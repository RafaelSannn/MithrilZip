mod archive_view;
mod cli;
mod compact_extract;
mod dialogs;
mod preview;
mod tasks;

pub(crate) use self::cli::{Destination, Launch, parse_cli_info, run_batch_cli, run_cli_info};
pub(crate) use self::compact_extract::{run_compact_extract, run_compact_quick_create};

use self::archive_view::{ArchiveColumns, ArchiveSortColumn, InternalClipboard, RowAction};
use self::cli::{BatchRequest, performance_preference, profile_label};
use self::dialogs::{AssociationsDialog, Sheet, Sources};
use self::preview::QuickPreview;
use self::tasks::{BatchQueue, Running, Task};
use crate::{
    chrome::{self, ButtonStyle, Icon, Surface, brand},
    fs_browser::{FsAction, FsBrowser, is_archive_path},
    i18n::Lang,
    platform,
    theme::{FontScale, Theme},
};
use eframe::egui::{self, Key, RichText, Vec2};
use mithrilzip::archive::Archive;
use mithrilzip::performance::{Controller, Profile};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::{Arc, atomic::Ordering},
};

pub fn run(launch: Launch) -> eframe::Result {
    // Release any folder CWD inherited from File Explorer so Windows never reports "Folder in Use".
    #[cfg(windows)]
    let _ = std::env::set_current_dir(std::env::temp_dir());
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1060.0, 675.0])
        .with_min_inner_size([860.0, 505.0])
        .with_app_id("mithrilzip");
    #[cfg(windows)]
    {
        viewport = viewport.with_decorations(false).with_transparent(true);
    }
    if let Ok(icon) =
        eframe::icon_data::from_png_bytes(include_bytes!(env!("MITHRILZIP_APP_ICON_PNG")))
    {
        viewport = viewport.with_icon(icon);
    }
    let start_with = |multisampling| {
        let options = eframe::NativeOptions {
            viewport: viewport.clone(),
            renderer: eframe::Renderer::Glow,
            multisampling,
            ..Default::default()
        };
        let launch_arg = launch.clone();
        eframe::run_native(
            "MithrilZip",
            options,
            Box::new(move |cc| {
                let desktop = Desktop::new(launch_arg);
                chrome::configure_fonts(&cc.egui_ctx);
                desktop.theme.apply(&cc.egui_ctx);
                desktop.font_scale.apply(&cc.egui_ctx);
                #[cfg(windows)]
                let desktop = {
                    let mut desktop = desktop;
                    desktop.window_chrome = crate::window_chrome::WindowChrome::attach(cc);
                    desktop.sync_backdrop(cc, cc.egui_ctx.global_style().visuals.dark_mode);
                    desktop
                };
                platform::prune_cache();
                Ok(Box::new(desktop))
            }),
        )
    };
    match start_with(4) {
        Err(eframe::Error::NoGlutinConfigs(..)) => start_with(0),
        other => other,
    }
}

struct Desktop {
    lang: Lang,
    theme: Theme,
    font_scale: FontScale,
    performance: Controller,
    language_preference: Option<Lang>,
    archive: Option<Arc<Archive>>,
    password: Option<String>,
    folder: String,
    filter: String,
    rows: Vec<usize>,
    selected: BTreeSet<usize>,
    anchor: Option<usize>,
    scroll_to_row: Option<usize>,
    preview: QuickPreview,
    internal_clipboard: Option<InternalClipboard>,
    open_sessions: Vec<tempfile::TempDir>,
    archive_columns: ArchiveColumns,
    archive_sort: (ArchiveSortColumn, bool),
    focus_archive_filter: bool,
    comment_expanded: bool,
    fs_browser: FsBrowser,
    launch: Option<Launch>,
    running: Option<Running>,
    batch: Option<BatchQueue>,
    sheet: Option<Sheet>,
    status: String,
    output: Option<PathBuf>,
    archive_drag: Option<(usize, egui::Pos2)>,
    was_focused: bool,
    clipboard: Option<crate::clipboard::Clipboard>,
    updater: Option<crate::update::Updater>,
    #[cfg(windows)]
    window_chrome: Option<std::rc::Rc<crate::window_chrome::WindowChrome>>,
    #[cfg(windows)]
    backdrop_state: Option<(bool, bool)>,
    acrylic: bool,
}

impl Desktop {
    fn new(launch: Launch) -> Self {
        crate::theme::overlay::ext::on_startup();
        let language_preference = Lang::preference();
        let lang = language_preference.unwrap_or_else(Lang::system);
        crate::associations::sync_explorer_menu_labels(lang);
        Self {
            lang,
            theme: Theme::load(),
            font_scale: FontScale::load(),
            performance: Controller::new(performance_preference()),
            language_preference,
            archive: None,
            password: None,
            folder: String::new(),
            filter: String::new(),
            rows: Vec::new(),
            selected: BTreeSet::new(),
            anchor: None,
            scroll_to_row: None,
            preview: QuickPreview::new(),
            internal_clipboard: None,
            open_sessions: Vec::new(),
            archive_columns: ArchiveColumns::default(),
            archive_sort: (ArchiveSortColumn::Name, true),
            focus_archive_filter: false,
            comment_expanded: true,
            fs_browser: FsBrowser::new(),
            launch: Some(launch),
            running: None,
            batch: None,
            sheet: None,
            status: lang.text("Pronto", "Ready", "Listo").into(),
            output: None,
            archive_drag: None,
            was_focused: true,
            clipboard: None,
            updater: crate::update::Updater::configured(),
            #[cfg(windows)]
            window_chrome: None,
            #[cfg(windows)]
            backdrop_state: None,
            acrylic: false,
        }
    }

