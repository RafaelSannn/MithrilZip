use super::{
    Desktop,
    cli::Destination,
    dialogs::Sheet,
    file_name,
    preview::{PreviewKind, classify_entry, compression_ratio_text},
    size_text,
    tasks::Task,
};
#[cfg(windows)]
use crate::fs_browser::is_archive_path;
use crate::{
    chrome::{self, ButtonStyle, Icon, Surface, brand},
    i18n::Lang,
    platform,
    theme::{FontScale, Theme},
};
use eframe::egui::{self, Color32, RichText, Stroke, Vec2};
#[cfg(windows)]
use mithrilzip::archive::Engine;
use mithrilzip::archive::{self, Archive, Entry, ReadOnlyReason};
use std::path::{Path, PathBuf};

#[derive(Clone)]
pub(super) struct InternalClipboard {
    pub(super) archive_path: PathBuf,
    pub(super) ids: Vec<usize>,
    pub(super) cut: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ArchiveColumns {
    pub(super) compressed: bool,
    pub(super) rate: bool,
    pub(super) crc: bool,
    pub(super) method: bool,
    pub(super) mode: bool,
}

impl Default for ArchiveColumns {
    fn default() -> Self {
        Self {
            compressed: true,
            rate: false,
            crc: false,
            method: false,
            mode: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ArchiveSortColumn {
    Name,
    Size,
    Compressed,
    Rate,
    Modified,
}

#[derive(Clone, Copy)]
pub(super) enum RowAction {
    Open(usize),
    OpenWith(usize),
    Copy,
    Cut,
    Rename,
    Extract,
    Delete,
}

pub(super) fn read_only_tooltip(archive: &Archive, lang: Lang) -> Option<String> {
    if archive.editable {
        return None;
    }
    Some(match archive.read_only_reason.as_ref() {
        Some(ReadOnlyReason::MultiVolume) => lang.readonly_multivolume().to_owned(),
        Some(ReadOnlyReason::CompressedTar) => lang.readonly_compressed_tar().to_owned(),
        Some(ReadOnlyReason::UnsupportedFormat(ext)) => lang.readonly_format(ext),
        None => lang.readonly_format(&format!(".{}", archive.format)),
    })
}

fn rate_percent(entry: &Entry) -> Option<f64> {
    if entry.directory {
        return None;
    }
    let size = entry.size?;
    let packed = entry.packed_size?;
    if size == 0 {
        return Some(0.0);
    }
    Some(((1.0 - (packed as f64 / size as f64)) * 100.0).clamp(-999.0, 100.0))
}

fn rate_text(entry: &Entry) -> String {
    rate_percent(entry)
        .map(|pct| format!("{pct:.0}%"))
        .unwrap_or_else(|| "—".to_owned())
}

impl Desktop {
    pub(super) fn navigate(&mut self, folder: String) {
        self.folder = folder;
        self.filter.clear();
        self.refresh();
    }

    pub(super) fn refresh(&mut self) {
        self.selected.clear();
        self.anchor = None;
        let Some(archive) = &self.archive else {
            return;
        };
        let filtering = !self.filter.trim().is_empty();
        let (sort_col, asc) = self.archive_sort;
        self.rows = archive.filter_entries(&self.folder, &self.filter);
        self.rows.sort_by(|a, b| {
            let ea = &archive.entries[*a];
            let eb = &archive.entries[*b];
            // Always keep folders grouped before files for clean browsing.
            let dir_ord = eb.directory.cmp(&ea.directory);
            if dir_ord != std::cmp::Ordering::Equal {
                return dir_ord;
            }
            let ord = match sort_col {
                ArchiveSortColumn::Name => {
                    let na = if filtering {
                        ea.path.as_str()
                    } else {
                        ea.name()
                    };
                    let nb = if filtering {
                        eb.path.as_str()
                    } else {
                        eb.name()
                    };
                    na.to_lowercase().cmp(&nb.to_lowercase())
                }
                ArchiveSortColumn::Size => ea.size.unwrap_or(0).cmp(&eb.size.unwrap_or(0)),
                ArchiveSortColumn::Compressed => ea
                    .packed_size
                    .unwrap_or(0)
                    .cmp(&eb.packed_size.unwrap_or(0)),
                ArchiveSortColumn::Rate => {
                    let ra = rate_percent(ea).unwrap_or(f64::NEG_INFINITY);
                    let rb = rate_percent(eb).unwrap_or(f64::NEG_INFINITY);
                    ra.total_cmp(&rb)
                }
                ArchiveSortColumn::Modified => ea.modified.cmp(&eb.modified),
            };
            let ordered = if asc { ord } else { ord.reverse() };
            ordered.then_with(|| ea.name().to_lowercase().cmp(&eb.name().to_lowercase()))
        });
        if self.anchor.is_some_and(|anchor| anchor >= self.rows.len()) {
            self.anchor = None;
        }
    }

    pub(super) fn choose_archive(&mut self, ctx: &egui::Context) {
        let mut picker = rfd::FileDialog::new().set_title(self.text(
            "Abrir arquivo compactado",
            "Open archive",
            "Abrir archivo comprimido",
        ));
        let folder = if self.archive.is_some() {
            self.archive
                .as_ref()
                .and_then(|archive| archive.path.parent())
                .map(Path::to_path_buf)
        } else {
            Some(self.fs_browser.current_dir().to_path_buf())
        };
        if let Some(folder) = folder {
            picker = picker.set_directory(folder);
        }
        if let Some(path) = picker.pick_file() {
            self.open_archive(ctx, path, None, false);
        }
    }

    pub(super) fn pick_and_add_files(&mut self, ctx: &egui::Context) {
        let Some(archive) = self.archive.clone() else {
            return;
        };
        if !archive.editable || !self.check_open_archive_exists(ctx, true) {
            return;
        }
        let mut picker = rfd::FileDialog::new().set_title(self.lang.ark_add_files());
        if let Some(parent) = archive.path.parent() {
            picker = picker.set_directory(parent);
        }
        if let Some(paths) = picker.pick_files()
            && !paths.is_empty()
        {
            self.start(
                ctx,
                Task::Add {
                    archive,
                    sources: paths,
                    folder: self.folder.clone(),
                },
                self.password.clone(),
            );
        }
    }

    pub(super) fn pick_and_add_folder(&mut self, ctx: &egui::Context) {
        let Some(archive) = self.archive.clone() else {
            return;
        };
        if !archive.editable || !self.check_open_archive_exists(ctx, true) {
            return;
        }
        let mut picker = rfd::FileDialog::new().set_title(self.lang.ark_add_folder());
        if let Some(parent) = archive.path.parent() {
            picker = picker.set_directory(parent);
        }
        if let Some(paths) = picker.pick_folders()
            && !paths.is_empty()
        {
            self.start(
                ctx,
                Task::Add {
                    archive,
                    sources: paths,
                    folder: self.folder.clone(),
                },
                self.password.clone(),
            );
        }
    }

    pub(super) fn has_pasteable_clipboard(&self, archive: &Archive) -> bool {
        if !archive.editable {
            return false;
        }
        self.internal_clipboard
            .as_ref()
            .is_some_and(|clip| clip.archive_path == archive.path && !clip.ids.is_empty())
    }

    pub(super) fn paste_into_archive(&mut self, ctx: &egui::Context) {
        if !self.check_open_archive_exists(ctx, true) {
            return;
        }
        let Some(archive) = self.archive.clone() else {
            return;
        };
        if !archive.editable {
            return;
        }
        if let Some(clip) = self
            .internal_clipboard
            .clone()
            .filter(|clip| clip.archive_path == archive.path && !clip.ids.is_empty())
        {
            let task = if clip.cut {
                Task::MoveEntries {
                    archive,
                    ids: clip.ids,
                    dest_folder: self.folder.clone(),
                }
            } else {
                Task::CopyEntries {
                    archive,
                    ids: clip.ids,
                    dest_folder: self.folder.clone(),
                }
            };
            self.start(ctx, task, self.password.clone());
            return;
        }
        let os_files = platform::read_os_clipboard_files();
        if !os_files.is_empty() {
            self.start(
                ctx,
                Task::Add {
                    archive,
                    sources: os_files,
                    folder: self.folder.clone(),
                },
                self.password.clone(),
            );
        }
    }

    pub(super) fn row_action(&mut self, ctx: &egui::Context, action: RowAction) {
        if !self.check_open_archive_exists(ctx, true) {
            return;
        }
        let Some(archive) = self.archive.clone() else {
            return;
        };
        match action {
            RowAction::Open(id) => {
                let entry = &archive.entries[id];
                if entry.directory {
                    self.navigate(entry.path.clone());
                } else if executable(entry.name()) {
                    self.sheet = Some(Sheet::OpenProgram {
                        id,
                        open_with: false,
                    });
                } else {
                    self.start(
                        ctx,
                        Task::OpenItem {
                            archive,
                            id,
                            open_with: false,
                        },
                        self.password.clone(),
                    );
                }
            }
            RowAction::OpenWith(id) => {
                let entry = &archive.entries[id];
                if entry.directory {
                    return;
                }
                if executable(entry.name()) {
                    self.sheet = Some(Sheet::OpenProgram {
                        id,
                        open_with: true,
                    });
                } else {
                    self.start(
                        ctx,
                        Task::OpenItem {
                            archive,
                            id,
                            open_with: true,
                        },
                        self.password.clone(),
                    );
                }
            }
            RowAction::Cut if archive.editable && !self.selected.is_empty() => {
                self.internal_clipboard = Some(InternalClipboard {
                    archive_path: archive.path.clone(),
                    ids: self.selected.iter().copied().collect(),
                    cut: true,
                });
                self.status = self.lang.status_cut_ready().into();
            }
            RowAction::Copy if !self.selected.is_empty() => {
                let ids: Vec<usize> = self.selected.iter().copied().collect();
                if archive.editable {
                    self.internal_clipboard = Some(InternalClipboard {
                        archive_path: archive.path.clone(),
                        ids: ids.clone(),
                        cut: false,
                    });
                }
                let copy_folder = if self.filter.trim().is_empty() {
                    self.folder.clone()
                } else {
                    String::new()
                };
                self.start(
                    ctx,
                    Task::Copy {
                        archive,
                        ids,
                        folder: copy_folder,
                    },
                    self.password.clone(),
                );
            }
            RowAction::Rename if archive.editable && self.selected.len() == 1 => {
                if let Some(&id) = self.selected.first()
                    && let Some(entry) = archive.entries.get(id)
                {
                    let name = entry.name().to_owned();
                    self.sheet = Some(Sheet::Rename {
                        id,
                        original: name.clone(),
                        value: name,
                        focus: true,
                        error: None,
                    });
                }
            }
            RowAction::Extract => self.extract(ctx, true, Destination::Chosen),
            RowAction::Delete if archive.editable && !self.selected.is_empty() => {
                self.sheet = Some(Sheet::Delete(self.selected.iter().copied().collect()))
            }
            _ => {}
        }
    }

    pub(super) fn select(&mut self, row: usize, modifiers: egui::Modifiers) {
        let Some(&id) = self.rows.get(row) else {
            return;
        };
        if modifiers.shift {
            let start = self
                .anchor
                .filter(|&anchor| anchor < self.rows.len())
                .unwrap_or(row);
            if !modifiers.command {
                self.selected.clear();
            }
            if let Some(slice) = self.rows.get(start.min(row)..=start.max(row)) {
                self.selected.extend(slice.iter().copied());
            }
        } else {
            if !modifiers.command {
                self.selected.clear();
            }
            if !self.selected.insert(id) {
                self.selected.remove(&id);
            }
            self.anchor = Some(row);
        }
    }

    pub(super) fn go_up_from_archive(&mut self) {
        if self.folder.is_empty() {
            if let Some(archive) = self.archive.take() {
                self.password = None;
                self.rows.clear();
                self.selected.clear();
                self.anchor = None;
                self.scroll_to_row = None;
                self.filter.clear();
                self.preview.close();
                self.internal_clipboard = None;
                self.open_sessions.clear();
                self.fs_browser.return_from_archive(&archive.path);
                self.status = self.text("Pronto", "Ready", "Listo").into();
            }
        } else {
            self.navigate(archive::parent(&self.folder).to_owned());
        }
    }

    pub(super) fn toolbar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let Some(archive) = self.archive.clone() else {
            return;
        };
        let idle = self.running.is_none();
        let has_selection = !self.selected.is_empty();
        let single_file_id = (self.selected.len() == 1)
            .then(|| self.primary_selected_entry())
            .flatten()
            .filter(|&id| !archive.entries[id].directory);
        let single_is_dir = self.selected.len() == 1
            && self
                .primary_selected_entry()
                .is_some_and(|id| archive.entries[id].directory);
        let ro_tip = read_only_tooltip(&archive, self.lang);
        let lang = self.lang;

        ui.horizontal(|ui| {
            // 1. Primary Extract dropdown (Smart, Here, To..., Selection...)
            let extract_btn = chrome::action(
                ui,
                Icon::Extract,
                lang.extract_action(),
                true,
                ButtonStyle::Dropdown,
            );
            chrome::popup(ui, &extract_btn, |ui| {
                if chrome::context_menu_item(
                    ui,
                    Icon::Extract,
                    lang.smart_extract(),
                    "",
                    true,
                    None,
                )
                .clicked()
                {
                    self.extract(ctx, false, Destination::Smart);
                    ui.close();
                }
                if chrome::context_menu_item(
                    ui,
                    Icon::Extract,
                    lang.ark_extract_here(),
                    "",
                    true,
                    None,
                )
                .clicked()
                {
                    self.extract(ctx, false, Destination::Here);
                    ui.close();
                }
                if chrome::context_menu_item(
                    ui,
                    Icon::Extract,
                    lang.ark_extract_to(),
                    "",
                    true,
                    None,
                )
                .clicked()
                {
                    self.extract(ctx, false, Destination::Chosen);
                    ui.close();
                }
                ui.separator();
                if chrome::context_menu_item(
                    ui,
                    Icon::Selection,
                    lang.ark_extract_selection(),
                    "Ctrl+E",
                    has_selection,
                    Some(lang.disabled_select_item()),
                )
                .clicked()
                {
                    self.extract(ctx, true, Destination::Chosen);
                    ui.close();
                }
            });

            // 2. Add Files / Folder dropdown (disabled with reason tooltip on read-only formats)
            let add_btn = chrome::action(
                ui,
                Icon::Plus,
                lang.ark_add_files(),
                archive.editable,
                ButtonStyle::Plain,
            );
            let add_btn = if let Some(reason) = ro_tip.as_deref() {
                add_btn.on_disabled_hover_text(reason)
            } else {
                add_btn.on_hover_text("Alt+A")
            };
            if archive.editable {
                chrome::popup(ui, &add_btn, |ui| {
                    if chrome::context_menu_item(
                        ui,
                        Icon::Plus,
                        lang.ark_add_files(),
                        "Alt+A",
                        true,
                        None,
                    )
                    .clicked()
                    {
                        ui.close();
                        self.pick_and_add_files(ctx);
                    }
                    if chrome::context_menu_item(
                        ui,
                        Icon::FolderPlus,
                        lang.ark_add_folder(),
                        "",
                        true,
                        None,
                    )
                    .clicked()
                    {
                        ui.close();
                        self.pick_and_add_folder(ctx);
                    }
                });
            }

            // 3. Find (Ctrl+F)
            if chrome::action(ui, Icon::Search, lang.ark_find(), true, ButtonStyle::Plain)
                .on_hover_text("Ctrl+F")
                .clicked()
            {
                self.focus_archive_filter = true;
            }

            // 4. Preview (Space / Ctrl+P)
            let preview_open = self.preview.is_open();
            let preview_enabled = preview_open || single_file_id.is_some();
            let preview_style = if preview_open {
                ButtonStyle::Primary
            } else {
                ButtonStyle::Plain
            };
            let preview_btn = chrome::action(
                ui,
                Icon::Eye,
                lang.preview_button(),
                preview_enabled,
                preview_style,
            )
            .on_hover_text(format!("{} / Ctrl+P", lang.preview_tooltip()))
            .on_disabled_hover_text(if single_is_dir {
                lang.disabled_folder_preview()
            } else {
                lang.disabled_select_file()
            });
            if preview_btn.clicked() && (preview_open || single_file_id.is_some()) {
                self.preview
                    .toggle(&archive, single_file_id, self.password.as_deref());
            }

            // 5. Open in External Application
            let open_ext_btn = chrome::action(
                ui,
                Icon::ExternalOpen,
                lang.ark_open_short(),
                single_file_id.is_some(),
                ButtonStyle::Plain,
            )
            .on_hover_text(lang.ark_open_external())
            .on_disabled_hover_text(lang.disabled_select_file());
            if open_ext_btn.clicked()
                && let Some(id) = single_file_id
            {
                self.row_action(ctx, RowAction::Open(id));
            }

            // 6. Remove from Archive
            let remove_enabled = archive.editable && has_selection;
            let remove_reason = ro_tip
                .as_deref()
                .unwrap_or_else(|| lang.disabled_select_item());
            let remove_btn = chrome::action(
                ui,
                Icon::Trash,
                lang.ark_remove_short(),
                remove_enabled,
                ButtonStyle::Destructive,
            )
            .on_hover_text(format!("{} (Del)", lang.ark_remove_from_archive()))
            .on_disabled_hover_text(remove_reason);
            if remove_btn.clicked() {
                self.row_action(ctx, RowAction::Delete);
            }

            // 7. Right-aligned compact hamburger menu (☰)
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let menu_btn =
                    chrome::action(ui, Icon::Menu, lang.ark_menu(), true, ButtonStyle::Compact);
                chrome::popup(ui, &menu_btn, |ui| {
                    if chrome::context_menu_item(
                        ui,
                        Icon::Shield,
                        self.text("Testar integridade", "Test integrity", "Probar integridad"),
                        "",
                        idle,
                        None,
                    )
                    .clicked()
                    {
                        ui.close();
                        self.start(ctx, Task::Test(archive.clone()), self.password.clone());
                    }
                    ui.separator();
                    self.settings_menu_contents(ui, ctx, idle);
                });
            });
        });
    }

