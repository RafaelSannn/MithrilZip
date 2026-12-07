#[cfg(windows)]
use crate::platform;
use crate::{
    associations::{self, AssociationStatus, FORMAT_SPECS, FormatGroup},
    chrome,
    i18n::Lang,
    theme::Theme,
};
use eframe::egui::{self, RichText};
use std::collections::BTreeSet;

pub(in crate::desktop) struct AssociationsDialog {
    pub(in crate::desktop) selected: BTreeSet<String>,
    pub(in crate::desktop) statuses: Vec<(&'static str, AssociationStatus)>,
    pub(in crate::desktop) pending_confirm: Vec<&'static str>,
    pub(in crate::desktop) feedback: Option<String>,
    pub(in crate::desktop) error: Option<String>,
    pub(in crate::desktop) was_focused: bool,
    #[cfg(target_os = "linux")]
    pub(in crate::desktop) dolphin_available: bool,
    #[cfg(target_os = "linux")]
    pub(in crate::desktop) dolphin_installed: bool,
}

impl AssociationsDialog {
    pub(in crate::desktop) fn open(focused: bool) -> Self {
        let (statuses, error) = match associations::query_statuses() {
            Ok(list) => (list, None),
            Err(err) => (Vec::new(), Some(err.to_string())),
        };
        let selected = statuses
            .iter()
            .filter(|(_, status)| {
                matches!(
                    status,
                    AssociationStatus::Default | AssociationStatus::Registered
                )
            })
            .map(|(ext, _)| (*ext).to_owned())
            .collect();
        let pending_confirm = statuses
            .iter()
            .filter_map(|(ext, status)| (*status == AssociationStatus::Registered).then_some(*ext))
            .collect();
        Self {
            selected,
            statuses,
            pending_confirm,
            feedback: None,
            error,
            was_focused: focused,
            #[cfg(target_os = "linux")]
            dolphin_available: associations::dolphin_kio_available(),
            #[cfg(target_os = "linux")]
            dolphin_installed: associations::dolphin_service_menu_installed(),
        }
    }

    pub(in crate::desktop) fn status_of(&self, extension: &str) -> AssociationStatus {
        self.statuses
            .iter()
            .find(|(ext, _)| *ext == extension)
            .map_or(
                if associations::is_supported_platform() {
                    AssociationStatus::Unassociated
                } else {
                    AssociationStatus::UnsupportedPlatform
                },
                |(_, status)| *status,
            )
    }

