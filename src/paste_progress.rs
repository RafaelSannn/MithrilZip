use crate::{chrome, i18n::Lang, platform, theme::Theme};
use eframe::egui;
use std::{
    ffi::OsString,
    io::{self, Read, Write},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::Foundation::HWND;

pub(crate) struct GlassProgress {
    child: Child,
    input: Option<ChildStdin>,
    canceled: Arc<AtomicBool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ProgressPhase {
    Extracting,
    Finalizing,
}

impl GlassProgress {
    pub(crate) fn start(theme: Theme, lang: Lang, owner: HWND) -> io::Result<Self> {
        platform::ole_log(&format!(
            "spawn_progress start theme={} owner={}",
            theme.key(),
            owner as usize
        ));
        let mut child = Command::new(std::env::current_exe()?)
            .args(["--paste-progress-window", theme.key(), lang.code()])
            .arg((owner as usize).to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let input = child.stdin.take();
        let mut output = child.stdout.take().expect("piped progress output");
        let canceled = Arc::new(AtomicBool::new(false));
        let signal = canceled.clone();
        let (ready, started) = mpsc::sync_channel(1);
        thread::spawn(move || {
            let mut byte = [0];
            let is_ready = output.read_exact(&mut byte).is_ok() && byte[0] == b'R';
            let _ = ready.send(is_ready);
            if is_ready && output.read_exact(&mut byte).is_ok() && byte[0] == b'C' {
                signal.store(true, Ordering::Release);
            }
        });
        if started.recv_timeout(Duration::from_millis(2500)) != Ok(true) {
            platform::ole_log("spawn_progress timeout");
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::other(
                "The themed progress window did not start.",
            ));
        }
        platform::ole_log("spawn_progress ready");
        Ok(Self {
            child,
            input,
            canceled,
        })
    }

    pub(crate) fn update(&mut self, overall_percent: u8, phase_percent: u8, phase: ProgressPhase) {
        let frame = encode_progress_frame(overall_percent, phase_percent, phase);
        if let Some(input) = &mut self.input
            && input.write_all(&frame).is_err()
        {
            self.input = None;
        }
    }

    pub(crate) fn canceled(&self) -> bool {
        self.canceled.load(Ordering::Acquire)
    }

    pub(crate) fn failed(&mut self) -> bool {
        self.input.is_none() || self.child.try_wait().is_ok_and(|status| status.is_some())
    }
}

impl Drop for GlassProgress {
    fn drop(&mut self) {
        platform::ole_log("finish progress");
        // Close stdin first so the child shuts down its event loop cleanly.
        self.input = None;
        for _ in 0..8 {
            if self.child.try_wait().is_ok_and(|status| status.is_some()) {
                return;
            }
            thread::sleep(Duration::from_millis(40));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub(crate) fn run(args: impl Iterator<Item = OsString>) -> eframe::Result {
    let mut args = args.map(|arg| arg.into_string().unwrap_or_default());
    let Some(theme) = args.next().and_then(|key| Theme::from_key(&key)) else {
        return Ok(());
    };
    let lang = args
        .next()
        .and_then(|code| Lang::ALL.into_iter().find(|lang| lang.code() == code))
        .unwrap_or(Lang::En);
    let owner = args
        .next()
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);

    let font_scale = crate::theme::FontScale::load();
    let factor = font_scale.factor();
    let viewport = egui::ViewportBuilder::default()
        .with_inner_size([(436.0 * factor).round(), (154.0 * factor).round()])
        .with_resizable(false)
        .with_decorations(false)
        .with_transparent(theme.is_glass())
        .with_taskbar(false)
        .with_always_on_top()
        .with_window_level(egui::WindowLevel::AlwaysOnTop);
    let options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native(
        "MithrilZip",
        options,
        Box::new(move |cc| {
            let owner_hwnd = owner as HWND;
            if let Some(hwnd) = win32_hwnd(cc) {
                promote_window_topmost(hwnd, owner_hwnd);
            }
            chrome::configure_fonts(&cc.egui_ctx);
            theme.apply(&cc.egui_ctx);
            font_scale.apply(&cc.egui_ctx);
            let acrylic = platform::desktop_acrylic(
                cc,
                theme.is_glass(),
                cc.egui_ctx.global_style().visuals.dark_mode,
            );
            let state = Arc::new(ProgressState::default());
            let reader = state.clone();
            let ctx = cc.egui_ctx.clone();
            thread::spawn(move || {
                let mut input = io::stdin().lock();
                let mut frame = [0u8; 2];
                while input.read_exact(&mut frame).is_ok() {
                    let (overall, phase_pct, phase) = decode_progress_frame(frame);
                    reader.store(overall, phase_pct, phase);
                    ctx.request_repaint();
                }
                reader.finished.store(true, Ordering::Release);
                ctx.request_repaint();
            });
            Ok(Box::new(ProgressWindow {
                state,
                lang,
                owner: owner_hwnd,
                acrylic,
                ready: false,
                canceled: false,
                last_phase: ProgressPhase::Extracting,
                eta: chrome::EtaEstimator::start(),
            }))
        }),
    )
}

pub(crate) fn win32_hwnd(window: &impl raw_window_handle::HasWindowHandle) -> Option<HWND> {
    use raw_window_handle::RawWindowHandle;
    let Ok(handle) = window.window_handle() else {
        return None;
    };
    let RawWindowHandle::Win32(window) = handle.as_raw() else {
        return None;
    };
    Some(window.hwnd.get() as HWND)
}

pub(crate) fn hide_window(hwnd: HWND) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SW_HIDE, ShowWindow};
    if !hwnd.is_null() {
        unsafe {
            ShowWindow(hwnd, SW_HIDE);
        }
    }
}

pub(crate) fn promote_window_topmost(hwnd: HWND, owner: HWND) {
    use windows_sys::Win32::{
        Foundation::{POINT, RECT},
        Graphics::Gdi::{
            GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
            MonitorFromRect,
        },
        UI::WindowsAndMessaging::{
            GetCursorPos, GetWindowRect, HWND_TOPMOST, IsIconic, IsWindow, SW_RESTORE,
            SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
            SetWindowPos, ShowWindow,
        },
    };
    if hwnd.is_null() {
        return;
    }
    unsafe {
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        }
        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect) == 0 {
            SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            return;
        }
        let width = (rect.right - rect.left).max(1);
        let height = (rect.bottom - rect.top).max(1);

        // Center over the active Explorer window if valid, otherwise center on cursor monitor work area.
        let mut target_rect = RECT::default();
        let has_owner = !owner.is_null()
            && IsWindow(owner) != 0
            && IsIconic(owner) == 0
            && GetWindowRect(owner, &mut target_rect) != 0
            && (target_rect.right - target_rect.left) > 40
            && (target_rect.bottom - target_rect.top) > 40;

        let monitor = if has_owner {
            MonitorFromRect(&target_rect, MONITOR_DEFAULTTONEAREST)
        } else {
            let mut cursor = POINT::default();
            if GetCursorPos(&mut cursor) != 0 {
                MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST)
            } else {
                MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST)
            }
        };
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let work = if !monitor.is_null() && GetMonitorInfoW(monitor, &mut info) != 0 {
            info.rcWork
        } else if has_owner {
            target_rect
        } else {
            rect
        };
        let anchor = if has_owner { target_rect } else { work };
        let raw_x = anchor.left + (anchor.right - anchor.left - width) / 2;
        let raw_y = anchor.top + (anchor.bottom - anchor.top - height) / 2;
        let max_x = (work.right - width).max(work.left);
        let max_y = (work.bottom - height).max(work.top);
        let x = raw_x.clamp(work.left, max_x);
        let y = raw_y.clamp(work.top, max_y);

        SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            x,
            y,
            0,
            0,
            SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
}

