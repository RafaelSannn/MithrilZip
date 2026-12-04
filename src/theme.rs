use crate::i18n::{Lang, settings_dir};
use eframe::egui::{self, Color32, Stroke, Vec2};
use std::fs;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
    Dracula,
    Nord,
}

impl Theme {
    pub const ALL: [Self; 5] = [
        Self::System,
        Self::Light,
        Self::Dark,
        Self::Dracula,
        Self::Nord,
    ];

    pub fn label(self, lang: Lang) -> &'static str {
        match self {
            Self::System => lang.text("Do sistema", "System", "Del sistema"),
            Self::Light => lang.text("Claro", "Light", "Claro"),
            Self::Dark => lang.text("Escuro", "Dark", "Oscuro"),
            Self::Dracula => "Dracula",
            Self::Nord => "Nord",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
            Self::Dracula => "dracula",
            Self::Nord => "nord",
        }
    }

    pub fn load() -> Self {
        settings_dir()
            .and_then(|root| fs::read_to_string(root.join("theme")).ok())
            .and_then(|value| {
                Self::ALL
                    .into_iter()
                    .find(|theme| theme.key() == value.trim())
            })
            .unwrap_or_default()
    }

    pub fn save(self) {
        if let Some(root) = settings_dir()
            && fs::create_dir_all(&root).is_ok()
        {
            let _ = fs::write(root.join("theme"), self.key());
        }
    }

    pub fn apply(self, ctx: &egui::Context) {
        use egui::{Theme as EguiTheme, ThemePreference};
        ctx.set_visuals_of(EguiTheme::Light, visuals(Self::Light));
        ctx.set_visuals_of(
            EguiTheme::Dark,
            visuals(match self {
                Self::Dracula | Self::Nord => self,
                _ => Self::Dark,
            }),
        );
        ctx.set_theme(match self {
            Self::System => ThemePreference::System,
            Self::Light => ThemePreference::Light,
            _ => ThemePreference::Dark,
        });
        ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(match self {
            Self::System => egui::SystemTheme::SystemDefault,
            Self::Light => egui::SystemTheme::Light,
            _ => egui::SystemTheme::Dark,
        }));
        ctx.global_style_mut(|style| {
            style.spacing.item_spacing = Vec2::new(8.0, 4.0);
            style.spacing.button_padding = Vec2::new(10.0, 5.0);
        });
    }
}

fn rgb(hex: u32) -> Color32 {
    let [_, r, g, b] = hex.to_be_bytes();
    Color32::from_rgb(r, g, b)
}

fn visuals(theme: Theme) -> egui::Visuals {
    let dark = theme != Theme::Light;
    let (background, panel, control, border, text, muted, accent, selection, hover) = match theme {
        Theme::Light => (
            0xf2f7f5, 0xffffff, 0xe4eeea, 0x9eb4aa, 0x192e26, 0x435e52, 0x175943, 0xc9e7d9,
            0xd6e8e0,
        ),
        Theme::Dracula => (
            0x20212b, 0x282a36, 0x343746, 0x595d72, 0xf8f8f2, 0xc8cae0, 0xbd93f9, 0x413354,
            0x46475d,
        ),
        Theme::Nord => (
            0x252a34, 0x2e3440, 0x3b4252, 0x616e86, 0xeceff4, 0xc6d0e0, 0x88c0d0, 0x364454,
            0x4c566a,
        ),
        _ => (
            0x101619, 0x171f23, 0x1f2b2f, 0x51646a, 0xeef5f4, 0xabbcbe, 0xa5e6c9, 0x27443d,
            0x334b48,
        ),
    };
    let mut style = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    style.panel_fill = rgb(background);
    style.window_fill = rgb(panel);
    style.window_stroke.color = rgb(border);
    style.window_corner_radius = 12.into();
    style.menu_corner_radius = 9.into();
    style.extreme_bg_color = rgb(background);
    style.faint_bg_color = rgb(control);
    style.override_text_color = Some(rgb(text));
    style.weak_text_color = Some(rgb(muted));
    style.hyperlink_color = rgb(accent);
    style.selection.bg_fill = rgb(selection);
    style.selection.stroke = Stroke::new(1.0_f32, rgb(text));
    for (widget, fill) in [
        (&mut style.widgets.inactive, control),
        (&mut style.widgets.hovered, hover),
        (&mut style.widgets.active, selection),
        (&mut style.widgets.open, hover),
    ] {
        widget.bg_fill = rgb(fill);
        widget.weak_bg_fill = rgb(fill);
        widget.bg_stroke = Stroke::new(1.0_f32, rgb(border));
        widget.fg_stroke.color = rgb(text);
    }
    style
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_theme_keeps_the_app_palette_in_light_mode() {
        let ctx = egui::Context::default();
        Theme::System.apply(&ctx);
        for theme in [egui::Theme::Dark, egui::Theme::Light] {
            let input = egui::RawInput {
                system_theme: Some(theme),
                ..Default::default()
            };
            let _ = ctx.run_ui(input, |ui| {
                assert_eq!(ui.visuals().dark_mode, theme == egui::Theme::Dark);
                let expected = if theme == egui::Theme::Dark {
                    Theme::Dark
                } else {
                    Theme::Light
                };
                assert_eq!(ui.visuals().panel_fill, visuals(expected).panel_fill);
                assert_eq!(ui.visuals().text_color(), visuals(expected).text_color());
            });
        }
    }

    fn luminance(color: Color32) -> f32 {
        let [r, g, b, _] = color.to_array().map(|byte| {
            let v = f32::from(byte) / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    #[test]
    fn text_is_readable_in_each_palette() {
        for theme in [Theme::Light, Theme::Dark, Theme::Dracula, Theme::Nord] {
            let style = visuals(theme);
            for background in [
                style.panel_fill,
                style.window_fill,
                style.faint_bg_color,
                style.selection.bg_fill,
            ] {
                for text in [
                    style.text_color(),
                    style.weak_text_color(),
                    style.hyperlink_color,
                ] {
                    let a = luminance(text) + 0.05;
                    let b = luminance(background) + 0.05;
                    assert!(
                        a.max(b) / a.min(b) >= 4.5,
                        "{} {text:?} on {background:?}",
                        theme.key()
                    );
                }
            }
        }
    }
}
