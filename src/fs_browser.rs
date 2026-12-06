use crate::{
    chrome::{self, ButtonStyle, Icon, Surface},
    desktop::size_text,
    i18n::{Lang, settings_dir},
    theme::{FontScale, Theme},
};
use eframe::egui::{self, Color32, Key, RichText, Vec2};
use std::{
    collections::BTreeSet,
    env, fs,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SortColumn {
    Name,
    Kind,
    Size,
    Modified,
}

#[derive(Clone, Debug)]
pub(crate) struct FsEntry {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
    pub is_archive: bool,
    pub is_hidden: bool,
    pub size: Option<u64>,
    pub modified_secs: i64,
    pub modified_text: String,
    pub extension: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct VisibilityPolicy {
    show_hidden: bool,
    show_super_hidden: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ActionBarState {
    extract_here: bool,
    extract_to: bool,
    test_integrity: bool,
    batch_extract: bool,
    create_archive: bool,
}

fn action_bar_state(selected_count: usize, selected_archives_count: usize) -> ActionBarState {
    let single_archive = selected_count == 1 && selected_archives_count == 1;
    ActionBarState {
        extract_here: single_archive,
        extract_to: single_archive,
        test_integrity: single_archive,
        batch_extract: selected_archives_count >= 2,
        create_archive: selected_count > 0,
    }
}

const WIN_FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
const WIN_FILE_ATTRIBUTE_SYSTEM: u32 = 0x4;

fn should_show_entry(name: &str, win_attrs: Option<u32>, policy: VisibilityPolicy) -> bool {
    if let Some(attrs) = win_attrs {
        let hidden = (attrs & WIN_FILE_ATTRIBUTE_HIDDEN) != 0;
        let system = (attrs & WIN_FILE_ATTRIBUTE_SYSTEM) != 0;
        if hidden && system {
            return policy.show_hidden && policy.show_super_hidden;
        }
        if hidden {
            return policy.show_hidden;
        }
        true
    } else if name.starts_with('.') {
        policy.show_hidden
    } else {
        true
    }
}

#[cfg(windows)]
fn load_visibility_policy() -> VisibilityPolicy {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    use windows::core::PCWSTR;

    let read_dword = |value: PCWSTR| -> Option<u32> {
        let mut data = 0u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        let err = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                windows::core::w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced"),
                value,
                RRF_RT_REG_DWORD,
                None,
                Some((&mut data as *mut u32).cast()),
                Some(&mut size),
            )
        };
        err.is_ok().then_some(data)
    };

    VisibilityPolicy {
        show_hidden: read_dword(windows::core::w!("Hidden")) == Some(1),
        show_super_hidden: read_dword(windows::core::w!("ShowSuperHidden")) == Some(1),
    }
}

#[cfg(not(windows))]
fn load_visibility_policy() -> VisibilityPolicy {
    VisibilityPolicy::default()
}

impl FsEntry {
    fn kind_label(&self, lang: Lang) -> String {
        if self.is_dir {
            lang.folder_kind().to_owned()
        } else if !self.extension.is_empty() {
            self.extension.to_ascii_uppercase()
        } else {
            lang.file_kind().to_owned()
        }
    }
}

pub(crate) enum FsAction {
    OpenArchive(PathBuf),
    OpenFile(PathBuf),
    ExtractSmart(PathBuf),
    ExtractHere(PathBuf),
    ExtractTo(PathBuf),
    TestArchive(PathBuf),
    HashArchive(PathBuf),
    BatchExtract(Vec<PathBuf>),
    CreateArchive(Vec<PathBuf>),
    Delete(Vec<PathBuf>),
    RevealInOs(PathBuf),
    Drag(Vec<PathBuf>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct SidebarPlace {
    icon: Icon,
    label: String,
    path: PathBuf,
    remapped: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct SidebarDrive {
    path: PathBuf,
    label: String,
}

pub(crate) struct FsBrowser {
    current_dir: PathBuf,
    back: Vec<PathBuf>,
    forward: Vec<PathBuf>,
    entries: Vec<FsEntry>,
    rows: Vec<usize>,
    selected: BTreeSet<PathBuf>,
    anchor: Option<usize>,
    filter: String,
    sort_by: SortColumn,
    sort_asc: bool,
    editing_path: bool,
    path_input: String,
    focus_path: bool,
    error: Option<String>,
    places: Vec<SidebarPlace>,
    places_lang: Option<Lang>,
    drives: Vec<SidebarDrive>,
    visibility: VisibilityPolicy,
    persist: bool,
    drag_origin: Option<(usize, egui::Pos2)>,
}

impl FsBrowser {
    pub(crate) fn new() -> Self {
        let start = initial_dir();
        let mut browser = Self::with_dir_internal(start, true, load_visibility_policy());
        browser.refresh_drives();
        browser
    }

    #[cfg(test)]
    pub(crate) fn with_dir(dir: PathBuf) -> Self {
        Self::with_dir_internal(dir, false, VisibilityPolicy::default())
    }

    fn with_dir_internal(dir: PathBuf, persist: bool, visibility: VisibilityPolicy) -> Self {
        let mut browser = Self {
            current_dir: dir.clone(),
            back: Vec::new(),
            forward: Vec::new(),
            entries: Vec::new(),
            rows: Vec::new(),
            selected: BTreeSet::new(),
            anchor: None,
            filter: String::new(),
            sort_by: SortColumn::Name,
            sort_asc: true,
            editing_path: false,
            path_input: dir.display().to_string(),
            focus_path: false,
            error: None,
            places: Vec::new(),
            places_lang: None,
            drives: Vec::new(),
            visibility,
            persist,
            drag_origin: None,
        };
        let _ = browser.load_dir(&dir);
        browser
    }

    pub(crate) fn current_dir(&self) -> &Path {
        &self.current_dir
    }

    pub(crate) fn selected_paths(&self) -> Vec<PathBuf> {
        self.selected.iter().cloned().collect()
    }

    pub(crate) fn selected_archives(&self) -> Vec<PathBuf> {
        self.selected
            .iter()
            .filter(|path| is_archive_path(path))
            .cloned()
            .collect()
    }

    pub(crate) fn selected_count(&self) -> usize {
        self.selected.len()
    }

    pub(crate) fn select_all(&mut self) {
        self.selected = self
            .rows
            .iter()
            .map(|&idx| self.entries[idx].path.clone())
            .collect();
    }

    pub(crate) fn can_go_back(&self) -> bool {
        !self.back.is_empty()
    }

    pub(crate) fn can_go_forward(&self) -> bool {
        !self.forward.is_empty()
    }

    pub(crate) fn can_go_up(&self) -> bool {
        self.current_dir.parent().is_some()
    }

    pub(crate) fn navigate(&mut self, dir: PathBuf) -> Result<(), String> {
        let target = normalize_dir(&dir);
        if target == self.current_dir {
            return self.reload();
        }
        let previous = self.current_dir.clone();
        self.load_dir(&target)?;
        if self.back.last() != Some(&previous) {
            self.back.push(previous);
            if self.back.len() > 64 {
                self.back.remove(0);
            }
        }
        self.forward.clear();
        Ok(())
    }

    pub(crate) fn go_back(&mut self) {
        if let Some(prev) = self.back.pop() {
            let current = self.current_dir.clone();
            if self.load_dir(&prev).is_ok() {
                self.forward.push(current);
            } else {
                self.back.push(prev);
            }
        }
    }

    pub(crate) fn go_forward(&mut self) {
        if let Some(next) = self.forward.pop() {
            let current = self.current_dir.clone();
            if self.load_dir(&next).is_ok() {
                self.back.push(current);
            } else {
                self.forward.push(next);
            }
        }
    }

    pub(crate) fn go_up(&mut self) {
        if let Some(parent) = self.current_dir.parent().map(Path::to_path_buf) {
            let previous = self.current_dir.clone();
            if self.navigate(parent).is_ok() {
                self.selected.clear();
                self.selected.insert(previous);
            }
        }
    }

    pub(crate) fn reload(&mut self) -> Result<(), String> {
        if self.persist {
            self.visibility = load_visibility_policy();
        }
        let dir = self.current_dir.clone();
        let selected = self.selected.clone();
        let res = self.load_dir(&dir);
        if res.is_ok() {
            self.selected = selected
                .into_iter()
                .filter(|path| self.entries.iter().any(|entry| entry.path == *path))
                .collect();
        }
        self.refresh_drives();
        if let Some(lang) = self.places_lang {
            self.places = build_sidebar_places(lang);
        }
        res
    }

    pub(crate) fn refresh_os_settings(&mut self) {
        if !self.persist {
            return;
        }
        let next = load_visibility_policy();
        if next != self.visibility {
            self.visibility = next;
            let _ = self.reload();
        }
    }

    pub(crate) fn return_from_archive(&mut self, archive_path: &Path) {
        if let Some(parent) = archive_path.parent().filter(|p| p.is_dir()) {
            let _ = self.navigate(parent.to_path_buf());
            self.selected.clear();
            self.selected.insert(archive_path.to_path_buf());
        }
    }

    pub(crate) fn return_to_existing_parent(&mut self, archive_path: &Path) {
        self.selected.clear();
        let mut cursor = archive_path.parent();
        while let Some(dir) = cursor {
            if dir.is_dir() {
                let _ = self.navigate(dir.to_path_buf());
                return;
            }
            cursor = dir.parent();
        }
        let _ = self.reload();
    }

    pub(crate) fn resolve_path_input(&mut self, raw: &str) -> Result<Option<PathBuf>, String> {
        let trimmed = raw.trim().trim_matches('"');
        if trimmed.is_empty() {
            return Err("Empty path".into());
        }
        let expanded = if let Some(rest) = trimmed.strip_prefix('~')
            && (rest.is_empty() || rest.starts_with(['/', '\\']))
            && let Some(home) = home_dir()
        {
            let tail = rest.trim_start_matches(['/', '\\']);
            if tail.is_empty() {
                home
            } else {
                home.join(tail)
            }
        } else {
            PathBuf::from(trimmed)
        };
        if expanded.is_dir() {
            self.navigate(expanded)?;
            Ok(None)
        } else if expanded.is_file() && is_archive_path(&expanded) {
            if let Some(parent) = expanded.parent() {
                let _ = self.navigate(parent.to_path_buf());
            }
            Ok(Some(expanded))
        } else if expanded.is_file() {
            if let Some(parent) = expanded.parent() {
                self.navigate(parent.to_path_buf())?;
                self.selected.clear();
                self.selected.insert(expanded);
            }
            Ok(None)
        } else {
            Err(format!("Path not found: {}", expanded.display()))
        }
    }

    pub(crate) fn trigger_selected(&self) -> Option<FsAction> {
        if self.selected.len() != 1 {
            return None;
        }
        let path = self.selected.iter().next()?;
        self.entries
            .iter()
            .find(|entry| &entry.path == path)
            .map(entry_open_action)
    }

    fn load_dir(&mut self, dir: &Path) -> Result<(), String> {
        let read = fs::read_dir(dir).map_err(|err| err.to_string())?;
        let mut entries = Vec::new();
        for item in read.flatten() {
            let path = item.path();
            let name = item.file_name().to_string_lossy().into_owned();
            let meta = item.metadata();
            #[cfg(windows)]
            let win_attrs = {
                use std::os::windows::fs::MetadataExt;
                meta.as_ref().ok().map(|m| m.file_attributes())
            };
            #[cfg(not(windows))]
            let win_attrs: Option<u32> = None;
            if !should_show_entry(&name, win_attrs, self.visibility) {
                continue;
            }
            let is_hidden = win_attrs
                .map(|attrs| (attrs & WIN_FILE_ATTRIBUTE_HIDDEN) != 0)
                .unwrap_or_else(|| name.starts_with('.'));
            let is_dir = meta
                .as_ref()
                .map(|m| m.is_dir())
                .unwrap_or_else(|_| item.file_type().is_ok_and(|t| t.is_dir()));
            let is_archive = !is_dir && is_archive_path(&path);
            let extension = if is_dir {
                String::new()
            } else {
                path.extension()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            };
            let size = (!is_dir)
                .then(|| meta.as_ref().ok().map(|m| m.len()))
                .flatten();
            let modified_secs = meta
                .as_ref()
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs() as i64);
            let modified_text = if modified_secs > 0 {
                format_unix_timestamp(modified_secs)
            } else {
                "—".into()
            };
            entries.push(FsEntry {
                path,
                name,
                is_dir,
                is_archive,
                is_hidden,
                size,
                modified_secs,
                modified_text,
                extension,
            });
        }
        self.current_dir = dir.to_path_buf();
        self.path_input = self.current_dir.display().to_string();
        self.editing_path = false;
        self.entries = entries;
        self.selected.clear();
        self.anchor = None;
        self.filter.clear();
        self.error = None;
        self.apply_filter_and_sort();
        if self.persist {
            save_last_dir(&self.current_dir);
        }
        Ok(())
    }

    pub(crate) fn apply_filter_and_sort(&mut self) {
        let query = self.filter.trim().to_lowercase();
        let mut indices: Vec<usize> = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| query.is_empty() || entry.name.to_lowercase().contains(&query))
            .map(|(i, _)| i)
            .collect();

        let sort_by = self.sort_by;
        let asc = self.sort_asc;
        indices.sort_by(|&a, &b| {
            let ea = &self.entries[a];
            let eb = &self.entries[b];
            // Directories always stay grouped before files for predictable Explorer navigation.
            let dir_ord = eb.is_dir.cmp(&ea.is_dir);
            if dir_ord != std::cmp::Ordering::Equal {
                return dir_ord;
            }
            let ord = match sort_by {
                SortColumn::Name => ea.name.to_lowercase().cmp(&eb.name.to_lowercase()),
                SortColumn::Kind => ea
                    .extension
                    .to_ascii_lowercase()
                    .cmp(&eb.extension.to_ascii_lowercase())
                    .then_with(|| ea.name.to_lowercase().cmp(&eb.name.to_lowercase())),
                SortColumn::Size => ea
                    .size
                    .unwrap_or(0)
                    .cmp(&eb.size.unwrap_or(0))
                    .then_with(|| ea.name.to_lowercase().cmp(&eb.name.to_lowercase())),
                SortColumn::Modified => ea
                    .modified_secs
                    .cmp(&eb.modified_secs)
                    .then_with(|| ea.name.to_lowercase().cmp(&eb.name.to_lowercase())),
            };
            if asc { ord } else { ord.reverse() }
        });
        self.rows = indices;
        if self.anchor.is_some_and(|anchor| anchor >= self.rows.len()) {
            self.anchor = None;
        }
    }

    fn toggle_sort(&mut self, column: SortColumn) {
        if self.sort_by == column {
            self.sort_asc = !self.sort_asc;
        } else {
            self.sort_by = column;
            self.sort_asc = true;
        }
        self.apply_filter_and_sort();
    }

    fn select_row(&mut self, row: usize, modifiers: egui::Modifiers) {
        let Some(entry_index) = self.rows.get(row).copied() else {
            return;
        };
        let path = self.entries[entry_index].path.clone();
        if modifiers.shift {
            let start = self
                .anchor
                .filter(|&anchor| anchor < self.rows.len())
                .unwrap_or(row);
            if !modifiers.command {
                self.selected.clear();
            }
            for idx in start.min(row)..=start.max(row) {
                if let Some(&item_idx) = self.rows.get(idx) {
                    self.selected.insert(self.entries[item_idx].path.clone());
                }
            }
        } else {
            if !modifiers.command {
                self.selected.clear();
            }
            if !self.selected.insert(path.clone()) {
                self.selected.remove(&path);
            }
            self.anchor = Some(row);
        }
    }

    fn refresh_drives(&mut self) {
        self.drives = enumerate_drives();
    }

    fn ensure_sidebar_places(&mut self, lang: Lang) {
        if self.places_lang != Some(lang) {
            self.places = build_sidebar_places(lang);
            self.places_lang = Some(lang);
        }
    }

    pub(crate) fn ui(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        lang: Lang,
        theme: Theme,
    ) -> Option<FsAction> {
        let mut action = None;
        let mut navigate_to = None;

        self.ensure_sidebar_places(lang);
        let scale = FontScale::current(ui);
        let label_font = egui::FontId::proportional(scale.size(13.5));
        let heading_font = egui::TextStyle::Small.resolve(ui.style());
        let max_text_w = ui.fonts_mut(|fonts| {
            let mut max_w = 0.0_f32;
            for header in [lang.quick_access(), lang.drives()] {
                let w = fonts
                    .layout_no_wrap(header.to_owned(), heading_font.clone(), Color32::WHITE)
                    .size()
                    .x;
                max_w = max_w.max(w);
            }
            for place in &self.places {
                let w = fonts
                    .layout_no_wrap(place.label.clone(), label_font.clone(), Color32::WHITE)
                    .size()
                    .x;
                max_w = max_w.max(w);
            }
            for drive in &self.drives {
                let w = fonts
                    .layout_no_wrap(drive.label.clone(), label_font.clone(), Color32::WHITE)
                    .size()
                    .x;
                max_w = max_w.max(w);
            }
            max_w
        });
        let sidebar_width = compute_sidebar_width(max_text_w, ui.available_width(), scale.factor());

        let sidebar_slot = ui.painter().add(egui::Shape::Noop);
        let sidebar = egui::Panel::left("fs-places")
            .show_separator_line(false)
            .resizable(false)
            .exact_size(sidebar_width)
            .frame(egui::Frame::new().inner_margin(12))
            .show_inside(ui, |ui| {
                // Keep a slim, visibly hinted vertical scrollbar whenever Places + Drives overflow.
                let scroll = &mut ui.style_mut().spacing.scroll;
                scroll.floating = true;
                scroll.bar_width = 5.0;
                scroll.floating_width = 4.0;
                scroll.floating_allocated_width = 6.0;
                scroll.dormant_handle_opacity = 0.45;
                scroll.dormant_background_opacity = 0.0;
                scroll.active_handle_opacity = 0.78;
                egui::ScrollArea::vertical()
                    .id_salt("fs-sidebar-scroll")
                    .auto_shrink([false, false])
                    .scroll_bar_visibility(
                        egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                    )
                    .max_height(ui.available_height())
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(lang.quick_access())
                                .small()
                                .strong()
                                .color(ui.visuals().weak_text_color()),
                        );
                        ui.add_space(4.0);
                        for place in &self.places {
                            let active = same_path(&self.current_dir, &place.path);
                            if place_button(
                                ui,
                                place.icon,
                                &place.label,
                                Some(&place.path),
                                place.remapped,
                                active,
                                theme,
                            ) {
                                navigate_to = Some(place.path.clone());
                            }
                        }
                        ui.add_space(10.0);
                        ui.label(
                            RichText::new(lang.drives())
                                .small()
                                .strong()
                                .color(ui.visuals().weak_text_color()),
                        );
                        ui.add_space(4.0);
                        for drive in &self.drives {
                            let active = same_path(&self.current_dir, &drive.path);
                            if place_button(
                                ui,
                                Icon::Drive,
                                &drive.label,
                                Some(&drive.path),
                                false,
                                active,
                                theme,
                            ) {
                                navigate_to = Some(drive.path.clone());
                            }
                        }
                        ui.add_space(4.0);
                    });
            });
        ui.painter().set(
            sidebar_slot,
            chrome::surface_shape(
                ui.painter(),
                sidebar.response.rect,
                17,
                theme,
                Surface::Card,
            ),
        );

        let list_slot = ui.painter().add(egui::Shape::Noop);
        let list_frame = egui::Frame::new()
            .inner_margin(12)
            .outer_margin(egui::Margin {
                left: 13,
                ..egui::Margin::ZERO
            });
        let main = egui::CentralPanel::default()
            .frame(list_frame)
            .show_inside(ui, |ui| {
                action = self.render_main(ui, ctx, lang, theme, &mut navigate_to);
            });
        let rect = main.response.rect;
        let rect = egui::Rect::from_min_max(rect.min + egui::vec2(13.0, 0.0), rect.max);
        ui.painter().set(
            list_slot,
            chrome::surface_shape(ui.painter(), rect, 17, theme, Surface::List),
        );

        if let Some(dir) = navigate_to
            && let Err(err) = self.navigate(dir)
        {
            self.error = Some(err);
        }
        action
    }

    fn render_main(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        lang: Lang,
        theme: Theme,
        navigate_to: &mut Option<PathBuf>,
    ) -> Option<FsAction> {
        let mut action = None;

        // Navigation bar: Back, Forward, Up, Refresh, Breadcrumbs/Edit path, Instant filter
        ui.horizontal(|ui| {
            if chrome::action(
                ui,
                Icon::Back,
                lang.back(),
                self.can_go_back(),
                ButtonStyle::Compact,
            )
            .clicked()
            {
                self.go_back();
            }
            if chrome::action(
                ui,
                Icon::Forward,
                lang.forward(),
                self.can_go_forward(),
                ButtonStyle::Compact,
            )
            .clicked()
            {
                self.go_forward();
            }
            if chrome::action(
                ui,
                Icon::Up,
                lang.text("Pasta superior", "Parent folder", "Carpeta superior"),
                self.can_go_up(),
                ButtonStyle::Compact,
            )
            .on_hover_text("Alt+↑")
            .clicked()
            {
                self.go_up();
            }
            if chrome::action(
                ui,
                Icon::Refresh,
                lang.refresh(),
                true,
                ButtonStyle::Compact,
            )
            .on_hover_text("F5")
            .clicked()
                && let Err(err) = self.reload()
            {
                self.error = Some(err);
            }

            let avail = ui.available_width();
            let spacing = ui.spacing().item_spacing.x;
            let search_width = (avail * 0.30)
                .clamp(120.0, 210.0)
                .min((avail - spacing - 80.0).max(72.0));
            let path_width = (avail - search_width - spacing).max(60.0);

            self.render_path_bar(ui, ctx, lang, path_width, &mut action, navigate_to);

            let filter_id = egui::Id::new("fs-filter");
            let hint = lang.text(
                "Filtrar nesta pasta",
                "Filter this folder",
                "Filtrar en esta carpeta",
            );
            if chrome::search_field(ui, filter_id, &mut self.filter, hint, search_width) {
                self.apply_filter_and_sort();
            }
        });

        if let Some(err) = &self.error {
            ui.add_space(6.0);
            ui.colored_label(ui.visuals().error_fg_color, err);
        }

        // Fixed-height action strip always stays mounted so selection changes never shift table rows.
        ui.add_space(6.0);
        let selected_paths = self.selected_paths();
        let selected_archives = self.selected_archives();
        let bar_state = action_bar_state(selected_paths.len(), selected_archives.len());
        let bar_height = (36.0 * FontScale::current(ui).factor()).round().max(36.0);
        let strip_width = ui.available_width();
        ui.allocate_ui_with_layout(
            Vec2::new(strip_width, bar_height),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_height(bar_height);
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.spacing_mut().button_padding.x = 8.0;
                egui::ScrollArea::horizontal()
                    .id_salt("fs-action-bar-scroll")
                    .max_width(strip_width)
                    .max_height(bar_height)
                    .auto_shrink([false, true])
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let single_archive = selected_archives.first();
                            if chrome::action(
                                ui,
                                Icon::Extract,
                                lang.smart_extract(),
                                bar_state.extract_here,
                                ButtonStyle::Plain,
                            )
                            .clicked()
                                && let Some(archive) = single_archive
                            {
                                action = Some(FsAction::ExtractSmart(archive.clone()));
                            }
                            if chrome::action(
                                ui,
                                Icon::Extract,
                                lang.text("Extrair aqui", "Extract here", "Extraer aquí"),
                                bar_state.extract_here,
                                ButtonStyle::Plain,
                            )
                            .clicked()
                                && let Some(archive) = single_archive
                            {
                                action = Some(FsAction::ExtractHere(archive.clone()));
                            }
                            if chrome::action(
                                ui,
                                Icon::Selection,
                                lang.text("Extrair para…", "Extract to…", "Extraer a…"),
                                bar_state.extract_to,
                                ButtonStyle::Plain,
                            )
                            .clicked()
                                && let Some(archive) = single_archive
                            {
                                action = Some(FsAction::ExtractTo(archive.clone()));
                            }
                            if chrome::action(
                                ui,
                                Icon::Shield,
                                lang.text(
                                    "Testar integridade",
                                    "Test integrity",
                                    "Probar integridad",
                                ),
                                bar_state.test_integrity,
                                ButtonStyle::Plain,
                            )
                            .clicked()
                                && let Some(archive) = single_archive
                            {
                                action = Some(FsAction::TestArchive(archive.clone()));
                            }
                            if chrome::action(
                                ui,
                                Icon::New,
                                lang.text("Criar arquivo", "Create archive", "Crear archivo"),
                                bar_state.create_archive,
                                ButtonStyle::Plain,
                            )
                            .clicked()
                            {
                                action = Some(FsAction::CreateArchive(selected_paths));
                            }
                            if bar_state.batch_extract
                                && chrome::action(
                                    ui,
                                    Icon::Stack,
                                    lang.text(
                                        "Extrair em lote",
                                        "Batch extract",
                                        "Extraer en lote",
                                    ),
                                    true,
                                    ButtonStyle::Primary,
                                )
                                .clicked()
                            {
                                action = Some(FsAction::BatchExtract(selected_archives));
                            }
                        });
                    });
            },
        );

        ui.add_space(8.0);
        self.render_columns_header(ui, lang);

        if self.rows.is_empty() {
            ui.add_space(40.0);
            ui.centered_and_justified(|ui| {
                ui.label(RichText::new(lang.empty_folder()).color(ui.visuals().weak_text_color()))
            });
            return action;
        }

        let row_scale = FontScale::current(ui).factor();
        egui::ScrollArea::vertical()
            .id_salt("fs-list-scroll")
            .auto_shrink([false, false])
            .show_rows(
                ui,
                (34.0 * row_scale).round(),
                self.rows.len(),
                |ui, range| {
                    for row in range {
                        let entry = self.entries[self.rows[row]].clone();
                        let (rect, response) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), (30.0 * row_scale).round()),
                            egui::Sense::click_and_drag(),
                        );
                        let selected = self.selected.contains(&entry.path);
                        if selected {
                            if theme.is_glass() {
                                ui.painter().add(chrome::glass_surface(
                                    ui.painter(),
                                    rect,
                                    8,
                                    theme,
                                    Surface::List,
                                    32,
                                ));
                            } else {
                                ui.painter()
                                    .rect_filled(rect, 6.0, ui.visuals().selection.bg_fill);
                            }
                            ui.painter().rect_filled(
                                egui::Rect::from_min_size(
                                    rect.left_top() + egui::vec2(0.0, 6.0),
                                    egui::vec2(2.0, rect.height() - 12.0),
                                ),
                                1.0,
                                ui.visuals().hyperlink_color,
                            );
                        } else if response.hovered() {
                            if theme.is_glass() {
                                ui.painter().add(chrome::glass_surface(
                                    ui.painter(),
                                    rect,
                                    8,
                                    theme,
                                    Surface::List,
                                    10,
                                ));
                            } else {
                                ui.painter()
                                    .rect_filled(rect, 4.0, ui.visuals().faint_bg_color);
                            }
                        }

                        let (icon, base_color) = if entry.is_dir {
                            (Icon::Folder, ui.visuals().hyperlink_color)
                        } else if entry.is_archive {
                            (Icon::Archive, ui.visuals().hyperlink_color)
                        } else {
                            (Icon::File, ui.visuals().weak_text_color())
                        };
                        let alpha = if entry.is_hidden { 0.58 } else { 1.0 };
                        let color = base_color.gamma_multiply(alpha);
                        let center = rect.left_center() + Vec2::new(15.0, 0.0);
                        icon.paint(
                            ui.painter(),
                            egui::Rect::from_center_size(center, Vec2::splat(17.0)),
                            color,
                        );

                        let kind = entry.kind_label(lang);
                        let size = if entry.is_dir {
                            "—".into()
                        } else {
                            entry.size.map(size_text).unwrap_or_else(|| "—".into())
                        };
                        let text_color = ui.visuals().text_color().gamma_multiply(alpha);
                        let weak_color = ui.visuals().weak_text_color().gamma_multiply(alpha);
                        paint_fs_columns(
                            ui,
                            rect,
                            [&entry.name, &kind, &size, &entry.modified_text],
                            text_color,
                            weak_color,
                            None,
                        );

                        let response = response.on_hover_text(&entry.name);
                        if response.is_pointer_button_down_on()
                            && ctx.input(|input| input.pointer.primary_down())
                            && self.drag_origin.is_none()
                        {
                            self.drag_origin = ctx
                                .input(|input| input.pointer.press_origin())
                                .map(|p| (row, p));
                        }
                        if response.clicked() {
                            self.select_row(row, ctx.input(|input| input.modifiers));
                        }
                        if response.double_clicked() {
                            if entry.is_dir {
                                *navigate_to = Some(entry.path.clone());
                            } else {
                                action = Some(entry_open_action(&entry));
                            }
                        }
                        if response.secondary_clicked() && !self.selected.contains(&entry.path) {
                            self.select_row(row, egui::Modifiers::NONE);
                        }
                        let selected_paths = self.selected_paths();
                        let selected_archives = self.selected_archives();
                        response.context_menu(|ui| {
                            if ui.button(lang.text("Abrir", "Open", "Abrir")).clicked() {
                                if entry.is_dir {
                                    *navigate_to = Some(entry.path.clone());
                                } else {
                                    action = Some(entry_open_action(&entry));
                                }
                                ui.close();
                            }
                            if entry.is_archive {
                                if ui.button(lang.smart_extract()).clicked() {
                                    action = Some(FsAction::ExtractSmart(entry.path.clone()));
                                    ui.close();
                                }
                                if ui
                                    .button(lang.text(
                                        "Extrair aqui",
                                        "Extract here",
                                        "Extraer aquí",
                                    ))
                                    .clicked()
                                {
                                    action = Some(FsAction::ExtractHere(entry.path.clone()));
                                    ui.close();
                                }
                                if ui
                                    .button(lang.text("Extrair para…", "Extract to…", "Extraer a…"))
                                    .clicked()
                                {
                                    action = Some(FsAction::ExtractTo(entry.path.clone()));
                                    ui.close();
                                }
                                if ui
                                    .button(lang.text(
                                        "Testar integridade",
                                        "Test integrity",
                                        "Probar integridad",
                                    ))
                                    .clicked()
                                {
                                    action = Some(FsAction::TestArchive(entry.path.clone()));
                                    ui.close();
                                }
                                if ui.button("SHA-256").clicked() {
                                    action = Some(FsAction::HashArchive(entry.path.clone()));
                                    ui.close();
                                }
                            }
                            if selected_archives.len() >= 2
                                && ui.button(lang.batch_extract_selected()).clicked()
                            {
                                action = Some(FsAction::BatchExtract(selected_archives.clone()));
                                ui.close();
                            }
                            ui.separator();
                            let create_targets = if selected_paths.is_empty() {
                                vec![entry.path.clone()]
                            } else {
                                selected_paths.clone()
                            };
                            if ui.button(lang.create_from_selection()).clicked() {
                                action = Some(FsAction::CreateArchive(create_targets.clone()));
                                ui.close();
                            }
                            if ui
                                .button(lang.text(
                                    "Excluir do disco",
                                    "Delete from disk",
                                    "Eliminar del disco",
                                ))
                                .clicked()
                            {
                                action = Some(FsAction::Delete(create_targets));
                                ui.close();
                            }
                            if ui.button(lang.open_in_os()).clicked() {
                                let target = if entry.is_dir {
                                    entry.path.clone()
                                } else {
                                    self.current_dir.clone()
                                };
                                action = Some(FsAction::RevealInOs(target));
                                ui.close();
                            }
                        });
                    }
                },
            );

        if let Some((drag_row, origin)) = self.drag_origin {
            if !ctx.input(|input| input.pointer.primary_down()) {
                self.drag_origin = None;
            } else if let Some(pos) = ctx.input(|input| input.pointer.interact_pos()) {
                if chrome::should_start_drag(origin, pos) {
                    self.drag_origin = None;
                    if let Some(&entry_idx) = self.rows.get(drag_row) {
                        let entry = &self.entries[entry_idx];
                        if !self.selected.contains(&entry.path) {
                            self.select_row(drag_row, egui::Modifiers::NONE);
                        }
                        let paths = self.selected_paths();
                        if !paths.is_empty() {
                            action = Some(FsAction::Drag(paths));
                        }
                    }
                } else if origin.distance(pos) >= 3.0
                    && let Some(&entry_idx) = self.rows.get(drag_row)
                {
                    let entry = &self.entries[entry_idx];
                    let icon = if entry.is_dir {
                        Icon::Folder
                    } else if entry.is_archive {
                        Icon::Archive
                    } else {
                        Icon::File
                    };
                    let count = if self.selected.contains(&entry.path) {
                        self.selected.len().max(1)
                    } else {
                        1
                    };
                    chrome::drag_ghost(ctx, pos, icon, &entry.name, count, theme);
                }
            }
        }

        action
    }

    fn render_path_bar(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        lang: Lang,
        path_width: f32,
        action: &mut Option<FsAction>,
        navigate_to: &mut Option<PathBuf>,
    ) {
        let edit_id = egui::Id::new("fs-path-edit");
        let frame =
            chrome::frame(ui, egui::Margin::symmetric(8, 0), 8).fill(ui.visuals().extreme_bg_color);
        if self.editing_path {
            let inner = (path_width - 18.0).max(40.0);
            let response = frame
                .show(ui, |ui| {
                    ui.set_width(inner);
                    let edit = ui.add_sized(
                        [inner, 32.0],
                        egui::TextEdit::singleline(&mut self.path_input)
                            .id(edit_id)
                            .desired_width(inner)
                            .margin(egui::Margin::ZERO)
                            .vertical_align(egui::Align::Center)
                            .frame(egui::Frame::NONE),
                    );
                    if self.focus_path {
                        edit.request_focus();
                        self.focus_path = false;
                    }
                    edit
                })
                .inner;
            if response.lost_focus() && ctx.input(|input| input.key_pressed(Key::Enter)) {
                let raw = self.path_input.clone();
                match self.resolve_path_input(&raw) {
                    Ok(Some(archive)) => *action = Some(FsAction::OpenArchive(archive)),
                    Ok(None) => {}
                    Err(err) => self.error = Some(err),
                }
                self.editing_path = false;
            } else if ctx.input(|input| input.key_pressed(Key::Escape))
                || (response.lost_focus() && !ctx.input(|input| input.key_pressed(Key::Enter)))
            {
                self.path_input = self.current_dir.display().to_string();
                self.editing_path = false;
            }
            return;
        }

        let inner_width = (path_width - 18.0).max(40.0);
        frame.show(ui, |ui| {
            ui.set_width(inner_width);
            ui.set_max_width(inner_width);
            ui.allocate_ui_with_layout(
                Vec2::new(inner_width, 32.0),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    let (edit_rect, btn) =
                        ui.allocate_exact_size(Vec2::splat(22.0), egui::Sense::click());
                    let color = if btn.hovered() {
                        ui.visuals().text_color()
                    } else {
                        ui.visuals().weak_text_color()
                    };
                    Icon::Edit.paint(
                        ui.painter(),
                        egui::Rect::from_center_size(edit_rect.center(), Vec2::splat(13.0)),
                        color,
                    );
                    if btn.on_hover_text(lang.edit_path()).clicked() {
                        self.path_input = self.current_dir.display().to_string();
                        self.editing_path = true;
                        self.focus_path = true;
                    }
                    ui.add_space(4.0);
                    let crumbs_width = ui.available_width().max(16.0);
                    let (crumbs_rect, _) =
                        ui.allocate_exact_size(Vec2::new(crumbs_width, 32.0), egui::Sense::hover());
                    ui.scope_builder(
                        egui::UiBuilder::new()
                            .max_rect(crumbs_rect)
                            .layout(egui::Layout::left_to_right(egui::Align::Center)),
                        |ui| {
                            ui.set_clip_rect(crumbs_rect.intersect(ui.clip_rect()));
                            ui.set_max_width(crumbs_width);
                            let crumbs = breadcrumbs(&self.current_dir);
                            let start = crumbs.len().saturating_sub(3);
                            if start > 0 {
                                ui.label(RichText::new("…").color(ui.visuals().weak_text_color()));
                                ui.label("›");
                            }
                            for (offset, (label, path)) in
                                crumbs.into_iter().skip(start).enumerate()
                            {
                                if offset > 0 {
                                    ui.label("›");
                                }
                                if ui
                                    .add(
                                        egui::Button::new(label)
                                            .truncate()
                                            .frame_when_inactive(false),
                                    )
                                    .clicked()
                                {
                                    *navigate_to = Some(path);
                                }
                            }
                            let remaining = ui.available_rect_before_wrap();
                            if remaining.width() > 8.0
                                && ui
                                    .interact(
                                        remaining,
                                        ui.id().with("path-blank"),
                                        egui::Sense::click(),
                                    )
                                    .clicked()
                            {
                                self.path_input = self.current_dir.display().to_string();
                                self.editing_path = true;
                                self.focus_path = true;
                            }
                        },
                    );
                },
            );
        });
    }

    fn render_columns_header(&mut self, ui: &mut egui::Ui, lang: Lang) {
        let scale = FontScale::current(ui);
        let row_width = ui.available_width();
        let (head, _) = ui.allocate_exact_size(
            Vec2::new(row_width, (33.0 * scale.factor()).round()),
            egui::Sense::hover(),
        );
        chrome::paint_table_header(ui, head);
        let bounds = column_bounds(head, scale.factor());
        let labels = [
            (SortColumn::Name, lang.text("Nome", "Name", "Nombre")),
            (SortColumn::Kind, lang.kind_column()),
            (SortColumn::Size, lang.text("Tamanho", "Size", "Tamaño")),
            (
                SortColumn::Modified,
                lang.text("Modificado", "Modified", "Modificado"),
            ),
        ];
        for ((column, label), (left, right)) in labels.into_iter().zip(bounds) {
            if left >= right {
                continue;
            }
            let rect = egui::Rect::from_min_max(
                egui::pos2(left, head.top()),
                egui::pos2(right, head.bottom()),
            );
            let resp = ui.interact(
                rect,
                ui.id().with(("fs-col", column as u8)),
                egui::Sense::click(),
            );
            let _ = label;
            if resp.clicked() {
                self.toggle_sort(column);
            }
        }
        let sort_state = Some((self.sort_by, self.sort_asc));
        let weak = ui.visuals().weak_text_color();
        paint_fs_columns(
            ui,
            head,
            [
                lang.text("Nome", "Name", "Nombre"),
                lang.kind_column(),
                lang.text("Tamanho", "Size", "Tamaño"),
                lang.text("Modificado", "Modified", "Modificado"),
            ],
            weak,
            weak,
            sort_state,
        );
    }
}