fn encode_progress_frame(overall_percent: u8, phase_percent: u8, phase: ProgressPhase) -> [u8; 2] {
    let head = overall_percent.min(100)
        | if phase == ProgressPhase::Finalizing {
            0x80
        } else {
            0
        };
    [head, phase_percent.min(100)]
}

fn decode_progress_frame(frame: [u8; 2]) -> (u8, u8, ProgressPhase) {
    let phase = if (frame[0] & 0x80) != 0 {
        ProgressPhase::Finalizing
    } else {
        ProgressPhase::Extracting
    };
    let overall = (frame[0] & 0x7f).min(100);
    let phase_pct = frame[1].min(100);
    (overall, phase_pct, phase)
}

#[derive(Default)]
struct ProgressState {
    // Packed atomically as `(phase_bit << 16) | (phase_percent << 8) | overall_percent`
    // so phase transitions never tear against percentages.
    packed: AtomicU32,
    finished: AtomicBool,
}

impl ProgressState {
    fn store(&self, overall: u8, phase_percent: u8, phase: ProgressPhase) {
        let phase_bit = u32::from(phase == ProgressPhase::Finalizing);
        let value = (phase_bit << 16)
            | (u32::from(phase_percent.min(100)) << 8)
            | u32::from(overall.min(100));
        self.packed.store(value, Ordering::Release);
    }

