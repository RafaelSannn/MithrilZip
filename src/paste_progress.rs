use crate::{chrome, i18n::Lang, platform, theme::Theme};
use eframe::egui;
use std::{
    ffi::OsString,
    io::{self, Read, Write},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};
use windows_sys::Win32::Foundation::HWND;

pub(crate) struct GlassProgress {
    child: Child,
    input: Option<ChildStdin>,
    canceled: Arc<AtomicBool>,
}

impl GlassProgress {
    pub(crate) fn start(theme: Theme, lang: Lang, owner: HWND) -> io::Result<Self> {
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
        if started.recv_timeout(Duration::from_millis(750)) != Ok(true) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::other(
                "The themed progress window did not start.",
            ));
        }
        Ok(Self {
            child,
            input,
            canceled,
        })
    }

    pub(crate) fn update(&mut self, percent: u8) {
        if let Some(input) = &mut self.input
            && input.write_all(&[percent]).is_err()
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
        // Close stdin first so the child shuts down its event loop cleanly.
        self.input = None;
        for _ in 0..5 {
            if self.child.try_wait().is_ok_and(|status| status.is_some()) {
                return;
            }
            thread::sleep(Duration::from_millis(50));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub(crate) fn run(args: impl Iterator<Item = OsString>) -> eframe::Result {
    let mut args = args.map(|arg| arg.into_string().unwrap_or_default());
    let Some(theme) = args
        .next()
        .and_then(|key| Theme::from_key(&key))
        .filter(|theme| theme.is_glass())
    else {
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

    let viewport = egui::ViewportBuilder::default()
        .with_inner_size([434.0, 148.0])
        .with_resizable(false)
        .with_decorations(false)
        .with_transparent(true)
        .with_taskbar(false)
        .with_always_on_top();
    let options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native(
        "MithrilZip",
        options,
        Box::new(move |cc| {
            set_owner(cc, owner as HWND);
            crate::chrome::configure_fonts(&cc.egui_ctx);
            theme.apply(&cc.egui_ctx);
            crate::theme::FontScale::load().apply(&cc.egui_ctx);
            let acrylic = platform::desktop_acrylic(cc, true, theme == Theme::LiquidGlassDark);
            let state = Arc::new(ProgressState::default());
            let reader = state.clone();
            let ctx = cc.egui_ctx.clone();
            thread::spawn(move || {
                let mut input = io::stdin().lock();
                let mut byte = [0];
                while input.read_exact(&mut byte).is_ok() {
                    reader.percent.store(byte[0].min(100), Ordering::Relaxed);
                    ctx.request_repaint();
                }
                reader.finished.store(true, Ordering::Release);
                ctx.request_repaint();
            });
            Ok(Box::new(ProgressWindow {
                state,
                lang,
                acrylic,
                ready: false,
                canceled: false,
            }))
        }),
    )
}

fn set_owner(window: &impl raw_window_handle::HasWindowHandle, owner: HWND) {
    use raw_window_handle::RawWindowHandle;
    use windows_sys::Win32::{
        Foundation::RECT,
        UI::WindowsAndMessaging::{
            GetWindowRect, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos,
        },
    };
    if owner.is_null() {
        return;
    }
    let Ok(handle) = window.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(window) = handle.as_raw() else {
        return;
    };
    let hwnd = window.hwnd.get() as HWND;
    let (mut owner_rect, mut rect) = (RECT::default(), RECT::default());
    unsafe {
        // Position over the paste target without setting GWLP_HWNDPARENT across
        // processes, which would attach input queues to File Explorer.
        if GetWindowRect(owner, &mut owner_rect) != 0 && GetWindowRect(hwnd, &mut rect) != 0 {
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                owner_rect.left
                    + (owner_rect.right - owner_rect.left - (rect.right - rect.left)) / 2,
                owner_rect.top
                    + (owner_rect.bottom - owner_rect.top - (rect.bottom - rect.top)) / 2,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE,
            );
        }
    }
}

#[derive(Default)]
struct ProgressState {
    percent: AtomicU8,
    finished: AtomicBool,
}

struct ProgressWindow {
    state: Arc<ProgressState>,
    lang: Lang,
    acrylic: bool,
    ready: bool,
    canceled: bool,
}

impl eframe::App for ProgressWindow {
    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        if self.acrylic {
            [0.0; 4]
        } else {
            visuals.panel_fill.to_normalized_gamma_f32()
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if !self.ready {
            self.ready = true;
            let _ = io::stdout()
                .write_all(b"R")
                .and_then(|_| io::stdout().flush());
        }
        if self.state.finished.load(Ordering::Acquire) {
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
        let background = ui.painter().add(egui::Shape::Noop);
        let percent = self.state.percent.load(Ordering::Relaxed);
        let width = ui.available_width() - 36.0;
        let frame = egui::Frame::new().inner_margin(18);
        let content = frame.show(ui, |ui| {
            ui.set_min_width(width);
            ui.heading(self.lang.text(
                "Preparando para colar",
                "Preparing to paste",
                "Preparando para pegar",
            ));
            ui.add_space(13.0);
            ui.horizontal(|ui| {
                chrome::progress_width(ui, Some(f32::from(percent) / 100.0), width - 44.0);
                ui.label(format!("{percent}%"));
            });
            ui.add_space(10.0);
            if ui
                .add_enabled(
                    !self.canceled,
                    egui::Button::new(self.lang.text("Cancelar", "Cancel", "Cancelar")),
                )
                .clicked()
                || ui.input(|input| input.key_pressed(egui::Key::Escape))
            {
                self.cancel();
            }
        });
        ui.painter().set(
            background,
            chrome::surface_shape(
                ui.painter(),
                content.response.rect,
                16,
                theme,
                chrome::Surface::Card,
            ),
        );
    }
}

impl ProgressWindow {
    fn cancel(&mut self) {
        if !self.canceled {
            self.canceled = true;
            let _ = io::stdout()
                .write_all(b"C")
                .and_then(|_| io::stdout().flush());
        }
    }
}
