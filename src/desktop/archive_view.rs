use super::{
    Desktop,
    cli::Destination,
    dialogs::{Sheet, Sources},
    file_name, size_text,
    tasks::Task,
};
#[cfg(windows)]
use crate::fs_browser::is_archive_path;
use crate::{
    chrome::{self, ButtonStyle, Icon, Surface, brand},
    theme::FontScale,
};
use eframe::egui::{self, Color32, RichText, Vec2};
#[cfg(windows)]
use mithrilzip::archive::Engine;
use mithrilzip::archive::{self, Archive};
use std::path::Path;

#[derive(Clone, Copy)]
pub(super) enum RowAction {
    Open(usize),
    Copy,
    Extract,
    Delete,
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
        self.rows = archive.filter_entries(&self.folder, &self.filter);
        self.rows.sort_by_cached_key(|id| {
            let entry = &archive.entries[*id];
            if filtering {
                (!entry.directory, entry.path.to_lowercase())
            } else {
                (!entry.directory, entry.name().to_lowercase())
            }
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
                    self.sheet = Some(Sheet::OpenProgram(id));
                } else {
                    self.start(ctx, Task::OpenItem { archive, id }, self.password.clone());
                }
            }
            RowAction::Copy if !self.selected.is_empty() => {
                let copy_folder = if self.filter.trim().is_empty() {
                    self.folder.clone()
                } else {
                    String::new()
                };
                self.start(
                    ctx,
                    Task::Copy {
                        archive,
                        ids: self.selected.iter().copied().collect(),
                        folder: copy_folder,
                    },
                    self.password.clone(),
                );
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
                self.fs_browser.return_from_archive(&archive.path);
                self.status = self.text("Pronto", "Ready", "Listo").into();
            }
        } else {
            self.navigate(archive::parent(&self.folder).to_owned());
        }
    }

    pub(super) fn toolbar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let archive = self.archive.clone();
        let selected = !self.selected.is_empty();
        let editable = archive.as_ref().is_some_and(|archive| archive.editable);
        ui.horizontal_wrapped(|ui| {
            if chrome::action(
                ui,
                Icon::Extract,
                self.lang.smart_extract(),
                archive.is_some(),
                ButtonStyle::Plain,
            )
            .clicked()
            {
                self.extract(ctx, false, Destination::Smart);
            }
            if chrome::action(
                ui,
                Icon::Extract,
                self.text("Extrair tudo", "Extract all", "Extraer todo"),
                archive.is_some(),
                ButtonStyle::Plain,
            )
            .clicked()
            {
                self.extract(ctx, false, Destination::Chosen);
            }
            if chrome::action(
                ui,
                Icon::Selection,
                self.text("Extrair seleção", "Extract selection", "Extraer selección"),
                selected,
                ButtonStyle::Plain,
            )
            .on_hover_text("Ctrl+E")
            .clicked()
            {
                self.extract(ctx, true, Destination::Chosen);
            }
            if chrome::action(
                ui,
                Icon::Copy,
                self.text("Copiar", "Copy", "Copiar"),
                selected,
                ButtonStyle::Plain,
            )
            .on_hover_text("Ctrl+C")
            .clicked()
            {
                self.row_action(ctx, RowAction::Copy);
            }
            ui.separator();
            if chrome::action(
                ui,
                Icon::Plus,
                self.text("Adicionar à raiz", "Add to root", "Añadir a la raíz"),
                editable,
                ButtonStyle::Plain,
            )
            .clicked()
            {
                self.sheet = Some(Sheet::Sources(Sources::new(Vec::new(), true)));
            }
            if chrome::action(
                ui,
                Icon::Trash,
                self.text("Excluir", "Delete", "Eliminar"),
                editable && selected,
                ButtonStyle::Destructive,
            )
            .clicked()
            {
                self.row_action(ctx, RowAction::Delete);
            }
            if chrome::action(
                ui,
                Icon::Shield,
                self.text("Testar integridade", "Test integrity", "Probar integridad"),
                archive.is_some(),
                ButtonStyle::Plain,
            )
            .clicked()
                && let Some(archive) = archive.clone()
            {
                self.start(ctx, Task::Test(archive), self.password.clone());
            }
            let preview_style = if self.preview.is_open() {
                ButtonStyle::Primary
            } else {
                ButtonStyle::Plain
            };
            if chrome::action(
                ui,
                Icon::Eye,
                self.lang.preview_button(),
                archive.is_some(),
                preview_style,
            )
            .on_hover_text(self.lang.preview_tooltip())
            .clicked()
                && let Some(archive) = archive
            {
                let entry_id = self.primary_selected_entry();
                self.preview
                    .toggle(&archive, entry_id, self.password.as_deref());
            }
        });
    }

    pub(super) fn info(&self, ui: &mut egui::Ui, archive: &Archive) {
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
                    .size(FontScale::current(ui).size(17.0))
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
        ] {
            ui.label(
                RichText::new(caption)
                    .color(ui.visuals().weak_text_color())
                    .small(),
            );
            ui.label(value);
            ui.add_space(10.0);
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
        if !archive.editable {
            ui.label(self.text("Somente leitura", "Read-only", "Solo lectura"));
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
            let search_width = (ui.available_width() * 0.34).clamp(152.0, 216.0);
            let path_width =
                (ui.available_width() - search_width - ui.spacing().item_spacing.x).max(0.0);
            ui.allocate_ui_with_layout(
                Vec2::new(path_width, 34.0),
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
            if chrome::search_field(ui, filter_id, &mut self.filter, hint, search_width) {
                self.refresh();
            }
        });
        ui.add_space(8.0);
        let mut action = None;
        let labels = [
            self.text("Nome", "Name", "Nombre"),
            self.text("Tamanho", "Size", "Tamaño"),
            self.text("Modificado", "Modified", "Modificado"),
        ];
        let row_scale = FontScale::current(ui).factor();
        let row_width = ui.available_width();
        let (head, _) = ui.allocate_exact_size(
            Vec2::new(row_width, (33.0 * row_scale).round()),
            egui::Sense::hover(),
        );
        chrome::paint_table_header(ui, head);
        columns(ui, head, labels, ui.visuals().weak_text_color(), false);

        if self.rows.is_empty() {
            ui.add_space(40.0);
            ui.centered_and_justified(|ui| {
                ui.label(
                    RichText::new(self.text(
                        "Nenhum item nesta visualização",
                        "No items in this view",
                        "No hay elementos en esta vista",
                    ))
                    .color(ui.visuals().weak_text_color()),
                )
            });
            return;
        }
        let row_pitch = (34.0 * row_scale).round();
        let scroll_id = ui.make_persistent_id("archive-list-scroll");
        let mut scroll_area = egui::ScrollArea::vertical()
            .id_salt("archive-list-scroll")
            .auto_shrink([false, false]);
        if let Some(target) = self.scroll_to_row.take() {
            let target_top = target as f32 * row_pitch;
            let target_bottom = target_top + row_pitch;
            let viewport_h = ui.available_height().max(row_pitch);
            let current_y =
                egui::scroll_area::State::load(ctx, scroll_id).map_or(0.0, |state| state.offset.y);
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
                    Vec2::new(ui.available_width(), (30.0 * row_scale).round()),
                    egui::Sense::click_and_drag(),
                );
                let selected = self.selected.contains(&id);
                if selected {
                    if self.theme.is_glass() {
                        ui.painter().add(chrome::glass_surface(
                            ui.painter(),
                            rect,
                            8,
                            self.theme,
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
                    if self.theme.is_glass() {
                        ui.painter().add(chrome::glass_surface(
                            ui.painter(),
                            rect,
                            8,
                            self.theme,
                            Surface::List,
                            10,
                        ));
                    } else {
                        ui.painter()
                            .rect_filled(rect, 4.0, ui.visuals().faint_bg_color);
                    }
                }
                let color = if entry.directory {
                    ui.visuals().hyperlink_color
                } else {
                    ui.visuals().weak_text_color()
                };
                let center = rect.left_center() + Vec2::new(15.0, 0.0);
                let icon = if entry.directory {
                    Icon::Folder
                } else {
                    Icon::File
                };
                icon.paint(
                    ui.painter(),
                    egui::Rect::from_center_size(center, Vec2::splat(17.0)),
                    color,
                );
                let size = if entry.directory {
                    "—".into()
                } else {
                    entry.size.map(size_text).unwrap_or_else(|| "—".into())
                };
                let modified = entry.modified.get(..16).unwrap_or("—");
                let text_color = ui.visuals().text_color();
                let display_name = if filtering {
                    entry.path.as_str()
                } else {
                    entry.name()
                };
                columns(
                    ui,
                    rect,
                    [display_name, &size, modified],
                    text_color,
                    entry.encrypted,
                );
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
                let mut preview_entry = None;
                response.context_menu(|ui| {
                    if ui.button(self.lang.preview_tooltip()).clicked() {
                        preview_entry = Some(id);
                        ui.close();
                    }
                    if ui
                        .button(self.text("Abrir item", "Open item", "Abrir elemento"))
                        .clicked()
                    {
                        action = Some(RowAction::Open(id));
                        ui.close();
                    }
                    if ui.button(self.lang.copy_to_file_manager()).clicked() {
                        action = Some(RowAction::Copy);
                        ui.close();
                    }
                    if ui
                        .button(self.text(
                            "Extrair seleção",
                            "Extract selection",
                            "Extraer selección",
                        ))
                        .clicked()
                    {
                        action = Some(RowAction::Extract);
                        ui.close();
                    }
                    if archive.editable
                        && ui
                            .button(self.text(
                                "Excluir do arquivo",
                                "Delete from archive",
                                "Eliminar del archivo",
                            ))
                            .clicked()
                    {
                        action = Some(RowAction::Delete);
                        ui.close();
                    }
                });
                if let Some(entry_id) = preview_entry
                    && let Some(archive_arc) = &self.archive
                {
                    self.preview
                        .open_entry(archive_arc, entry_id, self.password.as_deref());
                }
            }
        });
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
        if let Some(action) = action {
            self.row_action(ctx, action);
        }
    }
}