    #[cfg(windows)]
    fn sync_backdrop(&mut self, window: &impl raw_window_handle::HasWindowHandle, dark: bool) {
        let state = (self.theme.is_glass(), dark);
        if self.backdrop_state != Some(state) {
            self.acrylic = platform::desktop_acrylic(window, state.0, state.1);
            self.backdrop_state = Some(state);
        }
    }

    fn text(&self, pt: &'static str, en: &'static str, es: &'static str) -> &'static str {
        self.lang.text(pt, en, es)
    }

    fn clear_clipboard_for_paths(&mut self, paths: &[PathBuf]) {
        if let Some(clipboard) = &mut self.clipboard {
            clipboard.clear_if_matches(paths);
        }
    }

    fn copy_local_paths(&mut self, paths: &[PathBuf]) {
        if paths.is_empty() {
            return;
        }
        let result = (|| -> mithrilzip::archive::Result<()> {
            if self.clipboard.is_none() {
                self.clipboard = Some(crate::clipboard::Clipboard::new()?);
            }
            if let Some(clipboard) = &mut self.clipboard {
                clipboard.copy_local(paths, self.lang)?;
            }
            Ok(())
        })();
        match result {
            Ok(()) => self.status = self.lang.clipboard_ready_local().into(),
            Err(error) => self.error(error),
        }
    }

    fn check_open_archive_exists(&mut self, ctx: &egui::Context, show_notice: bool) -> bool {
        let Some(archive) = &self.archive else {
            return true;
        };
        if archive.path.is_file() {
            return true;
        }
        let missing = archive.path.clone();
        self.close_missing_archive(ctx, &missing, show_notice);
        false
    }

    fn close_missing_archive(&mut self, ctx: &egui::Context, missing: &Path, show_notice: bool) {
        self.clear_clipboard_for_paths(&[missing.to_path_buf()]);
        self.archive = None;
        self.password = None;
        self.folder.clear();
        self.filter.clear();
        self.rows.clear();
        self.selected.clear();
        self.anchor = None;
        self.scroll_to_row = None;
        self.preview.close();
        self.internal_clipboard = None;
        self.open_sessions.clear();
        self.archive_drag = None;
        self.sheet = None;
        ctx.send_viewport_cmd(egui::ViewportCommand::Title("MithrilZip".into()));
        self.fs_browser.return_to_existing_parent(missing);
        let notice = match self.lang {
            Lang::Pt => format!(
                "O arquivo compactado \"{}\" não existe mais no disco. Voltando à pasta pai.",
                file_name(missing)
            ),
            Lang::En => format!(
                "Archive \"{}\" no longer exists on disk. Returned to the parent folder.",
                file_name(missing)
            ),
            Lang::Es => format!(
                "El archivo comprimido \"{}\" ya no existe en el disco. Volviendo a la carpeta principal.",
                file_name(missing)
            ),
        };
        self.status = notice.clone();
        if show_notice {
            self.sheet = Some(Sheet::Error(notice));
        }
    }

    pub(super) fn primary_selected_entry(&self) -> Option<usize> {
        if self.selected.is_empty() {
            return None;
        }
        if let Some(anchor) = self.anchor
            && let Some(&id) = self.rows.get(anchor)
            && self.selected.contains(&id)
        {
            return Some(id);
        }
        self.selected.iter().next().copied()
    }

    fn move_archive_selection(&mut self, delta: isize) {
        if self.rows.is_empty() {
            return;
        }
        let current = self
            .anchor
            .filter(|&row| row < self.rows.len())
            .or_else(|| {
                self.selected
                    .iter()
                    .next()
                    .and_then(|id| self.rows.iter().position(|row_id| row_id == id))
            });
        let next = match current {
            Some(row) if delta < 0 => row.saturating_sub(delta.unsigned_abs()),
            Some(row) => (row + delta as usize).min(self.rows.len() - 1),
            None if delta < 0 => self.rows.len() - 1,
            None => 0,
        };
        let id = self.rows[next];
        self.selected.clear();
        self.selected.insert(id);
        self.anchor = Some(next);
        self.scroll_to_row = Some(next);
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        use egui::Modifiers;
        let consume = |mods, key| ctx.input_mut(|input| input.consume_key(mods, key));
        if let Some(running) = &self.running {
            if consume(Modifiers::NONE, Key::Escape) {
                running.stop.store(true, Ordering::Relaxed);
            }
            return;
        }
        if self.sheet.is_some() {
            return;
        }
        let editing = ctx.egui_wants_keyboard_input()
            || ctx.memory(|memory| {
                memory.has_focus(egui::Id::new("archive-filter"))
                    || memory.has_focus(egui::Id::new("fs-filter"))
                    || memory.has_focus(egui::Id::new("fs-path-edit"))
            });
        let label_selected = ctx
            .plugin::<egui::text_selection::LabelSelectionState>()
            .lock()
            .has_selection();
        if !editing && self.preview.is_open() && consume(Modifiers::NONE, Key::Escape) {
            self.preview.close();
            return;
        }
        if self.archive.is_some() && consume(Modifiers::COMMAND, Key::F) {
            self.focus_archive_filter = true;
            return;
        }
        if !editing
            && self.archive.is_some()
            && (consume(Modifiers::NONE, Key::Space) || consume(Modifiers::COMMAND, Key::P))
        {
            if let Some(archive) = self.archive.clone() {
                let single_file = self
                    .primary_selected_entry()
                    .filter(|&id| !archive.entries[id].directory);
                if self.preview.is_open() || single_file.is_some() {
                    self.preview
                        .toggle(&archive, single_file, self.password.as_deref());
                }
            }
            return;
        }
        if !editing && self.archive.is_some() && consume(Modifiers::NONE, Key::F2) {
            self.row_action(ctx, RowAction::Rename);
            return;
        }
        if !editing && self.archive.is_some() && consume(Modifiers::ALT, Key::A) {
            self.pick_and_add_files(ctx);
            return;
        }
        if !editing
            && !label_selected
            && self.archive.is_some()
            && consume(Modifiers::COMMAND, Key::X)
        {
            self.row_action(ctx, RowAction::Cut);
            return;
        }
        if !editing
            && self.archive.is_some()
            && (consume(Modifiers::COMMAND, Key::V)
                || ctx.input(|input| {
                    input
                        .events
                        .iter()
                        .any(|ev| matches!(ev, egui::Event::Paste(_)))
                }))
        {
            self.paste_into_archive(ctx);
            return;
        }
        if !editing && self.archive.is_some() && !self.rows.is_empty() {
            if consume(Modifiers::NONE, Key::ArrowDown) {
                self.move_archive_selection(1);
                return;
            }
            if consume(Modifiers::NONE, Key::ArrowUp) {
                self.move_archive_selection(-1);
                return;
            }
        }
        if consume(Modifiers::COMMAND, Key::O) {
            self.choose_archive(ctx);
        } else if consume(Modifiers::COMMAND, Key::N) {
            let paths = if self.archive.is_none() {
                self.fs_browser.selected_paths()
            } else {
                Vec::new()
            };
            self.sheet = Some(Sheet::Sources(Sources::new(paths, false)));
        } else if consume(Modifiers::COMMAND, Key::E) {
            self.row_action(ctx, RowAction::Extract);
        } else if !editing
            && !label_selected
            && (consume(Modifiers::COMMAND, Key::C)
                || ctx.input(|input| input.events.contains(&egui::Event::Copy)))
        {
            if self.archive.is_some() {
                self.row_action(ctx, RowAction::Copy);
            } else {
                let paths = self.fs_browser.selected_paths();
                self.copy_local_paths(&paths);
            }
        } else if !editing && consume(Modifiers::COMMAND, Key::A) {
            if self.archive.is_some() {
                self.selected = self.rows.iter().copied().collect();
            } else {
                self.fs_browser.select_all();
            }
        } else if !editing && self.archive.is_none() && consume(Modifiers::COMMAND, Key::H) {
            self.fs_browser.toggle_hidden();
        } else if !editing && consume(Modifiers::NONE, Key::Delete) {
            if self.archive.is_some() {
                self.row_action(ctx, RowAction::Delete);
            } else {
                let paths = self.fs_browser.selected_paths();
                if !paths.is_empty() {
                    self.sheet = Some(Sheet::DeleteLocal(paths));
                }
            }
        } else if consume(Modifiers::ALT, Key::ArrowUp) {
            if self.archive.is_some() {
                self.go_up_from_archive();
            } else {
                self.fs_browser.go_up();
            }
        } else if consume(Modifiers::NONE, Key::F5) {
            if let Some(path) = self.archive.as_ref().map(|a| a.path.clone()) {
                if self.check_open_archive_exists(ctx, true) {
                    self.open_archive(ctx, path, None, false);
                }
            } else {
                let _ = self.fs_browser.reload();
            }
        } else if !editing && consume(Modifiers::NONE, Key::Enter) {
            if self.archive.is_some()
                && self.selected.len() == 1
                && let Some(&id) = self.selected.first()
            {
                self.row_action(ctx, RowAction::Open(id));
            } else if self.archive.is_none()
                && let Some(action) = self.fs_browser.trigger_selected()
            {
                self.handle_fs_action(ctx, action);
            }
        }
    }

    fn handle_fs_action(&mut self, ctx: &egui::Context, action: FsAction) {
        match action {
            FsAction::OpenArchive(path) => self.open_archive(ctx, path, None, false),
            FsAction::OpenFile(path) => {
                if let Err(error) = platform::open(&path) {
                    self.error(error);
                }
            }
            FsAction::ExtractSmart(path) => {
                self.open_archive(ctx, path, Some(Destination::Smart), false)
            }
            FsAction::ExtractHere(path) => {
                self.open_archive(ctx, path, Some(Destination::Here), false)
            }
            FsAction::ExtractTo(path) => {
                self.open_archive(ctx, path, Some(Destination::Chosen), false)
            }
            FsAction::TestArchive(path) => self.open_archive(ctx, path, None, true),
            FsAction::HashArchive(path) => self.start(ctx, Task::Hash(path), None),
            FsAction::BatchExtract(paths) => {
                self.sheet = Some(Sheet::Batch(BatchRequest::new(paths)));
            }
            FsAction::CreateArchive(paths) => {
                self.sheet = Some(Sheet::Sources(Sources::new(paths, false)));
            }
            FsAction::Delete(paths) => {
                if !paths.is_empty() {
                    self.sheet = Some(Sheet::DeleteLocal(paths));
                }
            }
            FsAction::Copy(paths) => self.copy_local_paths(&paths),
            FsAction::RevealInOs(path) => {
                if let Err(error) = platform::open(&path) {
                    self.error(error);
                }
            }
            FsAction::Drag(paths) => {
                #[cfg(windows)]
                if !paths.is_empty() {
                    let first = &paths[0];
                    let label = file_name(first);
                    match crate::clipboard::drag_local(
                        &paths,
                        &label,
                        first.is_dir(),
                        is_archive_path(first),
                        self.theme,
                    ) {
                        Ok(true) => {
                            let _ = self.fs_browser.reload();
                        }
                        Ok(false) => {}
                        Err(error) => self.error(error),
                    }
                }
                #[cfg(not(windows))]
                let _ = paths;
            }
        }
    }

    fn header(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
    ) -> (Option<egui::Rect>, Vec<egui::Rect>) {
        let idle = self.running.is_none();
        let has_updater = idle && self.updater.is_some();
        let header_rect = ui.available_rect_before_wrap();
        let (bar_rect, _) =
            ui.allocate_exact_size(Vec2::new(header_rect.width(), 48.0), egui::Sense::hover());
        let width = bar_rect.width();
        let compact = width < if has_updater { 1220.0 } else { 1120.0 };
        let utility = if compact {
            ButtonStyle::Compact
        } else {
            ButtonStyle::Plain
        };
        let create_style = if width < 960.0 {
            ButtonStyle::Compact
        } else {
            ButtonStyle::Plain
        };
        let mut interactive = Vec::with_capacity(10);
        #[cfg(windows)]
        let mut maximize_rect = None;
        #[cfg(not(windows))]
        let maximize_rect: Option<egui::Rect> = None;
        let context_title = self
            .archive
            .as_ref()
            .map(|archive| file_name(&archive.path))
            .unwrap_or_else(|| file_name(self.fs_browser.current_dir()));

        #[cfg(windows)]
        let controls_left = {
            let controls_w = crate::window_chrome::CAPTION_BUTTON_SIZE.x * 3.0;
            let controls_rect = egui::Rect::from_min_max(
                egui::pos2(bar_rect.right() - controls_w, bar_rect.top()),
                egui::pos2(
                    bar_rect.right(),
                    bar_rect.top() + crate::window_chrome::CAPTION_BUTTON_SIZE.y,
                ),
            );
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(controls_rect)
                    .layout(egui::Layout::left_to_right(egui::Align::Min)),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let (controls, maximize) = chrome::window_controls(
                        ui,
                        self.lang,
                        self.window_chrome
                            .as_ref()
                            .map(|window| window.maximize_state()),
                    );
                    interactive.extend(controls);
                    maximize_rect = maximize;
                },
            );
            controls_rect.left()
        };
        #[cfg(not(windows))]
        let controls_left = bar_rect.right() - 16.0;