    pub(super) fn comment_bar(&mut self, ui: &mut egui::Ui, comment: &str, theme: Theme) {
        let scale = FontScale::current(ui);
        let slot = ui.painter().add(egui::Shape::Noop);
        let panel = egui::Panel::bottom("archive-comment")
            .show_separator_line(false)
            .frame(
                egui::Frame::new()
                    .inner_margin(egui::Margin::symmetric(12, 8))
                    .outer_margin(egui::Margin {
                        top: 10,
                        ..egui::Margin::ZERO
                    }),
            )
            .show_inside(ui, |ui| {
                ui.horizontal(|ui| {
                    let (icon_rect, _) =
                        ui.allocate_exact_size(Vec2::splat(16.0), egui::Sense::hover());
                    Icon::Comment.paint(ui.painter(), icon_rect, ui.visuals().hyperlink_color);
                    let toggle = ui.add(
                        egui::Button::new(
                            RichText::new(self.lang.ark_comment_header())
                                .size(scale.size(13.0))
                                .strong(),
                        )
                        .frame_when_inactive(false),
                    );
                    if toggle.clicked() {
                        self.comment_expanded = !self.comment_expanded;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let chevron = if self.comment_expanded {
                            Icon::Chevron
                        } else {
                            Icon::SortUp
                        };
                        let (btn_rect, resp) =
                            ui.allocate_exact_size(Vec2::splat(20.0), egui::Sense::click());
                        chevron.paint(
                            ui.painter(),
                            egui::Rect::from_center_size(btn_rect.center(), Vec2::splat(12.0)),
                            ui.visuals().weak_text_color(),
                        );
                        if resp.clicked() {
                            self.comment_expanded = !self.comment_expanded;
                        }
                    });
                });
                if self.comment_expanded {
                    ui.add_space(4.0);
                    egui::ScrollArea::vertical()
                        .id_salt("archive-comment-scroll")
                        .max_height(86.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.add(
                                egui::Label::new(
                                    RichText::new(comment).monospace().size(scale.size(12.0)),
                                )
                                .selectable(true),
                            );
                        });
                }
            });
        let rect = egui::Rect::from_min_max(
            panel.response.rect.min + egui::vec2(0.0, 10.0),
            panel.response.rect.max,
        );
        ui.painter().set(
            slot,
            chrome::surface_shape(ui.painter(), rect, 14, theme, Surface::Card),
        );
    }

    pub(super) fn info(&self, ui: &mut egui::Ui, archive: &Archive) {
        let scale = FontScale::current(ui);
        let lang = self.lang;

        if let Some(entry_id) = self.primary_selected_entry()
            && let Some(entry) = archive.entries.get(entry_id)
        {
            ui.vertical_centered(|ui| {
                ui.add_space(4.0);
                let badge = Vec2::splat((46.0 * scale.factor()).round());
                let (badge_rect, _) = ui.allocate_exact_size(badge, egui::Sense::hover());
                ui.painter()
                    .rect_filled(badge_rect, 12.0, ui.visuals().faint_bg_color);
                let icon = if entry.directory {
                    Icon::Folder
                } else if entry.encrypted {
                    Icon::Lock
                } else if classify_entry(entry.name(), false) == PreviewKind::Image {
                    Icon::Pictures
                } else {
                    Icon::File
                };
                icon.paint(
                    ui.painter(),
                    egui::Rect::from_center_size(badge_rect.center(), Vec2::splat(24.0)),
                    ui.visuals().hyperlink_color,
                );
                ui.add_space(8.0);
                ui.add(
                    egui::Label::new(RichText::new(entry.name()).size(scale.size(14.5)).strong())
                        .truncate(),
                )
                .on_hover_text(entry.path.as_str());

                if entry.directory {
                    let (subfolders, files, total_size, total_packed) =
                        archive.folder_stats(&entry.path);
                    let summary = if subfolders > 0 {
                        format!(
                            "{subfolders} {}, {files} {} ({})",
                            lang.text("pastas", "folders", "carpetas"),
                            lang.text("arquivos", "files", "archivos"),
                            size_text(total_size)
                        )
                    } else {
                        format!(
                            "{files} {} ({})",
                            lang.text("arquivos", "files", "archivos"),
                            size_text(total_size)
                        )
                    };
                    ui.label(
                        RichText::new(summary)
                            .size(scale.size(12.0))
                            .color(ui.visuals().weak_text_color()),
                    );
                    ui.add_space(10.0);
                    ui.separator();
                    ui.add_space(8.0);
                    ui.with_layout(egui::Layout::top_down(egui::Align::LEFT), |ui| {
                        inspector_row(ui, scale, lang.kind_column(), lang.folder_kind());
                        inspector_row(
                            ui,
                            scale,
                            lang.preview_meta_uncompressed(),
                            &size_text(total_size),
                        );
                        if let Some(packed) = total_packed {
                            inspector_row(
                                ui,
                                scale,
                                lang.preview_meta_compressed(),
                                &size_text(packed),
                            );
                        }
                    });
                } else {
                    let size_lbl = entry.size.map(size_text).unwrap_or_else(|| "—".into());
                    let packed_lbl = entry
                        .packed_size
                        .map(size_text)
                        .unwrap_or_else(|| "—".into());
                    let ratio_lbl = compression_ratio_text(entry.size, entry.packed_size)
                        .unwrap_or_else(|| "—".into());
                    ui.label(
                        RichText::new(size_lbl.as_str())
                            .size(scale.size(12.0))
                            .color(ui.visuals().weak_text_color()),
                    );
                    ui.add_space(10.0);
                    ui.separator();
                    ui.add_space(8.0);
                    ui.with_layout(egui::Layout::top_down(egui::Align::LEFT), |ui| {
                        inspector_row(ui, scale, lang.kind_column(), lang.file_kind());
                        inspector_row(ui, scale, lang.preview_meta_uncompressed(), &size_lbl);
                        inspector_row(ui, scale, lang.preview_meta_compressed(), &packed_lbl);
                        inspector_row(ui, scale, lang.preview_meta_ratio(), &ratio_lbl);
                        if !entry.method.is_empty() {
                            inspector_row(ui, scale, lang.ark_col_method(), &entry.method);
                        }
                        if !entry.crc.is_empty() {
                            inspector_row(ui, scale, lang.ark_col_crc(), &entry.crc);
                        }
                        if !entry.mode.is_empty() {
                            inspector_row(ui, scale, lang.ark_col_mode(), &entry.mode);
                        }
                        if let Some(date) = entry.modified.get(..16).filter(|s| !s.is_empty()) {
                            inspector_row(ui, scale, lang.preview_meta_modified(), date);
                        }
                        inspector_row(
                            ui,
                            scale,
                            lang.engine_label(),
                            lang.engine_backend_name(archive.backend),
                        );
                    });
                }
            });
            if let Some(reason) = read_only_tooltip(archive, lang) {
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);
                ui.label(
                    RichText::new(reason)
                        .size(scale.size(12.0))
                        .color(ui.visuals().weak_text_color()),
                );
            }
            return;
        }

        ui.horizontal(|ui| {
            brand(ui, 30.0);
            ui.label(
                RichText::new(self.text("Arquivo", "Archive", "Archivo"))
                    .color(ui.visuals().weak_text_color())
                    .strong(),
            );
        });
        ui.add_space(6.0);
        ui.add(
            egui::Label::new(
                RichText::new(file_name(&archive.path))
                    .size(scale.size(16.0))
                    .strong(),
            )
            .truncate(),
        )
        .on_hover_text(archive.path.display().to_string());
        ui.add_space(8.0);
        ui.separator();
        ui.add_space(8.0);
        for (caption, value) in [
            (
                self.text("Formato", "Format", "Formato"),
                archive.format.to_uppercase(),
            ),
            (
                self.text("Tamanho em disco", "Size on disk", "Tamaño en disco"),
                size_text(archive.bytes),
            ),
            (
                self.text(
                    "Arquivos no pacote",
                    "Files in archive",
                    "Archivos en el paquete",
                ),
                archive.file_count.to_string(),
            ),
            (
                lang.engine_label(),
                lang.engine_backend_name(archive.backend).to_owned(),
            ),
        ] {
            inspector_row(ui, scale, caption, &value);
        }
        if archive.encrypted {
            ui.label(
                RichText::new(self.text(
                    "Protegido por senha",
                    "Password protected",
                    "Protegido con contraseña",
                ))
                .color(ui.visuals().hyperlink_color),
            );
        }
        if let Some(reason) = read_only_tooltip(archive, lang) {
            ui.label(
                RichText::new(reason)
                    .size(scale.size(12.0))
                    .color(ui.visuals().weak_text_color()),
            );
        }
        if archive.hidden > 0 {
            ui.label(self.text(
                "O arquivo contém caminhos incompatíveis",
                "Archive has incompatible paths",
                "El archivo tiene rutas incompatibles",
            ));
        }
        ui.add_space(8.0);
        ui.separator();
        ui.add_space(6.0);
        ui.label(RichText::new(self.lang.archive_paste_title()).strong());
        ui.label(
            RichText::new(self.lang.archive_paste_hint()).color(ui.visuals().weak_text_color()),
        );
    }

    pub(super) fn contents(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, archive: &Archive) {
        let hint = self.lang.filter_archive_hint();
        let filtering = !self.filter.trim().is_empty();
        ui.horizontal(|ui| {
            if chrome::action(
                ui,
                Icon::Up,
                self.text("Pasta superior", "Parent folder", "Carpeta superior"),
                true,
                ButtonStyle::Compact,
            )
            .on_hover_text("Alt+↑")
            .clicked()
            {
                self.go_up_from_archive();
            }
            let cols_width = 36.0;
            let search_width = (ui.available_width() * 0.32).clamp(146.0, 210.0);
            let path_width = (ui.available_width()
                - search_width
                - cols_width
                - ui.spacing().item_spacing.x * 2.0)
                .max(0.0);
            ui.allocate_ui_with_layout(
                Vec2::new(path_width, 32.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_min_width(path_width);
                    let root = self.text("Raiz do arquivo", "Archive root", "Raíz del archivo");
                    if self.folder.is_empty() {
                        ui.label(RichText::new(root).strong());
                    } else {
                        if ui
                            .add(egui::Button::new(root).frame_when_inactive(false))
                            .clicked()
                        {
                            self.navigate(String::new());
                        }
                        if !self.folder.is_empty() {
                            let path = self.folder.replace('/', "  ›  ");
                            ui.label("›");
                            ui.add(egui::Label::new(path.as_str()).truncate())
                                .on_hover_text(self.folder.as_str());
                        }
                    }
                },
            );
            let filter_id = egui::Id::new("archive-filter");
            if self.focus_archive_filter {
                self.focus_archive_filter = false;
                ctx.memory_mut(|mem| mem.request_focus(filter_id));
            }
            if chrome::search_field(ui, filter_id, &mut self.filter, hint, search_width) {
                self.refresh();
            }
            let lang = self.lang;
            let cols_btn = chrome::action(
                ui,
                Icon::Columns,
                lang.ark_columns(),
                true,
                ButtonStyle::Compact,
            );
            chrome::popup(ui, &cols_btn, |ui| {
                ui.label(
                    RichText::new(lang.ark_columns())
                        .strong()
                        .color(ui.visuals().weak_text_color()),
                );
                ui.separator();
                ui.checkbox(
                    &mut self.archive_columns.compressed,
                    lang.ark_col_compressed(),
                );
                ui.checkbox(&mut self.archive_columns.rate, lang.ark_col_rate());
                ui.checkbox(&mut self.archive_columns.crc, lang.ark_col_crc());
                ui.checkbox(&mut self.archive_columns.method, lang.ark_col_method());
                ui.checkbox(&mut self.archive_columns.mode, lang.ark_col_mode());
            });
        });
        ui.add_space(6.0);

        let scale = FontScale::current(ui);
        let row_scale = scale.factor();
        let row_width = ui.available_width();
        let header_h = (30.0 * row_scale).round();
        let (head, head_resp) =
            ui.allocate_exact_size(Vec2::new(row_width, header_h), egui::Sense::click());
        chrome::paint_table_header(ui, head);

        let col_layout = compute_columns(head, self.archive_columns, row_scale);
        let mut clicked_sort = None;
        for col in &col_layout {
            let col_rect = egui::Rect::from_min_max(
                egui::pos2(col.left, head.top()),
                egui::pos2(col.right, head.bottom()),
            );
            let active_sort = col.sort_key.is_some_and(|key| key == self.archive_sort.0);
            let label_text = col.label(self.lang);
            let text_color = if active_sort {
                ui.visuals().text_color()
            } else {
                ui.visuals().weak_text_color()
            };
            ui.painter()
                .with_clip_rect(ui.clip_rect().intersect(col_rect))
                .text(
                    egui::pos2(col.left, head.center().y),
                    egui::Align2::LEFT_CENTER,
                    label_text,
                    egui::FontId::proportional(scale.size(12.5)),
                    text_color,
                );
            if active_sort {
                let arrow = if self.archive_sort.1 {
                    Icon::SortUp
                } else {
                    Icon::Chevron
                };
                arrow.paint(
                    ui.painter(),
                    egui::Rect::from_center_size(
                        egui::pos2((col.right - 10.0).max(col.left + 32.0), head.center().y),
                        Vec2::splat(10.0),
                    ),
                    ui.visuals().hyperlink_color,
                );
            }
            if let Some(sort_key) = col.sort_key
                && head_resp.clicked()
                && head_resp
                    .interact_pointer_pos()
                    .is_some_and(|pos| col_rect.contains(pos))
            {
                clicked_sort = Some(sort_key);
            }
        }
        if let Some(key) = clicked_sort {
            if self.archive_sort.0 == key {
                self.archive_sort.1 = !self.archive_sort.1;
            } else {
                self.archive_sort = (key, true);
            }
            self.refresh();
        }

        // Right-click table header to toggle optional technical columns (Ark-style).
        let lang = self.lang;
        head_resp.context_menu(|ui| {
            ui.label(
                RichText::new(lang.ark_columns())
                    .strong()
                    .color(ui.visuals().weak_text_color()),
            );
            ui.separator();
            ui.checkbox(
                &mut self.archive_columns.compressed,
                lang.ark_col_compressed(),
            );
            ui.checkbox(&mut self.archive_columns.rate, lang.ark_col_rate());
            ui.checkbox(&mut self.archive_columns.crc, lang.ark_col_crc());
            ui.checkbox(&mut self.archive_columns.method, lang.ark_col_method());
            ui.checkbox(&mut self.archive_columns.mode, lang.ark_col_mode());
        });

        let mut action = None;
        let mut preview_entry = None;
        let mut open_add_files = false;
        let mut open_add_folder = false;
        let mut trigger_paste = false;
        let mut trigger_extract_mode: Option<(bool, Destination)> = None;

        if self.rows.is_empty() {
            let empty_rect = ui.available_rect_before_wrap();
            let empty_resp = ui.interact(
                empty_rect,
                ui.id().with("archive-empty-area"),
                egui::Sense::click(),
            );
            ui.painter().text(
                empty_rect.center(),
                egui::Align2::CENTER_CENTER,
                self.text(
                    "Nenhum item nesta visualização",
                    "No items in this view",
                    "No hay elementos en esta vista",
                ),
                egui::FontId::proportional(scale.size(14.0)),
                ui.visuals().weak_text_color(),
            );
            empty_resp.context_menu(|ui| {
                self.render_context_menu(
                    ui,
                    archive,
                    None,
                    &mut action,
                    &mut preview_entry,
                    &mut trigger_paste,
                    &mut open_add_files,
                    &mut open_add_folder,
                    &mut trigger_extract_mode,
                );
            });
        } else {
            let row_height = (26.0 * row_scale).round();
            let row_pitch = (28.0 * row_scale).round();
            let scroll_id = ui.make_persistent_id("archive-list-scroll");
            let mut scroll_area = egui::ScrollArea::vertical()
                .id_salt("archive-list-scroll")
                .auto_shrink([false, false]);
            if let Some(target) = self.scroll_to_row.take() {
                let target_top = target as f32 * row_pitch;
                let target_bottom = target_top + row_pitch;
                let viewport_h = ui.available_height().max(row_pitch);
                let current_y = egui::scroll_area::State::load(ctx, scroll_id)
                    .map_or(0.0, |state| state.offset.y);
                if target_top < current_y {
                    scroll_area = scroll_area.vertical_scroll_offset(target_top);
                } else if target_bottom > current_y + viewport_h {
                    scroll_area =
                        scroll_area.vertical_scroll_offset((target_bottom - viewport_h).max(0.0));
                }
            }
            scroll_area.show_rows(ui, row_pitch, self.rows.len(), |ui, range| {
                for row in range {
                    let id = self.rows[row];
                    let entry = &archive.entries[id];
                    let (rect, response) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width(), row_height),
                        egui::Sense::click_and_drag(),
                    );
                    let selected = self.selected.contains(&id);
                    let is_cut = self.internal_clipboard.as_ref().is_some_and(|clip| {
                        clip.cut && clip.archive_path == archive.path && clip.ids.contains(&id)
                    });
                    if selected {
                        if self.theme.is_glass() {
                            ui.painter().add(chrome::glass_surface(
                                ui.painter(),
                                rect,
                                7,
                                self.theme,
                                Surface::List,
                                32,
                            ));
                        } else {
                            ui.painter()
                                .rect_filled(rect, 5.0, ui.visuals().selection.bg_fill);
                            if self.theme.palette().border_accent.is_some() {
                                let line = ui.visuals().selection.stroke.color;
                                ui.painter().rect_stroke(
                                    rect,
                                    5.0,
                                    Stroke::new(
                                        1.0_f32,
                                        Color32::from_rgba_unmultiplied(
                                            line.r(),
                                            line.g(),
                                            line.b(),
                                            96,
                                        ),
                                    ),
                                    egui::StrokeKind::Inside,
                                );
                            }
                        }
                        ui.painter().rect_filled(
                            egui::Rect::from_min_size(
                                rect.left_top() + egui::vec2(0.0, 5.0),
                                egui::vec2(2.0, rect.height() - 10.0),
                            ),
                            1.0,
                            ui.visuals().hyperlink_color,
                        );
                    } else if response.hovered() {
                        if self.theme.is_glass() {
                            ui.painter().add(chrome::glass_surface(
                                ui.painter(),
                                rect,
                                7,
                                self.theme,
                                Surface::List,
                                10,
                            ));
                        } else {
                            ui.painter()
                                .rect_filled(rect, 4.0, ui.visuals().faint_bg_color);
                        }
                    }
                    let mut icon_color = if entry.directory {
                        ui.visuals().hyperlink_color
                    } else {
                        ui.visuals().weak_text_color()
                    };
                    let mut text_color = ui.visuals().text_color();
                    if is_cut {
                        icon_color = icon_color.gamma_multiply(0.5);
                        text_color = text_color.gamma_multiply(0.5);
                    }
                    let center = rect.left_center() + Vec2::new(14.0, 0.0);
                    let icon = if entry.directory {
                        Icon::Folder
                    } else {
                        Icon::File
                    };
                    icon.paint(
                        ui.painter(),
                        egui::Rect::from_center_size(center, Vec2::splat(16.0)),
                        icon_color,
                    );
                    let display_name = if filtering {
                        entry.path.as_str()
                    } else {
                        entry.name()
                    };
                    paint_row_columns(ui, rect, &col_layout, entry, display_name, text_color);

                    let response = response.on_hover_text(display_name);
                    if response.is_pointer_button_down_on()
                        && ctx.input(|input| input.pointer.primary_down())
                        && self.archive_drag.is_none()
                    {
                        self.archive_drag = ctx
                            .input(|input| input.pointer.press_origin())
                            .map(|p| (row, p));
                    }
                    if response.clicked() {
                        self.select(row, ctx.input(|input| input.modifiers));
                    }
                    if response.double_clicked() {
                        action = Some(RowAction::Open(id));
                    }
                    if response.secondary_clicked() && !self.selected.contains(&id) {
                        self.select(row, egui::Modifiers::NONE);
                    }
                    response.context_menu(|ui| {
                        self.render_context_menu(
                            ui,
                            archive,
                            Some(id),
                            &mut action,
                            &mut preview_entry,
                            &mut trigger_paste,
                            &mut open_add_files,
                            &mut open_add_folder,
                            &mut trigger_extract_mode,
                        );
                    });
                }
            });
        }

        if let Some((drag_row, origin)) = self.archive_drag {
            if !ctx.input(|input| input.pointer.primary_down()) {
                self.archive_drag = None;
            } else if let Some(pos) = ctx.input(|input| input.pointer.interact_pos()) {
                if chrome::should_start_drag(origin, pos) {
                    self.archive_drag = None;
                    if let Some(&id) = self.rows.get(drag_row) {
                        if !self.selected.contains(&id) {
                            self.select(drag_row, egui::Modifiers::NONE);
                        }
                        #[cfg(windows)]
                        if !self.selected.is_empty()
                            && self.check_open_archive_exists(ctx, true)
                            && let Some(archive_arc) = self.archive.clone()
                        {
                            let ids: Vec<usize> = self.selected.iter().copied().collect();
                            let entry = &archive.entries[ids[0]];
                            let label = entry.name().to_owned();
                            let is_dir = entry.directory;
                            let count = ids.len();
                            let result = Engine::discover().and_then(|engine| {
                                let selection = crate::clipboard::Selection::new(
                                    engine,
                                    archive_arc,
                                    ids,
                                    &self.folder,
                                    self.password.clone(),
                                )?;
                                crate::clipboard::drag_archive(
                                    selection,
                                    &label,
                                    count,
                                    is_dir,
                                    is_archive_path(Path::new(&label)),
                                    self.theme,
                                    self.lang,
                                )
                            });
                            if let Err(error) = result {
                                self.error(error);
                            }
                        }
                    }
                } else if origin.distance(pos) >= 3.0
                    && let Some(&id) = self.rows.get(drag_row)
                {
                    let entry = &archive.entries[id];
                    let icon = if entry.directory {
                        Icon::Folder
                    } else {
                        Icon::File
                    };
                    let count = if self.selected.contains(&id) {
                        self.selected.len().max(1)
                    } else {
                        1
                    };
                    chrome::drag_ghost(ctx, pos, icon, entry.name(), count, self.theme);
                }
            }
        }

        if let Some(entry_id) = preview_entry
            && let Some(archive_arc) = &self.archive
        {
            self.preview
                .open_entry(archive_arc, entry_id, self.password.as_deref());
        }
        if let Some((selection_only, mode)) = trigger_extract_mode {
            self.extract(ctx, selection_only, mode);
        }
        if trigger_paste {
            self.paste_into_archive(ctx);
        }
        if open_add_files {
            self.pick_and_add_files(ctx);
        }
        if open_add_folder {
            self.pick_and_add_folder(ctx);
        }
        if let Some(action) = action {
            self.row_action(ctx, action);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_context_menu(
        &self,
        ui: &mut egui::Ui,
        archive: &Archive,
        clicked_id: Option<usize>,
        action: &mut Option<RowAction>,
        preview_entry: &mut Option<usize>,
        trigger_paste: &mut bool,
        open_add_files: &mut bool,
        open_add_folder: &mut bool,
        trigger_extract_mode: &mut Option<(bool, Destination)>,
    ) {
        let lang = self.lang;
        let ro_tip = read_only_tooltip(archive, lang);
        let has_sel = !self.selected.is_empty();
        let single_id = if self.selected.len() == 1 {
            self.primary_selected_entry()
        } else {
            clicked_id.filter(|_| self.selected.is_empty())
        };
        let single_entry = single_id.and_then(|id| archive.entries.get(id));
        let single_is_file = single_entry.is_some_and(|e| !e.directory);
        let single_is_dir = single_entry.is_some_and(|e| e.directory);

        // Group 1: Inspection & Opening
        let preview_reason = if single_is_dir {
            Some(lang.disabled_folder_preview())
        } else {
            Some(lang.disabled_select_file())
        };
        if chrome::context_menu_item(
            ui,
            Icon::Eye,
            lang.preview_button(),
            "Ctrl+P",
            single_is_file,
            preview_reason,
        )
        .clicked()
        {
            *preview_entry = single_id;
            ui.close();
        }
        if chrome::context_menu_item(
            ui,
            Icon::ExternalOpen,
            lang.ark_open_external(),
            "",
            single_is_file,
            Some(lang.disabled_select_file()),
        )
        .clicked()
            && let Some(id) = single_id
        {
            *action = Some(RowAction::Open(id));
            ui.close();
        }
        if chrome::context_menu_item(
            ui,
            Icon::ExternalOpen,
            lang.ark_open_with(),
            "",
            single_is_file,
            Some(lang.disabled_select_file()),
        )
        .clicked()
            && let Some(id) = single_id
        {
            *action = Some(RowAction::OpenWith(id));
            ui.close();
        }

        ui.separator();

        // Group 2: Modify & Extract
        let rename_enabled = archive.editable && single_entry.is_some();
        let rename_reason = ro_tip.as_deref().or(Some(lang.disabled_select_item()));
        if chrome::context_menu_item(
            ui,
            Icon::Edit,
            lang.ark_rename(),
            "F2",
            rename_enabled,
            rename_reason,
        )
        .clicked()
        {
            *action = Some(RowAction::Rename);
            ui.close();
        }

        let remove_enabled = archive.editable && has_sel;
        let remove_reason = ro_tip.as_deref().or(Some(lang.disabled_select_item()));
        if chrome::context_menu_item(
            ui,
            Icon::Trash,
            lang.ark_remove_from_archive(),
            "Del",
            remove_enabled,
            remove_reason,
        )
        .clicked()
        {
            *action = Some(RowAction::Delete);
            ui.close();
        }

        ui.menu_button(format!("{}   Ctrl+E", lang.extract_action()), |ui| {
            if chrome::context_menu_item(
                ui,
                Icon::Selection,
                lang.ark_extract_selection(),
                "Ctrl+E",
                has_sel,
                Some(lang.disabled_select_item()),
            )
            .clicked()
            {
                *trigger_extract_mode = Some((true, Destination::Chosen));
                ui.close();
            }
            if chrome::context_menu_item(ui, Icon::Extract, lang.ark_extract_here(), "", true, None)
                .clicked()
            {
                *trigger_extract_mode = Some((false, Destination::Here));
                ui.close();
            }
            if chrome::context_menu_item(ui, Icon::Extract, lang.ark_extract_all(), "", true, None)
                .clicked()
            {
                *trigger_extract_mode = Some((false, Destination::Chosen));
                ui.close();
            }
        });

        ui.separator();

        // Group 3: Clipboard (internal + OS)
        let cut_enabled = archive.editable && has_sel;
        let cut_reason = ro_tip.as_deref().or(Some(lang.disabled_select_item()));
        if chrome::context_menu_item(
            ui,
            Icon::Scissors,
            lang.ark_cut(),
            "Ctrl+X",
            cut_enabled,
            cut_reason,
        )
        .clicked()
        {
            *action = Some(RowAction::Cut);
            ui.close();
        }
        if chrome::context_menu_item(
            ui,
            Icon::Copy,
            lang.ark_copy(),
            "Ctrl+C",
            has_sel,
            Some(lang.disabled_select_item()),
        )
        .clicked()
        {
            *action = Some(RowAction::Copy);
            ui.close();
        }
        let can_paste = self.has_pasteable_clipboard(archive)
            || (archive.editable && platform::has_os_clipboard_files_cached());
        let paste_reason = ro_tip.as_deref().or(Some(lang.disabled_clipboard_empty()));
        if chrome::context_menu_item(
            ui,
            Icon::Clipboard,
            lang.ark_paste(),
            "Ctrl+V",
            can_paste,
            paste_reason,
        )
        .clicked()
        {
            *trigger_paste = true;
            ui.close();
        }

        ui.separator();

        // Group 4: Insertion in current folder
        if chrome::context_menu_item(
            ui,
            Icon::Plus,
            lang.ark_add_files(),
            "Alt+A",
            archive.editable,
            ro_tip.as_deref(),
        )
        .clicked()
        {
            *open_add_files = true;
            ui.close();
        }
        if chrome::context_menu_item(
            ui,
            Icon::FolderPlus,
            lang.ark_add_folder(),
            "",
            archive.editable,
            ro_tip.as_deref(),
        )
        .clicked()
        {
            *open_add_folder = true;
            ui.close();
        }
    }
}