    pub(in crate::desktop) fn refresh(&mut self) {
        match associations::query_statuses() {
            Ok(list) => {
                self.pending_confirm = list
                    .iter()
                    .filter_map(|(ext, status)| {
                        (self.selected.contains(*ext) && *status == AssociationStatus::Registered)
                            .then_some(*ext)
                    })
                    .collect();
                self.statuses = list;
                self.error = None;
                #[cfg(target_os = "linux")]
                {
                    self.dolphin_installed = associations::dolphin_service_menu_installed();
                }
            }
            Err(err) => self.error = Some(err.to_string()),
        }
    }
}

pub(super) fn render_associations_sheet(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    lang: Lang,
    theme: Theme,
    status: &mut String,
    state: &mut AssociationsDialog,
    close: &mut bool,
) {
    let focused = ctx.input(|input| input.focused);
    if !state.was_focused && focused {
        state.refresh();
    }
    state.was_focused = focused;

    ui.set_width(660.0);
    ui.heading(lang.assoc_title());
    ui.label(RichText::new(lang.assoc_subtitle()).color(ui.visuals().weak_text_color()));
    ui.add_space(6.0);
    let supported = associations::is_supported_platform();
    ui.horizontal_wrapped(|ui| {
        if ui.button(lang.assoc_most_used()).clicked() {
            state.selected = associations::most_used_extensions();
        }
        if ui.button(lang.assoc_select_all()).clicked() {
            state.selected = associations::all_extensions();
        }
        if ui.button(lang.assoc_deselect_all()).clicked() {
            state.selected.clear();
        }
        if ui.button(lang.assoc_refresh()).clicked() {
            state.refresh();
        }
    });
    ui.add_space(4.0);
    if !supported {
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
                ui.label(lang.assoc_unsupported_platform());
            });
        ui.add_space(4.0);
    }

    let modal_budget = (ctx.content_rect().height() - 104.0).max(260.0);
    let mut reserved = 172.0;
    if !supported {
        reserved += 52.0;
    }
    if !state.pending_confirm.is_empty() {
        reserved += 116.0;
    }
    #[cfg(target_os = "linux")]
    {
        reserved += 58.0;
    }
    if state.error.is_some() || state.feedback.is_some() {
        reserved += 28.0;
    }
    let scroll_height = (modal_budget - reserved).clamp(135.0, 310.0);
    egui::ScrollArea::vertical()
        .id_salt("associations-grid-scroll")
        .max_height(scroll_height)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for group in FormatGroup::ALL {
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
                            RichText::new(group.label(lang))
                                .strong()
                                .color(ui.visuals().hyperlink_color),
                        );
                        ui.add_space(4.0);
                        egui::Grid::new(format!("assoc-group-{group:?}"))
                            .num_columns(3)
                            .spacing([14.0, 6.0])
                            .show(ui, |ui| {
                                let items: Vec<_> = FORMAT_SPECS
                                    .iter()
                                    .filter(|spec| spec.group == group)
                                    .collect();
                                for (idx, spec) in items.iter().enumerate() {
                                    ui.horizontal(|ui| {
                                        let mut checked = state.selected.contains(spec.extension);
                                        if ui.checkbox(&mut checked, spec.extension).changed() {
                                            if checked {
                                                state.selected.insert(spec.extension.into());
                                            } else {
                                                state.selected.remove(spec.extension);
                                            }
                                        }
                                        match state.status_of(spec.extension) {
                                            AssociationStatus::Default => {
                                                let fg = theme.success_color(ui.visuals());
                                                egui::Frame::new()
                                                    .fill(fg.linear_multiply(0.18))
                                                    .corner_radius(7)
                                                    .inner_margin(egui::Margin::symmetric(6, 1))
                                                    .show(ui, |ui| {
                                                        ui.label(
                                                            RichText::new(
                                                                lang.assoc_status_default(),
                                                            )
                                                            .small()
                                                            .strong()
                                                            .color(fg),
                                                        );
                                                    });
                                            }
                                            AssociationStatus::Registered => {
                                                let fg = ui.visuals().warn_fg_color;
                                                egui::Frame::new()
                                                    .fill(fg.linear_multiply(0.18))
                                                    .corner_radius(7)
                                                    .inner_margin(egui::Margin::symmetric(6, 1))
                                                    .show(ui, |ui| {
                                                        ui.label(
                                                            RichText::new(
                                                                lang.assoc_badge_registered(),
                                                            )
                                                            .small()
                                                            .strong()
                                                            .color(fg),
                                                        );
                                                    })
                                                    .response
                                                    .on_hover_text(lang.assoc_status_registered());
                                            }
                                            AssociationStatus::Unassociated
                                            | AssociationStatus::UnsupportedPlatform => {
                                                ui.label(
                                                    RichText::new("–")
                                                        .small()
                                                        .color(ui.visuals().weak_text_color()),
                                                )
                                                .on_hover_text(lang.assoc_status_unassociated());
                                            }
                                        }
                                    });
                                    if (idx + 1) % 3 == 0 {
                                        ui.end_row();
                                    }
                                }
                            });
                    });
                ui.add_space(6.0);
            }
        });

    #[cfg(windows)]
    if !state.pending_confirm.is_empty() {
        ui.add_space(4.0);
        egui::Frame::new()
            .fill(ui.visuals().selection.bg_fill)
            .stroke(egui::Stroke::new(1.0_f32, ui.visuals().hyperlink_color))
            .corner_radius(10)
            .inner_margin(egui::Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(lang.assoc_confirm_banner());
                ui.label(
                    RichText::new(state.pending_confirm.join(", "))
                        .small()
                        .strong(),
                );
                ui.add_space(4.0);
                if chrome::primary_text(ui, lang.assoc_confirm_button()).clicked()
                    && let Err(err) = platform::open_file_associations()
                {
                    state.error = Some(err.to_string());
                }
            });
    }

    #[cfg(target_os = "linux")]
    {
        ui.add_space(4.0);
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
                ui.horizontal_wrapped(|ui| {
                    if ui.button(lang.assoc_dolphin_button()).clicked() {
                        match associations::install_dolphin_service_menu() {
                            Ok(_) => {
                                state.dolphin_installed = true;
                                state.error = None;
                                state.feedback = Some(lang.assoc_dolphin_installed().into());
                                *status = lang.assoc_dolphin_installed().into();
                            }
                            Err(err) => {
                                state.feedback = None;
                                state.error = Some(err.to_string());
                            }
                        }
                    }
                    if state.dolphin_installed {
                        let fg = theme.success_color(ui.visuals());
                        egui::Frame::new()
                            .fill(fg.linear_multiply(0.18))
                            .corner_radius(7)
                            .inner_margin(egui::Margin::symmetric(6, 1))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(lang.text("Instalado", "Installed", "Instalado"))
                                        .small()
                                        .strong()
                                        .color(fg),
                                );
                            });
                    } else if state.dolphin_available {
                        ui.label(
                            RichText::new("KDE Dolphin")
                                .small()
                                .color(ui.visuals().hyperlink_color),
                        );
                    }
                });
                ui.label(
                    RichText::new(lang.assoc_dolphin_hint())
                        .small()
                        .color(ui.visuals().weak_text_color()),
                );
            });
    }

    if let Some(error) = &state.error {
        ui.add_space(4.0);
        ui.colored_label(ui.visuals().error_fg_color, error);
    } else if let Some(feedback) = &state.feedback {
        ui.add_space(4.0);
        ui.colored_label(theme.success_color(ui.visuals()), feedback);
    }

    ui.add_space(6.0);
    ui.separator();
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        *close = ui.button(lang.text("Fechar", "Close", "Cerrar")).clicked();
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add_enabled_ui(supported, |ui| chrome::primary_text(ui, lang.assoc_apply()))
                .inner
                .clicked()
            {
                match associations::apply_selections(&state.selected, lang) {
                    Ok(report) => {
                        state.statuses = report.statuses;
                        state.pending_confirm = report.needs_windows_confirm;
                        state.error = None;
                        state.feedback = Some(lang.assoc_applied_ok().into());
                        *status = lang.assoc_applied_ok().into();
                    }
                    Err(err) => {
                        state.feedback = None;
                        state.error = Some(err.to_string());
                    }
                }
            }
        });
    });
}
