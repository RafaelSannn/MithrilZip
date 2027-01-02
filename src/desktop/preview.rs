use super::size_text;
use crate::{
    chrome::{self, ButtonStyle, Icon},
    i18n::Lang,
    theme::{FontScale, Theme},
};
use eframe::egui::{self, Color32, ColorImage, Pos2, Rect, RichText, Stroke, TextureHandle, Vec2};
use image::{GenericImageView, ImageReader, Limits, imageops::FilterType};
use mithrilzip::archive::{Archive, Engine, Entry};
use mithrilzip::performance::Controller;
use std::{
    io::Cursor,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

pub(crate) const TEXT_STREAM_MAX_BYTES: usize = 512 * 1024;
pub(crate) const TEXT_DECLARED_MAX_BYTES: u64 = 16 * 1024 * 1024;
pub(crate) const IMAGE_MAX_BYTES: usize = 12 * 1024 * 1024;
pub(crate) const HEURISTIC_MAX_BYTES: u64 = 512 * 1024;

const DEBOUNCE_DURATION: Duration = Duration::from_millis(120);
const COPIED_FEEDBACK_DURATION: Duration = Duration::from_millis(1500);
const MAX_IMAGE_DIMENSION: u32 = 8192;
const MAX_GPU_TEXTURE_SIDE: u32 = 2048;
const MAX_IMAGE_DECODE_ALLOC: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PreviewKind {
    Directory,
    Text,
    Image,
    Binary,
    Heuristic,
}

#[derive(Debug, Clone)]
pub(crate) struct EntryMeta {
    pub(crate) name: String,
    pub(crate) path: String,
    pub(crate) directory: bool,
    pub(crate) size: Option<u64>,
    pub(crate) packed_size: Option<u64>,
    pub(crate) modified: String,
    pub(crate) encrypted: bool,
}

impl EntryMeta {
    fn from_entry(entry: &Entry) -> Self {
        Self {
            name: entry.name().to_owned(),
            path: entry.path.clone(),
            directory: entry.directory,
            size: entry.size,
            packed_size: entry.packed_size,
            modified: entry.modified.clone(),
            encrypted: entry.encrypted,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FallbackReason {
    Directory,
    Binary,
    TooLarge,
    PasswordRequired,
    SpecialEntry,
    UnsupportedFormat,
    DecodeFailed,
}

#[derive(Debug, Clone)]
pub(crate) struct DecodedImage {
    pub(crate) orig_width: u32,
    pub(crate) orig_height: u32,
    pub(crate) tex_width: usize,
    pub(crate) tex_height: usize,
    pub(crate) rgba: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PreviewTarget {
    archive_path: PathBuf,
    entry_id: usize,
    password_present: bool,
}

enum PreviewPlan {
    Immediate(FallbackReason),
    Fetch { kind: PreviewKind, max_bytes: usize },
}

enum WorkerPayload {
    Text {
        content: String,
        truncated: bool,
        loaded_bytes: usize,
    },
    Image {
        decoded: DecodedImage,
        byte_len: usize,
    },
    Fallback(FallbackReason),
}

struct PreviewOutcome {
    generation: u64,
    meta: EntryMeta,
    payload: WorkerPayload,
}

struct InFlightPreview {
    cancel: Arc<AtomicBool>,
    receiver: mpsc::Receiver<PreviewOutcome>,
}

struct PendingFetch {
    target: PreviewTarget,
    meta: EntryMeta,
    kind: PreviewKind,
    max_bytes: usize,
    due_at: Instant,
}

enum PreviewState {
    Empty,
    Loading {
        meta: EntryMeta,
    },
    Text {
        meta: EntryMeta,
        content: String,
        truncated: bool,
        loaded_bytes: usize,
    },
    Image {
        meta: EntryMeta,
        width: u32,
        height: u32,
        byte_len: usize,
    },
    Fallback {
        meta: EntryMeta,
        reason: FallbackReason,
    },
}

pub(crate) struct QuickPreview {
    open: bool,
    generation: u64,
    target: Option<PreviewTarget>,
    pending: Option<PendingFetch>,
    in_flight: Option<InFlightPreview>,
    state: PreviewState,
    texture: Option<TextureHandle>,
    copied_until: Option<Instant>,
}

impl Default for QuickPreview {
    fn default() -> Self {
        Self::new()
    }
}

impl QuickPreview {
    pub(crate) fn new() -> Self {
        Self {
            open: false,
            generation: 0,
            target: None,
            pending: None,
            in_flight: None,
            state: PreviewState::Empty,
            texture: None,
            copied_until: None,
        }
    }

    pub(crate) fn is_open(&self) -> bool {
        self.open
    }

    pub(crate) fn close(&mut self) {
        self.open = false;
        self.reset_contents();
    }

    /// Discards any active worker, pending debounce, cached target, and GPU texture handle.
    pub(crate) fn reset_contents(&mut self) {
        self.cancel_active();
        self.target = None;
        self.state = PreviewState::Empty;
        self.copied_until = None;
    }

    fn cancel_active(&mut self) {
        if let Some(in_flight) = self.in_flight.take() {
            in_flight.cancel.store(true, Ordering::Relaxed);
        }
        self.pending = None;
        self.texture = None;
        self.generation = self.generation.wrapping_add(1);
    }

    pub(crate) fn toggle(
        &mut self,
        archive: &Arc<Archive>,
        entry_id: Option<usize>,
        password: Option<&str>,
    ) {
        if self.open {
            self.close();
        } else {
            self.open = true;
            self.sync_selection(archive, entry_id, password, true);
        }
    }

    pub(crate) fn open_entry(
        &mut self,
        archive: &Arc<Archive>,
        entry_id: usize,
        password: Option<&str>,
    ) {
        self.open = true;
        self.sync_selection(archive, Some(entry_id), password, true);
    }

    pub(crate) fn sync_selection(
        &mut self,
        archive: &Arc<Archive>,
        entry_id: Option<usize>,
        password: Option<&str>,
        immediate: bool,
    ) {
        if !self.open {
            return;
        }
        let Some(entry_id) = entry_id else {
            if self.target.is_some() || !matches!(self.state, PreviewState::Empty) {
                self.reset_contents();
            }
            return;
        };
        let Some(entry) = archive.entries.get(entry_id) else {
            self.reset_contents();
            return;
        };
        let new_target = PreviewTarget {
            archive_path: archive.path.clone(),
            entry_id,
            password_present: password.is_some(),
        };
        if self.target.as_ref() == Some(&new_target) {
            return;
        }

        self.cancel_active();
        self.copied_until = None;
        self.target = Some(new_target.clone());
        let meta = EntryMeta::from_entry(entry);

        match plan_preview(entry, password.is_some()) {
            PreviewPlan::Immediate(reason) => {
                self.state = PreviewState::Fallback { meta, reason };
            }
            PreviewPlan::Fetch { kind, max_bytes } => {
                let due_at = if immediate {
                    Instant::now()
                } else {
                    Instant::now() + DEBOUNCE_DURATION
                };
                self.state = PreviewState::Loading { meta: meta.clone() };
                self.pending = Some(PendingFetch {
                    target: new_target,
                    meta,
                    kind,
                    max_bytes,
                    due_at,
                });
            }
        }
    }

    pub(crate) fn tick(
        &mut self,
        ctx: &egui::Context,
        archive: Option<&Arc<Archive>>,
        password: Option<&str>,
        performance: &Controller,
    ) {
        if !self.open {
            return;
        }
        let Some(archive) = archive else {
            self.close();
            return;
        };

        if let Some(until) = self.copied_until {
            let now = Instant::now();
            if now >= until {
                self.copied_until = None;
            } else {
                ctx.request_repaint_after(until.saturating_duration_since(now));
            }
        }

        if let Some(pending) = &self.pending {
            let now = Instant::now();
            if now < pending.due_at {
                ctx.request_repaint_after(pending.due_at.saturating_duration_since(now));
            } else {
                let pending = self.pending.take().expect("pending preview");
                self.spawn_worker(ctx, archive.clone(), password, performance.clone(), pending);
            }
        }

        if let Some(in_flight) = &self.in_flight {
            match in_flight.receiver.try_recv() {
                Ok(outcome) => {
                    self.in_flight = None;
                    if outcome.generation != self.generation {
                        return;
                    }
                    self.apply_outcome(ctx, outcome);
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.in_flight = None;
                    if let PreviewState::Loading { meta } = &self.state {
                        self.state = PreviewState::Fallback {
                            meta: meta.clone(),
                            reason: FallbackReason::UnsupportedFormat,
                        };
                    }
                }
            }
        }
    }

    fn spawn_worker(
        &mut self,
        ctx: &egui::Context,
        archive: Arc<Archive>,
        password: Option<&str>,
        performance: Controller,
        pending: PendingFetch,
    ) {
        let generation = self.generation;
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = cancel.clone();
        let (send, receiver) = mpsc::channel();
        let secret = password.map(str::to_owned);
        let ctx = ctx.clone();

        thread::spawn(move || {
            let payload = run_preview_job(
                &archive,
                pending.target.entry_id,
                secret.as_deref(),
                pending.kind,
                pending.max_bytes,
                performance,
                &worker_cancel,
            );
            if !worker_cancel.load(Ordering::Relaxed) {
                let _ = send.send(PreviewOutcome {
                    generation,
                    meta: pending.meta,
                    payload,
                });
                ctx.request_repaint();
            }
        });

        self.in_flight = Some(InFlightPreview { cancel, receiver });
    }

    fn apply_outcome(&mut self, ctx: &egui::Context, outcome: PreviewOutcome) {
        // Always release any prior GPU texture before updating state.
        self.texture = None;
        match outcome.payload {
            WorkerPayload::Text {
                content,
                truncated,
                loaded_bytes,
            } => {
                self.state = PreviewState::Text {
                    meta: outcome.meta,
                    content,
                    truncated,
                    loaded_bytes,
                };
            }
            WorkerPayload::Image { decoded, byte_len } => {
                let color_image = ColorImage::from_rgba_unmultiplied(
                    [decoded.tex_width, decoded.tex_height],
                    &decoded.rgba,
                );
                let handle = ctx.load_texture(
                    format!("quick-preview-{}", self.generation),
                    color_image,
                    egui::TextureOptions::LINEAR,
                );
                self.texture = Some(handle);
                self.state = PreviewState::Image {
                    meta: outcome.meta,
                    width: decoded.orig_width,
                    height: decoded.orig_height,
                    byte_len,
                };
            }
            WorkerPayload::Fallback(reason) => {
                self.state = PreviewState::Fallback {
                    meta: outcome.meta,
                    reason,
                };
            }
        }
    }

    pub(crate) fn ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, lang: Lang, theme: Theme) {
        let scale = FontScale::current(ui);
        let mut close_requested = false;

        let (header_icon, meta_opt) = match &self.state {
            PreviewState::Empty => (Icon::Eye, None),
            PreviewState::Loading { meta } => (icon_for_meta(meta), Some(meta)),
            PreviewState::Text { meta, .. } => (Icon::File, Some(meta)),
            PreviewState::Image { meta, .. } => (Icon::Pictures, Some(meta)),
            PreviewState::Fallback { meta, reason } => (
                match reason {
                    FallbackReason::Directory => Icon::Folder,
                    FallbackReason::PasswordRequired => Icon::Lock,
                    _ => icon_for_meta(meta),
                },
                Some(meta),
            ),
        };

        // Header bar with item icon, truncated title, and compact close button.
        ui.horizontal(|ui| {
            let icon_color = if meta_opt.is_some_and(|m| m.directory || m.encrypted) {
                ui.visuals().hyperlink_color
            } else {
                ui.visuals().weak_text_color()
            };
            let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(20.0), egui::Sense::hover());
            header_icon.paint(ui.painter(), icon_rect, icon_color);

            let close_space = 38.0;
            let title_width = (ui.available_width() - close_space).max(40.0);
            ui.allocate_ui_with_layout(
                Vec2::new(title_width, (26.0 * scale.factor()).round()),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_max_width(title_width);
                    let title = meta_opt.map_or(lang.preview_button(), |m| m.name.as_str());
                    let label = ui.add(
                        egui::Label::new(RichText::new(title).size(scale.size(15.0)).strong())
                            .truncate(),
                    );
                    if let Some(meta) = meta_opt {
                        label.on_hover_text(meta.path.as_str());
                    }
                },
            );

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let close = chrome::action(
                    ui,
                    Icon::Close,
                    lang.preview_close_tooltip(),
                    true,
                    ButtonStyle::Compact,
                );
                if close.clicked() {
                    close_requested = true;
                }
            });
        });

        if let Some(meta) = meta_opt {
            let mut parts = Vec::new();
            if !meta.directory
                && let Some(size) = meta.size
            {
                parts.push(size_text(size));
            }
            if let Some(date) = meta.modified.get(..16)
                && !date.is_empty()
            {
                parts.push(date.to_owned());
            }
            if !parts.is_empty() {
                ui.label(
                    RichText::new(parts.join(" · "))
                        .size(scale.size(12.0))
                        .color(ui.visuals().weak_text_color()),
                );
            }
        }

        ui.add_space(6.0);
        ui.separator();
        ui.add_space(8.0);

        let copied_now = self.copied_until.is_some();
        let mut trigger_copy: Option<String> = None;

        match &self.state {
            PreviewState::Empty => {
                ui.centered_and_justified(|ui| {
                    ui.label(
                        RichText::new(lang.preview_empty()).color(ui.visuals().weak_text_color()),
                    );
                });
            }
            PreviewState::Loading { .. } => {
                if let Some(pending) = &self.pending {
                    let wait = pending.due_at.saturating_duration_since(Instant::now());
                    if wait.is_zero() {
                        ctx.request_repaint();
                    } else {
                        ctx.request_repaint_after(wait);
                    }
                }
                ui.centered_and_justified(|ui| {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(lang.preview_loading())
                                .color(ui.visuals().weak_text_color()),
                        );
                    });
                });
            }
            PreviewState::Text {
                content,
                truncated,
                loaded_bytes,
                ..
            } => {
                ui.horizontal_wrapped(|ui| {
                    let copy_label = if copied_now {
                        lang.preview_copied()
                    } else {
                        lang.preview_copy_text()
                    };
                    if chrome::action(
                        ui,
                        Icon::Copy,
                        copy_label,
                        !content.is_empty(),
                        if copied_now {
                            ButtonStyle::Primary
                        } else {
                            ButtonStyle::Plain
                        },
                    )
                    .clicked()
                    {
                        trigger_copy = Some(content.clone());
                    }
                    if *truncated {
                        ui.label(
                            RichText::new(format!(
                                "{} {}",
                                lang.preview_truncated_notice(),
                                size_text(*loaded_bytes as u64)
                            ))
                            .size(scale.size(12.0))
                            .color(ui.visuals().warn_fg_color),
                        );
                    }
                });
                ui.add_space(8.0);

                let code_frame = code_surface_frame(ui, theme);
                code_frame.show(ui, |ui| {
                    ui.set_min_size(ui.available_size());
                    egui::ScrollArea::both()
                        .id_salt(("quick-preview-text", self.generation))
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(content).monospace().size(scale.size(12.5)),
                                )
                                .selectable(true)
                                .wrap_mode(egui::TextWrapMode::Extend),
                            );
                        });
                });
            }
            PreviewState::Image {
                width,
                height,
                byte_len,
                ..
            } => {
                let footer_h = (28.0 * scale.factor()).round();
                let canvas_size = Vec2::new(
                    ui.available_width().max(40.0),
                    (ui.available_height() - footer_h - 8.0).max(60.0),
                );
                let (canvas_rect, _) = ui.allocate_exact_size(canvas_size, egui::Sense::hover());

                if let Some(texture) = &self.texture {
                    let nat_w = (*width).max(1) as f32;
                    let nat_h = (*height).max(1) as f32;
                    let pad = 10.0;
                    let fit_w = (canvas_rect.width() - pad * 2.0).max(16.0);
                    let fit_h = (canvas_rect.height() - pad * 2.0).max(16.0);
                    let max_scale = if (*width).max(*height) <= 64 {
                        2.0
                    } else {
                        1.0
                    };
                    let ratio = (fit_w / nat_w).min(fit_h / nat_h).min(max_scale);
                    let display_size =
                        Vec2::new((nat_w * ratio).max(1.0), (nat_h * ratio).max(1.0));
                    let img_rect = Rect::from_center_size(canvas_rect.center(), display_size);

                    paint_checkerboard(ui, img_rect, theme);
                    egui::Image::new((texture.id(), display_size)).paint_at(ui, img_rect);
                    ui.painter().rect_stroke(
                        img_rect,
                        4.0,
                        Stroke::new(1.0_f32, ui.visuals().widgets.noninteractive.bg_stroke.color),
                        egui::StrokeKind::Outside,
                    );
                }

                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("{width} × {height} px"))
                            .monospace()
                            .size(scale.size(12.5))
                            .color(ui.visuals().weak_text_color()),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(size_text(*byte_len as u64))
                                .size(scale.size(12.5))
                                .color(ui.visuals().weak_text_color()),
                        );
                    });
                });
            }
            PreviewState::Fallback { meta, reason } => {
                egui::ScrollArea::vertical()
                    .id_salt(("quick-preview-fallback", self.generation))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.add_space(10.0);
                        ui.vertical_centered(|ui| {
                            let badge_size = Vec2::splat((46.0 * scale.factor()).round());
                            let (badge_rect, _) =
                                ui.allocate_exact_size(badge_size, egui::Sense::hover());
                            ui.painter()
                                .rect_filled(badge_rect, 12.0, ui.visuals().faint_bg_color);
                            let icon = match reason {
                                FallbackReason::Directory => Icon::Folder,
                                FallbackReason::PasswordRequired => Icon::Lock,
                                _ => Icon::File,
                            };
                            icon.paint(
                                ui.painter(),
                                Rect::from_center_size(badge_rect.center(), Vec2::splat(24.0)),
                                ui.visuals().hyperlink_color,
                            );
                            ui.add_space(10.0);
                            ui.label(
                                RichText::new(fallback_reason_text(lang, reason))
                                    .size(scale.size(13.5))
                                    .color(ui.visuals().weak_text_color()),
                            );
                        });
                        ui.add_space(16.0);
                        render_metadata_card(ui, meta, lang, theme, scale);
                    });
            }
        }

        if let Some(text) = trigger_copy {
            ctx.copy_text(text);
            self.copied_until = Some(Instant::now() + COPIED_FEEDBACK_DURATION);
            ctx.request_repaint_after(COPIED_FEEDBACK_DURATION);
        }
        if close_requested {
            self.close();
        }
    }
}

