use super::{
    cli::{Destination, performance_preference},
    file_name,
};
use crate::{
    chrome,
    i18n::Lang,
    platform,
    theme::{FontScale, Theme},
};
use eframe::egui;
use mithrilzip::{
    archive::{self, CreateOptions, CreateSettings, Engine, Error, FORMATS, Result},
    batch::extraction_name,
    performance::{Controller, Profile},
};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, Ordering},
        mpsc::{self, Receiver, TryRecvError},
    },
    thread,
    time::{Duration, Instant},
};
use tempfile::TempDir;

const COMPACT_WIDTH: f32 = 456.0;
const COMPACT_HEIGHT_PROGRESS: f32 = 154.0;
const COMPACT_HEIGHT_PROMPT: f32 = 248.0;

const PHASE_OPENING: u8 = 0;
const PHASE_EXTRACTING: u8 = 1;
const PHASE_FINALIZING: u8 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ConflictResolution {
    AutoRename,
    Overwrite,
    Skip,
}

#[derive(Debug)]
pub(crate) struct StagedItem {
    pub(crate) source: PathBuf,
    pub(crate) destination_dir: PathBuf,
    pub(crate) original_name: String,
    pub(crate) is_dir: bool,
}

pub(crate) struct StagedConflict {
    pub(crate) _stage: TempDir,
    pub(crate) items: Vec<StagedItem>,
    pub(crate) first_collision: String,
    pub(crate) folder: bool,
}

enum WorkerOutcome {
    Done,
    Canceled,
    PasswordRequired { retry: bool },
    Conflict(StagedConflict),
    Error(Error),
}

enum UiStage {
    Working {
        rx: Receiver<WorkerOutcome>,
        cancel: Arc<AtomicBool>,
        progress: Arc<AtomicU8>,
        phase: Arc<AtomicU8>,
        canceled: bool,
        handle: Option<thread::JoinHandle<()>>,
    },
    Password {
        input: String,
        retry: bool,
        focus: bool,
    },
    Conflict(StagedConflict),
    Error(String),
}

#[derive(Clone)]
enum CompactJob {
    Extract { path: PathBuf, mode: Destination },
    QuickCreate { paths: Vec<PathBuf>, format: usize },
}

impl CompactJob {
    fn is_compress(&self) -> bool {
        matches!(self, Self::QuickCreate { .. })
    }

    fn display_name(&self) -> String {
        match self {
            Self::Extract { path, .. } => file_name(path),
            Self::QuickCreate { paths, format } => resolve_quick_create_target(paths, *format)
                .map(|target| file_name(&target))
                .unwrap_or_else(|_| {
                    let suffix = FORMATS.get(*format).map_or("zip", |fmt| fmt.suffix);
                    format!("archive.{suffix}")
                }),
        }
    }
}

pub(crate) fn resolve_quick_create_target(paths: &[PathBuf], format: usize) -> Result<PathBuf> {
    let spec = FORMATS
        .get(format)
        .ok_or_else(|| Error::new("Unsupported archive format."))?;
    let first = paths
        .first()
        .ok_or_else(|| Error::new("Select at least one item to compress."))?;
    let first = std::path::absolute(first)?;
    let parent = first
        .parent()
        .ok_or_else(|| Error::new("Choose files or folders inside a drive."))?;
    let stem = if paths.len() == 1 {
        if first.is_dir() {
            file_name(&first)
        } else {
            extraction_name(&first)
        }
    } else {
        parent.file_name().map_or_else(
            || "archive".into(),
            |name| name.to_string_lossy().into_owned(),
        )
    };
    Ok(parent.join(format!("{stem}.{}", spec.suffix)))
}

pub(crate) fn resolve_extract_target(
    archive_path: &Path,
    mode: Destination,
    smart_needs_subfolder: bool,
) -> (PathBuf, bool) {
    let parent = archive_path.parent().unwrap_or(Path::new("."));
    let auto_folder = matches!(mode, Destination::Folder)
        || (matches!(mode, Destination::Smart) && smart_needs_subfolder);
    let destination = if auto_folder {
        parent.join(extraction_name(archive_path))
    } else {
        parent.to_path_buf()
    };
    (destination, auto_folder)
}

pub(crate) fn publish_staged_conflict(
    conflict: StagedConflict,
    resolution: ConflictResolution,
    cancel: &AtomicBool,
) -> Result<()> {
    for item in conflict.items {
        archive::check(cancel)?;
        let target = item.destination_dir.join(&item.original_name);
        let collides = std::fs::symlink_metadata(&target).is_ok();
        if !collides {
            archive::move_new(&item.source, &target)?;
            continue;
        }
        match resolution {
            ConflictResolution::AutoRename => {
                let unique = platform::suggest_unique_name(
                    &item.destination_dir,
                    &item.original_name,
                    item.is_dir,
                );
                archive::move_new(&item.source, &item.destination_dir.join(unique))?;
            }
            ConflictResolution::Overwrite => {
                platform::replace_path(&item.source, &target)?;
            }
            ConflictResolution::Skip => {}
        }
    }
    Ok(())
}