fn inspector_row(ui: &mut egui::Ui, scale: FontScale, caption: &str, value: &str) {
    ui.label(
        RichText::new(caption)
            .color(ui.visuals().weak_text_color())
            .size(scale.size(11.5)),
    );
    ui.add(egui::Label::new(RichText::new(value).size(scale.size(13.0))).truncate())
        .on_hover_text(value);
    ui.add_space(7.0);
}

#[derive(Clone, Copy)]
enum ColKind {
    Name,
    Size,
    Compressed,
    Rate,
    Crc,
    Method,
    Mode,
    Modified,
}

struct ColSpan {
    kind: ColKind,
    sort_key: Option<ArchiveSortColumn>,
    left: f32,
    right: f32,
}

impl ColSpan {
    fn label(&self, lang: Lang) -> &'static str {
        match self.kind {
            ColKind::Name => lang.text("Nome", "Name", "Nombre"),
            ColKind::Size => lang.text("Tamanho", "Original Size", "Tamaño"),
            ColKind::Compressed => lang.ark_col_compressed(),
            ColKind::Rate => lang.ark_col_rate(),
            ColKind::Crc => lang.ark_col_crc(),
            ColKind::Method => lang.ark_col_method(),
            ColKind::Mode => lang.ark_col_mode(),
            ColKind::Modified => lang.text("Modificado", "Modified", "Modificado"),
        }
    }
}