fn icon_for_meta(meta: &EntryMeta) -> Icon {
    if meta.directory {
        Icon::Folder
    } else if meta.encrypted {
        Icon::Lock
    } else if classify_entry(&meta.name, false) == PreviewKind::Image {
        Icon::Pictures
    } else {
        Icon::File
    }
}

fn fallback_reason_text(lang: Lang, reason: &FallbackReason) -> &'static str {
    match reason {
        FallbackReason::Directory => lang.preview_reason_directory(),
        FallbackReason::Binary => lang.preview_reason_binary(),
        FallbackReason::TooLarge => lang.preview_reason_too_large(),
        FallbackReason::PasswordRequired => lang.preview_reason_password(),
        FallbackReason::SpecialEntry => lang.preview_reason_special(),
        FallbackReason::UnsupportedFormat => lang.preview_reason_unsupported(),
        FallbackReason::DecodeFailed => lang.preview_reason_decode_failed(),
    }
}

fn code_surface_frame(ui: &egui::Ui, theme: Theme) -> egui::Frame {
    let visuals = ui.visuals();
    let fill = if theme.is_glass() {
        let base = visuals.extreme_bg_color;
        Color32::from_rgba_unmultiplied(
            base.r(),
            base.g(),
            base.b(),
            if visuals.dark_mode { 150 } else { 190 },
        )
    } else {
        visuals.faint_bg_color
    };
    egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::new(
            1.0_f32,
            visuals.widgets.noninteractive.bg_stroke.color,
        ))
        .corner_radius(10)
        .inner_margin(egui::Margin::same(10))
}