fn run_extract_job(
    path: &Path,
    mode: Destination,
    password: Option<&str>,
    profile: Profile,
    cancel: &AtomicBool,
    progress: Arc<AtomicU8>,
    phase: &AtomicU8,
) -> WorkerOutcome {
    let result = (|| -> Result<Option<StagedConflict>> {
        phase.store(PHASE_OPENING, Ordering::Release);
        progress.store(archive::PROGRESS_UNKNOWN, Ordering::Release);
        let engine = Engine::discover()?.with_performance(Controller::new(profile));
        let requested = std::env::current_dir()?.join(path);
        let resolved_path = match archive::resolve_primary_volume(&requested) {
            archive::VolumeResolution::Primary(p) => p,
            archive::VolumeResolution::Redirected { primary, .. } => primary,
            archive::VolumeResolution::MissingPrimary { .. } => requested,
        };
        let stage_parent = resolved_path.parent().unwrap_or(Path::new("."));
        let stage = archive::temporary(Some(stage_parent))?;

        phase.store(PHASE_EXTRACTING, Ordering::Release);
        let files = engine
            .with_extract_progress(progress.clone())
            .extract_direct(&resolved_path, stage.path(), password, cancel)?;
        archive::check(cancel)?;

        let smart_subfolder =
            matches!(mode, Destination::Smart) && archive::smart_needs_subfolder_for_roots(&files);
        let (to, auto_folder) = resolve_extract_target(&resolved_path, mode, smart_subfolder);

        phase.store(PHASE_FINALIZING, Ordering::Release);
        progress.store(100, Ordering::Release);

        let mut items = Vec::new();
        if auto_folder {
            let parent = to
                .parent()
                .ok_or_else(|| Error::new("Invalid destination folder."))?
                .to_path_buf();
            items.push(StagedItem {
                source: stage.path().to_path_buf(),
                destination_dir: parent,
                original_name: file_name(&to),
                is_dir: true,
            });
        } else {
            for source in files {
                let is_dir =
                    std::fs::symlink_metadata(&source).is_ok_and(|meta| meta.file_type().is_dir());
                items.push(StagedItem {
                    original_name: file_name(&source),
                    source,
                    destination_dir: to.clone(),
                    is_dir,
                });
            }
        }

        let first_collision = items.iter().find_map(|item| {
            std::fs::symlink_metadata(item.destination_dir.join(&item.original_name))
                .is_ok()
                .then(|| item.original_name.clone())
        });
        if let Some(first_collision) = first_collision {
            return Ok(Some(StagedConflict {
                _stage: stage,
                items,
                first_collision,
                folder: auto_folder,
            }));
        }

        if auto_folder {
            archive::move_new(stage.path(), &to)?;
        } else {
            let sources: Vec<PathBuf> = items.into_iter().map(|item| item.source).collect();
            platform::publish(&sources, &to)?;
        }
        Ok(None)
    })();

    match result {
        Ok(None) => WorkerOutcome::Done,
        Ok(Some(conflict)) => WorkerOutcome::Conflict(conflict),
        Err(err) if err.canceled => WorkerOutcome::Canceled,
        Err(err) if err.needs_password => WorkerOutcome::PasswordRequired {
            retry: password.is_some(),
        },
        Err(err) => WorkerOutcome::Error(err),
    }
}

fn run_quick_create_job(
    paths: &[PathBuf],
    format: usize,
    profile: Profile,
    cancel: &AtomicBool,
    progress: Arc<AtomicU8>,
    phase: &AtomicU8,
) -> WorkerOutcome {
    let result = (|| -> Result<Option<StagedConflict>> {
        phase.store(PHASE_OPENING, Ordering::Release);
        progress.store(archive::PROGRESS_UNKNOWN, Ordering::Release);
        let target = resolve_quick_create_target(paths, format)?;
        let parent = target
            .parent()
            .ok_or_else(|| Error::new("Invalid destination folder."))?
            .to_path_buf();
        let archive_name = file_name(&target);

        let engine = Engine::discover()?.with_performance(Controller::new(profile));
        let stage = archive::temporary(Some(&parent))?;
        let staged_target = stage.path().join(&archive_name);

        phase.store(PHASE_EXTRACTING, Ordering::Release);
        engine
            .with_extract_progress(progress.clone())
            .create_with_settings(
                &staged_target,
                paths,
                CreateOptions {
                    format: FORMATS[format],
                    level: 5,
                    password: None,
                    headers: false,
                },
                CreateSettings::default(),
                cancel,
            )?;
        archive::check(cancel)?;

        phase.store(PHASE_FINALIZING, Ordering::Release);
        progress.store(100, Ordering::Release);

        if std::fs::symlink_metadata(&target).is_ok() {
            return Ok(Some(StagedConflict {
                _stage: stage,
                items: vec![StagedItem {
                    source: staged_target,
                    destination_dir: parent,
                    original_name: archive_name.clone(),
                    is_dir: false,
                }],
                first_collision: archive_name,
                folder: true,
            }));
        }
        archive::move_new(&staged_target, &target)?;
        Ok(None)
    })();

    match result {
        Ok(None) => WorkerOutcome::Done,
        Ok(Some(conflict)) => WorkerOutcome::Conflict(conflict),
        Err(err) if err.canceled => WorkerOutcome::Canceled,
        Err(err) => WorkerOutcome::Error(err),
    }
}