use egui::Rect;

fn entry_open_action(entry: &FsEntry) -> FsAction {
    if entry.is_archive {
        FsAction::OpenArchive(entry.path.clone())
    } else {
        FsAction::OpenFile(entry.path.clone())
    }
}

pub(crate) fn compute_sidebar_width(
    max_text_width: f32,
    available_window_width: f32,
    font_scale: f32,
) -> f32 {
    let overhead = (24.0 + 36.0 * font_scale.min(1.15)).round();
    let min_w = (140.0 * font_scale).round();
    let fixed_max = (232.0 * font_scale).round();
    let ratio_max = (available_window_width * 0.26).floor();
    let max_w = fixed_max.min(ratio_max).max(min_w);
    (max_text_width + overhead).ceil().clamp(min_w, max_w)
}

fn sidebar_tooltip(
    label: &str,
    path: Option<&Path>,
    truncated: bool,
    remapped: bool,
) -> Option<String> {
    if truncated {
        Some(match path {
            Some(path) => format!("{label}\n{}", path.display()),
            None => label.to_owned(),
        })
    } else if remapped {
        path.map(|path| path.display().to_string())
    } else {
        None
    }
}

fn place_button(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    tooltip_path: Option<&Path>,
    remapped: bool,
    active: bool,
    theme: Theme,
) -> bool {
    let scale = FontScale::current(ui);
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), (28.0 * scale.factor()).round()),
        egui::Sense::click(),
    );
    if active {
        if theme.is_glass() {
            ui.painter().add(chrome::glass_surface(
                ui.painter(),
                rect,
                8,
                theme,
                Surface::List,
                28,
            ));
        } else {
            ui.painter()
                .rect_filled(rect, 7.0, ui.visuals().selection.bg_fill);
        }
    } else if response.hovered() {
        ui.painter()
            .rect_filled(rect, 7.0, ui.visuals().faint_bg_color);
    }
    let icon_rect =
        egui::Rect::from_center_size(rect.left_center() + Vec2::new(14.0, 0.0), Vec2::splat(15.0));
    icon.paint(
        ui.painter(),
        icon_rect,
        if active {
            ui.visuals().hyperlink_color
        } else {
            ui.visuals().weak_text_color()
        },
    );
    let text_rect = egui::Rect::from_min_max(
        egui::pos2(rect.left() + 26.0, rect.top()),
        egui::pos2(rect.right() - 6.0, rect.bottom()),
    );
    let mut job = egui::text::LayoutJob::single_section(
        label.to_owned(),
        egui::TextFormat {
            font_id: egui::FontId::proportional(scale.size(13.5)),
            color: ui.visuals().text_color(),
            ..Default::default()
        },
    );
    job.wrap = egui::text::TextWrapping {
        max_width: text_rect.width().max(1.0),
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
    let truncated = galley.elided;
    let text_pos = egui::pos2(text_rect.left(), rect.center().y - galley.size().y * 0.5);
    ui.painter()
        .with_clip_rect(ui.clip_rect().intersect(text_rect))
        .galley(text_pos, galley, ui.visuals().text_color());
    if let Some(tip) = sidebar_tooltip(label, tooltip_path, truncated, remapped) {
        response.on_hover_text(tip).clicked()
    } else {
        response.clicked()
    }
}