fn paint_checkerboard(ui: &egui::Ui, rect: Rect, theme: Theme) {
    let dark = ui.visuals().dark_mode;
    let (a, b) = if dark {
        (Color32::from_rgb(38, 42, 50), Color32::from_rgb(52, 58, 68))
    } else if theme.is_glass() {
        (
            Color32::from_rgba_unmultiplied(245, 248, 252, 220),
            Color32::from_rgba_unmultiplied(220, 226, 236, 220),
        )
    } else {
        (
            Color32::from_rgb(242, 244, 248),
            Color32::from_rgb(220, 224, 232),
        )
    };
    let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(rect));
    painter.rect_filled(rect, 4.0, a);
    let tile = 10.0;
    let cols = ((rect.width() / tile).ceil() as usize).min(256);
    let rows = ((rect.height() / tile).ceil() as usize).min(256);
    for row in 0..rows {
        for col in 0..cols {
            if (row + col) % 2 == 1 {
                let min = Pos2::new(
                    rect.left() + col as f32 * tile,
                    rect.top() + row as f32 * tile,
                );
                let cell = Rect::from_min_size(min, Vec2::splat(tile)).intersect(rect);
                painter.rect_filled(cell, 0.0, b);
            }
        }
    }
}

fn render_metadata_card(
    ui: &mut egui::Ui,
    meta: &EntryMeta,
    lang: Lang,
    theme: Theme,
    scale: FontScale,
) {
    let uncompressed = if meta.directory {
        "—".to_owned()
    } else {
        meta.size.map(size_text).unwrap_or_else(|| "—".to_owned())
    };
    let compressed = if meta.directory {
        "—".to_owned()
    } else {
        meta.packed_size
            .map(size_text)
            .unwrap_or_else(|| "—".to_owned())
    };
    let ratio = if meta.directory {
        "—".to_owned()
    } else {
        compression_ratio_text(meta.size, meta.packed_size).unwrap_or_else(|| "—".to_owned())
    };
    let modified = meta
        .modified
        .get(..19)
        .filter(|s| !s.is_empty())
        .unwrap_or("—");

    let frame = code_surface_frame(ui, theme);
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        let rows = [
            (lang.preview_meta_name(), meta.name.as_str()),
            (lang.preview_meta_uncompressed(), uncompressed.as_str()),
            (lang.preview_meta_compressed(), compressed.as_str()),
            (lang.preview_meta_ratio(), ratio.as_str()),
            (lang.preview_meta_modified(), modified),
        ];
        for (idx, (label, value)) in rows.into_iter().enumerate() {
            if idx > 0 {
                ui.add_space(6.0);
            }
            ui.label(
                RichText::new(label)
                    .size(scale.size(11.5))
                    .color(ui.visuals().weak_text_color()),
            );
            ui.add(
                egui::Label::new(RichText::new(value).size(scale.size(13.0)))
                    .truncate()
                    .selectable(true),
            )
            .on_hover_text(value);
        }
    });
}