pub fn run_compact_extract(path: PathBuf, mode: Destination) -> eframe::Result {
    run_compact_job(CompactJob::Extract { path, mode })
}

pub fn run_compact_quick_create(paths: Vec<PathBuf>, format: usize) -> eframe::Result {
    run_compact_job(CompactJob::QuickCreate { paths, format })
}

fn run_compact_job(job: CompactJob) -> eframe::Result {
    // Release any folder CWD inherited from File Explorer so Windows never reports "Folder in Use".
    #[cfg(windows)]
    let _ = std::env::set_current_dir(std::env::temp_dir());

    let lang = Lang::preference().unwrap_or_else(Lang::system);
    let theme = Theme::load();
    let font_scale = FontScale::load();
    let profile = performance_preference();
    let factor = font_scale.factor();

    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([
            (COMPACT_WIDTH * factor).round(),
            (COMPACT_HEIGHT_PROGRESS * factor).round(),
        ])
        .with_resizable(false)
        .with_decorations(false)
        .with_app_id("mithrilzip");
    #[cfg(windows)]
    {
        viewport = viewport
            .with_transparent(theme.is_glass())
            .with_always_on_top()
            .with_window_level(egui::WindowLevel::AlwaysOnTop);
    }
    if let Ok(icon) =
        eframe::icon_data::from_png_bytes(include_bytes!("../../assets/mithrilzip.png"))
    {
        viewport = viewport.with_icon(icon);
    }

    let options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };

    eframe::run_native(
        "MithrilZip",
        options,
        Box::new(move |cc| {
            #[cfg(windows)]
            if let Some(hwnd) = crate::paste_progress::win32_hwnd(cc) {
                crate::paste_progress::promote_window_topmost(hwnd, std::ptr::null_mut());
            }
            chrome::configure_fonts(&cc.egui_ctx);
            theme.apply(&cc.egui_ctx);
            font_scale.apply(&cc.egui_ctx);
            #[cfg(windows)]
            let acrylic = platform::desktop_acrylic(
                cc,
                theme.is_glass(),
                cc.egui_ctx.global_style().visuals.dark_mode,
            );
            #[cfg(not(windows))]
            let acrylic = false;

            let mut app = CompactExtractApp {
                archive_name: job.display_name(),
                job,
                lang,
                profile,
                acrylic,
                #[cfg(windows)]
                promoted: false,
                stage: UiStage::Error(String::new()),
                last_phase: PHASE_OPENING,
                eta: chrome::EtaEstimator::start(),
                target_height: (COMPACT_HEIGHT_PROGRESS * factor).round(),
                should_close: false,
            };
            app.start_worker(&cc.egui_ctx, None);
            Ok(Box::new(app))
        }),
    )
}

struct CompactExtractApp {
    job: CompactJob,
    archive_name: String,
    lang: Lang,
    profile: Profile,
    acrylic: bool,
    #[cfg(windows)]
    promoted: bool,
    stage: UiStage,
    last_phase: u8,
    eta: chrome::EtaEstimator,
    target_height: f32,
    should_close: bool,
}

impl CompactExtractApp {
    fn start_worker(&mut self, ctx: &egui::Context, password: Option<String>) {
        let cancel = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(AtomicU8::new(archive::PROGRESS_UNKNOWN));
        let phase = Arc::new(AtomicU8::new(PHASE_OPENING));
        let (tx, rx) = mpsc::channel();

        let job = self.job.clone();
        let profile = self.profile;
        let cancel_worker = cancel.clone();
        let progress_worker = progress.clone();
        let phase_worker = phase.clone();
        let repaint = ctx.clone();

        let handle = thread::spawn(move || {
            let outcome = match &job {
                CompactJob::Extract { path, mode } => run_extract_job(
                    path,
                    *mode,
                    password.as_deref(),
                    profile,
                    &cancel_worker,
                    progress_worker,
                    &phase_worker,
                ),
                CompactJob::QuickCreate { paths, format } => run_quick_create_job(
                    paths,
                    *format,
                    profile,
                    &cancel_worker,
                    progress_worker,
                    &phase_worker,
                ),
            };
            let _ = tx.send(outcome);
            repaint.request_repaint();
        });

        self.last_phase = PHASE_OPENING;
        self.eta = chrome::EtaEstimator::start();
        self.stage = UiStage::Working {
            rx,
            cancel,
            progress,
            phase,
            canceled: false,
            handle: Some(handle),
        };
    }