fn column_bounds(rect: Rect, factor: f32) -> [(f32, f32); 4] {
    let left = rect.left() + 31.0;
    let kind = (rect.right() - 348.0 * factor).max(left + 112.0 * factor);
    let size = (rect.right() - 248.0 * factor).max(kind + 64.0 * factor);
    let date = (rect.right() - 148.0 * factor).max(size + 58.0 * factor);
    [
        (left, kind - 8.0),
        (kind, size - 8.0),
        (size, date - 8.0),
        (date, rect.right()),
    ]
}

fn paint_fs_columns(
    ui: &egui::Ui,
    rect: Rect,
    labels: [&str; 4],
    color: Color32,
    weak_color: Color32,
    sort: Option<(SortColumn, bool)>,
) {
    let scale = FontScale::current(ui);
    let cols = [
        SortColumn::Name,
        SortColumn::Kind,
        SortColumn::Size,
        SortColumn::Modified,
    ];
    for ((index, (x, right)), text) in column_bounds(rect, scale.factor())
        .into_iter()
        .enumerate()
        .zip(labels)
    {
        if x >= right {
            continue;
        }
        let clip = Rect::from_min_max(egui::pos2(x, rect.top()), egui::pos2(right, rect.bottom()));
        let text_color = if index == 0 { color } else { weak_color };
        let galley = ui.painter().layout_no_wrap(
            text.to_owned(),
            egui::FontId::proportional(scale.size(14.0)),
            text_color,
        );
        let text_width = galley.size().x;
        ui.painter()
            .with_clip_rect(ui.clip_rect().intersect(clip))
            .galley(
                egui::pos2(x, rect.center().y - galley.size().y * 0.5),
                galley,
                text_color,
            );
        if let Some((active_col, asc)) = sort
            && active_col == cols[index]
            && x + text_width + 18.0 <= right
        {
            let icon = if asc { Icon::SortUp } else { Icon::Chevron };
            let icon_rect = Rect::from_center_size(
                egui::pos2(x + text_width + 10.0, rect.center().y),
                Vec2::splat(10.0),
            );
            icon.paint(ui.painter(), icon_rect, ui.visuals().hyperlink_color);
        }
    }
}