fn plan_preview(entry: &Entry, has_password: bool) -> PreviewPlan {
    if entry.directory {
        return PreviewPlan::Immediate(FallbackReason::Directory);
    }
    if entry.is_special() {
        return PreviewPlan::Immediate(FallbackReason::SpecialEntry);
    }
    if entry.encrypted && !has_password {
        return PreviewPlan::Immediate(FallbackReason::PasswordRequired);
    }
    let kind = classify_entry(entry.name(), entry.directory);
    match kind {
        PreviewKind::Directory => PreviewPlan::Immediate(FallbackReason::Directory),
        PreviewKind::Binary => PreviewPlan::Immediate(FallbackReason::Binary),
        PreviewKind::Text => {
            if entry
                .size
                .is_some_and(|size| size > TEXT_DECLARED_MAX_BYTES)
            {
                return PreviewPlan::Immediate(FallbackReason::TooLarge);
            }
            PreviewPlan::Fetch {
                kind,
                max_bytes: TEXT_STREAM_MAX_BYTES,
            }
        }
        PreviewKind::Image => {
            if entry.size.is_some_and(|size| size > IMAGE_MAX_BYTES as u64) {
                return PreviewPlan::Immediate(FallbackReason::TooLarge);
            }
            PreviewPlan::Fetch {
                kind,
                max_bytes: IMAGE_MAX_BYTES,
            }
        }
        PreviewKind::Heuristic => {
            if entry.size.is_some_and(|size| size > HEURISTIC_MAX_BYTES) {
                return PreviewPlan::Immediate(FallbackReason::Binary);
            }
            PreviewPlan::Fetch {
                kind,
                max_bytes: TEXT_STREAM_MAX_BYTES,
            }
        }
    }
}