fn compute_columns(rect: egui::Rect, opts: ArchiveColumns, factor: f32) -> Vec<ColSpan> {
    let mut trailing: Vec<(ColKind, Option<ArchiveSortColumn>, f32)> =
        vec![(ColKind::Size, Some(ArchiveSortColumn::Size), 86.0 * factor)];
    if opts.compressed {
        trailing.push((
            ColKind::Compressed,
            Some(ArchiveSortColumn::Compressed),
            88.0 * factor,
        ));
    }
    if opts.rate {
        trailing.push((ColKind::Rate, Some(ArchiveSortColumn::Rate), 54.0 * factor));
    }
    if opts.crc {
        trailing.push((ColKind::Crc, None, 84.0 * factor));
    }
    if opts.method {
        trailing.push((ColKind::Method, None, 96.0 * factor));
    }
    if opts.mode {
        trailing.push((ColKind::Mode, None, 72.0 * factor));
    }
    trailing.push((
        ColKind::Modified,
        Some(ArchiveSortColumn::Modified),
        126.0 * factor,
    ));

    let name_left = rect.left() + 28.0;
    let min_name = 130.0 * factor;
    let available = (rect.right() - name_left - 8.0).max(min_name);

    // Drop lowest-priority optional columns if window is too narrow so Name stays readable.
    while trailing.len() > 2 {
        let needed: f32 = trailing.iter().map(|(_, _, w)| *w).sum();
        if available - needed >= min_name {
            break;
        }
        // Drop the rightmost optional column (just before Modified).
        trailing.remove(trailing.len() - 2);
    }

    let trailing_width: f32 = trailing.iter().map(|(_, _, w)| *w).sum();
    let name_right = (rect.right() - trailing_width - 8.0).max(name_left + 80.0);

    let mut cols = Vec::with_capacity(trailing.len() + 1);
    cols.push(ColSpan {
        kind: ColKind::Name,
        sort_key: Some(ArchiveSortColumn::Name),
        left: name_left,
        right: name_right,
    });
    let mut x = name_right + 8.0;
    for (kind, sort_key, w) in trailing {
        let right = (x + w - 6.0).min(rect.right() - 4.0);
        cols.push(ColSpan {
            kind,
            sort_key,
            left: x,
            right,
        });
        x += w;
    }
    cols
}

