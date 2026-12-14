use super::super::{
    cli::BatchRequest,
    file_name,
    tasks::{BatchQueue, Task},
};
use crate::{chrome, i18n::Lang, platform, theme::Theme};
use eframe::egui::{self, RichText};
use mithrilzip::archive::{Archive, FORMATS};
use std::{
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Clone)]
pub(in crate::desktop) struct Sources {
    pub(in crate::desktop) paths: Vec<PathBuf>,
    pub(in crate::desktop) format: usize,
    pub(in crate::desktop) level: u8,
    pub(in crate::desktop) password: String,
    pub(in crate::desktop) again: String,
    pub(in crate::desktop) headers: bool,
    pub(in crate::desktop) verify: bool,
    pub(in crate::desktop) solid: Option<bool>,
    pub(in crate::desktop) volume_mib: u32,
    profile_status: Option<bool>,
    pub(in crate::desktop) adding: bool,
}

impl Sources {
    pub(in crate::desktop) fn new(paths: Vec<PathBuf>, adding: bool) -> Self {
        Self {
            paths,
            format: 0,
            level: 5,
            password: String::new(),
            again: String::new(),
            headers: false,
            verify: false,
            solid: None,
            volume_mib: 0,
            profile_status: None,
            adding,
        }
    }

    pub(in crate::desktop) fn save_profile(&self) -> Option<()> {
        let dir = crate::i18n::settings_dir()?;
        std::fs::create_dir_all(&dir).ok()?;
        let mut file = tempfile::NamedTempFile::new_in(&dir).ok()?;
        writeln!(
            file,
            "{} {} {} {} {}",
            FORMATS[self.format].suffix,
            self.level,
            self.verify,
            self.solid
                .map_or("auto", |value| if value { "on" } else { "off" }),
            self.volume_mib
        )
        .ok()?;
        file.persist(dir.join("compression-profile")).ok()?;
        Some(())
    }

    pub(in crate::desktop) fn load_profile(&mut self) -> Option<()> {
        let file = crate::i18n::settings_dir()?.join("compression-profile");
        let raw = std::fs::read_to_string(file).ok()?;
        let settings = raw.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
        let [suffix, level, verify, solid, volume] = settings
            .split_whitespace()
            .collect::<Vec<_>>()
            .try_into()
            .ok()?;
        let format = FORMATS.iter().position(|format| format.suffix == suffix)?;
        let level = level.parse::<u8>().ok().filter(|level| *level <= 9)?;
        let volume = volume
            .parse::<u32>()
            .ok()
            .filter(|volume| *volume <= 1_048_576)?;
        let solid = match solid {
            "auto" => None,
            "on" => Some(true),
            "off" => Some(false),
            _ => return None,
        };
        self.verify = verify.parse().ok()?;
        self.format = format;
        self.level = level;
        self.solid = solid;
        self.volume_mib = volume;
        Some(())
    }
}