fn columns(ui: &egui::Ui, rect: egui::Rect, labels: [&str; 3], color: Color32, locked: bool) {
    let scale = FontScale::current(ui);
    let factor = scale.factor();
    let mut left = rect.left() + 31.0;
    if locked {
        let area =
            egui::Rect::from_min_size(egui::pos2(left, rect.center().y - 7.0), Vec2::splat(14.0));
        Icon::Lock.paint(ui.painter(), area, ui.visuals().hyperlink_color);
        left += 19.0;
    }
    let size = (rect.right() - 252.0 * factor).max(left + 100.0 * factor);
    let date = (rect.right() - 148.0 * factor).max(size + 58.0 * factor);
    for (index, (x, right, text)) in [
        (left, size - 8.0, labels[0]),
        (size, date - 8.0, labels[1]),
        (date, rect.right(), labels[2]),
    ]
    .into_iter()
    .enumerate()
    {
        if x >= right {
            continue;
        }
        let clip =
            egui::Rect::from_min_max(egui::pos2(x, rect.top()), egui::pos2(right, rect.bottom()));
        ui.painter()
            .with_clip_rect(ui.clip_rect().intersect(clip))
            .text(
                egui::pos2(x, rect.center().y),
                egui::Align2::LEFT_CENTER,
                text,
                egui::FontId::proportional(scale.size(14.0)),
                if index == 0 {
                    color
                } else {
                    ui.visuals().weak_text_color()
                },
            );
    }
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
}
