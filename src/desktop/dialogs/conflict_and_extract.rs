use super::super::{
    Desktop, file_name,
    tasks::{ConflictPolicy, PendingPublish, PostExtractOptions, Task},
};
use crate::{chrome, i18n::Lang, platform};
use eframe::egui::{self, Key, RichText};
use mithrilzip::archive::{self, Archive, Error};
use mithrilzip::batch::extraction_name;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

pub(in crate::desktop) struct ExtractDialog {
    pub(in crate::desktop) archive: Arc<Archive>,
    pub(in crate::desktop) ids: Option<Vec<usize>>,
    pub(in crate::desktop) destination: PathBuf,
    pub(in crate::desktop) smart_subfolder: bool,
    pub(in crate::desktop) post: PostExtractOptions,
}

pub(in crate::desktop) enum ConflictKind {
    Extract(PendingPublish),
    Batch {
        source: PathBuf,
        destination_dir: PathBuf,
        original_name: String,
    },
}

pub(in crate::desktop) struct ConflictDialog {
    pub(in crate::desktop) kind: ConflictKind,
    pub(in crate::desktop) rename_input: String,
    pub(in crate::desktop) apply_to_all: bool,
    pub(in crate::desktop) error: Option<String>,
}

impl ConflictDialog {
    pub(in crate::desktop) fn new_extract(pending: PendingPublish) -> Self {
        let (dir, name, is_dir) = pending
            .items
            .front()
            .map(|item| {
                (
                    item.destination_dir.as_path(),
                    item.original_name.as_str(),
                    item.is_dir,
                )
            })
            .unwrap_or((Path::new("."), "", false));
        let rename_input = platform::suggest_unique_name(dir, name, is_dir);
        Self {
            kind: ConflictKind::Extract(pending),
            rename_input,
            apply_to_all: false,
            error: None,
        }
    }

    pub(in crate::desktop) fn new_batch(
        source: PathBuf,
        destination_dir: PathBuf,
        original_name: String,
    ) -> Self {
        let rename_input = platform::suggest_unique_name(&destination_dir, &original_name, true);
        Self {
            kind: ConflictKind::Batch {
                source,
                destination_dir,
                original_name,
            },
            rename_input,
            apply_to_all: false,
            error: None,
        }
    }

    pub(in crate::desktop) fn current_info(&self) -> (&Path, &str, bool, bool) {
        match &self.kind {
            ConflictKind::Extract(pending) => {
                let item = pending.items.front().expect("colliding item");
                (
                    &item.destination_dir,
                    &item.original_name,
                    item.is_dir,
                    pending.items.len() > 1,
                )
            }
            ConflictKind::Batch {
                destination_dir,
                original_name,
                ..
            } => (destination_dir, original_name, true, true),
        }
    }
}

pub(super) enum ConflictChoice {
    Rename(String),
    AutoRename,
    Overwrite,
    Skip,
    Cancel,
}

pub(super) fn render_conflict_sheet(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    lang: Lang,
    dialog: &mut ConflictDialog,
    conflict_choice: &mut Option<(ConflictChoice, bool)>,
) {
    ui.set_width(510.0);
    let (dest_dir, orig_name, _is_dir, has_more) = dialog.current_info();
    let dest_dir = dest_dir.to_path_buf();
    let conflicting_path = dest_dir.join(orig_name);
    ui.heading(lang.conflict_title());
    ui.label(RichText::new(lang.conflict_subtitle()).color(ui.visuals().weak_text_color()));
    ui.add_space(6.0);
    egui::Frame::new()
        .fill(ui.visuals().faint_bg_color)
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(
                egui::Label::new(RichText::new(conflicting_path.display().to_string()).strong())
                    .truncate(),
            );
        });
    ui.add_space(8.0);
    ui.label(lang.conflict_rename_label());
    let edit =
        ui.add(egui::TextEdit::singleline(&mut dialog.rename_input).desired_width(f32::INFINITY));
    let candidate = dialog.rename_input.clone();
    let validation = if platform::validate_entry_name(&candidate).is_err() {
        Err(lang.conflict_invalid_name())
    } else if std::fs::symlink_metadata(dest_dir.join(&candidate)).is_ok() {
        Err(lang.conflict_exists_error())
    } else {
        Ok(())
    };
    if let Err(msg) = validation {
        ui.colored_label(ui.visuals().error_fg_color, msg);
    } else if let Some(err) = &dialog.error {
        ui.colored_label(ui.visuals().error_fg_color, err);
    }
    if has_more {
        ui.add_space(4.0);
        ui.checkbox(&mut dialog.apply_to_all, lang.conflict_apply_all());
    }
    ui.add_space(8.0);
    ui.separator();
    ui.add_space(4.0);
    let apply_all = dialog.apply_to_all;
    let enter_rename =
        edit.lost_focus() && ctx.input(|input| input.key_pressed(Key::Enter)) && validation.is_ok();
    ui.horizontal_wrapped(|ui| {
        if ui
            .button(lang.text("Cancelar", "Cancel", "Cancelar"))
            .clicked()
        {
            *conflict_choice = Some((ConflictChoice::Cancel, false));
        }
        if has_more && ui.button(lang.conflict_skip()).clicked() {
            *conflict_choice = Some((ConflictChoice::Skip, apply_all));
        }
        if ui.button(lang.conflict_overwrite()).clicked() {
            *conflict_choice = Some((ConflictChoice::Overwrite, apply_all));
        }
        if ui.button(lang.conflict_auto_rename()).clicked() {
            *conflict_choice = Some((ConflictChoice::AutoRename, apply_all));
        }
        if ui
            .add_enabled_ui(validation.is_ok(), |ui| {
                chrome::primary_text(ui, lang.conflict_rename())
            })
            .inner
            .clicked()
            || enter_rename
        {
            *conflict_choice = Some((ConflictChoice::Rename(candidate), apply_all));
        }
    });
}