fn run_preview_job(
    archive: &Arc<Archive>,
    entry_id: usize,
    password: Option<&str>,
    kind: PreviewKind,
    max_bytes: usize,
    performance: Controller,
    cancel: &AtomicBool,
) -> WorkerPayload {
    let engine = match Engine::discover() {
        Ok(engine) => engine.with_performance(performance),
        Err(_) => return WorkerPayload::Fallback(FallbackReason::UnsupportedFormat),
    };
    let preview = match engine.read_entry_bytes(archive, entry_id, password, max_bytes, cancel) {
        Ok(bytes) => bytes,
        Err(error) if error.needs_password => {
            return WorkerPayload::Fallback(FallbackReason::PasswordRequired);
        }
        Err(_) => {
            return WorkerPayload::Fallback(FallbackReason::UnsupportedFormat);
        }
    };
    if cancel.load(Ordering::Relaxed) {
        return WorkerPayload::Fallback(FallbackReason::UnsupportedFormat);
    }

    match kind {
        PreviewKind::Text => match decode_preview_text(&preview.data, preview.truncated, false) {
            Some(content) => WorkerPayload::Text {
                content,
                truncated: preview.truncated,
                loaded_bytes: preview.data.len(),
            },
            None => WorkerPayload::Fallback(FallbackReason::Binary),
        },
        PreviewKind::Heuristic => {
            match decode_preview_text(&preview.data, preview.truncated, true) {
                Some(content) => WorkerPayload::Text {
                    content,
                    truncated: preview.truncated,
                    loaded_bytes: preview.data.len(),
                },
                None => WorkerPayload::Fallback(FallbackReason::Binary),
            }
        }
        PreviewKind::Image => {
            if preview.truncated {
                return WorkerPayload::Fallback(FallbackReason::TooLarge);
            }
            let byte_len = preview.data.len();
            match decode_preview_image(&preview.data) {
                Ok(decoded) => WorkerPayload::Image { decoded, byte_len },
                Err(_) => WorkerPayload::Fallback(FallbackReason::DecodeFailed),
            }
        }
        PreviewKind::Directory => WorkerPayload::Fallback(FallbackReason::Directory),
        PreviewKind::Binary => WorkerPayload::Fallback(FallbackReason::Binary),
    }
}

