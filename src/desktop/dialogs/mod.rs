pub(super) mod associations;
pub(super) mod batch_and_sources;
pub(super) mod conflict_and_extract;

pub(super) use self::associations::AssociationsDialog;
pub(super) use self::batch_and_sources::Sources;
#[cfg(test)]
pub(super) use self::conflict_and_extract::ConflictKind;
pub(super) use self::conflict_and_extract::{ConflictDialog, ExtractDialog};

use self::associations::render_associations_sheet;
use self::batch_and_sources::{
    render_batch_report_sheet, render_batch_sheet, render_sources_sheet,
};
use self::conflict_and_extract::{
    ConflictChoice, render_conflict_sheet, render_extract_options_sheet,
};
use super::{
    Desktop,
    cli::BatchRequest,
    file_name,
    tasks::{BatchQueue, Task},
};
use crate::{
    chrome::{self, brand},
    platform,
    theme::Theme,
};
use eframe::egui::{self, Color32, Key, RichText};
use mithrilzip::archive::Error;
use std::path::{Path, PathBuf};

pub(super) enum Sheet {
    About,
    Associations(AssociationsDialog),
    Sources(Sources),
    ExtractOptions(ExtractDialog),
    Batch(BatchRequest),
    BatchReport(BatchQueue),
    Password {
        task: Task,
        value: String,
        retry: bool,
        focus: bool,
    },
    Delete(Vec<usize>),
    Rename {
        id: usize,
        original: String,
        value: String,
        focus: bool,
        error: Option<String>,
    },
    DeleteLocal(Vec<PathBuf>),
    Conflict(ConflictDialog),
    OpenProgram {
        id: usize,
        open_with: bool,
    },
    Hash {
        digest: String,
        expected: String,
        file: String,
        import_failed: bool,
    },
    Error(String),
}