pub(crate) fn is_archive_path(path: &Path) -> bool {
    let extension = path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    matches!(
        extension.as_str(),
        "7z" | "zip"
            | "zipx"
            | "rar"
            | "tar"
            | "gz"
            | "gzip"
            | "tgz"
            | "bz2"
            | "tbz"
            | "tbz2"
            | "xz"
            | "txz"
            | "zst"
            | "tzst"
            | "cab"
            | "iso"
            | "wim"
            | "esd"
            | "001"
            | "arj"
            | "lzh"
            | "rpm"
            | "deb"
            | "dmg"
            | "vhd"
            | "vhdx"
            | "vmdk"
            | "squashfs"
    )
}

fn home_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        env::var_os("USERPROFILE").map(PathBuf::from)
    } else {
        env::var_os("HOME").map(PathBuf::from)
    }
}

fn initial_dir() -> PathBuf {
    if let Some(saved) = settings_dir()
        .and_then(|root| fs::read_to_string(root.join("last-dir")).ok())
        .map(|s| PathBuf::from(s.trim()))
        .filter(|path| path.is_dir())
    {
        return saved;
    }
    #[cfg(windows)]
    if let Some(downloads) = known_folder(&windows::Win32::UI::Shell::FOLDERID_Downloads) {
        return downloads;
    }
    if let Some(home) = home_dir() {
        let downloads = home.join("Downloads");
        if downloads.is_dir() {
            return downloads;
        }
        if home.is_dir() {
            return home;
        }
    }
    env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

fn save_last_dir(dir: &Path) {
    if let Some(root) = settings_dir()
        && fs::create_dir_all(&root).is_ok()
    {
        let _ = fs::write(root.join("last-dir"), dir.to_string_lossy().as_bytes());
    }
}

fn normalize_dir(path: &Path) -> PathBuf {
    let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let text = abs.to_string_lossy();
    if let Some(stripped) = text.strip_prefix(r"\\?\") {
        PathBuf::from(stripped)
    } else {
        abs
    }
}

fn breadcrumbs(dir: &Path) -> Vec<(String, PathBuf)> {
    let mut parts = Vec::new();
    let mut acc = PathBuf::new();
    for component in dir.components() {
        acc.push(component.as_os_str());
        let label = match component {
            std::path::Component::Prefix(prefix) => {
                format!("{}\\", prefix.as_os_str().to_string_lossy())
            }
            std::path::Component::RootDir => {
                if cfg!(windows) {
                    if let Some((last_label, last_path)) = parts.last_mut() {
                        *last_path = acc.clone();
                        let _ = last_label;
                    }
                    continue;
                }
                "/".to_owned()
            }
            other => other.as_os_str().to_string_lossy().into_owned(),
        };
        parts.push((label, acc.clone()));
    }
    if parts.is_empty() {
        parts.push((dir.display().to_string(), dir.to_path_buf()));
    }
    parts
}

fn path_compare_key(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let trimmed = if cfg!(windows) {
        let s = raw.trim_end_matches(['\\', '/']);
        if s.is_empty() { raw.as_ref() } else { s }
    } else if raw.len() > 1 {
        raw.trim_end_matches('/')
    } else {
        raw.as_ref()
    };
    if cfg!(windows) {
        trimmed.to_ascii_lowercase()
    } else {
        trimmed.to_owned()
    }
}

fn same_path(a: &Path, b: &Path) -> bool {
    path_compare_key(a) == path_compare_key(b)
}

fn is_remapped_outside_profile(path: &Path, profile: Option<&Path>) -> bool {
    let Some(profile) = profile else {
        return false;
    };
    let p_key = path_compare_key(path);
    let root_key = path_compare_key(profile);
    if p_key == root_key {
        return false;
    }
    let sep = if cfg!(windows) { '\\' } else { '/' };
    let Some(rest) = p_key.strip_prefix(&root_key) else {
        return true;
    };
    !rest.starts_with(sep) && !rest.starts_with('/')
}

fn dedupe_sidebar_places(
    standard: Vec<SidebarPlace>,
    pinned: Vec<(String, PathBuf)>,
) -> Vec<SidebarPlace> {
    let mut seen = BTreeSet::new();
    let mut result = Vec::with_capacity(standard.len() + pinned.len());
    for place in standard {
        if seen.insert(path_compare_key(&place.path)) {
            result.push(place);
        }
    }
    for (label, path) in pinned {
        if seen.insert(path_compare_key(&path)) {
            result.push(SidebarPlace {
                icon: Icon::Pin,
                label,
                path,
                remapped: false,
            });
        }
    }
    result
}

#[cfg(any(not(windows), test))]
fn parse_xdg_user_dirs(contents: &str, home: &Path) -> std::collections::BTreeMap<String, PathBuf> {
    let mut map = std::collections::BTreeMap::new();
    for raw_line in contents.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if !key.starts_with("XDG_") || !key.ends_with("_DIR") {
            continue;
        }
        let mut val = value.trim();
        if val.starts_with('"') && val.ends_with('"') && val.len() >= 2 {
            val = &val[1..val.len() - 1];
        }
        let unescaped = val.replace(r#"\""#, "\"").replace(r"\\", r"\");
        let expanded = if unescaped == "$HOME" || unescaped == "${HOME}" {
            home.to_path_buf()
        } else if let Some(rest) = unescaped
            .strip_prefix("$HOME/")
            .or_else(|| unescaped.strip_prefix("${HOME}/"))
        {
            home.join(rest)
        } else if unescaped.is_empty() {
            continue;
        } else {
            PathBuf::from(unescaped)
        };
        map.insert(key.to_owned(), expanded);
    }
    map
}

#[cfg(windows)]
fn known_folder(id: &windows::core::GUID) -> Option<PathBuf> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{KF_FLAG_DEFAULT, SHGetKnownFolderPath};

    let raw = unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()? };
    let text = unsafe { raw.to_string().ok() };
    unsafe { CoTaskMemFree(Some(raw.as_ptr().cast())) };
    let path = PathBuf::from(text?);
    path.is_dir().then(|| normalize_dir(&path))
}