pub(super) fn render_extract_options_sheet(
    ui: &mut egui::Ui,
    lang: Lang,
    password: &Option<String>,
    dialog: &mut ExtractDialog,
    execute: &mut Option<(Task, Option<String>)>,
    close: &mut bool,
) {
    ui.set_min_width(430.0);
    ui.heading(lang.extract_options_title());
    ui.add_space(4.0);
    ui.label(RichText::new(file_name(&dialog.archive.path)).color(ui.visuals().weak_text_color()));
    ui.add_space(8.0);
    ui.label(lang.extract_destination_label());
    ui.horizontal(|ui| {
        ui.add(egui::Label::new(dialog.destination.display().to_string()).truncate())
            .on_hover_text(dialog.destination.display().to_string());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button(lang.extract_choose_folder()).clicked()
                && let Some(chosen) = rfd::FileDialog::new()
                    .set_title(lang.extract_destination_label())
                    .set_directory(&dialog.destination)
                    .pick_folder()
            {
                dialog.destination = chosen;
            }
        });
    });
    ui.add_space(8.0);
    if dialog.ids.is_none() {
        ui.checkbox(&mut dialog.smart_subfolder, lang.extract_smart_mode());
    }
    ui.checkbox(
        &mut dialog.post.open_destination,
        lang.extract_open_destination(),
    );
    ui.add_enabled(
        dialog.ids.is_none(),
        egui::Checkbox::new(&mut dialog.post.trash_archive, lang.extract_trash_archive()),
    );
    ui.add_space(12.0);
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let can_extract = dialog.destination.is_dir();
        if ui
            .add_enabled(can_extract, |ui: &mut egui::Ui| {
                chrome::primary_text(ui, lang.extract_action())
            })
            .clicked()
        {
            let auto_folder = dialog.ids.is_none()
                && dialog.smart_subfolder
                && dialog.archive.smart_needs_subfolder();
            let to = if auto_folder {
                dialog
                    .destination
                    .join(extraction_name(&dialog.archive.path))
            } else {
                dialog.destination.clone()
            };
            let mut post = dialog.post;
            if dialog.ids.is_some() {
                post.trash_archive = false;
            }
            *execute = Some((
                Task::Extract {
                    archive: dialog.archive.clone(),
                    ids: dialog.ids.clone(),
                    to,
                    folder: auto_folder,
                    post,
                },
                password.clone(),
            ));
            *close = true;
        }
        if ui
            .button(lang.text("Cancelar", "Cancel", "Cancelar"))
            .clicked()
        {
            *close = true;
        }
    });
}