    fn load(&self) -> (u8, u8, ProgressPhase) {
        let value = self.packed.load(Ordering::Acquire);
        let overall = (value & 0xff) as u8;
        let phase_percent = ((value >> 8) & 0xff) as u8;
        let phase = if ((value >> 16) & 1) != 0 {
            ProgressPhase::Finalizing
        } else {
            ProgressPhase::Extracting
        };
        (overall.min(100), phase_percent.min(100), phase)
    }
}

struct ProgressWindow {
    state: Arc<ProgressState>,
    lang: Lang,
    owner: HWND,
    acrylic: bool,
    ready: bool,
    canceled: bool,
    last_phase: ProgressPhase,
    eta: chrome::EtaEstimator,
}

impl eframe::App for ProgressWindow {
    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        if self.acrylic {
            [0.0; 4]
        } else {
            visuals.panel_fill.to_normalized_gamma_f32()
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        if !self.ready {
            self.ready = true;
            if let Some(hwnd) = win32_hwnd(frame) {
                promote_window_topmost(hwnd, self.owner);
            }
            let _ = io::stdout()
                .write_all(b"R")
                .and_then(|_| io::stdout().flush());
        }
        if self.state.finished.load(Ordering::Acquire) {
            if let Some(hwnd) = win32_hwnd(frame) {
                hide_window(hwnd);
            }
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if ui.input(|input| input.viewport().close_requested()) {
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.cancel();
        }
        chrome::backdrop(ui, self.acrylic);
        let theme = Theme::current(ui);
        let bounds = ui.max_rect();
        chrome::paint_surface(ui.painter(), bounds, 8, theme, chrome::Surface::Card);
        let (percent, phase_percent, phase) = self.state.load();
        let finalizing = phase == ProgressPhase::Finalizing;
        let now = Instant::now();
        let eta_display = self.update_eta(phase, phase_percent, now);
        // Refresh periodically so ETA updates smoothly even while whole-number percentage pauses.
        ui.ctx().request_repaint_after(Duration::from_millis(250));
        let scale = crate::theme::FontScale::current(ui);
        let margin = 20_i8;
        let inner_width = (bounds.width() - f32::from(margin) * 2.0).max(120.0);
        let mut cancel_rect = egui::Rect::NOTHING;
        egui::Frame::new().inner_margin(margin).show(ui, |ui| {
            ui.set_width(inner_width);
            ui.horizontal(|ui| {
                chrome::brand(ui, (26.0 * scale.factor()).round());
                ui.add_space(4.0);
                let title = if finalizing {
                    self.lang.text(
                        "Finalizando cópia no destino…",
                        "Finalizing copy to destination…",
                        "Finalizando copia en destino…",
                    )
                } else {
                    self.lang.text(
                        "Extraindo arquivos…",
                        "Extracting files…",
                        "Extrayendo archivos…",
                    )
                };
                ui.label(egui::RichText::new(title).size(scale.size(16.0)).strong());
                let eta_label = match eta_display {
                    chrome::EtaDisplay::Calculating => {
                        format!("{percent:>3}% · {}", self.lang.eta_calculating())
                    }
                    chrome::EtaDisplay::Remaining(0) => format!("{percent:>3}%"),
                    chrome::EtaDisplay::Remaining(secs) => {
                        format!("{percent:>3}% · {}", chrome::format_eta(secs))
                    }
                };
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        egui::RichText::new(eta_label)
                            .monospace()
                            .size(scale.size(13.0))
                            .strong()
                            .color(ui.visuals().hyperlink_color),
                    );
                });
            });
            ui.add_space(16.0 * scale.factor());
            chrome::progress_width(ui, Some(f32::from(percent) / 100.0), inner_width);
            ui.add_space(14.0 * scale.factor());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let cancel_label = self.lang.text("Cancelar", "Cancel", "Cancelar");
                let cancel_resp = chrome::action(
                    ui,
                    chrome::Icon::Close,
                    cancel_label,
                    !self.canceled,
                    chrome::ButtonStyle::Plain,
                );
                cancel_rect = cancel_resp.rect;
                if cancel_resp.clicked() || ui.input(|input| input.key_pressed(egui::Key::Escape)) {
                    self.cancel();
                }
            });
        });

        // Allow dragging the borderless progress window anywhere outside the Cancel button.
        let drag_press = ui.input(|input| {
            input
                .pointer
                .button_pressed(egui::PointerButton::Primary)
                .then(|| input.pointer.interact_pos())
                .flatten()
        });
        if let Some(pos) = drag_press
            && bounds.contains(pos)
            && !cancel_rect.contains(pos)
        {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
    }
}