impl Desktop {
    pub(super) fn dialog(&mut self, ctx: &egui::Context, modal_frame: egui::Frame) {
        let Some(mut sheet) = self.sheet.take() else {
            return;
        };
        let lang = self.lang;
        let mut close = false;
        let mut execute = None;
        let mut begin_batch = None;
        let mut delete_local: Option<Vec<PathBuf>> = None;
        let mut conflict_choice: Option<(ConflictChoice, bool)> = None;
        let render = |ui: &mut egui::Ui| {
            ui.set_width(455.0);
            match &mut sheet {
                Sheet::About => {
                    ui.set_width(515.0);
                    ui.horizontal(|ui| {
                        brand(ui, 34.0);
                        ui.vertical(|ui| {
                            ui.heading(concat!("MithrilZip ", env!("CARGO_PKG_VERSION")));
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(lang.text(
                                        "Gerenciador de arquivos compactados em Rust ·",
                                        "Archive manager written in Rust ·",
                                        "Gestor de archivos comprimidos en Rust ·",
                                    ))
                                    .color(ui.visuals().weak_text_color()),
                                );
                                ui.hyperlink_to("RafaelSannn", "https://github.com/RafaelSannn");
                                ui.label(RichText::new("·").color(ui.visuals().weak_text_color()));
                                ui.hyperlink_to(
                                    lang.text(
                                        "Apoiar no Ko-fi",
                                        "Support on Ko-fi",
                                        "Apoyar en Ko-fi",
                                    ),
                                    "https://ko-fi.com/rafaelsannn",
                                );
                            });
                        });
                    });
                    ui.add_space(6.0);
                    let card_section =
                        |ui: &mut egui::Ui, title: &str, body: &mut dyn FnMut(&mut egui::Ui)| {
                            egui::Frame::new()
                                .fill(ui.visuals().faint_bg_color)
                                .stroke(egui::Stroke::new(
                                    1.0_f32,
                                    ui.visuals().widgets.inactive.bg_stroke.color,
                                ))
                                .corner_radius(10)
                                .inner_margin(egui::Margin::symmetric(12, 8))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.label(
                                        RichText::new(title)
                                            .strong()
                                            .color(ui.visuals().hyperlink_color),
                                    );
                                    ui.add_space(3.0);
                                    body(ui);
                                });
                        };
                    let row_link = |ui: &mut egui::Ui, title: &str, url: &str, note: &str| {
                        ui.horizontal_wrapped(|ui| {
                            ui.hyperlink_to(RichText::new(title).strong(), url);
                            ui.label(RichText::new(note).color(ui.visuals().weak_text_color()));
                        });
                    };
                    egui::ScrollArea::vertical()
                        .id_salt("about-credits-scroll")
                        .max_height(360.0)
                        .show(ui, |ui| {
                            card_section(ui, lang.credits_engine_section(), &mut |ui| {
                                row_link(
                                    ui,
                                    "7-Zip (Igor Pavlov)",
                                    "https://www.7-zip.org/license.txt",
                                    lang.text(
                                        "— motor externo GNU LGPL / BSD / unRAR (código e licenças em engine).",
                                        "— external compression engine, GNU LGPL / BSD / unRAR (sources & notices in engine).",
                                        "— motor externo GNU LGPL / BSD / unRAR (código y licencias en engine).",
                                    ),
                                );
                                row_link(
                                    ui,
                                    "NanaZip (M2-Team)",
                                    "https://github.com/M2Team/NanaZip",
                                    lang.text(
                                        "— MIT; referência para fluxos do Explorador.",
                                        "— MIT; reference for Explorer workflows.",
                                        "— MIT; referencia para flujos del Explorador.",
                                    ),
                                );
                                row_link(
                                    ui,
                                    "egui & eframe (Emil Ernerfeldt)",
                                    "https://github.com/emilk/egui",
                                    "— MIT / Apache-2.0.",
                                );
                            });
                            ui.add_space(6.0);
                            card_section(ui, lang.credits_icons_section(), &mut |ui| {
                                ui.label(lang.phosphor_credit());
                                ui.horizontal(|ui| {
                                    ui.hyperlink_to(
                                        "Phosphor Icons",
                                        "https://github.com/phosphor-icons/core",
                                    );
                                    ui.label(
                                        RichText::new("·").color(ui.visuals().weak_text_color()),
                                    );
                                    ui.hyperlink_to(
                                        "egui-phosphor",
                                        "https://github.com/amPerl/egui-phosphor",
                                    );
                                });
                            });
                            ui.add_space(6.0);
                            card_section(ui, lang.credits_themes_section(), &mut |ui| {
                                row_link(
                                    ui,
                                    "Dracula",
                                    "https://draculatheme.com",
                                    "— Zeno Rocha & Dracula Theme contributors (MIT)",
                                );
                                row_link(
                                    ui,
                                    "Nord (Nord Frost)",
                                    "https://www.nordtheme.com",
                                    "— Sven Greb / Arctic Ice Studio (MIT)",
                                );
                                row_link(
                                    ui,
                                    "Catppuccin (Catppuccin Mocha)",
                                    "https://catppuccin.com",
                                    "— Catppuccin community (MIT)",
                                );
                                row_link(
                                    ui,
                                    "Solarized (Solarized Dark)",
                                    "https://ethanschoonover.com/solarized/",
                                    "— Ethan Schoonover (MIT)",
                                );
                                row_link(
                                    ui,
                                    "Paul Tol – Muted",
                                    "https://sronpersonalpages.nl/~pault/",
                                    lang.text(
                                        "— Paul Tol (SRON, paletas acessíveis para daltonismo)",
                                        "— Paul Tol (SRON, colorblind-safe qualitative palettes)",
                                        "— Paul Tol (SRON, paletas accesibles para daltonismo)",
                                    ),
                                );
                                ui.add_space(2.0);
                                ui.label(
                                    RichText::new(lang.text(
                                        "Originais / adaptados do projeto: Liquid Glass, Liquid Glass Dark, Cyberpunk (Conforto Protanopia) e Arcane (Conforto Protanopia) — paletas próprias com foco em legibilidade e daltonismo.",
                                        "Project originals / adapted: Liquid Glass, Liquid Glass Dark, Cyberpunk (Protanopia Comfort), and Arcane (Protanopia Comfort) — custom & colorblind-inspired palettes.",
                                        "Originales / adaptados del proyecto: Liquid Glass, Liquid Glass Dark, Cyberpunk (Confort Protanopia) y Arcane (Confort Protanopia) — paletas propias inspiradas en accesibilidad.",
                                    ))
                                    .color(ui.visuals().weak_text_color()),
                                );
                            });
                        });
                    ui.add_space(8.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        close = chrome::primary_text(ui, lang.text("Fechar", "Close", "Cerrar"))
                            .clicked();
                    });
                }
                Sheet::Associations(state) => {
                    render_associations_sheet(
                        ui,
                        ctx,
                        lang,
                        self.theme,
                        &mut self.status,
                        state,
                        &mut close,
                    );
                }
                Sheet::Batch(request) => {
                    render_batch_sheet(
                        ui,
                        lang,
                        self.output.as_deref(),
                        request,
                        &mut begin_batch,
                        &mut close,
                    );
                }
                Sheet::BatchReport(queue) => {
                    render_batch_report_sheet(
                        ui,
                        lang,
                        self.theme,
                        &mut self.status,
                        queue,
                        &mut close,
                    );
                }
                Sheet::Sources(form) => {
                    render_sources_sheet(
                        ui,
                        lang,
                        self.archive.as_ref(),
                        &self.folder,
                        &self.password,
                        form,
                        &mut execute,
                        &mut close,
                    );
                }
                Sheet::Password {
                    task,
                    value,
                    retry,
                    focus,
                } => {
                    ui.heading(lang.text(
                        "Senha do arquivo",
                        "Archive password",
                        "Contraseña del archivo",
                    ));
                    ui.label(file_name(task.path()));
                    if *retry {
                        ui.label(lang.text(
                            "Senha incorreta. Tente novamente.",
                            "Incorrect password. Try again.",
                            "Contraseña incorrecta. Inténtalo de nuevo.",
                        ));
                    }
                    let input = ui.add(
                        egui::TextEdit::singleline(value)
                            .password(true)
                            .desired_width(f32::INFINITY),
                    );
                    if *focus {
                        input.request_focus();
                        *focus = false;
                    }
                    ui.horizontal(|ui| {
                        let skip = if matches!(task, Task::BatchItem { .. }) {
                            lang.text("Pular arquivo", "Skip archive", "Omitir archivo")
                        } else {
                            lang.text("Cancelar", "Cancel", "Cancelar")
                        };
                        close = ui.button(skip).clicked();
                        let submit = ui
                            .add_enabled_ui(!value.is_empty(), |ui| {
                                chrome::primary_text(
                                    ui,
                                    lang.text("Continuar", "Continue", "Continuar"),
                                )
                            })
                            .inner
                            .clicked()
                            || (input.lost_focus()
                                && ctx.input(|input| input.key_pressed(Key::Enter)));
                        if submit && !value.is_empty() {
                            execute = Some((task.clone(), Some(std::mem::take(value))));
                        }
                    });
                }
                Sheet::Delete(ids) => {
                    ui.heading(lang.text(
                        "Excluir itens do arquivo?",
                        "Delete items from archive?",
                        "¿Eliminar elementos del archivo?",
                    ));
                    ui.label(format!(
                        "{} {}",
                        ids.len(),
                        lang.text(
                            "itens selecionados",
                            "selected items",
                            "elementos seleccionados"
                        )
                    ));
                    ui.horizontal(|ui| {
                        close = ui
                            .button(lang.text("Cancelar", "Cancel", "Cancelar"))
                            .clicked();
                        if ui
                            .button(lang.text("Excluir", "Delete", "Eliminar"))
                            .clicked()
                            && let Some(archive) = self.archive.clone()
                        {
                            execute = Some((
                                Task::Delete {
                                    archive,
                                    ids: ids.clone(),
                                },
                                self.password.clone(),
                            ));
                        }
                    });
                }
                Sheet::DeleteLocal(paths) => {
                    ui.heading(lang.text(
                        "Excluir arquivos selecionados?",
                        "Delete selected files?",
                        "¿Eliminar los archivos seleccionados?",
                    ));
                    ui.label(format!(
                        "{} {}",
                        paths.len(),
                        lang.text(
                            "itens selecionados",
                            "selected items",
                            "elementos seleccionados"
                        )
                    ));
                    ui.horizontal(|ui| {
                        close = ui
                            .button(lang.text("Cancelar", "Cancel", "Cancelar"))
                            .clicked();
                        if ui
                            .button(lang.text("Excluir", "Delete", "Eliminar"))
                            .clicked()
                        {
                            delete_local = Some(paths.clone());
                        }
                    });
                }
                Sheet::Conflict(dialog) => {
                    render_conflict_sheet(ui, ctx, lang, dialog, &mut conflict_choice);
                }
                Sheet::Rename {
                    id,
                    original,
                    value,
                    focus,
                    error,
                } => {
                    ui.heading(lang.ark_rename_title());
                    ui.label(
                        RichText::new(original.as_str()).color(ui.visuals().weak_text_color()),
                    );
                    let input =
                        ui.add(egui::TextEdit::singleline(value).desired_width(f32::INFINITY));
                    if *focus {
                        input.request_focus();
                        *focus = false;
                    }
                    if input.changed() {
                        *error = None;
                    }
                    if let Some(msg) = error.as_deref() {
                        ui.colored_label(ui.visuals().error_fg_color, msg);
                    }
                    ui.horizontal(|ui| {
                        close = ui
                            .button(lang.text("Cancelar", "Cancel", "Cancelar"))
                            .clicked();
                        let submit = chrome::primary_text(ui, lang.conflict_rename()).clicked()
                            || (input.lost_focus()
                                && ctx.input(|input| input.key_pressed(Key::Enter)));
                        if submit {
                            if let Err(err) = platform::validate_entry_name(value) {
                                *error = Some(err.to_string());
                            } else if value == original {
                                close = true;
                            } else if let Some(archive) = self.archive.clone() {
                                execute = Some((
                                    Task::Rename {
                                        archive,
                                        id: *id,
                                        new_name: value.clone(),
                                    },
                                    self.password.clone(),
                                ));
                            }
                        }
                    });
                }
                Sheet::OpenProgram { id, open_with } => {
                    ui.heading(lang.text(
                        "Abrir item executável?",
                        "Open executable item?",
                        "¿Abrir elemento ejecutable?",
                    ));
                    ui.horizontal(|ui| {
                        close = ui
                            .button(lang.text("Cancelar", "Cancel", "Cancelar"))
                            .clicked();
                        if ui.button(lang.text("Abrir", "Open", "Abrir")).clicked()
                            && let Some(archive) = self.archive.clone()
                        {
                            execute = Some((
                                Task::OpenItem {
                                    archive,
                                    id: *id,
                                    open_with: *open_with,
                                },
                                self.password.clone(),
                            ));
                        }
                    });
                }
                Sheet::Hash {
                    digest,
                    expected,
                    file,
                    import_failed,
                } => {
                    ui.heading("SHA-256");
                    ui.code(digest.as_str());
                    ui.add(
                        egui::TextEdit::singleline(expected)
                            .hint_text(lang.text(
                                "Cole o SHA-256 esperado",
                                "Paste the expected SHA-256",
                                "Pega el SHA-256 esperado",
                            ))
                            .desired_width(f32::INFINITY),
                    );
                    if !expected.trim().is_empty() {
                        let input = expected.trim();
                        let (message, color) = if !is_sha256(input) {
                            (
                                lang.text(
                                    "Use 64 dígitos hexadecimais.",
                                    "Enter 64 hexadecimal digits.",
                                    "Introduce 64 dígitos hexadecimales.",
                                ),
                                ui.visuals().error_fg_color,
                            )
                        } else if input.eq_ignore_ascii_case(digest) {
                            (
                                lang.text("SHA-256 confere", "SHA-256 matches", "SHA-256 coincide"),
                                self.theme.success_color(ui.visuals()),
                            )
                        } else {
                            (
                                lang.text(
                                    "SHA-256 diferente",
                                    "SHA-256 mismatch",
                                    "SHA-256 distinto",
                                ),
                                ui.visuals().error_fg_color,
                            )
                        };
                        ui.colored_label(color, message);
                    }
                    if *import_failed {
                        ui.label(lang.text(
                            "O arquivo não contém um SHA-256 para este pacote.",
                            "The file has no SHA-256 for this archive.",
                            "El archivo no contiene un SHA-256 para este paquete.",
                        ));
                    }
                    ui.horizontal(|ui| {
                        close = ui.button(lang.text("Fechar", "Close", "Cerrar")).clicked();
                        if ui
                            .button(lang.text("Copiar SHA-256", "Copy SHA-256", "Copiar SHA-256"))
                            .clicked()
                        {
                            ctx.copy_text(digest.clone());
                        }
                        if ui
                            .button(lang.text(
                                "Abrir checksums…",
                                "Open checksums…",
                                "Abrir checksums…",
                            ))
                            .clicked()
                            && let Some(path) = rfd::FileDialog::new().pick_file()
                        {
                            if let Some(hash) = load_sha256(&path, file) {
                                *expected = hash;
                                *import_failed = false;
                            } else {
                                *import_failed = true;
                            }
                        }
                    });
                }
                Sheet::ExtractOptions(dialog) => {
                    render_extract_options_sheet(
                        ui,
                        lang,
                        &self.password,
                        dialog,
                        &mut execute,
                        &mut close,
                    );
                }
                Sheet::Error(detail) => {
                    ui.heading(RichText::new(&self.status).color(ui.visuals().error_fg_color));
                    ui.add_space(8.0);
                    egui::ScrollArea::vertical()
                        .max_height(220.0)
                        .show(ui, |ui| {
                            ui.label(detail.as_str());
                        });
                    close = chrome::primary_text(ui, "OK").clicked();
                }
            }
        };
        let frame = chrome::overlay_frame(self.theme, modal_frame);
        let backdrop = match self.theme {
            Theme::LiquidGlassDark => Color32::from_rgba_unmultiplied(4, 14, 11, 165),
            Theme::LiquidGlass => Color32::from_rgba_unmultiplied(235, 248, 242, 150),
            _ if ctx.global_style().visuals.dark_mode => Color32::from_black_alpha(140),
            _ => Color32::from_black_alpha(95),
        };
        let modal = egui::Modal::new(egui::Id::new("mithril-dialog"))
            .frame(frame)
            .backdrop_color(backdrop)
            .show(ctx, |ui| chrome::overlay_contents(ui, frame, render));
        if let Some((choice, apply_all)) = conflict_choice {
            self.apply_conflict_choice(ctx, lang, sheet, choice, apply_all);
        } else if let Some(targets) = delete_local {
            self.clear_clipboard_for_paths(&targets);
            if self.archive.as_ref().is_some_and(|open| {
                targets
                    .iter()
                    .any(|target| open.path == *target || open.path.starts_with(target))
            }) {
                self.archive = None;
                self.password = None;
                self.folder.clear();
                self.filter.clear();
                self.rows.clear();
                self.selected.clear();
                self.anchor = None;
                self.archive_drag = None;
                ctx.send_viewport_cmd(egui::ViewportCommand::Title("MithrilZip".into()));
            }
            match platform::trash_or_delete(&targets) {
                Ok(()) => {
                    let _ = self.fs_browser.reload();
                    self.status = lang
                        .text("Itens excluídos", "Items deleted", "Elementos eliminados")
                        .into();
                }
                Err(err) => self.error(err),
            }
        } else if let Some(request) = begin_batch {
            self.start_batch(ctx, request);
        } else if let Some((task, password)) = execute {
            self.start(ctx, task, password);
        } else if !close && !modal.should_close() {
            self.sheet = Some(sheet);
        } else if let Sheet::Password {
            task: Task::BatchItem { source, .. },
            ..
        } = &sheet
        {
            self.record_batch_item(
                ctx,
                source.clone(),
                Err(Error::new(lang.text(
                    "Arquivo pulado. A senha é necessária.",
                    "Archive skipped. A password is required.",
                    "Archivo omitido. Se requiere una contraseña.",
                ))),
                false,
            );
        } else if matches!(sheet, Sheet::Password { .. }) {
            self.status = self
                .text(
                    "Operação cancelada",
                    "Operation canceled",
                    "Operación cancelada",
                )
                .into();
        }
    }
}