#[cfg(windows)]
fn enumerate_quick_access_pins() -> Vec<(String, PathBuf)> {
    use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
    use windows::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize,
    };
    use windows::Win32::UI::Shell::{
        BHID_EnumItems, IEnumShellItems, IShellItem, SHCreateItemFromParsingName,
        SIGDN_FILESYSPATH, SIGDN_NORMALDISPLAY,
    };

    struct ComGuard(bool);
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let _guard = if hr.is_ok() {
        ComGuard(true)
    } else if hr == RPC_E_CHANGED_MODE {
        ComGuard(false)
    } else {
        return Vec::new();
    };

    let Ok(root) = (unsafe {
        SHCreateItemFromParsingName::<_, _, IShellItem>(
            windows::core::w!("shell:::{679f85cb-0220-4080-b29b-5540cc05aab6}"),
            None,
        )
    }) else {
        return Vec::new();
    };
    let Ok(enum_items) =
        (unsafe { root.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems) })
    else {
        return Vec::new();
    };

    let mut pins = Vec::new();
    loop {
        let mut batch = [None];
        let mut fetched = 0u32;
        if unsafe { enum_items.Next(&mut batch, Some(&mut fetched)) }.is_err() || fetched == 0 {
            break;
        }
        let Some(item) = batch[0].take() else {
            continue;
        };
        let Ok(raw) = (unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }) else {
            continue;
        };
        let text = unsafe { raw.to_string().ok() };
        unsafe { CoTaskMemFree(Some(raw.as_ptr().cast())) };
        let Some(fs_path) = text else {
            continue;
        };
        // Skip UNC / network paths so Explorer Quick Access never stalls on unreachable shares.
        if fs_path.starts_with(r"\\") {
            continue;
        }
        let path = PathBuf::from(&fs_path);
        if !path.is_dir() {
            continue;
        }
        let normalized = normalize_dir(&path);
        let label = normalized
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .filter(|name| !name.is_empty())
            .or_else(|| {
                let raw_disp = unsafe { item.GetDisplayName(SIGDN_NORMALDISPLAY).ok()? };
                let disp = unsafe { raw_disp.to_string().ok() };
                unsafe { CoTaskMemFree(Some(raw_disp.as_ptr().cast())) };
                disp.filter(|s| !s.trim().is_empty())
            })
            .unwrap_or_else(|| drive_label(&normalized));
        pins.push((label, normalized));
    }
    pins
}