        let content_rect = egui::Rect::from_min_max(
            egui::pos2(bar_rect.left() + 16.0, bar_rect.top()),
            egui::pos2(
                (controls_left - 12.0).max(bar_rect.left() + 16.0),
                bar_rect.bottom(),
            ),
        );
        let actions_reserve = if compact {
            if has_updater { 515.0 } else { 475.0 }
        } else if has_updater {
            760.0
        } else {
            630.0
        };
        let mut last_right = content_rect.left();
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(content_rect)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
            |ui| {
                ui.set_clip_rect(content_rect.intersect(ui.clip_rect()));
                brand(ui, 32.0);
                ui.label(
                    RichText::new("MithrilZip")
                        .size(19.0)
                        .strong()
                        .color(ui.visuals().hyperlink_color),
                );
                let context_max =
                    (content_rect.right() - ui.cursor().left() - actions_reserve).clamp(0.0, 175.0);
                if !context_title.is_empty() && context_max >= 56.0 {
                    ui.label(RichText::new("·").color(ui.visuals().weak_text_color()));
                    let title_width = (context_max - 16.0).max(24.0);
                    ui.allocate_ui_with_layout(
                        Vec2::new(title_width, 32.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.set_max_width(title_width);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(context_title)
                                        .size(13.0)
                                        .color(ui.visuals().weak_text_color()),
                                )
                                .truncate()
                                .selectable(false),
                            );
                        },
                    );
                }
                ui.add_space(6.0);

                let settings = chrome::action(
                    ui,
                    Icon::Settings,
                    self.text("Configurações", "Settings", "Configuración"),
                    true,
                    utility,
                );
                interactive.push(settings.rect);
                chrome::popup(ui, &settings, |ui| {
                    self.settings_menu_contents(ui, ctx, idle);
                });

                if idle && let Some(updater) = &mut self.updater {
                    let update_btn = updater.ui(ui, ctx, self.lang, utility, !idle);
                    interactive.push(update_btn.rect);
                }

                let previous = self.language_preference;
                let automatic = self.text("Do sistema", "System language", "Del sistema");
                let language = chrome::action(
                    ui,
                    Icon::Globe,
                    self.lang.code(),
                    idle,
                    ButtonStyle::Dropdown,
                )
                .on_hover_text(self.text("Idioma", "Language", "Idioma"));
                interactive.push(language.rect);
                chrome::popup(ui, &language, |ui| {
                    ui.set_min_width(148.0);
                    if chrome::menu_option(ui, self.language_preference.is_none(), automatic)
                        .clicked()
                    {
                        self.language_preference = None;
                        ui.close();
                    }
                    for lang in Lang::ALL {
                        if chrome::menu_option(
                            ui,
                            self.language_preference == Some(lang),
                            lang.name(),
                        )
                        .clicked()
                        {
                            self.language_preference = Some(lang);
                            ui.close();
                        }
                    }
                });
                if self.language_preference != previous {
                    self.lang = self.language_preference.unwrap_or_else(Lang::system);
                    Lang::save_preference(self.language_preference);
                    crate::associations::sync_explorer_menu_labels(self.lang);
                    self.status = self.text("Pronto", "Ready", "Listo").into();
                }

                let batch_label = self.text("Extrair em lote", "Batch extract", "Extraer en lote");
                let batch_btn = chrome::action(ui, Icon::Stack, batch_label, idle, utility);
                interactive.push(batch_btn.rect);
                if batch_btn.clicked() {
                    let selected_archives = if self.archive.is_none() {
                        self.fs_browser.selected_archives()
                    } else {
                        Vec::new()
                    };
                    if selected_archives.len() >= 2 {
                        self.sheet = Some(Sheet::Batch(BatchRequest::new(selected_archives)));
                    } else if let Some(paths) =
                        rfd::FileDialog::new().set_title(batch_label).pick_files()
                    {
                        self.sheet = Some(Sheet::Batch(BatchRequest::new(paths)));
                    }
                }

                let create_btn = chrome::action(
                    ui,
                    Icon::New,
                    self.text("Criar arquivo", "Create archive", "Crear archivo"),
                    idle,
                    create_style,
                )
                .on_hover_text("Ctrl+N");
                interactive.push(create_btn.rect);
                if create_btn.clicked() {
                    let paths = if self.archive.is_none() {
                        self.fs_browser.selected_paths()
                    } else {
                        Vec::new()
                    };
                    self.sheet = Some(Sheet::Sources(Sources::new(paths, false)));
                }

                let open_btn = chrome::action(
                    ui,
                    Icon::Open,
                    self.text("Abrir arquivo", "Open archive", "Abrir archivo"),
                    idle,
                    ButtonStyle::Primary,
                )
                .on_hover_text("Ctrl+O");
                interactive.push(open_btn.rect);
                if open_btn.clicked() {
                    self.choose_archive(ctx);
                }
                last_right = open_btn.rect.right();
            },
        );

        let drag_rect = egui::Rect::from_min_max(
            egui::pos2(last_right.max(content_rect.left()), bar_rect.top()),
            egui::pos2(controls_left, bar_rect.bottom()),
        );
        #[cfg(windows)]
        if self.window_chrome.is_none() && drag_rect.width() > 8.0 {
            let drag = ui.interact(
                drag_rect,
                ui.id().with("header-drag-fallback"),
                egui::Sense::click_and_drag(),
            );
            if drag.double_clicked() {
                let maximized = ui.input(|input| input.viewport().maximized.unwrap_or(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
            } else if drag.drag_started() {
                ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
        }
        #[cfg(not(windows))]
        let _ = drag_rect;

        (maximize_rect, interactive)
    }

    pub(super) fn settings_menu_contents(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        idle: bool,
    ) {
        self.performance_menu(ui, ctx);
        chrome::submenu(ui, self.text("Tema", "Theme", "Tema"), |ui| {
            for theme in Theme::all() {
                if chrome::menu_option(ui, self.theme == theme, theme.label(self.lang)).clicked() {
                    self.theme = theme;
                    theme.apply(ctx);
                    theme.save();
                    ui.close();
                }
            }
        });
        chrome::submenu(ui, self.lang.font_size_menu(), |ui| {
            for scale in FontScale::ALL {
                if chrome::menu_option(ui, self.font_scale == scale, scale.label(self.lang))
                    .clicked()
                {
                    self.font_scale = scale;
                    scale.apply(ctx);
                    scale.save();
                    ui.close();
                }
            }
        });
        if ui
            .add_enabled(idle, egui::Button::new(self.lang.assoc_menu_entry()))
            .clicked()
        {
            ui.close();
            let focused = ctx.input(|input| input.focused);
            self.sheet = Some(Sheet::Associations(AssociationsDialog::open(focused)));
        }
        if let Some(notice) = self
            .updater
            .as_ref()
            .and_then(crate::update::Updater::available_notice)
        {
            ui.separator();
            let label = format!(
                "{} v{} — {}",
                self.lang.update_available_short(),
                notice.version,
                self.lang.update_open_release_page()
            );
            if ui.button(label).clicked() {
                let _ = platform::open(Path::new(&notice.page_url));
                ui.close();
            }
        }
        if ui
            .add_enabled(
                idle,
                egui::Button::new(self.text("Sobre", "About", "Acerca de")),
            )
            .clicked()
        {
            ui.close();
            self.sheet = Some(Sheet::About);
        }
    }

    fn performance_menu(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        chrome::submenu(
            ui,
            self.text("Desempenho", "Performance", "Rendimiento"),
            |ui| {
                for profile in Profile::ALL {
                    if chrome::menu_option(
                        ui,
                        self.performance.profile() == profile,
                        profile_label(profile, self.lang),
                    )
                    .clicked()
                    {
                        self.performance.set_profile(profile);
                        if let Some(root) = crate::i18n::settings_dir()
                            && std::fs::create_dir_all(&root).is_ok()
                        {
                            let _ = std::fs::write(root.join("performance"), profile.key());
                        }
                        ui.close();
                    }
                }
                ui.separator();
                let load = self.performance.load();
                let cpu = load
                    .cpu_percent
                    .map_or_else(|| "–".into(), |value| format!("{value}%"));
                let ram = load.available_ram.map_or_else(|| "–".into(), size_text);
                ui.label(format!(
                    "CPU {cpu} · {} {}",
                    self.performance.logical_cpus(),
                    self.text(
                        "processadores lógicos",
                        "logical processors",
                        "procesadores lógicos"
                    )
                ));
                ui.label(format!(
                    "{} {ram}",
                    self.text("RAM disponível", "Available RAM", "RAM disponible")
                ));
                ctx.request_repaint_after(std::time::Duration::from_millis(500));
            },
        );
    }

    fn footer(&mut self, ui: &mut egui::Ui) {
        let selected_count = if self.archive.is_some() {
            self.selected.len()
        } else {
            self.fs_browser.selected_count()
        };
        ui.horizontal(|ui| {
            ui.label(RichText::new(&self.status).color(ui.visuals().weak_text_color()));
            if selected_count > 0 {
                let border = match Theme::current(ui) {
                    Theme::SolarizedDark => egui::Stroke::new(1.0_f32, crate::theme::rgb(0x586e75)),
                    Theme::PaulTolMuted => egui::Stroke::new(1.0_f32, crate::theme::rgb(0xaa4499)),
                    _ => egui::Stroke::NONE,
                };
                egui::Frame::new()
                    .fill(ui.visuals().selection.bg_fill)
                    .stroke(border)
                    .corner_radius(10)
                    .inner_margin(egui::Margin::symmetric(8, 3))
                    .show(ui, |ui| {
                        ui.label(format!(
                            "{selected_count} {}",
                            self.text("na seleção", "selected", "en la selección")
                        ));
                    });
            }
            let lang = self.lang;
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(running) = &mut self.running {
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(80));
                    if ui
                        .button(lang.text("Cancelar", "Cancel", "Cancelar"))
                        .clicked()
                    {
                        running.stop.store(true, Ordering::Relaxed);
                    }
                    let raw = running.progress.load(Ordering::Relaxed);
                    let sub_fraction = (raw <= 100).then(|| f32::from(raw) / 100.0);
                    let fraction = if let Some(queue) = self.batch.as_ref().filter(|q| q.total > 0)
                    {
                        let base = queue.results.len() as f32;
                        let part = sub_fraction.unwrap_or(0.0);
                        Some(((base + part) / queue.total as f32).clamp(0.0, 1.0))
                    } else {
                        sub_fraction
                    };
                    let scale = FontScale::current(ui);
                    let metric_text = if let Some(frac) = fraction {
                        let pct = (frac * 100.0).round() as u8;
                        match running.eta.update(frac, std::time::Instant::now()) {
                            chrome::EtaDisplay::Calculating | chrome::EtaDisplay::Remaining(0) => {
                                format!("{pct:>3}%")
                            }
                            chrome::EtaDisplay::Remaining(secs) => {
                                format!("{pct:>3}% · {}", chrome::format_eta(secs))
                            }
                        }
                    } else {
                        String::new()
                    };
                    // Fixed reserved width keeps the Cancel button completely steady as numbers update.
                    let metric_width = (144.0 * scale.factor()).round();
                    ui.allocate_ui_with_layout(
                        Vec2::new(metric_width, (22.0 * scale.factor()).round()),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            ui.label(
                                RichText::new(metric_text)
                                    .monospace()
                                    .small()
                                    .color(ui.visuals().weak_text_color()),
                            );
                        },
                    );
                    chrome::progress(ui, fraction);
                } else if let Some(output) = &self.output
                    && ui
                        .button(self.text("Abrir pasta", "Open folder", "Abrir carpeta"))
                        .clicked()
                    && let Err(error) = platform::open(output)
                {
                    self.error(error);
                }
            });
        });
    }
}