impl Desktop {
    pub(super) fn apply_conflict_choice(
        &mut self,
        ctx: &egui::Context,
        lang: Lang,
        sheet: super::Sheet,
        choice: ConflictChoice,
        apply_all: bool,
    ) {
        use super::Sheet;
        if let Sheet::Conflict(dialog) = sheet {
            match dialog.kind {
                ConflictKind::Extract(mut pending) => match choice {
                    ConflictChoice::Cancel => {
                        let _ = self.fs_browser.reload();
                        self.status = self
                            .text(
                                "Operação cancelada",
                                "Operation canceled",
                                "Operación cancelada",
                            )
                            .into();
                    }
                    ConflictChoice::Rename(new_name) => {
                        if let Some(item) = pending.items.pop_front() {
                            let target = item.destination_dir.join(&new_name);
                            if let Err(err) = archive::move_new(&item.source, &target) {
                                self.error(err.into());
                                return;
                            }
                            if pending.items.is_empty()
                                && pending.output_folder
                                    == item.destination_dir.join(&item.original_name)
                            {
                                pending.output_folder = target;
                            }
                            pending.moved_any = true;
                        }
                        if apply_all {
                            pending.policy = Some(ConflictPolicy::AutoRename);
                        }
                        self.advance_pending_publish(ctx, pending);
                    }
                    ConflictChoice::AutoRename => {
                        if let Some(item) = pending.items.pop_front() {
                            let unique = platform::suggest_unique_name(
                                &item.destination_dir,
                                &item.original_name,
                                item.is_dir,
                            );
                            let target = item.destination_dir.join(&unique);
                            if let Err(err) = archive::move_new(&item.source, &target) {
                                self.error(err.into());
                                return;
                            }
                            if pending.items.is_empty()
                                && pending.output_folder
                                    == item.destination_dir.join(&item.original_name)
                            {
                                pending.output_folder = target;
                            }
                            pending.moved_any = true;
                        }
                        if apply_all {
                            pending.policy = Some(ConflictPolicy::AutoRename);
                        }
                        self.advance_pending_publish(ctx, pending);
                    }
                    ConflictChoice::Overwrite => {
                        if let Some(item) = pending.items.pop_front() {
                            let target = item.destination_dir.join(&item.original_name);
                            if let Err(err) = platform::replace_path(&item.source, &target) {
                                self.error(err);
                                return;
                            }
                            pending.moved_any = true;
                        }
                        if apply_all {
                            pending.policy = Some(ConflictPolicy::Overwrite);
                        }
                        self.advance_pending_publish(ctx, pending);
                    }
                    ConflictChoice::Skip => {
                        let _ = pending.items.pop_front();
                        if apply_all {
                            pending.policy = Some(ConflictPolicy::Skip);
                        }
                        self.advance_pending_publish(ctx, pending);
                    }
                },
                ConflictKind::Batch {
                    source,
                    destination_dir,
                    original_name,
                } => {
                    let threads = self.batch.as_ref().and_then(|q| q.threads);
                    match choice {
                        ConflictChoice::Cancel => {
                            if let Some(queue) = self.batch.as_mut() {
                                queue.canceled = true;
                            }
                            self.next_batch_item(ctx);
                        }
                        ConflictChoice::Rename(new_name) => {
                            if apply_all && let Some(queue) = self.batch.as_mut() {
                                queue.conflict_policy = Some(ConflictPolicy::AutoRename);
                            }
                            let target = destination_dir.join(new_name);
                            self.start(
                                ctx,
                                Task::BatchItem {
                                    source,
                                    destination: destination_dir,
                                    target_folder: Some(target),
                                    overwrite: false,
                                    threads,
                                },
                                None,
                            );
                        }
                        ConflictChoice::AutoRename => {
                            if apply_all && let Some(queue) = self.batch.as_mut() {
                                queue.conflict_policy = Some(ConflictPolicy::AutoRename);
                            }
                            let unique = platform::suggest_unique_name(
                                &destination_dir,
                                &original_name,
                                true,
                            );
                            self.start(
                                ctx,
                                Task::BatchItem {
                                    source,
                                    destination: destination_dir.clone(),
                                    target_folder: Some(destination_dir.join(unique)),
                                    overwrite: false,
                                    threads,
                                },
                                None,
                            );
                        }
                        ConflictChoice::Overwrite => {
                            if apply_all && let Some(queue) = self.batch.as_mut() {
                                queue.conflict_policy = Some(ConflictPolicy::Overwrite);
                            }
                            let target = destination_dir.join(original_name);
                            self.start(
                                ctx,
                                Task::BatchItem {
                                    source,
                                    destination: destination_dir,
                                    target_folder: Some(target),
                                    overwrite: true,
                                    threads,
                                },
                                None,
                            );
                        }
                        ConflictChoice::Skip => {
                            if let Some(queue) = self.batch.as_mut() {
                                if apply_all {
                                    queue.conflict_policy = Some(ConflictPolicy::Skip);
                                }
                                let skipped = Error::new(lang.text(
                                    "Pulado pelo usuário.",
                                    "Skipped by user.",
                                    "Omitido por el usuario.",
                                ));
                                queue.results.push((source, Err(skipped)));
                            }
                            self.next_batch_item(ctx);
                        }
                    }
                }
            }
        }
    }
}