    fn start_publish_worker(
        &mut self,
        ctx: &egui::Context,
        conflict: StagedConflict,
        resolution: ConflictResolution,
    ) {
        let cancel = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(AtomicU8::new(100));
        let phase = Arc::new(AtomicU8::new(PHASE_FINALIZING));
        let (tx, rx) = mpsc::channel();

        let cancel_worker = cancel.clone();
        let repaint = ctx.clone();
        let handle = thread::spawn(move || {
            let outcome = match publish_staged_conflict(conflict, resolution, &cancel_worker) {
                Ok(()) => WorkerOutcome::Done,
                Err(err) if err.canceled => WorkerOutcome::Canceled,
                Err(err) => WorkerOutcome::Error(err),
            };
            let _ = tx.send(outcome);
            repaint.request_repaint();
        });

        self.last_phase = PHASE_FINALIZING;
        self.eta = chrome::EtaEstimator::start();
        self.stage = UiStage::Working {
            rx,
            cancel,
            progress,
            phase,
            canceled: false,
            handle: Some(handle),
        };
    }

    fn sync_window_height(&mut self, ctx: &egui::Context, factor: f32) {
        let desired = match self.stage {
            UiStage::Working { .. } => COMPACT_HEIGHT_PROGRESS,
            UiStage::Password { .. } | UiStage::Conflict(_) | UiStage::Error(_) => {
                COMPACT_HEIGHT_PROMPT
            }
        };
        let desired_scaled = (desired * factor).round();
        if (desired_scaled - self.target_height).abs() > 1.0 {
            self.target_height = desired_scaled;
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(
                (COMPACT_WIDTH * factor).round(),
                desired_scaled,
            )));
        }
    }

    fn poll_worker(&mut self) {
        let outcome = match &self.stage {
            UiStage::Working { rx, .. } => match rx.try_recv() {
                Ok(outcome) => Some(outcome),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some(WorkerOutcome::Error(Error::new(
                    if self.job.is_compress() {
                        self.lang.text(
                            "A tarefa de compactação foi encerrada inesperadamente.",
                            "The compression task stopped unexpectedly.",
                            "La tarea de compresión se detuvo inesperadamente.",
                        )
                    } else {
                        self.lang.text(
                            "A tarefa de extração foi encerrada inesperadamente.",
                            "The extraction task stopped unexpectedly.",
                            "La tarea de extracción se detuvo inesperadamente.",
                        )
                    },
                ))),
            },
            _ => None,
        };
        if let Some(outcome) = outcome {
            if let UiStage::Working { handle, .. } = &mut self.stage
                && let Some(join) = handle.take()
            {
                let _ = join.join();
            }
            match outcome {
                WorkerOutcome::Done | WorkerOutcome::Canceled => self.should_close = true,
                WorkerOutcome::PasswordRequired { retry } => {
                    self.stage = UiStage::Password {
                        input: String::new(),
                        retry,
                        focus: true,
                    };
                }
                WorkerOutcome::Conflict(conflict) => {
                    self.stage = UiStage::Conflict(conflict);
                }
                WorkerOutcome::Error(err) => {
                    self.stage = UiStage::Error(self.lang.format_archive_error(&err));
                }
            }
        }
    }

    fn cancel_or_close(&mut self) {
        match &mut self.stage {
            UiStage::Working {
                cancel, canceled, ..
            } => {
                cancel.store(true, Ordering::Relaxed);
                *canceled = true;
            }
            UiStage::Password { .. } | UiStage::Conflict(_) | UiStage::Error(_) => {
                self.should_close = true;
            }
        }
    }
}