fn paint_row_columns(
    ui: &egui::Ui,
    rect: egui::Rect,
    cols: &[ColSpan],
    entry: &Entry,
    display_name: &str,
    name_color: Color32,
) {
    let scale = FontScale::current(ui);
    let weak = ui.visuals().weak_text_color();
    let font_prop = egui::FontId::proportional(scale.size(13.5));
    let font_mono = egui::FontId::monospace(scale.size(12.0));

    for col in cols {
        let mut left = col.left;
        if matches!(col.kind, ColKind::Name) && entry.encrypted {
            let area = egui::Rect::from_min_size(
                egui::pos2(left, rect.center().y - 6.5),
                Vec2::splat(13.0),
            );
            Icon::Lock.paint(ui.painter(), area, ui.visuals().hyperlink_color);
            left += 17.0;
        }
        if left >= col.right {
            continue;
        }
        let clip = egui::Rect::from_min_max(
            egui::pos2(left, rect.top()),
            egui::pos2(col.right, rect.bottom()),
        );
        let (text, font, color) = match col.kind {
            ColKind::Name => (display_name.to_owned(), font_prop.clone(), name_color),
            ColKind::Size => (
                if entry.directory {
                    "—".into()
                } else {
                    entry.size.map(size_text).unwrap_or_else(|| "—".into())
                },
                font_prop.clone(),
                weak,
            ),
            ColKind::Compressed => (
                if entry.directory {
                    "—".into()
                } else {
                    entry
                        .packed_size
                        .map(size_text)
                        .unwrap_or_else(|| "—".into())
                },
                font_prop.clone(),
                weak,
            ),
            ColKind::Rate => (rate_text(entry), font_prop.clone(), weak),
            ColKind::Crc => (
                if entry.crc.is_empty() {
                    "—".into()
                } else {
                    entry.crc.clone()
                },
                font_mono.clone(),
                weak,
            ),
            ColKind::Method => (
                if entry.method.is_empty() {
                    "—".into()
                } else {
                    entry.method.clone()
                },
                font_prop.clone(),
                weak,
            ),
            ColKind::Mode => (
                if entry.mode.is_empty() {
                    "—".into()
                } else {
                    entry.mode.clone()
                },
                font_mono.clone(),
                weak,
            ),
            ColKind::Modified => (
                entry.modified.get(..16).unwrap_or("—").to_owned(),
                font_prop.clone(),
                weak,
            ),
        };
        ui.painter()
            .with_clip_rect(ui.clip_rect().intersect(clip))
            .text(
                egui::pos2(left, rect.center().y),
                egui::Align2::LEFT_CENTER,
                text,
                font,
                color,
            );
    }
    let _ = Stroke::NONE;
}