fn is_sha256(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn load_sha256(path: &Path, file: &str) -> Option<String> {
    use std::io::Read;
    let mut contents = String::new();
    platform::open_shared_read(path)
        .ok()?
        .take(65_537)
        .read_to_string(&mut contents)
        .ok()?;
    if contents.len() > 65_536 {
        return None;
    }
    let contents = contents.trim_start_matches('\u{feff}').trim();
    if is_sha256(contents) {
        return Some(contents.to_owned());
    }
    contents.lines().find_map(|line| {
        let (hash, name) = line.trim_start().split_once(char::is_whitespace)?;
        let name = name
            .trim_start()
            .trim_start_matches('*')
            .strip_prefix("./")
            .unwrap_or_else(|| name.trim_start().trim_start_matches('*'));
        let same = if cfg!(windows) {
            name.eq_ignore_ascii_case(file)
        } else {
            name == file
        };
        (is_sha256(hash) && same).then(|| hash.to_owned())
    })
}

#[cfg(test)]
mod tests {
    use super::super::cli::Launch;
    use super::super::tests::displays_text;
    use super::*;
    use crate::i18n::Lang;

    #[test]
    fn about_dialog_displays_credits_in_all_languages() {
        for lang in Lang::ALL {
            let ctx = egui::Context::default();
            let mut desktop = Desktop::new(Launch::Empty);
            desktop.lang = lang;
            desktop.sheet = Some(Sheet::About);
            let screen = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(860.0, 505.0),
                )),
                ..Default::default()
            };
            let _ = ctx.run_ui(screen.clone(), |ui| {
                desktop.dialog(ui.ctx(), chrome::surface_frame(ui))
            });
            let output = ctx.run_ui(screen, |ui| {
                desktop.dialog(ui.ctx(), chrome::surface_frame(ui))
            });
            for text in [
                "RafaelSannn",
                "Igor Pavlov",
                "M2-Team",
                "Emil Ernerfeldt",
                "Zeno Rocha",
                "Sven Greb",
                "Catppuccin",
                "Ethan Schoonover",
                "Paul Tol",
                "Liquid Glass",
                lang.phosphor_credit(),
                lang.credits_engine_section(),
                lang.credits_icons_section(),
                lang.credits_themes_section(),
                lang.text("Fechar", "Close", "Cerrar"),
            ] {
                assert!(
                    output
                        .shapes
                        .iter()
                        .any(|shape| displays_text(&shape.shape, text)),
                    "Missing {text} in the {} credits dialog",
                    lang.code()
                );
            }
        }
    }

    #[test]
    fn desktop_selection_and_associations_sheet_survive_edge_cases() {
        let mut desktop = Desktop::new(Launch::Empty);
        desktop.rows = vec![0, 1, 2, 3, 4];
        desktop.select(4, egui::Modifiers::NONE);
        desktop.rows = vec![0, 1];
        // Prior anchor=4 must not panic after filtering narrows rows.
        desktop.select(1, egui::Modifiers::SHIFT);
        desktop.select(42, egui::Modifiers::SHIFT);
        assert!(desktop.selected.contains(&1));

        let ctx = egui::Context::default();
        for theme in [Theme::Light, Theme::LiquidGlass, Theme::LiquidGlassDark] {
            desktop.theme = theme;
            theme.apply(&ctx);
            desktop.sheet = Some(Sheet::Associations(AssociationsDialog::open(true)));
            let screen = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1060.0, 675.0),
                )),
                ..Default::default()
            };
            let _ = ctx.run_ui(screen, |ui| {
                let frame = egui::Frame::window(ui.style());
                desktop.dialog(&ctx, frame);
            });
            assert!(matches!(desktop.sheet, Some(Sheet::Associations(_))));
        }
    }
}