impl eframe::App for CompactExtractApp {
    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        if self.acrylic {
            [0.0; 4]
        } else {
            visuals.panel_fill.to_normalized_gamma_f32()
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let UiStage::Working { cancel, handle, .. } = &mut self.stage {
            cancel.store(true, Ordering::Relaxed);
            // Wait briefly for the worker to terminate 7z/7zz and drop staging TempDir cleanly.
            if let Some(join) = handle.take() {
                let deadline = Instant::now() + Duration::from_millis(1500);
                while !join.is_finished() && Instant::now() < deadline {
                    thread::sleep(Duration::from_millis(15));
                }
                if join.is_finished() {
                    let _ = join.join();
                }
            }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        #[cfg(windows)]
        if !self.promoted {
            self.promoted = true;
            if let Some(hwnd) = crate::paste_progress::win32_hwnd(frame) {
                crate::paste_progress::promote_window_topmost(hwnd, std::ptr::null_mut());
            }
        }
        #[cfg(not(windows))]
        let _ = frame;

        self.poll_worker();
        if self.should_close {
            #[cfg(windows)]
            if let Some(hwnd) = crate::paste_progress::win32_hwnd(frame) {
                crate::paste_progress::hide_window(hwnd);
            }
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }

        if ui.input(|input| input.viewport().close_requested()) {
            if matches!(self.stage, UiStage::Working { .. }) {
                ui.ctx()
                    .send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.cancel_or_close();
            } else {
                self.should_close = true;
                return;
            }
        }

        let scale = FontScale::current(ui);
        self.sync_window_height(ui.ctx(), scale.factor());

        chrome::backdrop(ui, self.acrylic);
        let theme = Theme::current(ui);
        let bounds = ui.max_rect();
        chrome::paint_surface(ui.painter(), bounds, 8, theme, chrome::Surface::Card);
        if let Some(accent_border) = theme.palette().border_accent {
            let color = crate::theme::rgb(accent_border);
            ui.painter().rect_stroke(
                bounds.shrink(0.5),
                8.0,
                egui::Stroke::new(
                    1.0_f32,
                    egui::Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 115),
                ),
                egui::StrokeKind::Inside,
            );
        }

        let margin = 20_i8;
        let inner_width = (bounds.width() - f32::from(margin) * 2.0).max(120.0);
        let mut interactive_rects: Vec<egui::Rect> = Vec::new();
        let mut submit_password: Option<String> = None;
        let mut resolve_conflict: Option<ConflictResolution> = None;
        let mut cancel_clicked = false;

        egui::Frame::new().inner_margin(margin).show(ui, |ui| {
            ui.set_width(inner_width);
            match &mut self.stage {
                UiStage::Working {
                    progress,
                    phase,
                    canceled,
                    ..
                } => {
                    let current_phase = phase.load(Ordering::Acquire);
                    let raw_percent = progress.load(Ordering::Acquire);
                    let known_percent = (raw_percent <= 100).then_some(raw_percent);
                    let percent = known_percent.unwrap_or(0);
                    let now = Instant::now();
                    if current_phase != self.last_phase {
                        self.last_phase = current_phase;
                        self.eta = chrome::EtaEstimator::start_at(now);
                    }
                    let eta_display = match (current_phase, known_percent) {
                        (PHASE_EXTRACTING, Some(pct)) => {
                            self.eta.update(f32::from(pct) / 100.0, now)
                        }
                        _ => chrome::EtaDisplay::Calculating,
                    };
                    ui.ctx().request_repaint_after(Duration::from_millis(120));

                    ui.horizontal(|ui| {
                        chrome::brand(ui, (26.0 * scale.factor()).round());
                        ui.add_space(4.0);
                        let title = if *canceled {
                            self.lang.text("Cancelando…", "Canceling…", "Cancelando…")
                        } else if self.job.is_compress() {
                            if current_phase == PHASE_FINALIZING {
                                self.lang.text(
                                    "Finalizando compactação…",
                                    "Finalizing archive…",
                                    "Finalizando archivo…",
                                )
                            } else {
                                self.lang.text(
                                    "Compactando arquivos…",
                                    "Compressing files…",
                                    "Comprimiendo archivos…",
                                )
                            }
                        } else if current_phase == PHASE_OPENING {
                            self.lang.text(
                                "Abrindo arquivo…",
                                "Opening archive…",
                                "Abriendo archivo…",
                            )
                        } else if current_phase == PHASE_FINALIZING {
                            self.lang.text(
                                "Finalizando extração…",
                                "Finalizing extraction…",
                                "Finalizando extracción…",
                            )
                        } else {
                            self.lang.text(
                                "Extraindo arquivos…",
                                "Extracting files…",
                                "Extrayendo archivos…",
                            )
                        };
                        ui.label(egui::RichText::new(title).size(scale.size(15.5)).strong());
                        let eta_label = match known_percent {
                            None => String::new(),
                            Some(_) => match eta_display {
                                chrome::EtaDisplay::Calculating
                                | chrome::EtaDisplay::Remaining(0) => format!("{percent:>3}%"),
                                chrome::EtaDisplay::Remaining(secs) => {
                                    format!("{percent:>3}% · {}", chrome::format_eta(secs))
                                }
                            },
                        };
                        if !eta_label.is_empty() {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        egui::RichText::new(eta_label)
                                            .monospace()
                                            .size(scale.size(13.0))
                                            .strong()
                                            .color(ui.visuals().hyperlink_color),
                                    );
                                },
                            );
                        }
                    });
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(&self.archive_name)
                                .size(scale.size(12.5))
                                .color(ui.visuals().weak_text_color()),
                        )
                        .truncate(),
                    );
                    ui.add_space(10.0 * scale.factor());
                    let bar_fraction = known_percent.map(|pct| f32::from(pct) / 100.0);
                    chrome::progress_width(ui, bar_fraction, inner_width);
                    ui.add_space(12.0 * scale.factor());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let cancel_label = self.lang.text("Cancelar", "Cancel", "Cancelar");
                        let resp = chrome::action(
                            ui,
                            chrome::Icon::Close,
                            cancel_label,
                            !*canceled,
                            chrome::ButtonStyle::Plain,
                        );
                        interactive_rects.push(resp.rect);
                        if resp.clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                            cancel_clicked = true;
                        }
                    });
                }
                UiStage::Password {
                    input,
                    retry,
                    focus,
                } => {
                    ui.horizontal(|ui| {
                        chrome::brand(ui, (26.0 * scale.factor()).round());
                        ui.add_space(4.0);
                        ui.label(
                            egui::RichText::new(self.lang.text(
                                "Arquivo protegido por senha",
                                "Password-protected archive",
                                "Archivo protegido con contraseña",
                            ))
                            .size(scale.size(15.5))
                            .strong(),
                        );
                    });
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(&self.archive_name)
                                .size(scale.size(12.5))
                                .color(ui.visuals().weak_text_color()),
                        )
                        .truncate(),
                    );
                    if *retry {
                        ui.colored_label(
                            ui.visuals().error_fg_color,
                            self.lang.text(
                                "Senha incorreta. Tente novamente.",
                                "Incorrect password. Try again.",
                                "Contraseña incorrecta. Inténtalo de nuevo.",
                            ),
                        );
                    }
                    ui.add_space(8.0);
                    let edit = ui.add_sized(
                        [inner_width, (30.0 * scale.factor()).round()],
                        egui::TextEdit::singleline(input)
                            .password(true)
                            .hint_text(self.lang.text("Digite a senha", "Enter password", "Ingresa la contraseña")),
                    );
                    interactive_rects.push(edit.rect);
                    if *focus {
                        edit.request_focus();
                        *focus = false;
                    }
                    let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    ui.add_space(12.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let ok = ui
                            .add_enabled_ui(!input.is_empty(), |ui| {
                                chrome::primary_text(
                                    ui,
                                    self.lang.text("Extrair", "Extract", "Extraer"),
                                )
                            })
                            .inner;
                        interactive_rects.push(ok.rect);
                        let cancel = ui.button(self.lang.text("Cancelar", "Cancel", "Cancelar"));
                        interactive_rects.push(cancel.rect);
                        if (ok.clicked() || enter) && !input.is_empty() {
                            submit_password = Some(std::mem::take(input));
                        } else if cancel.clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape))
                        {
                            cancel_clicked = true;
                        }
                    });
                }
                UiStage::Conflict(conflict) => {
                    ui.horizontal(|ui| {
                        chrome::brand(ui, (26.0 * scale.factor()).round());
                        ui.add_space(4.0);
                        ui.label(
                            egui::RichText::new(self.lang.text(
                                "Conflito no destino",
                                "Destination conflict",
                                "Conflicto en el destino",
                            ))
                            .size(scale.size(15.5))
                            .strong(),
                        );
                    });
                    ui.add_space(6.0);
                    egui::ScrollArea::vertical()
                        .max_height(64.0 * scale.factor())
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new(match self.lang {
                                    Lang::Pt => format!(
                                        "Já existe \"{}\" na pasta de destino. Como deseja continuar?",
                                        conflict.first_collision
                                    ),
                                    Lang::En => format!(
                                        "\"{}\" already exists in the destination folder. How would you like to proceed?",
                                        conflict.first_collision
                                    ),
                                    Lang::Es => format!(
                                        "\"{}\" ya existe en la carpeta de destino. ¿Cómo deseas continuar?",
                                        conflict.first_collision
                                    ),
                                })
                                .size(scale.size(13.0)),
                            );
                        });
                    ui.add_space(12.0);
                    ui.horizontal_wrapped(|ui| {
                        let rename = chrome::primary_text(
                            ui,
                            self.lang.text(
                                "Renomear auto.",
                                "Auto-rename",
                                "Renombrar auto.",
                            ),
                        );
                        interactive_rects.push(rename.rect);
                        let overwrite =
                            ui.button(self.lang.text("Substituir", "Overwrite", "Sobrescribir"));
                        interactive_rects.push(overwrite.rect);
                        let mut skip_clicked = false;
                        if !conflict.folder {
                            let skip = ui.button(self.lang.text("Ignorar", "Skip", "Omitir"));
                            interactive_rects.push(skip.rect);
                            skip_clicked = skip.clicked();
                        }
                        let cancel = ui.button(self.lang.text("Cancelar", "Cancel", "Cancelar"));
                        interactive_rects.push(cancel.rect);

                        if rename.clicked() {
                            resolve_conflict = Some(ConflictResolution::AutoRename);
                        } else if overwrite.clicked() {
                            resolve_conflict = Some(ConflictResolution::Overwrite);
                        } else if skip_clicked {
                            resolve_conflict = Some(ConflictResolution::Skip);
                        } else if cancel.clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape))
                        {
                            cancel_clicked = true;
                        }
                    });
                }
                UiStage::Error(detail) => {
                    ui.horizontal(|ui| {
                        chrome::brand(ui, (26.0 * scale.factor()).round());
                        ui.add_space(4.0);
                        ui.label(
                            egui::RichText::new(if self.job.is_compress() {
                                self.lang.text(
                                    "Não foi possível compactar",
                                    "Could not create archive",
                                    "No se pudo crear el archivo",
                                )
                            } else {
                                self.lang.text(
                                    "Não foi possível extrair",
                                    "Could not extract archive",
                                    "No se pudo extraer el archivo",
                                )
                            })
                            .size(scale.size(15.5))
                            .strong()
                            .color(ui.visuals().error_fg_color),
                        );
                    });
                    ui.add_space(6.0);
                    egui::ScrollArea::vertical()
                        .max_height(72.0 * scale.factor())
                        .show(ui, |ui| {
                            ui.label(egui::RichText::new(detail.as_str()).size(scale.size(13.0)));
                        });
                    ui.add_space(10.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let close =
                            chrome::primary_text(ui, self.lang.text("Fechar", "Close", "Cerrar"));
                        interactive_rects.push(close.rect);
                        if close.clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                            cancel_clicked = true;
                        }
                    });
                }
            }
        });

        if cancel_clicked {
            self.cancel_or_close();
        } else if let Some(password) = submit_password {
            self.start_worker(ui.ctx(), Some(password));
        } else if let Some(resolution) = resolve_conflict
            && let UiStage::Conflict(conflict) =
                std::mem::replace(&mut self.stage, UiStage::Error(String::new()))
        {
            self.start_publish_worker(ui.ctx(), conflict, resolution);
        }

        // Allow dragging the borderless compact window anywhere outside interactive controls.
        let drag_press = ui.input(|input| {
            input
                .pointer
                .button_pressed(egui::PointerButton::Primary)
                .then(|| input.pointer.interact_pos())
                .flatten()
        });
        if let Some(pos) = drag_press
            && bounds.contains(pos)
            && !interactive_rects.iter().any(|rect| rect.contains(pos))
        {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_quick_create_targets_for_single_file_folder_and_multi_selection() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("report.pdf");
        let dir = root.path().join("photos");
        std::fs::write(&file, b"pdf").unwrap();
        std::fs::create_dir(&dir).unwrap();

        assert_eq!(
            resolve_quick_create_target(std::slice::from_ref(&file), 0).unwrap(),
            root.path().join("report.zip")
        );
        assert_eq!(
            resolve_quick_create_target(std::slice::from_ref(&dir), 1).unwrap(),
            root.path().join("photos.7z")
        );
        let parent_name = root
            .path()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        assert_eq!(
            resolve_quick_create_target(&[file, dir], 0).unwrap(),
            root.path().join(format!("{parent_name}.zip"))
        );
        assert!(resolve_quick_create_target(&[], 0).is_err());
    }

    #[test]
    fn resolves_extract_targets_for_here_folder_and_smart_modes() {
        let archive = Path::new("/tmp/downloads/release.tar.gz");
        assert_eq!(
            resolve_extract_target(archive, Destination::Here, true),
            (PathBuf::from("/tmp/downloads"), false)
        );
        assert_eq!(
            resolve_extract_target(archive, Destination::Folder, false),
            (PathBuf::from("/tmp/downloads/release"), true)
        );
        assert_eq!(
            resolve_extract_target(archive, Destination::Smart, false),
            (PathBuf::from("/tmp/downloads"), false)
        );
        assert_eq!(
            resolve_extract_target(archive, Destination::Smart, true),
            (PathBuf::from("/tmp/downloads/release"), true)
        );
    }

    #[test]
    fn publishes_staged_conflicts_with_auto_rename_overwrite_and_skip() {
        let dest = tempfile::tempdir().unwrap();
        let existing = dest.path().join("notes.txt");
        std::fs::write(&existing, b"old").unwrap();

        let cancel = AtomicBool::new(false);

        // 1. AutoRename keeps original intact and writes notes (2).txt.
        let stage1 = tempfile::tempdir_in(dest.path()).unwrap();
        let src1 = stage1.path().join("notes.txt");
        std::fs::write(&src1, b"new-1").unwrap();
        publish_staged_conflict(
            StagedConflict {
                _stage: stage1,
                items: vec![StagedItem {
                    source: src1,
                    destination_dir: dest.path().to_path_buf(),
                    original_name: "notes.txt".into(),
                    is_dir: false,
                }],
                first_collision: "notes.txt".into(),
                folder: false,
            },
            ConflictResolution::AutoRename,
            &cancel,
        )
        .unwrap();
        assert_eq!(std::fs::read(&existing).unwrap(), b"old");
        assert_eq!(
            std::fs::read(dest.path().join("notes (2).txt")).unwrap(),
            b"new-1"
        );

        // 2. Skip leaves original untouched and publishes non-colliding siblings.
        let stage2 = tempfile::tempdir_in(dest.path()).unwrap();
        let src2_dup = stage2.path().join("notes.txt");
        let src2_fresh = stage2.path().join("extra.txt");
        std::fs::write(&src2_dup, b"skipped").unwrap();
        std::fs::write(&src2_fresh, b"fresh").unwrap();
        publish_staged_conflict(
            StagedConflict {
                _stage: stage2,
                items: vec![
                    StagedItem {
                        source: src2_dup,
                        destination_dir: dest.path().to_path_buf(),
                        original_name: "notes.txt".into(),
                        is_dir: false,
                    },
                    StagedItem {
                        source: src2_fresh,
                        destination_dir: dest.path().to_path_buf(),
                        original_name: "extra.txt".into(),
                        is_dir: false,
                    },
                ],
                first_collision: "notes.txt".into(),
                folder: false,
            },
            ConflictResolution::Skip,
            &cancel,
        )
        .unwrap();
        assert_eq!(std::fs::read(&existing).unwrap(), b"old");
        assert_eq!(
            std::fs::read(dest.path().join("extra.txt")).unwrap(),
            b"fresh"
        );

        // 3. Overwrite replaces existing content safely.
        let stage3 = tempfile::tempdir_in(dest.path()).unwrap();
        let src3 = stage3.path().join("notes.txt");
        std::fs::write(&src3, b"replaced").unwrap();
        publish_staged_conflict(
            StagedConflict {
                _stage: stage3,
                items: vec![StagedItem {
                    source: src3,
                    destination_dir: dest.path().to_path_buf(),
                    original_name: "notes.txt".into(),
                    is_dir: false,
                }],
                first_collision: "notes.txt".into(),
                folder: false,
            },
            ConflictResolution::Overwrite,
            &cancel,
        )
        .unwrap();
        assert_eq!(std::fs::read(&existing).unwrap(), b"replaced");

        // 4. Canceled conflict publish leaves destination untouched and removes staging TempDir.
        let stage4 = tempfile::tempdir_in(dest.path()).unwrap();
        let stage4_path = stage4.path().to_path_buf();
        let src4 = stage4.path().join("notes.txt");
        std::fs::write(&src4, b"should-not-write").unwrap();
        let pre_canceled = AtomicBool::new(true);
        let err = publish_staged_conflict(
            StagedConflict {
                _stage: stage4,
                items: vec![StagedItem {
                    source: src4,
                    destination_dir: dest.path().to_path_buf(),
                    original_name: "notes.txt".into(),
                    is_dir: false,
                }],
                first_collision: "notes.txt".into(),
                folder: false,
            },
            ConflictResolution::Overwrite,
            &pre_canceled,
        )
        .unwrap_err();
        assert!(err.canceled);
        assert_eq!(std::fs::read(&existing).unwrap(), b"replaced");
        assert!(
            !stage4_path.exists(),
            "staging directory must be deleted on cancel"
        );
    }

    #[test]
    fn async_conflict_publish_worker_completes_and_cleans_staging() {
        let dest = tempfile::tempdir().unwrap();
        let existing = dest.path().join("dup.txt");
        std::fs::write(&existing, b"original").unwrap();

        let stage = tempfile::tempdir_in(dest.path()).unwrap();
        let stage_path = stage.path().to_path_buf();
        let staged = stage.path().join("dup.txt");
        std::fs::write(&staged, b"updated").unwrap();

        let conflict = StagedConflict {
            _stage: stage,
            items: vec![StagedItem {
                source: staged,
                destination_dir: dest.path().to_path_buf(),
                original_name: "dup.txt".into(),
                is_dir: false,
            }],
            first_collision: "dup.txt".into(),
            folder: false,
        };

        let ctx = egui::Context::default();
        let mut app = CompactExtractApp {
            job: CompactJob::Extract {
                path: dest.path().join("sample.zip"),
                mode: Destination::Here,
            },
            archive_name: "sample.zip".into(),
            lang: Lang::Pt,
            profile: Profile::Auto,
            acrylic: false,
            #[cfg(windows)]
            promoted: false,
            stage: UiStage::Error(String::new()),
            last_phase: PHASE_OPENING,
            eta: chrome::EtaEstimator::start(),
            target_height: COMPACT_HEIGHT_PROGRESS,
            should_close: false,
        };

        app.start_publish_worker(&ctx, conflict, ConflictResolution::AutoRename);
        assert!(matches!(app.stage, UiStage::Working { .. }));

        let deadline = Instant::now() + Duration::from_secs(3);
        while !app.should_close && Instant::now() < deadline {
            app.poll_worker();
            thread::sleep(Duration::from_millis(10));
        }
        assert!(
            app.should_close,
            "async conflict worker must close cleanly on success"
        );
        assert_eq!(std::fs::read(&existing).unwrap(), b"original");
        assert_eq!(
            std::fs::read(dest.path().join("dup (2).txt")).unwrap(),
            b"updated"
        );
        assert!(
            !stage_path.exists(),
            "staging directory must be removed after async publish"
        );
    }
}