pub(super) fn executable(name: &str) -> bool {
    let extension = Path::new(name)
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    matches!(
        extension.as_str(),
        "appref-ms"
            | "bat"
            | "cmd"
            | "com"
            | "cpl"
            | "exe"
            | "hta"
            | "inf"
            | "js"
            | "jse"
            | "lnk"
            | "msc"
            | "msi"
            | "msp"
            | "ps1"
            | "reg"
            | "scr"
            | "url"
            | "vb"
            | "vbe"
            | "vbs"
            | "wsf"
            | "wsh"
    )
}

#[cfg(test)]
mod tests {
    use super::super::cli::Launch;
    use super::*;
    use mithrilzip::archive::{self, CreateOptions, Engine, FORMATS};
    use std::sync::{Arc, atomic::AtomicBool};

    #[test]
    fn desktop_archive_filter_searches_recursively_and_restores_current_folder() {
        let Ok(engine) = Engine::discover() else {
            return;
        };
        let work = archive::temporary(None).unwrap();
        let data = work.path().join("Data");
        let plugins = data.join("SKSE").join("Plugins");
        std::fs::create_dir_all(&plugins).unwrap();
        std::fs::write(plugins.join("mod.ini"), b"enabled=1").unwrap();
        std::fs::write(data.join("index.txt"), b"top").unwrap();
        let zip = work.path().join("mod.zip");
        let stop = AtomicBool::new(false);
        engine
            .create(
                &zip,
                std::slice::from_ref(&data),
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

        let mut desktop = Desktop::new(Launch::Empty);
        desktop.archive = Some(opened.clone());
        desktop.navigate("Data".into());
        assert_eq!(desktop.rows.len(), 2);

        // Typing a filter finds nested Data/SKSE/Plugins/mod.ini recursively.
        desktop.filter = "mod.ini".into();
        desktop.refresh();
        assert_eq!(desktop.rows.len(), 1);
        assert_eq!(
            opened.entries[desktop.rows[0]].path,
            "Data/SKSE/Plugins/mod.ini"
        );

        // Clearing the filter restores the exact folder ("Data") without losing location.
        desktop.filter.clear();
        desktop.refresh();
        assert_eq!(desktop.folder, "Data");
        assert_eq!(desktop.rows.len(), 2);
    }

    #[test]
    fn ark_toolbar_columns_inspector_and_comment_bar_render_cleanly() {
        let Ok(engine) = Engine::discover() else {
            return;
        };
        let work = archive::temporary(None).unwrap();
        let src = work.path().join("note.txt");
        std::fs::write(&src, b"hello ark ui").unwrap();
        let zip = work.path().join("demo.zip");
        let stop = AtomicBool::new(false);
        engine
            .create(
                &zip,
                std::slice::from_ref(&src),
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

        let ctx = egui::Context::default();
        let mut desktop = Desktop::new(Launch::Empty);
        desktop.lang = Lang::Pt;
        desktop.archive = Some(opened.clone());
        desktop.archive_columns = ArchiveColumns {
            compressed: true,
            rate: true,
            crc: true,
            method: true,
            mode: true,
        };
        desktop.navigate(String::new());
        desktop.selected.insert(desktop.rows[0]);

        let screen = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1060.0, 675.0),
            )),
            ..Default::default()
        };
        let _ = ctx.run_ui(screen, |ui| {
            desktop.toolbar(ui, &ctx);
            desktop.comment_bar(ui, "Archive comment line", desktop.theme);
            desktop.info(ui, &opened);
            desktop.contents(ui, &ctx, &opened);
        });
    }
}