fn add_paths(paths: &mut Vec<PathBuf>, values: Vec<PathBuf>) {
    for path in values {
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
}

pub(super) fn render_batch_sheet(
    ui: &mut egui::Ui,
    lang: Lang,
    output: Option<&Path>,
    request: &mut BatchRequest,
    begin_batch: &mut Option<BatchRequest>,
    close: &mut bool,
) {
    ui.heading(lang.text("Extrair em lote", "Batch extract", "Extraer en lote"));
    ui.label(lang.text(
        "Cada arquivo será extraído para sua própria pasta.",
        "Each archive will be extracted to its own folder.",
        "Cada archivo se extraerá en su propia carpeta.",
    ));
    egui::ScrollArea::vertical()
        .max_height(160.0)
        .show(ui, |ui| {
            for path in &request.paths {
                ui.add(egui::Label::new(file_name(path)).truncate())
                    .on_hover_text(path.display().to_string());
            }
        });
    ui.horizontal(|ui| {
        *close = ui
            .button(lang.text("Cancelar", "Cancel", "Cancelar"))
            .clicked();
        let title = lang.text(
            "Escolher pasta e extrair",
            "Choose folder and extract",
            "Elegir carpeta y extraer",
        );
        if chrome::primary_text(ui, title).clicked() {
            let mut picker = rfd::FileDialog::new().set_title(title);
            if let Some(parent) = output.or_else(|| request.paths.first()?.parent()) {
                picker = picker.set_directory(parent);
            }
            if let Some(destination) = picker.pick_folder() {
                request.destination = Some(destination);
                *begin_batch = Some(std::mem::replace(request, BatchRequest::new(Vec::new())));
            }
        }
    });
}

pub(super) fn render_batch_report_sheet(
    ui: &mut egui::Ui,
    lang: Lang,
    theme: Theme,
    status: &mut String,
    queue: &BatchQueue,
    close: &mut bool,
) {
    ui.heading(status.as_str());
    let completed = queue
        .results
        .iter()
        .filter(|(_, result)| result.is_ok())
        .count();
    let failed = queue
        .results
        .iter()
        .filter(|(_, result)| result.as_ref().is_err_and(|error| !error.canceled))
        .count();
    ui.label(format!(
        "{} {}/{} · {} {}",
        lang.text("Extraídos", "Extracted", "Extraídos"),
        completed,
        queue.total,
        lang.text("Com erro", "Failed", "Con error"),
        failed
    ));
    egui::ScrollArea::vertical()
        .max_height(235.0)
        .show(ui, |ui| {
            for (path, result) in &queue.results {
                ui.add(egui::Label::new(RichText::new(file_name(path)).strong()).truncate());
                match result {
                    Ok(result) => {
                        let total = result.list_time + result.extract_time + result.publish_time;
                        ui.colored_label(
                            theme.success_color(ui.visuals()),
                            format!(
                                "{} · {:.2} s",
                                file_name(&result.destination),
                                total.as_secs_f64()
                            ),
                        );
                    }
                    Err(error) => {
                        let color = if error.canceled {
                            ui.visuals().weak_text_color()
                        } else {
                            ui.visuals().error_fg_color
                        };
                        ui.colored_label(color, lang.format_archive_error(error));
                    }
                }
                ui.add_space(5.0);
            }
        });
    ui.horizontal(|ui| {
        *close = ui.button(lang.text("Fechar", "Close", "Cerrar")).clicked();
        if ui
            .button(lang.text("Abrir pasta", "Open folder", "Abrir carpeta"))
            .clicked()
            && let Err(error) = platform::open(&queue.destination)
        {
            *status = error.to_string();
        }
    });
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_sources_sheet(
    ui: &mut egui::Ui,
    lang: Lang,
    archive: Option<&Arc<Archive>>,
    target_folder: &str,
    password: &Option<String>,
    form: &mut Sources,
    execute: &mut Option<(Task, Option<String>)>,
    close: &mut bool,
) {
    let title = if form.adding {
        lang.text(
            "Adicionar à raiz",
            "Add to archive root",
            "Añadir a la raíz",
        )
    } else {
        lang.text(
            "Criar arquivo compactado",
            "Create archive",
            "Crear archivo comprimido",
        )
    };
    ui.heading(title);
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        if ui
            .button(lang.text("Arquivos…", "Files…", "Archivos…"))
            .clicked()
            && let Some(paths) = rfd::FileDialog::new().set_title(title).pick_files()
        {
            add_paths(&mut form.paths, paths);
        }
        if ui
            .button(lang.text("Pastas…", "Folders…", "Carpetas…"))
            .clicked()
            && let Some(paths) = rfd::FileDialog::new().set_title(title).pick_folders()
        {
            add_paths(&mut form.paths, paths);
        }
    });
    ui.add_space(6.0);
    egui::ScrollArea::vertical()
        .max_height(115.0)
        .min_scrolled_height(72.0)
        .show(ui, |ui| {
            let mut remove = None;
            for (id, path) in form.paths.iter().enumerate() {
                ui.horizontal(|ui| {
                    if ui
                        .small_button("×")
                        .on_hover_text(lang.text("Remover item", "Remove item", "Quitar elemento"))
                        .clicked()
                    {
                        remove = Some(id);
                    }
                    ui.add(egui::Label::new(file_name(path)).truncate())
                        .on_hover_text(path.display().to_string());
                });
            }
            if let Some(id) = remove {
                form.paths.remove(id);
            }
            if form.paths.is_empty() {
                ui.label(
                    RichText::new(lang.text(
                        "Selecione arquivos ou pastas",
                        "Choose files or folders",
                        "Elige archivos o carpetas",
                    ))
                    .color(ui.visuals().weak_text_color()),
                );
            }
        });
    if !form.adding {
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(lang.text("Formato", "Format", "Formato"));
            egui::ComboBox::from_id_salt("archive-format")
                .selected_text(FORMATS[form.format].label)
                .show_ui(ui, |ui| {
                    for (index, format) in FORMATS.iter().enumerate() {
                        ui.selectable_value(&mut form.format, index, format.label);
                    }
                });
            if FORMATS[form.format].compression() {
                let levels = [
                    (1, lang.text("Rápida", "Fast", "Rápida")),
                    (5, "Normal"),
                    (9, lang.text("Máxima", "Maximum", "Máxima")),
                ];
                let current = levels
                    .iter()
                    .find(|(level, _)| *level == form.level)
                    .map(|(_, name)| *name)
                    .unwrap_or("Normal");
                egui::ComboBox::from_id_salt("compression-level")
                    .selected_text(current)
                    .show_ui(ui, |ui| {
                        for (level, text) in levels {
                            ui.selectable_value(&mut form.level, level, text);
                        }
                    });
            }
        });
        if FORMATS[form.format].password() {
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut form.password)
                        .password(true)
                        .desired_width(210.0)
                        .hint_text(lang.text(
                            "Senha opcional",
                            "Optional password",
                            "Contraseña opcional",
                        )),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut form.again)
                        .password(true)
                        .desired_width(210.0)
                        .hint_text(lang.text(
                            "Confirmar senha",
                            "Confirm password",
                            "Confirmar contraseña",
                        )),
                );
            });
            if FORMATS[form.format].kind == "7z" && !form.password.is_empty() {
                ui.checkbox(
                    &mut form.headers,
                    lang.text(
                        "Criptografar os nomes",
                        "Encrypt file names",
                        "Cifrar nombres de archivo",
                    ),
                );
            }
        }
    }
    if !form.adding {
        ui.collapsing(
            lang.text("Opções avançadas", "Advanced options", "Opciones avanzadas"),
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .button(lang.text("ZIP rápido", "Fast ZIP", "ZIP rápido"))
                        .clicked()
                    {
                        form.format = 0;
                        form.level = 1;
                        form.solid = None;
                        form.volume_mib = 0;
                    }
                    if ui
                        .button(lang.text("7z compacto", "Compact 7z", "7z compacto"))
                        .clicked()
                    {
                        form.format = 1;
                        form.level = 9;
                        form.solid = Some(true);
                        form.volume_mib = 0;
                    }
                    if ui
                        .button(lang.text("Salvar perfil", "Save profile", "Guardar perfil"))
                        .clicked()
                    {
                        form.profile_status = Some(form.save_profile().is_some());
                    }
                    if ui
                        .button(lang.text("Carregar perfil", "Load profile", "Cargar perfil"))
                        .clicked()
                    {
                        form.profile_status = Some(form.load_profile().is_some());
                    }
                });
                if let Some(ok) = form.profile_status {
                    ui.label(if ok {
                        lang.text(
                            "Perfil aplicado ao comando.",
                            "Profile action completed.",
                            "Acción del perfil completada.",
                        )
                    } else {
                        lang.text(
                            "Não foi possível acessar o perfil.",
                            "Could not access the profile.",
                            "No se pudo acceder al perfil.",
                        )
                    });
                }
                ui.checkbox(
                    &mut form.verify,
                    lang.text(
                        "Testar após criar",
                        "Test after creating",
                        "Probar después de crear",
                    ),
                );
                if FORMATS[form.format].kind == "7z" {
                    let auto = lang.text("Automático", "Automatic", "Automático");
                    let on = lang.text("Ligado", "On", "Activado");
                    let off = lang.text("Desligado", "Off", "Desactivado");
                    egui::ComboBox::from_id_salt("solid-mode")
                        .selected_text(if let Some(solid) = form.solid {
                            if solid { on } else { off }
                        } else {
                            auto
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut form.solid, None, auto);
                            ui.selectable_value(&mut form.solid, Some(true), on);
                            ui.selectable_value(&mut form.solid, Some(false), off);
                        });
                    ui.label(lang.text("Modo sólido (7z)", "Solid mode (7z)", "Modo sólido (7z)"));
                }
                if matches!(FORMATS[form.format].kind, "zip" | "7z") {
                    ui.horizontal(|ui| {
                        ui.label(lang.text(
                            "Tamanho do volume",
                            "Volume size",
                            "Tamaño del volumen",
                        ));
                        ui.add(
                            egui::DragValue::new(&mut form.volume_mib)
                                .range(0..=1_048_576)
                                .suffix(" MiB"),
                        );
                        ui.label(lang.text(
                            "0 para arquivo único",
                            "0 for a single file",
                            "0 para un solo archivo",
                        ));
                    });
                } else {
                    form.volume_mib = 0;
                }
            },
        );
    }
    let mismatch = !form.adding && FORMATS[form.format].password() && form.password != form.again;
    if mismatch {
        ui.label(lang.text(
            "As senhas precisam ser iguais",
            "Passwords must match",
            "Las contraseñas deben coincidir",
        ));
    }
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        *close = ui
            .button(lang.text("Cancelar", "Cancel", "Cancelar"))
            .clicked();
        let button = if form.adding {
            lang.text("Adicionar", "Add", "Añadir")
        } else {
            lang.text(
                "Escolher destino…",
                "Choose destination…",
                "Elegir destino…",
            )
        };
        if ui
            .add_enabled_ui(!form.paths.is_empty() && !mismatch, |ui| {
                chrome::primary_text(ui, button)
            })
            .inner
            .clicked()
        {
            if form.adding {
                if let Some(archive) = archive.cloned() {
                    *execute = Some((
                        Task::Add {
                            archive,
                            sources: form.paths.clone(),
                            folder: target_folder.to_owned(),
                        },
                        password.clone(),
                    ));
                }
            } else {
                let format = FORMATS[form.format];
                let title = lang.text(
                    "Salvar arquivo compactado",
                    "Save archive",
                    "Guardar archivo comprimido",
                );
                let stem = if let [source] = form.paths.as_slice() {
                    source
                        .file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned()
                } else {
                    "archive".to_owned()
                };
                let proposed = format!("{stem}.{}", format.suffix);
                let mut picker = rfd::FileDialog::new()
                    .set_title(title)
                    .set_file_name(&proposed)
                    .add_filter(format.label, &[format.suffix]);
                if let Some(parent) = form.paths.first().and_then(|path| path.parent()) {
                    picker = picker.set_directory(parent);
                }
                if let Some(mut path) = picker.save_file() {
                    if !file_name(&path)
                        .to_ascii_lowercase()
                        .ends_with(&format!(".{}", format.suffix))
                    {
                        let name = format!("{}.{}", file_name(&path), format.suffix);
                        path.set_file_name(name);
                    }
                    let secret = (format.password() && !form.password.is_empty())
                        .then(|| std::mem::take(&mut form.password));
                    form.again.clear();
                    *execute = Some((
                        Task::Create {
                            path,
                            form: form.clone(),
                        },
                        secret,
                    ));
                }
            }
        }
    });
}