#[cfg(windows)]
fn build_sidebar_places(lang: Lang) -> Vec<SidebarPlace> {
    use windows::Win32::UI::Shell::{
        FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music,
        FOLDERID_Pictures, FOLDERID_Profile, FOLDERID_Videos,
    };

    let profile = known_folder(&FOLDERID_Profile)
        .or_else(|| home_dir().filter(|p| p.is_dir()).map(|p| normalize_dir(&p)));
    let mut standard = Vec::with_capacity(7);
    if let Some(home) = profile.clone() {
        standard.push(SidebarPlace {
            icon: Icon::Home,
            label: lang.home_place().to_owned(),
            path: home,
            remapped: false,
        });
    }
    let known = [
        (Icon::Desktop, lang.desktop_place(), &FOLDERID_Desktop),
        (Icon::Extract, lang.downloads_place(), &FOLDERID_Downloads),
        (Icon::Folder, lang.documents_place(), &FOLDERID_Documents),
        (Icon::Pictures, lang.pictures_place(), &FOLDERID_Pictures),
        (Icon::Music, lang.music_place(), &FOLDERID_Music),
        (Icon::Videos, lang.videos_place(), &FOLDERID_Videos),
    ];
    for (icon, label, folder_id) in known {
        if let Some(path) = known_folder(folder_id) {
            let remapped = is_remapped_outside_profile(&path, profile.as_deref());
            standard.push(SidebarPlace {
                icon,
                label: label.to_owned(),
                path,
                remapped,
            });
        }
    }
    dedupe_sidebar_places(standard, enumerate_quick_access_pins())
}

#[cfg(not(windows))]
fn build_sidebar_places(lang: Lang) -> Vec<SidebarPlace> {
    let Some(home) = home_dir().filter(|p| p.is_dir()).map(|p| normalize_dir(&p)) else {
        return Vec::new();
    };
    let config_dir = env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".config"));
    let parsed = fs::read_to_string(config_dir.join("user-dirs.dirs"))
        .map(|text| parse_xdg_user_dirs(&text, &home))
        .unwrap_or_default();

    let mut standard = vec![SidebarPlace {
        icon: Icon::Home,
        label: lang.home_place().to_owned(),
        path: home.clone(),
        remapped: false,
    }];
    let defs = [
        (
            Icon::Desktop,
            lang.desktop_place(),
            "XDG_DESKTOP_DIR",
            "Desktop",
        ),
        (
            Icon::Extract,
            lang.downloads_place(),
            "XDG_DOWNLOAD_DIR",
            "Downloads",
        ),
        (
            Icon::Folder,
            lang.documents_place(),
            "XDG_DOCUMENTS_DIR",
            "Documents",
        ),
        (
            Icon::Pictures,
            lang.pictures_place(),
            "XDG_PICTURES_DIR",
            "Pictures",
        ),
        (Icon::Music, lang.music_place(), "XDG_MUSIC_DIR", "Music"),
        (
            Icon::Videos,
            lang.videos_place(),
            "XDG_VIDEOS_DIR",
            "Videos",
        ),
    ];
    for (icon, label, xdg_key, fallback_name) in defs {
        let candidate = env::var_os(xdg_key)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| parsed.get(xdg_key).cloned())
            .unwrap_or_else(|| home.join(fallback_name));
        if candidate.is_dir() {
            let path = normalize_dir(&candidate);
            let remapped = is_remapped_outside_profile(&path, Some(&home));
            standard.push(SidebarPlace {
                icon,
                label: label.to_owned(),
                path,
                remapped,
            });
        }
    }
    dedupe_sidebar_places(standard, Vec::new())
}

fn drive_label(path: &Path) -> String {
    let text = path.to_string_lossy();
    text.strip_suffix('\\').unwrap_or(&text).to_owned()
}

fn format_drive_label(letter: char, volume_name: Option<&str>) -> String {
    match volume_name.map(str::trim).filter(|name| !name.is_empty()) {
        Some(name) => format!("{name} ({letter}:)"),
        None => format!("{letter}:"),
    }
}