impl eframe::App for Desktop {
    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        if self.acrylic && self.theme.is_glass() {
            [0.0; 4]
        } else {
            visuals.panel_fill.to_normalized_gamma_f32()
        }
    }
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.preview.close();
        self.open_sessions.clear();
        self.clipboard = None;
        if let Some(running) = &self.running {
            running.stop.store(true, Ordering::Relaxed);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let focused = ctx.input(|input| input.focused);
        let regained_focus = focused && !self.was_focused;
        self.was_focused = focused;
        #[cfg(windows)]
        let appearance_dirty = self
            .window_chrome
            .as_ref()
            .is_some_and(|chrome| chrome.take_appearance_dirty());
        #[cfg(not(windows))]
        let appearance_dirty = false;
        if (regained_focus || appearance_dirty)
            && self.theme == Theme::System
            && crate::theme::SystemAppearance::refresh().1
        {
            self.theme.apply(&ctx);
        }
        #[cfg(windows)]
        self.sync_backdrop(frame, ui.visuals().dark_mode);
        #[cfg(not(windows))]
        let _ = frame;
        self.poll(&ctx);
        if regained_focus && self.running.is_none() {
            let _ = self.check_open_archive_exists(&ctx, true);
            self.fs_browser.refresh_os_settings();
        }
        let clipboard_active = self
            .clipboard
            .as_mut()
            .is_some_and(crate::clipboard::Clipboard::check_owner);
        if clipboard_active {
            ctx.request_repaint_after(std::time::Duration::from_secs(1));
        }
        self.launch(&ctx);
        self.shortcuts(&ctx);
        if let Some(archive) = &self.archive {
            self.preview.sync_selection(
                archive,
                self.primary_selected_entry(),
                self.password.as_deref(),
                false,
            );
        }
        self.preview.tick(
            &ctx,
            self.archive.as_ref(),
            self.password.as_deref(),
            &self.performance,
        );
        if self.running.is_none() && self.sheet.is_none() {
            let drops = ctx.input(|input| {
                input
                    .raw
                    .dropped_files
                    .iter()
                    .filter_map(|file| file.path.clone())
                    .collect::<Vec<_>>()
            });
            match drops.as_slice() {
                [path] if path.is_file() => self.open_archive(&ctx, path.clone(), None, false),
                [] => {}
                _ if drops
                    .iter()
                    .all(|path| path.is_file() && is_archive_path(path)) =>
                {
                    self.sheet = Some(Sheet::Batch(BatchRequest::new(drops)));
                }
                _ => self.sheet = Some(Sheet::Sources(Sources::new(drops, false))),
            }
        }
        if let Some(updater) = &mut self.updater {
            updater.tick(&ctx);
        }
        let update_busy = self.running.is_some() || self.batch.is_some() || clipboard_active;
        chrome::backdrop(ui, self.acrylic);
        let theme = Theme::current(ui);
        #[cfg(windows)]
        if self.window_chrome.is_none() {
            chrome::resize_fallback(ui, ui.max_rect());
        }
        let header_slot = ui.painter().add(egui::Shape::Noop);
        let header = egui::Panel::top("header")
            .show_separator_line(false)
            .frame(egui::Frame::new().inner_margin(egui::Margin::ZERO))
            .show_inside(ui, |ui| self.header(ui, &ctx));
        ui.painter().set(
            header_slot,
            chrome::surface_shape(
                ui.painter(),
                header.response.rect,
                0,
                theme,
                Surface::Header,
            ),
        );
        #[cfg(windows)]
        if let Some(window_chrome) = &self.window_chrome {
            let (maximize_rect, interactive_rects) = header.inner;
            let blocked = egui::Popup::is_any_open(&ctx)
                || self.sheet.is_some()
                || self
                    .updater
                    .as_ref()
                    .is_some_and(crate::update::Updater::is_modal_open);
            window_chrome.update_header(
                header.response.rect.bottom(),
                maximize_rect,
                interactive_rects,
                blocked,
            );
        }
        if let Some(updater) = &mut self.updater {
            updater.banner_ui(ui, &ctx, self.lang, update_busy, theme);
        }
        if self.archive.is_some() {
            let toolbar = egui::Panel::top("toolbar")
                .show_separator_line(false)
                .frame(bar(6))
                .show_inside(ui, |ui| {
                    ui.add_enabled_ui(self.running.is_none(), |ui| self.toolbar(ui, &ctx));
                });
            if let Some(accent_border) = theme.palette().border_accent {
                let r = toolbar.response.rect;
                let color = crate::theme::rgb(accent_border);
                ui.painter().line_segment(
                    [
                        egui::pos2(r.left() + 12.0, r.bottom() - 0.5),
                        egui::pos2(r.right() - 12.0, r.bottom() - 0.5),
                    ],
                    egui::Stroke::new(
                        1.0_f32,
                        egui::Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 72),
                    ),
                );
            }
        }
        egui::Panel::bottom("status")
            .show_separator_line(false)
            .frame(bar(8))
            .show_inside(ui, |ui| self.footer(ui));
        let center_margin = if self.archive.is_some() { 12 } else { 18 };
        egui::CentralPanel::default()
            .frame(egui::Frame::new().inner_margin(center_margin))
            .show_inside(ui, |ui| {
                ui.add_enabled_ui(self.running.is_none(), |ui| {
                    if let Some(archive) = self.archive.clone() {
                        if let Some(comment) = archive.comment.as_deref() {
                            self.comment_bar(ui, comment, theme);
                        }
                        let card = ui.painter().add(egui::Shape::Noop);
                        let right_rect = if self.preview.is_open() {
                            let max_preview = (ui.available_width() - 320.0).clamp(250.0, 560.0);
                            let default_preview = 360.0_f32.min(max_preview);
                            let panel = egui::Panel::right("quick-preview")
                                .show_separator_line(false)
                                .resizable(true)
                                .default_size(default_preview)
                                .min_size(250.0)
                                .max_size(max_preview)
                                .frame(egui::Frame::new().inner_margin(14))
                                .show_inside(ui, |ui| {
                                    self.preview.ui(ui, &ctx, self.lang, theme);
                                });
                            panel.response.rect
                        } else {
                            let info = egui::Panel::right("archive-info")
                                .show_separator_line(false)
                                .resizable(false)
                                .exact_size(226.0)
                                .frame(egui::Frame::new().inner_margin(14))
                                .show_inside(ui, |ui| self.info(ui, &archive));
                            info.response.rect
                        };
                        ui.painter().set(
                            card,
                            chrome::surface_shape(
                                ui.painter(),
                                right_rect,
                                17,
                                theme,
                                Surface::Card,
                            ),
                        );
                        let files =
                            egui::Frame::new()
                                .inner_margin(10)
                                .outer_margin(egui::Margin {
                                    right: 11,
                                    ..egui::Margin::ZERO
                                });
                        let list = ui.painter().add(egui::Shape::Noop);
                        let contents = egui::CentralPanel::default()
                            .frame(files)
                            .show_inside(ui, |ui| self.contents(ui, &ctx, &archive));
                        let rect = contents.response.rect;
                        let rect =
                            egui::Rect::from_min_max(rect.min, rect.max - egui::vec2(11.0, 0.0));
                        ui.painter().set(
                            list,
                            chrome::surface_shape(ui.painter(), rect, 17, theme, Surface::List),
                        );
                    } else if let Some(action) = self.fs_browser.ui(ui, &ctx, self.lang, theme) {
                        self.handle_fs_action(&ctx, action);
                    }
                });
            });
        crate::theme::overlay::ext::paint_window_accent(ui, theme);
        let dialog_frame = chrome::surface_frame(ui).inner_margin(18).corner_radius(17);
        self.dialog(&ctx, dialog_frame);
        if let Some(updater) = &mut self.updater {
            updater.modal_ui(&ctx, self.lang, theme, dialog_frame);
        }
    }
}