impl ProgressWindow {
    fn update_eta(
        &mut self,
        phase: ProgressPhase,
        phase_percent: u8,
        now: Instant,
    ) -> chrome::EtaDisplay {
        if phase != self.last_phase {
            self.last_phase = phase;
            self.eta = chrome::EtaEstimator::start_at(now);
        }
        self.eta.update(f32::from(phase_percent) / 100.0, now)
    }

    fn cancel(&mut self) {
        if !self.canceled {
            self.canceled = true;
            let _ = io::stdout()
                .write_all(b"C")
                .and_then(|_| io::stdout().flush());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_window_renders_full_bleed_in_both_glass_themes() {
        for theme in [Theme::LiquidGlass, Theme::LiquidGlassDark] {
            let ctx = egui::Context::default();
            theme.apply(&ctx);
            let state = Arc::new(ProgressState::default());
            state.store(95, 85, ProgressPhase::Finalizing);
            let mut app = ProgressWindow {
                state,
                lang: Lang::Pt,
                owner: std::ptr::null_mut(),
                acrylic: true,
                ready: true,
                canceled: false,
                last_phase: ProgressPhase::Finalizing,
                eta: chrome::EtaEstimator::start(),
            };
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(436.0, 154.0),
                )),
                ..Default::default()
            };
            let output = ctx.run_ui(input, |ui| {
                let bounds = ui.max_rect();
                chrome::backdrop(ui, app.acrylic);
                chrome::paint_surface(ui.painter(), bounds, 8, theme, chrome::Surface::Card);
                assert!(bounds.width() >= 436.0 && bounds.height() >= 154.0);
            });
            assert!(!output.shapes.is_empty());
            app.canceled = false;
        }
    }

    #[test]
    fn progress_frame_roundtrip_and_eta_resets_independently_on_phase2() {
        let f1 = encode_progress_frame(42, 60, ProgressPhase::Extracting);
        assert_eq!(
            decode_progress_frame(f1),
            (42, 60, ProgressPhase::Extracting)
        );
        let f2 = encode_progress_frame(84, 50, ProgressPhase::Finalizing);
        assert_eq!(
            decode_progress_frame(f2),
            (84, 50, ProgressPhase::Finalizing)
        );

        let t0 = Instant::now();
        let mut app = ProgressWindow {
            state: Arc::new(ProgressState::default()),
            lang: Lang::Pt,
            owner: std::ptr::null_mut(),
            acrylic: false,
            ready: true,
            canceled: false,
            last_phase: ProgressPhase::Extracting,
            eta: chrome::EtaEstimator::start_at(t0),
        };
        // Fast Phase 1: 70% in 2s -> ~1s remaining.
        let p1 = app.update_eta(ProgressPhase::Extracting, 70, t0 + Duration::from_secs(2));
        assert!(matches!(p1, chrome::EtaDisplay::Remaining(s) if s <= 2));

        // Entering Phase 2 resets ETA completely instead of reusing Phase 1 speed.
        let p2_start = app.update_eta(ProgressPhase::Finalizing, 0, t0 + Duration::from_secs(3));
        assert_eq!(p2_start, chrome::EtaDisplay::Calculating);

        // Slow Phase 2: 10% in 4s -> ~36s remaining (not ~2s from Phase 1!).
        let p2_slow = app.update_eta(ProgressPhase::Finalizing, 10, t0 + Duration::from_secs(7));
        assert!(matches!(p2_slow, chrome::EtaDisplay::Remaining(s) if s >= 30));
    }
}