#[cfg(windows)]
fn enumerate_drives() -> Vec<SidebarDrive> {
    use windows_sys::Win32::Storage::FileSystem::{
        GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
    };
    use windows_sys::Win32::System::Diagnostics::Debug::{
        SEM_FAILCRITICALERRORS, SetThreadErrorMode,
    };
    use windows_sys::Win32::System::WindowsProgramming::{
        DRIVE_NO_ROOT_DIR, DRIVE_REMOTE, DRIVE_UNKNOWN,
    };

    let mask = unsafe { GetLogicalDrives() };
    let mut prev_mode = 0u32;
    let error_mode_changed =
        unsafe { SetThreadErrorMode(SEM_FAILCRITICALERRORS, &mut prev_mode) } != 0;

    let mut drives = Vec::new();
    for bit in 0..26u32 {
        if mask & (1 << bit) == 0 {
            continue;
        }
        let letter = (b'A' + bit as u8) as char;
        let wide_root = [letter as u16, b':' as u16, b'\\' as u16, 0];
        let kind = unsafe { GetDriveTypeW(wide_root.as_ptr()) };
        if kind == DRIVE_UNKNOWN || kind == DRIVE_NO_ROOT_DIR {
            continue;
        }
        let vol_name = if kind == DRIVE_REMOTE {
            None
        } else {
            let mut buf = [0u16; 261];
            let ok = unsafe {
                GetVolumeInformationW(
                    wide_root.as_ptr(),
                    buf.as_mut_ptr(),
                    buf.len() as u32,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    0,
                )
            };
            if ok != 0 {
                let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                Some(String::from_utf16_lossy(&buf[..len]))
            } else {
                None
            }
        };
        drives.push(SidebarDrive {
            path: PathBuf::from(format!("{letter}:\\")),
            label: format_drive_label(letter, vol_name.as_deref()),
        });
    }

    if error_mode_changed {
        unsafe {
            SetThreadErrorMode(prev_mode, std::ptr::null_mut());
        }
    }
    drives
}

#[cfg(not(windows))]
fn enumerate_drives() -> Vec<SidebarDrive> {
    let mut mounts = vec![PathBuf::from("/")];
    for base in ["/mnt", "/media"] {
        if let Ok(read) = fs::read_dir(base) {
            for item in read.flatten() {
                let path = item.path();
                if path.is_dir() {
                    mounts.push(path);
                }
            }
        }
    }
    if let Some(user) = env::var_os("USER") {
        let user_media = PathBuf::from("/run/media").join(user);
        if let Ok(read) = fs::read_dir(user_media) {
            for item in read.flatten() {
                let path = item.path();
                if path.is_dir() {
                    mounts.push(path);
                }
            }
        }
    }
    mounts
        .into_iter()
        .map(|path| {
            let label = drive_label(&path);
            SidebarDrive { path, label }
        })
        .collect()
}