fn bar(padding: i8) -> egui::Frame {
    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(18, padding))
        .corner_radius(0)
        .shadow(egui::Shadow::NONE)
}

pub(super) fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

pub(crate) fn size_text(bytes: u64) -> String {
    let units = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut size = bytes as f64;
    let mut unit = 0;
    while size >= 1024.0 && unit + 1 < units.len() {
        size /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{size:.1} {}", units[unit])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mithrilzip::archive::{self, Engine};
    use std::sync::atomic::AtomicBool;

    pub(super) fn displays_text(shape: &egui::Shape, text: &str) -> bool {
        match shape {
            egui::Shape::Text(shape) => shape.galley.text().contains(text),
            egui::Shape::Vec(shapes) => shapes.iter().any(|shape| displays_text(shape, text)),
            _ => false,
        }
    }

    #[test]
    fn header_context_title_never_overlaps_action_buttons() {
        for width in [860.0, 980.0, 1060.0, 1280.0] {
            let ctx = egui::Context::default();
            let mut desktop = Desktop::new(Launch::Empty);
            desktop.lang = Lang::Pt;
            let folder = tempfile::tempdir().unwrap();
            let long_dir = folder.path().join("Desktop-muito-longo-para-testar-limite");
            std::fs::create_dir_all(&long_dir).unwrap();
            desktop.fs_browser = FsBrowser::with_dir(long_dir);

            let screen = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, 505.0),
                )),
                ..Default::default()
            };
            let mut header_result = None;
            let output = ctx.run_ui(screen, |ui| {
                egui::Panel::top("header")
                    .show_separator_line(false)
                    .frame(egui::Frame::new().inner_margin(egui::Margin::ZERO))
                    .show_inside(ui, |ui| {
                        header_result = Some(desktop.header(ui, &ctx));
                    });
            });
            let (maximize, interactive) = header_result.unwrap();
            let first_action_left = interactive
                .iter()
                .map(|r| r.left())
                .fold(f32::INFINITY, f32::min);
            // Every text glyph painted in the header left section must stay strictly left of all buttons.
            for placed in &output.shapes {
                if let egui::Shape::Text(shape) = &placed.shape {
                    let text = shape.galley.text();
                    if text == "MithrilZip"
                        || text == "·"
                        || text.starts_with("Desktop-muito-longo")
                    {
                        assert!(
                            placed
                                .clip_rect
                                .right()
                                .min(shape.visual_bounding_rect().right())
                                <= first_action_left + 1.0,
                            "Header text '{text}' overlapped button at width {width}: right={} vs button={first_action_left}",
                            shape.visual_bounding_rect().right()
                        );
                    }
                }
            }
            if width >= 1060.0 {
                // Verify generous drag zone between left-clustered actions and right window controls.
                let actions_right = interactive
                    .iter()
                    .filter(|r| maximize.is_none_or(|m| r.right() < m.left() - 60.0))
                    .map(|r| r.right())
                    .fold(0.0_f32, f32::max);
                if let Some(max_rect) = maximize {
                    assert!(
                        max_rect.left() - actions_right >= 60.0,
                        "Expected drag room at width {width}: actions_right={actions_right}, controls_left={}",
                        max_rect.left()
                    );
                }
            }
        }
    }

    #[test]
    fn fs_browser_stays_within_minimum_window_width() {
        let ctx = egui::Context::default();
        let mut desktop = Desktop::new(Launch::Empty);
        desktop.lang = Lang::Pt;
        let folder = tempfile::tempdir().unwrap();
        let long_dir = folder
            .path()
            .join("PastaComNomeExtremamenteLongoParaTestarOverflowHorizontal");
        std::fs::create_dir_all(&long_dir).unwrap();
        desktop.fs_browser = FsBrowser::with_dir(long_dir);

        let screen = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(860.0, 505.0),
            )),
            ..Default::default()
        };
        let mut panel_rect = egui::Rect::NOTHING;
        let _ = ctx.run_ui(screen, |ui| {
            let panel = egui::CentralPanel::default()
                .frame(egui::Frame::new().inner_margin(18))
                .show_inside(ui, |ui| {
                    desktop.fs_browser.ui(ui, &ctx, Lang::Pt, desktop.theme);
                });
            panel_rect = panel.response.rect;
        });
        assert!(
            panel_rect.right() <= 860.5,
            "FsBrowser overflowed minimum 860px window: right={}",
            panel_rect.right()
        );
    }

    #[test]
    fn fs_browser_with_populated_dir_and_theme_switching_never_produces_nan_or_panic() {
        let dir = tempfile::tempdir().unwrap();
        for index in 0..12 {
            std::fs::write(dir.path().join(format!("item-{index:02}.zip")), b"pk").unwrap();
        }
        let ctx = egui::Context::default();
        let mut desktop = Desktop::new(Launch::Empty);
        desktop.lang = Lang::Pt;
        desktop.fs_browser = FsBrowser::with_dir(dir.path().to_path_buf());
        let _ = desktop.fs_browser.reload();

        for scale in FontScale::ALL {
            desktop.font_scale = scale;
            scale.apply(&ctx);
            for theme in Theme::all() {
                desktop.theme = theme;
                theme.apply(&ctx);
                let screen = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1060.0, 675.0),
                    )),
                    ..Default::default()
                };
                let _ = ctx.run_ui(screen, |ui| {
                    let _ = desktop.header(ui, &ctx);
                    desktop.fs_browser.ui(ui, &ctx, desktop.lang, desktop.theme);
                });
            }
        }
    }

    #[test]
    fn externally_deleted_open_archive_returns_gracefully_to_parent_folder() {
        let Ok(engine) = Engine::discover() else {
            return;
        };
        let work = tempfile::tempdir().unwrap();
        let folder = work.path().join("folder");
        std::fs::create_dir_all(&folder).unwrap();
        let sample = folder.join("note.txt");
        std::fs::write(&sample, b"hello").unwrap();
        let zip_path = folder.join("demo.zip");
        let stop = AtomicBool::new(false);
        engine
            .create(
                &zip_path,
                std::slice::from_ref(&sample),
                archive::CreateOptions {
                    format: archive::FORMATS[0],
                    level: 1,
                    password: None,
                    headers: false,
                },
                &stop,
            )
            .unwrap();
        let opened = Arc::new(engine.open(&zip_path, None, &stop).unwrap());

        let ctx = egui::Context::default();
        let mut desktop = Desktop::new(Launch::Empty);
        desktop.lang = Lang::En;
        desktop.archive = Some(opened);
        desktop.rows = vec![0];

        std::fs::remove_file(&zip_path).unwrap();
        assert!(!desktop.check_open_archive_exists(&ctx, true));
        assert!(desktop.archive.is_none());
        assert!(desktop.rows.is_empty());
        assert_eq!(desktop.fs_browser.current_dir(), folder.as_path());
        assert!(matches!(desktop.sheet, Some(Sheet::Error(_))));
    }
}