pub(crate) fn classify_entry(name: &str, directory: bool) -> PreviewKind {
    if directory {
        return PreviewKind::Directory;
    }
    let ext = Path::new(name)
        .extension()
        .and_then(|s| s.to_str())
        .map(str::to_ascii_lowercase);
    if let Some(ext) = ext.as_deref() {
        return match ext {
            // Text / code / config / logs
            "txt" | "md" | "markdown" | "json" | "jsonc" | "toml" | "yaml" | "yml" | "xml"
            | "csv" | "tsv" | "ini" | "cfg" | "conf" | "log" | "rs" | "py" | "js" | "mjs"
            | "cjs" | "jsx" | "ts" | "tsx" | "html" | "htm" | "css" | "scss" | "less" | "c"
            | "cpp" | "cc" | "cxx" | "h" | "hpp" | "hh" | "java" | "kt" | "go" | "rb" | "php"
            | "sh" | "bash" | "zsh" | "fish" | "ps1" | "psm1" | "bat" | "cmd" | "sql" | "lua"
            | "env" | "gitignore" | "editorconfig" | "cmake" | "svg" | "properties" | "plist"
            | "diff" | "patch" | "srt" | "vtt" | "nfo" | "inf" => PreviewKind::Text,

            // Image formats supported by the active `image` crate features (`png`, `jpeg`, `bmp`, `ico`)
            "png" | "jpg" | "jpeg" | "bmp" | "ico" => PreviewKind::Image,

            // Known binary formats (skip 7z invocation immediately)
            "exe" | "dll" | "so" | "dylib" | "bin" | "dat" | "o" | "a" | "lib" | "obj" | "pdb"
            | "class" | "jar" | "war" | "pyc" | "pyo" | "wasm" | "zip" | "7z" | "rar" | "tar"
            | "gz" | "bz2" | "xz" | "zst" | "lz4" | "br" | "lzma" | "cab" | "iso" | "img"
            | "dmg" | "msi" | "deb" | "rpm" | "apk" | "ipa" | "pdf" | "doc" | "docx" | "xls"
            | "xlsx" | "ppt" | "pptx" | "odt" | "ods" | "odp" | "mp3" | "wav" | "flac" | "ogg"
            | "aac" | "m4a" | "mp4" | "mkv" | "avi" | "mov" | "webm" | "wmv" | "ttf" | "otf"
            | "woff" | "woff2" | "eot" | "sqlite" | "db" | "webp" | "gif" | "tiff" | "tif"
            | "psd" | "ai" | "blend" | "fbx" | "glb" | "pak" | "bsa" | "ba2" | "esp" | "esm"
            | "esl" | "dds" | "tga" | "exr" | "hdr" => PreviewKind::Binary,

            _ => PreviewKind::Heuristic,
        };
    }

    let lower = name.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "readme"
            | "license"
            | "licence"
            | "copying"
            | "changelog"
            | "makefile"
            | "dockerfile"
            | "authors"
            | "notice"
            | "contributing"
            | "todo"
            | "gemfile"
            | "rakefile"
            | "justfile"
            | "procfile"
    ) {
        PreviewKind::Text
    } else {
        PreviewKind::Heuristic
    }
}

/// Decodes raw bytes as displayable UTF-8 text.
///
/// Rejects buffers containing `NUL` bytes. When `truncated` is true, strips an incomplete trailing
/// multi-byte UTF-8 sequence caused by cutting the stream at an arbitrary byte boundary.
/// When `strict_heuristic` is true, requires valid UTF-8 and rejects non-whitespace control bytes.
pub(crate) fn decode_preview_text(
    bytes: &[u8],
    truncated: bool,
    strict_heuristic: bool,
) -> Option<String> {
    if bytes.contains(&0) {
        return None;
    }
    let slice = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    let slice = if truncated {
        trim_incomplete_utf8_tail(slice)
    } else {
        slice
    };
    let text = match std::str::from_utf8(slice) {
        Ok(valid) => {
            if strict_heuristic && has_binary_control_bytes(valid.as_bytes()) {
                return None;
            }
            valid.to_owned()
        }
        Err(_) if strict_heuristic => return None,
        Err(_) => String::from_utf8_lossy(slice).into_owned(),
    };
    Some(text.replace("\r\n", "\n").replace('\r', "\n"))
}

fn trim_incomplete_utf8_tail(bytes: &[u8]) -> &[u8] {
    match std::str::from_utf8(bytes) {
        Ok(_) => bytes,
        Err(err) if err.error_len().is_none() => &bytes[..err.valid_up_to()],
        Err(_) => bytes,
    }
}

fn has_binary_control_bytes(bytes: &[u8]) -> bool {
    bytes
        .iter()
        .any(|&b| b < 0x20 && !matches!(b, b'\t' | b'\n' | b'\r' | 0x0C | 0x1B))
}

pub(crate) fn decode_preview_image(bytes: &[u8]) -> Result<DecodedImage, String> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_DIMENSION);
    limits.max_image_height = Some(MAX_IMAGE_DIMENSION);
    limits.max_alloc = Some(MAX_IMAGE_DECODE_ALLOC);
    reader.limits(limits);

    let img = reader.decode().map_err(|e| e.to_string())?;
    let (orig_width, orig_height) = img.dimensions();
    if orig_width == 0 || orig_height == 0 {
        return Err("Empty image dimensions.".to_owned());
    }
    let resized = if orig_width > MAX_GPU_TEXTURE_SIDE || orig_height > MAX_GPU_TEXTURE_SIDE {
        img.resize(
            MAX_GPU_TEXTURE_SIDE,
            MAX_GPU_TEXTURE_SIDE,
            FilterType::Triangle,
        )
    } else {
        img
    };
    let rgba = resized.to_rgba8();
    let (tex_width, tex_height) = rgba.dimensions();
    Ok(DecodedImage {
        orig_width,
        orig_height,
        tex_width: tex_width as usize,
        tex_height: tex_height as usize,
        rgba: rgba.into_raw(),
    })
}