fn format_unix_timestamp(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let hour = rem / 3_600;
    let minute = (rem % 3_600) / 60;
    // Howard Hinnant's civil-from-days algorithm (UTC).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    let y = y + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02} {hour:02}:{minute:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn navigates_and_tracks_back_forward_history() {
        let root = tempfile::tempdir().unwrap();
        let folder_a = root.path().join("alpha");
        let folder_b = folder_a.join("beta");
        fs::create_dir_all(&folder_b).unwrap();
        fs::write(folder_a.join("sample.zip"), b"pk").unwrap();
        fs::write(folder_a.join("notes.txt"), b"hello").unwrap();

        let mut browser = FsBrowser::with_dir(root.path().to_path_buf());
        assert!(!browser.can_go_back());
        assert!(!browser.can_go_forward());

        browser.navigate(folder_a.clone()).unwrap();
        assert_eq!(browser.current_dir(), folder_a.as_path());
        assert!(browser.can_go_back());
        assert_eq!(browser.rows.len(), 3);

        browser.navigate(folder_b.clone()).unwrap();
        assert_eq!(browser.current_dir(), folder_b.as_path());

        browser.go_back();
        assert_eq!(browser.current_dir(), folder_a.as_path());
        assert!(browser.can_go_forward());

        browser.go_forward();
        assert_eq!(browser.current_dir(), folder_b.as_path());

        browser.go_up();
        assert_eq!(browser.current_dir(), folder_a.as_path());
    }

    #[test]
    fn resolves_path_input_and_detects_archive_extensions() {
        assert!(is_archive_path(Path::new("backup.tar.gz")));
        assert!(is_archive_path(Path::new("game.7z")));
        assert!(is_archive_path(Path::new("distro.ISO")));
        assert!(!is_archive_path(Path::new("readme.txt")));

        let root = tempfile::tempdir().unwrap();
        let sub = root.path().join("sub");
        fs::create_dir_all(&sub).unwrap();
        let zip = sub.join("bundle.zip");
        fs::write(&zip, b"zip").unwrap();

        let mut browser = FsBrowser::with_dir(root.path().to_path_buf());
        assert_eq!(
            browser
                .resolve_path_input(&sub.display().to_string())
                .unwrap(),
            None
        );
        assert_eq!(browser.current_dir(), sub.as_path());

        let opened = browser
            .resolve_path_input(&format!("\"{}\"", zip.display()))
            .unwrap();
        assert_eq!(opened.as_deref(), Some(zip.as_path()));
        assert!(
            browser
                .resolve_path_input("definitely-missing-xyz")
                .is_err()
        );
    }

    #[test]
    fn returns_from_archive_to_parent_folder_and_selects_archive() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("packages");
        fs::create_dir_all(&folder).unwrap();
        let archive = folder.join("release.7z");
        fs::write(&archive, b"7z").unwrap();

        let mut browser = FsBrowser::with_dir(root.path().to_path_buf());
        browser.return_from_archive(&archive);

        assert_eq!(browser.current_dir(), folder.as_path());
        assert_eq!(browser.selected_paths(), vec![archive]);
    }

    #[test]
    fn shift_selection_and_timestamp_formatting_handle_filter_shrink_and_extremes() {
        let root = tempfile::tempdir().unwrap();
        for index in 0..8 {
            fs::write(root.path().join(format!("item-{index}.txt")), b"data").unwrap();
        }
        fs::write(root.path().join("unique.zip"), b"pk").unwrap();

        let mut browser = FsBrowser::with_dir(root.path().to_path_buf());
        assert_eq!(browser.rows.len(), 9);

        // Anchor near the bottom, then shrink rows via filter and Shift-click without panicking.
        browser.select_row(8, egui::Modifiers::NONE);
        browser.filter = "unique".into();
        browser.apply_filter_and_sort();
        assert_eq!(browser.rows.len(), 1);
        browser.select_row(0, egui::Modifiers::SHIFT);
        browser.select_row(99, egui::Modifiers::SHIFT);
        assert_eq!(browser.selected_paths().len(), 1);

        assert_eq!(format_unix_timestamp(0), "1970-01-01 00:00");
        assert_eq!(format_unix_timestamp(1_700_000_000), "2023-11-14 22:13");
        assert!(!format_unix_timestamp(-86_400).is_empty());
    }

    #[test]
    fn stress_sorts_filters_and_multi_selects_two_thousand_entries() {
        let root = tempfile::tempdir().unwrap();
        let mut entries = Vec::with_capacity(2_000);
        for index in 0..2_000usize {
            let name = format!("file-{index:04}.txt");
            entries.push(FsEntry {
                path: root.path().join(&name),
                name,
                is_dir: index % 20 == 0,
                is_archive: index % 50 == 0,
                is_hidden: false,
                size: (index % 20 != 0).then_some((index as u64) * 128),
                modified_secs: 1_700_000_000 + index as i64,
                modified_text: "2023-11-14 22:13".into(),
                extension: "txt".into(),
            });
        }
        let mut browser = FsBrowser::with_dir(root.path().to_path_buf());
        browser.entries = entries;
        browser.apply_filter_and_sort();
        assert_eq!(browser.rows.len(), 2_000);

        browser.select_row(0, egui::Modifiers::NONE);
        browser.select_row(1_999, egui::Modifiers::SHIFT);
        assert_eq!(browser.selected_count(), 2_000);

        browser.filter = "file-042".into();
        browser.apply_filter_and_sort();
        assert_eq!(browser.rows.len(), 10);
        browser.select_row(9, egui::Modifiers::SHIFT);
    }

    #[test]
    fn dynamic_sidebar_width_clamps_min_max_ratio_and_truncates_long_labels() {
        // Floor clamp for very short labels.
        assert_eq!(compute_sidebar_width(24.0, 1060.0, 1.0), 140.0);
        // Fits typical label ("Área de Trabalho" ~100px + 60px chrome = 160px) tightly without excess blank space.
        let fitted = compute_sidebar_width(100.0, 1060.0, 1.0);
        assert_eq!(fitted, 160.0);
        // Caps at fixed max (232px) on wide windows even for huge names.
        assert_eq!(compute_sidebar_width(400.0, 1400.0, 1.0), 232.0);
        // Caps at 26% of window width on narrower windows (e.g. 700 * 0.26 = 182px).
        assert_eq!(compute_sidebar_width(400.0, 700.0, 1.0), 182.0);

        // Verify egui single-line ellipsis truncation triggers only when text exceeds available width.
        let ctx = egui::Context::default();
        let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
            let layout_for = |label: &str, max_w: f32| {
                let mut job = egui::text::LayoutJob::single_section(
                    label.to_owned(),
                    egui::TextFormat {
                        font_id: egui::FontId::proportional(13.5),
                        color: Color32::WHITE,
                        ..Default::default()
                    },
                );
                job.wrap = egui::text::TextWrapping {
                    max_width: max_w,
                    max_rows: 1,
                    break_anywhere: true,
                    overflow_character: Some('…'),
                };
                ui.fonts_mut(|fonts| fonts.layout_job(job))
            };
            assert!(!layout_for("Início", 140.0).elided);
            assert!(
                layout_for(
                    "Unidade de Rede Corporativa Com Nome Extremamente Longo",
                    120.0
                )
                .elided
            );
        });
    }

    #[test]
    fn parses_xdg_user_dirs_dedupes_places_and_formats_drive_labels() {
        let home = Path::new("/home/alice");
        let parsed = parse_xdg_user_dirs(
            r#"
            # Comment line
            XDG_DESKTOP_DIR="$HOME/Área de Trabalho"
            XDG_DOWNLOAD_DIR="/mnt/fast/Downloads"
            XDG_DOCUMENTS_DIR="${HOME}/Documentos"
            XDG_PICTURES_DIR="$HOME/Imagens"
            XDG_MUSIC_DIR="$HOME/Músicas"
            XDG_VIDEOS_DIR="$HOME/Vídeos"
            "#,
            home,
        );
        assert_eq!(
            parsed.get("XDG_DESKTOP_DIR").map(PathBuf::as_path),
            Some(Path::new("/home/alice/Área de Trabalho"))
        );
        assert_eq!(
            parsed.get("XDG_DOWNLOAD_DIR").map(PathBuf::as_path),
            Some(Path::new("/mnt/fast/Downloads"))
        );
        assert_eq!(
            parsed.get("XDG_DOCUMENTS_DIR").map(PathBuf::as_path),
            Some(Path::new("/home/alice/Documentos"))
        );

        // Volume label formatting.
        assert_eq!(format_drive_label('B', Some("SSD 120GB")), "SSD 120GB (B:)");
        assert_eq!(format_drive_label('C', Some("   ")), "C:");
        assert_eq!(format_drive_label('D', None), "D:");

        // Remapped folder detection & deduplication between standard and pinned places.
        let profile = Path::new(if cfg!(windows) {
            r"C:\Users\Alice"
        } else {
            "/home/alice"
        });
        let desktop = profile.join("Desktop");
        let remapped_downloads = PathBuf::from(if cfg!(windows) {
            r"H:\Downloads"
        } else {
            "/mnt/fast/Downloads"
        });
        let pinned_work = PathBuf::from(if cfg!(windows) {
            r"D:\Projetos\MithrilZip"
        } else {
            "/srv/work/MithrilZip"
        });
        assert!(!is_remapped_outside_profile(&desktop, Some(profile)));
        assert!(is_remapped_outside_profile(
            &remapped_downloads,
            Some(profile)
        ));

        let standard = vec![
            SidebarPlace {
                icon: Icon::Desktop,
                label: "Área de Trabalho".into(),
                path: desktop.clone(),
                remapped: false,
            },
            SidebarPlace {
                icon: Icon::Extract,
                label: "Downloads".into(),
                path: remapped_downloads.clone(),
                remapped: true,
            },
        ];
        let dup_downloads = if cfg!(windows) {
            PathBuf::from(r"h:\downloads\")
        } else {
            PathBuf::from("/mnt/fast/Downloads/")
        };
        let merged = dedupe_sidebar_places(
            standard,
            vec![
                ("Downloads".into(), dup_downloads),
                ("MithrilZip".into(), pinned_work.clone()),
            ],
        );
        assert_eq!(merged.len(), 3);
        assert_eq!(merged[0].icon, Icon::Desktop);
        assert_eq!(merged[1].icon, Icon::Extract);
        assert_eq!(merged[2].icon, Icon::Pin);
        assert_eq!(merged[2].path, pinned_work);

        // Tooltip appears only when truncated or remapped outside user profile.
        assert_eq!(
            sidebar_tooltip("Área de Trabalho", Some(&desktop), false, false),
            None
        );
        assert_eq!(
            sidebar_tooltip("Downloads", Some(&remapped_downloads), false, true),
            Some(remapped_downloads.display().to_string())
        );
        assert_eq!(
            sidebar_tooltip(
                "SSD Corporativo Enorme (B:)",
                Some(Path::new("B:\\")),
                true,
                false
            ),
            Some("SSD Corporativo Enorme (B:)\nB:\\".to_owned())
        );
    }

    #[test]
    fn visibility_policy_respects_windows_attributes_and_never_filters_plain_ini() {
        const ARCHIVE: u32 = 0x20;
        let super_hidden = WIN_FILE_ATTRIBUTE_HIDDEN | WIN_FILE_ATTRIBUTE_SYSTEM;
        let hidden_only = WIN_FILE_ATTRIBUTE_HIDDEN;

        let default_win = VisibilityPolicy {
            show_hidden: false,
            show_super_hidden: false,
        };
        let hidden_enabled = VisibilityPolicy {
            show_hidden: true,
            show_super_hidden: false,
        };
        let all_enabled = VisibilityPolicy {
            show_hidden: true,
            show_super_hidden: true,
        };
        let super_without_hidden = VisibilityPolicy {
            show_hidden: false,
            show_super_hidden: true,
        };

        // Protected OS files (desktop.ini, Thumbs.db, $RECYCLE.BIN) require BOTH flags.
        assert!(!should_show_entry(
            "desktop.ini",
            Some(super_hidden),
            default_win
        ));
        assert!(!should_show_entry(
            "desktop.ini",
            Some(super_hidden),
            hidden_enabled
        ));
        assert!(!should_show_entry(
            "desktop.ini",
            Some(super_hidden),
            super_without_hidden
        ));
        assert!(should_show_entry(
            "desktop.ini",
            Some(super_hidden),
            all_enabled
        ));

        // Regular .ini files (e.g. Skyrim configs) without HIDDEN are ALWAYS visible.
        for policy in [
            default_win,
            hidden_enabled,
            all_enabled,
            super_without_hidden,
        ] {
            for name in ["Skyrim.ini", "SkyrimPrefs.ini", "SkyrimCustom.ini"] {
                assert!(should_show_entry(name, Some(ARCHIVE), policy));
            }
        }

        // Hidden-only items respect show_hidden.
        assert!(!should_show_entry(
            "secret.txt",
            Some(hidden_only),
            default_win
        ));
        assert!(should_show_entry(
            "secret.txt",
            Some(hidden_only),
            hidden_enabled
        ));
        assert!(should_show_entry(
            "secret.txt",
            Some(hidden_only),
            all_enabled
        ));

        // Non-Windows fallback hides dotfiles by default without hiding plain .ini files.
        assert!(!should_show_entry(".gitignore", None, default_win));
        assert!(should_show_entry(".gitignore", None, hidden_enabled));
        assert!(should_show_entry("Skyrim.ini", None, default_win));
    }

    #[test]
    fn action_bar_states_and_zero_layout_shift_across_selection_changes() {
        // Empty selection: everything disabled.
        assert_eq!(
            action_bar_state(0, 0),
            ActionBarState {
                extract_here: false,
                extract_to: false,
                test_integrity: false,
                batch_extract: false,
                create_archive: false,
            }
        );
        // Plain folder or regular file: only Create archive enabled.
        assert_eq!(
            action_bar_state(1, 0),
            ActionBarState {
                extract_here: false,
                extract_to: false,
                test_integrity: false,
                batch_extract: false,
                create_archive: true,
            }
        );
        // Single archive: Extract here, Extract to, Test integrity, and Create archive enabled.
        assert_eq!(
            action_bar_state(1, 1),
            ActionBarState {
                extract_here: true,
                extract_to: true,
                test_integrity: true,
                batch_extract: false,
                create_archive: true,
            }
        );
        // Multiple archives: Batch extract and Create archive enabled; single-archive actions disabled.
        assert_eq!(
            action_bar_state(2, 2),
            ActionBarState {
                extract_here: false,
                extract_to: false,
                test_integrity: false,
                batch_extract: true,
                create_archive: true,
            }
        );

        // Render FsBrowser across empty -> folder selected -> archive selected and assert 0px row shift.
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("alpha");
        fs::create_dir_all(&folder).unwrap();
        let archive = root.path().join("pack.zip");
        fs::write(&archive, b"pk").unwrap();

        let mut browser = FsBrowser::with_dir(root.path().to_path_buf());
        // Pre-mark sidebar places as initialized so headless test avoids Shell COM calls.
        browser.places_lang = Some(Lang::Pt);
        let ctx = egui::Context::default();
        Theme::Dark.apply(&ctx);

        let measure_row_y = |browser: &mut FsBrowser| -> f32 {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(1060.0, 675.0),
                )),
                ..Default::default()
            };
            let output = ctx.run_ui(input, |ui| {
                browser.ui(ui, &ctx, Lang::Pt, Theme::Dark);
            });
            output
                .shapes
                .iter()
                .find_map(|placed| match &placed.shape {
                    egui::Shape::Text(text) if text.galley.text() == "alpha" => Some(text.pos.y),
                    _ => None,
                })
                .expect("first row 'alpha' should be painted")
        };

        // Warm up layout once so panel sizes settle, then compare Y across selection states.
        let _ = measure_row_y(&mut browser);
        let y_empty = measure_row_y(&mut browser);

        browser.selected.clear();
        browser.selected.insert(folder.clone());
        let y_folder = measure_row_y(&mut browser);

        browser.selected.clear();
        browser.selected.insert(archive.clone());
        let y_archive = measure_row_y(&mut browser);

        assert!(
            (y_empty - y_folder).abs() < 0.01,
            "selecting folder shifted row Y from {y_empty} to {y_folder}"
        );
        assert!(
            (y_empty - y_archive).abs() < 0.01,
            "selecting archive shifted row Y from {y_empty} to {y_archive}"
        );
    }
}