pub(crate) fn compression_ratio_text(
    uncompressed: Option<u64>,
    compressed: Option<u64>,
) -> Option<String> {
    let size = uncompressed?;
    let packed = compressed?;
    if size == 0 {
        return Some("0.0%".to_owned());
    }
    let saved = (1.0 - (packed as f64 / size as f64)) * 100.0;
    Some(format!("{:.1}%", saved.clamp(-999.9, 100.0)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use mithrilzip::archive::{self, CreateOptions, Engine, FORMATS};
    use std::fs;

    #[test]
    fn classifies_text_image_binary_directory_and_heuristic_entries() {
        assert_eq!(classify_entry("src", true), PreviewKind::Directory);
        assert_eq!(classify_entry("README", false), PreviewKind::Text);
        assert_eq!(classify_entry("config.TOML", false), PreviewKind::Text);
        assert_eq!(classify_entry("script.ps1", false), PreviewKind::Text);
        assert_eq!(classify_entry("query.sql", false), PreviewKind::Text);
        assert_eq!(classify_entry("sprite.PNG", false), PreviewKind::Image);
        assert_eq!(classify_entry("photo.jpeg", false), PreviewKind::Image);
        assert_eq!(classify_entry("icon.ico", false), PreviewKind::Image);
        assert_eq!(classify_entry("bitmap.bmp", false), PreviewKind::Image);
        assert_eq!(classify_entry("app.exe", false), PreviewKind::Binary);
        assert_eq!(classify_entry("bundle.zip", false), PreviewKind::Binary);
        assert_eq!(classify_entry("anim.webp", false), PreviewKind::Binary);
        assert_eq!(
            classify_entry("mystery.customext", false),
            PreviewKind::Heuristic
        );
        assert_eq!(classify_entry("Makefile", false), PreviewKind::Text);
    }

    #[test]
    fn heuristic_text_decoder_distinguishes_utf8_from_nul_and_handles_truncation() {
        assert_eq!(
            decode_preview_text(b"hello\r\nworld", false, true).as_deref(),
            Some("hello\nworld")
        );
        // UTF-8 BOM stripped cleanly.
        assert_eq!(
            decode_preview_text(b"\xEF\xBB\xBFol\xC3\xA1", false, true).as_deref(),
            Some("olá")
        );
        // NUL bytes always rejected as binary (even for known text extensions).
        assert_eq!(decode_preview_text(b"abc\0def", false, false), None);
        assert_eq!(decode_preview_text(b"abc\0def", false, true), None);
        // Non-whitespace control bytes rejected in heuristic mode.
        assert_eq!(decode_preview_text(b"abc\x07def", false, true), None);
        // Invalid UTF-8 rejected in strict heuristic mode.
        assert_eq!(decode_preview_text(&[0xFF, 0xFE, 0x80], false, true), None);
        // Truncated right in the middle of a multi-byte UTF-8 sequence ("é" = 0xC3 0xA9).
        let cut = b"caf\xC3";
        assert_eq!(decode_preview_text(cut, true, true).as_deref(), Some("caf"));
    }

    #[test]
    fn compression_ratio_formats_cleanly() {
        assert_eq!(
            compression_ratio_text(Some(1000), Some(250)).as_deref(),
            Some("75.0%")
        );
        assert_eq!(
            compression_ratio_text(Some(0), Some(0)).as_deref(),
            Some("0.0%")
        );
        assert_eq!(compression_ratio_text(Some(100), None), None);
    }

    #[test]
    fn previews_real_txt_and_png_from_zip_and_7z() {
        let Ok(engine) = Engine::discover() else {
            return;
        };
        let work = archive::temporary(None).unwrap();
        let stop = AtomicBool::new(false);

        let txt_path = work.path().join("notes.txt");
        fs::write(
            &txt_path,
            b"MithrilZip Quick Preview\nLinha 2: a\xC3\xA7\xC3\xA3o\n",
        )
        .unwrap();

        // Generate a real 4x3 RGBA PNG in memory.
        let img = image::RgbaImage::from_fn(4, 3, |x, y| {
            image::Rgba([(x * 60) as u8, (y * 80) as u8, 200, 255])
        });
        let png_path = work.path().join("sample.png");
        img.save_with_format(&png_path, image::ImageFormat::Png)
            .unwrap();

        for format in [FORMATS[0], FORMATS[1]] {
            let arc_path = work.path().join(format!("preview_test.{}", format.kind));
            engine
                .create(
                    &arc_path,
                    &[txt_path.clone(), png_path.clone()],
                    CreateOptions {
                        format,
                        level: 1,
                        password: None,
                        headers: false,
                    },
                    &stop,
                )
                .unwrap();
            let opened = Arc::new(engine.open(&arc_path, None, &stop).unwrap());

            let txt_id = opened
                .entries
                .iter()
                .position(|e| e.name() == "notes.txt")
                .expect("notes.txt entry");
            let png_id = opened
                .entries
                .iter()
                .position(|e| e.name() == "sample.png")
                .expect("sample.png entry");

            let txt_bytes = engine
                .read_entry_bytes(&opened, txt_id, None, TEXT_STREAM_MAX_BYTES, &stop)
                .unwrap();
            assert!(!txt_bytes.truncated);
            assert_eq!(
                decode_preview_text(&txt_bytes.data, txt_bytes.truncated, false).as_deref(),
                Some("MithrilZip Quick Preview\nLinha 2: ação\n")
            );

            let png_bytes = engine
                .read_entry_bytes(&opened, png_id, None, IMAGE_MAX_BYTES, &stop)
                .unwrap();
            assert!(!png_bytes.truncated);
            let decoded = decode_preview_image(&png_bytes.data).unwrap();
            assert_eq!((decoded.orig_width, decoded.orig_height), (4, 3));
            assert_eq!(decoded.rgba.len(), 4 * 3 * 4);
        }
    }

    #[test]
    fn rapid_generation_switching_cancels_prior_worker_and_ignores_stale_results() {
        let Ok(engine) = Engine::discover() else {
            return;
        };
        let work = archive::temporary(None).unwrap();
        let stop = AtomicBool::new(false);
        let a = work.path().join("a.txt");
        let b = work.path().join("b.txt");
        fs::write(&a, b"first file").unwrap();
        fs::write(&b, b"second file").unwrap();
        let zip = work.path().join("switch.zip");
        engine
            .create(
                &zip,
                &[a, b],
                CreateOptions {
                    format: FORMATS[0],
                    level: 1,
                    password: None,
                    headers: false,
                },
                &stop,
            )
            .unwrap();
        let opened = Arc::new(engine.open(&zip, None, &stop).unwrap());
        let id_a = opened
            .entries
            .iter()
            .position(|e| e.name() == "a.txt")
            .unwrap();
        let id_b = opened
            .entries
            .iter()
            .position(|e| e.name() == "b.txt")
            .unwrap();

        let ctx = egui::Context::default();
        let perf = Controller::new(mithrilzip::performance::Profile::Background);
        let mut preview = QuickPreview::new();

        // Open on A immediately and spawn worker.
        preview.open_entry(&opened, id_a, None);
        let gen_a = preview.generation;
        preview.tick(&ctx, Some(&opened), None, &perf);
        let cancel_a = preview
            .in_flight
            .as_ref()
            .map(|f| f.cancel.clone())
            .expect("worker spawned for A");

        // Switch quickly to B: A's cancel flag must immediately flip true and generation must advance.
        preview.sync_selection(&opened, Some(id_b), None, true);
        assert!(cancel_a.load(Ordering::Relaxed));
        assert!(preview.generation > gen_a);
        assert!(preview.texture.is_none());

        // Injecting a stale outcome with gen_a must be ignored by tick/apply.
        let (tx, rx) = mpsc::channel();
        tx.send(PreviewOutcome {
            generation: gen_a,
            meta: EntryMeta::from_entry(&opened.entries[id_a]),
            payload: WorkerPayload::Text {
                content: "STALE".into(),
                truncated: false,
                loaded_bytes: 5,
            },
        })
        .unwrap();
        preview.pending = None;
        preview.in_flight = Some(InFlightPreview {
            cancel: Arc::new(AtomicBool::new(false)),
            receiver: rx,
        });
        preview.tick(&ctx, Some(&opened), None, &perf);
        // State must NOT become the stale "STALE" text.
        assert!(!matches!(
            &preview.state,
            PreviewState::Text { content, .. } if content == "STALE"
        ));

        // Now load B cleanly and verify final content.
        preview.target = None;
        preview.sync_selection(&opened, Some(id_b), None, true);
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            preview.tick(&ctx, Some(&opened), None, &perf);
            if matches!(&preview.state, PreviewState::Text { .. }) {
                break;
            }
            thread::sleep(Duration::from_millis(15));
        }
        match &preview.state {
            PreviewState::Text { content, .. } => assert_eq!(content, "second file"),
            other => panic!(
                "Expected Text preview for b.txt, got state discriminant: {}",
                matches!(other, PreviewState::Fallback { .. })
            ),
        }

        // Closing immediately releases state & texture handle.
        preview.close();
        assert!(!preview.is_open());
        assert!(preview.texture.is_none());
        assert!(preview.in_flight.is_none());
    }

    #[test]
    fn quick_preview_ui_renders_all_modes_across_themes_and_releases_texture() {
        let ctx = egui::Context::default();
        let meta = EntryMeta {
            name: "demo.png".into(),
            path: "assets/demo.png".into(),
            directory: false,
            size: Some(12_345),
            packed_size: Some(4_321),
            modified: "2026-12-13 09:00:00".into(),
            encrypted: false,
        };
        let mut preview = QuickPreview::new();
        preview.open = true;

        let states: Vec<(&str, PreviewState, bool)> = vec![
            ("empty", PreviewState::Empty, false),
            (
                "text",
                PreviewState::Text {
                    meta: meta.clone(),
                    content: "fn main() {\n    println!(\"MithrilZip\");\n}\n".into(),
                    truncated: true,
                    loaded_bytes: TEXT_STREAM_MAX_BYTES,
                },
                false,
            ),
            (
                "image",
                PreviewState::Image {
                    meta: meta.clone(),
                    width: 2,
                    height: 2,
                    byte_len: 128,
                },
                true,
            ),
            (
                "fallback-large",
                PreviewState::Fallback {
                    meta: meta.clone(),
                    reason: FallbackReason::TooLarge,
                },
                false,
            ),
            (
                "fallback-password",
                PreviewState::Fallback {
                    meta,
                    reason: FallbackReason::PasswordRequired,
                },
                false,
            ),
        ];

        for (_label, state, load_tex) in states {
            preview.state = state;
            preview.texture = if load_tex {
                let image = ColorImage::from_rgba_unmultiplied([2, 2], &[255; 16]);
                Some(ctx.load_texture("test-preview", image, egui::TextureOptions::LINEAR))
            } else {
                None
            };
            for theme in [
                Theme::LiquidGlass,
                Theme::LiquidGlassDark,
                Theme::Dark,
                Theme::Light,
            ] {
                theme.apply(&ctx);
                for scale in [FontScale::Normal, FontScale::ExtraLarge] {
                    scale.apply(&ctx);
                    let screen = egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(860.0, 505.0))),
                        ..Default::default()
                    };
                    let _ = ctx.run_ui(screen, |ui| {
                        egui::Panel::right("quick-preview")
                            .default_size(340.0)
                            .show_inside(ui, |ui| {
                                preview.ui(ui, &ctx, Lang::Pt, theme);
                            });
                    });
                }
            }
        }

        preview.close();
        assert!(preview.texture.is_none());
    }
}
