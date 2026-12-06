use crate::i18n::{Lang, settings_dir};
use eframe::egui::{self, Color32, Stroke, Vec2};
use std::fs;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FontScale {
    #[default]
    Normal,
    Large,
    ExtraLarge,
}

impl FontScale {
    pub const ALL: [Self; 3] = [Self::Normal, Self::Large, Self::ExtraLarge];

    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Large => "large",
            Self::ExtraLarge => "extra-large",
        }
    }

    pub(crate) fn from_key(key: &str) -> Option<Self> {
        let clean = key.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
        Self::ALL.into_iter().find(|scale| scale.key() == clean)
    }

    pub fn factor(self) -> f32 {
        match self {
            Self::Normal => 1.0,
            Self::Large => 1.15,
            Self::ExtraLarge => 1.30,
        }
    }

    pub fn size(self, base: f32) -> f32 {
        (base * self.factor()).round()
    }

    pub fn label(self, lang: Lang) -> &'static str {
        match self {
            Self::Normal => lang.font_normal(),
            Self::Large => lang.font_large(),
            Self::ExtraLarge => lang.font_extra_large(),
        }
    }

    pub fn load() -> Self {
        settings_dir()
            .and_then(|root| fs::read_to_string(root.join("font-scale")).ok())
            .and_then(|value| Self::from_key(&value))
            .unwrap_or_default()
    }

    pub fn save(self) {
        if let Some(root) = settings_dir()
            && fs::create_dir_all(&root).is_ok()
        {
            let _ = fs::write(root.join("font-scale"), self.key());
        }
    }

    pub fn apply(self, ctx: &egui::Context) {
        ctx.data_mut(|data| data.insert_temp(egui::Id::new("mithrilzip-font-scale"), self));
        let factor = self.factor();
        let base_styles = egui::Style::default().text_styles;
        ctx.all_styles_mut(|style| {
            for (text_style, base_font) in &base_styles {
                let mut font = base_font.clone();
                font.size = (base_font.size * factor * 2.0).round() * 0.5;
                style.text_styles.insert(text_style.clone(), font);
            }
        });
    }

    pub(crate) fn current(ui: &egui::Ui) -> Self {
        ui.ctx()
            .data(|data| data.get_temp::<Self>(egui::Id::new("mithrilzip-font-scale")))
            .unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
    Dracula,
    NordFrost,
    Mocha,
    SolarizedDark,
    CyberpunkProtanopia,
    ArcaneProtanopia,
    PaulTolMuted,
    LiquidGlass,
    LiquidGlassDark,
}

#[derive(Clone, Copy)]
pub(crate) struct Palette {
    pub base: u32,
    pub top: u32,
    pub depth: u32,
    pub card: u32,
    pub list: u32,
    pub control: u32,
    pub hover: u32,
    pub line: u32,
    pub text: u32,
    pub muted: u32,
    pub accent: u32,
    pub accent_end: u32,
    pub accent_ink: u32,
    pub selection: u32,
    pub selected_line: u32,
    pub success: u32,
    pub error: u32,
    pub warning: u32,
}

impl Theme {
    pub const ALL: [Self; 12] = [
        Self::System,
        Self::Light,
        Self::Dark,
        Self::Dracula,
        Self::NordFrost,
        Self::Mocha,
        Self::SolarizedDark,
        Self::CyberpunkProtanopia,
        Self::ArcaneProtanopia,
        Self::PaulTolMuted,
        Self::LiquidGlass,
        Self::LiquidGlassDark,
    ];

    pub fn label(self, lang: Lang) -> &'static str {
        match self {
            Self::System => lang.text("Do sistema", "System", "Del sistema"),
            Self::Light => lang.text("Claro", "Light", "Claro"),
            Self::Dark => lang.text("Escuro", "Dark", "Oscuro"),
            Self::Dracula => "Dracula",
            Self::NordFrost => lang.nord_frost(),
            Self::Mocha => "Catppuccin Mocha",
            Self::SolarizedDark => lang.solarized_dark(),
            Self::CyberpunkProtanopia => lang.cyberpunk_protanopia(),
            Self::ArcaneProtanopia => lang.arcane_protanopia(),
            Self::PaulTolMuted => lang.paul_tol_muted(),
            Self::LiquidGlass => lang.liquid_glass(),
            Self::LiquidGlassDark => lang.liquid_glass_dark(),
        }
    }

    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
            Self::Dracula => "dracula",
            Self::NordFrost => "nord-frost",
            Self::Mocha => "catppuccin-mocha",
            Self::SolarizedDark => "solarized-dark",
            Self::CyberpunkProtanopia => "cyberpunk-protanopia",
            Self::ArcaneProtanopia => "arcane-protanopia",
            Self::PaulTolMuted => "paul-tol-muted",
            Self::LiquidGlass => "liquid-glass",
            Self::LiquidGlassDark => "liquid-glass-dark",
        }
    }

    pub(crate) fn from_key(key: &str) -> Option<Self> {
        match key.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}') {
            "nord" => Some(Self::NordFrost),
            "okabe-ito-protanopia" => Some(Self::CyberpunkProtanopia),
            key => Self::ALL.into_iter().find(|theme| theme.key() == key),
        }
    }

    pub fn load() -> Self {
        settings_dir()
            .and_then(|root| fs::read_to_string(root.join("theme")).ok())
            .and_then(|value| Self::from_key(&value))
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
        ctx.data_mut(|data| data.insert_temp(egui::Id::new("mithrilzip-theme"), self));
        ctx.set_visuals_of(EguiTheme::Light, visuals(self.effective(false)));
        ctx.set_visuals_of(EguiTheme::Dark, visuals(self.effective(true)));
        ctx.set_theme(match self {
            Self::System => ThemePreference::System,
            Self::Light | Self::LiquidGlass => ThemePreference::Light,
            _ => ThemePreference::Dark,
        });
        ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(match self {
            Self::System => egui::SystemTheme::SystemDefault,
            Self::Light | Self::LiquidGlass => egui::SystemTheme::Light,
            _ => egui::SystemTheme::Dark,
        }));
        ctx.global_style_mut(|style| {
            style.spacing.item_spacing = Vec2::new(8.0, 4.0);
            style.spacing.button_padding = Vec2::new(10.0, 5.0);
        });
    }

    pub(crate) fn current(ui: &egui::Ui) -> Self {
        ui.ctx()
            .data(|data| data.get_temp::<Self>(egui::Id::new("mithrilzip-theme")))
            .unwrap_or_default()
            .effective(ui.visuals().dark_mode)
    }

    fn effective(self, dark: bool) -> Self {
        match (self, dark) {
            (Self::System, true) => Self::Dark,
            (Self::System, false) => Self::Light,
            (theme, _) => theme,
        }
    }

    pub fn success_color(self, visuals: &egui::Visuals) -> Color32 {
        rgb(self.effective(visuals.dark_mode).palette().success)
    }

    #[cfg(test)]
    pub(crate) fn heading_color(self) -> Color32 {
        rgb(self.palette().text)
    }

    pub(crate) fn link_color(self) -> Color32 {
        match self {
            Self::SolarizedDark => rgb(0x71c8f6),
            Self::CyberpunkProtanopia => rgb(0x33bbee),
            Self::ArcaneProtanopia => rgb(0x5cc8ff),
            Self::PaulTolMuted => rgb(0x88ccee),
            Self::LiquidGlass => rgb(0x04583f),
            Self::LiquidGlassDark => rgb(0xa0f0d3),
            _ => rgb(self.palette().accent),
        }
    }

    pub(crate) fn progress_colors(self) -> [Color32; 2] {
        let p = self.palette();
        match self {
            Self::LiquidGlass => [rgb(0x0d9488), rgb(0x15803d)],
            Self::SolarizedDark => [rgb(0x859900), rgb(p.success)],
            Self::CyberpunkProtanopia => [rgb(0x33bbee), rgb(0x86dcfa)],
            Self::ArcaneProtanopia => [rgb(0x4db8ff), rgb(0x5cc8ff)],
            Self::PaulTolMuted => [
                rgb(0x44aa99),
                rgb(0x117733).lerp_to_gamma(rgb(0x44aa99), 0.24),
            ],
            _ => [rgb(p.accent), rgb(p.accent_end)],
        }
    }

    pub(crate) fn is_glass(self) -> bool {
        matches!(self, Self::LiquidGlass | Self::LiquidGlassDark)
    }

    pub(crate) fn palette(self) -> Palette {
        match self {
            Self::Light => Palette {
                base: 0xf0f6f3,
                top: 0xe2f1e9,
                depth: 0xcde4dd,
                card: 0xf9fcfa,
                list: 0xffffff,
                control: 0xe2eee8,
                hover: 0xd2e8dc,
                line: 0xa1bcb1,
                text: 0x172e26,
                muted: 0x36564b,
                accent: 0x145e45,
                accent_end: 0x006057,
                accent_ink: 0xffffff,
                selection: 0xc7e9db,
                selected_line: 0x237257,
                success: 0x176441,
                error: 0xa12747,
                warning: 0x785014,
            },
            Self::Dark | Self::System => Palette {
                base: 0x10191c,
                top: 0x16302e,
                depth: 0x0a141a,
                card: 0x1a2b2d,
                list: 0x122023,
                control: 0x233736,
                hover: 0x304641,
                line: 0x46645e,
                text: 0xf1faf7,
                muted: 0xc5dad6,
                accent: 0xa5e6c9,
                accent_end: 0x6dcfc1,
                accent_ink: 0x0b2621,
                selection: 0x28453f,
                selected_line: 0x83d4b5,
                success: 0x96dfaa,
                error: 0xf29aab,
                warning: 0xf1cf88,
            },
            Self::Dracula => Palette {
                base: 0x20212b,
                top: 0x31263f,
                depth: 0x1a1b26,
                card: 0x282a36,
                list: 0x232431,
                control: 0x343746,
                hover: 0x46475d,
                line: 0x595d72,
                text: 0xf8f8f2,
                muted: 0xd8daee,
                accent: 0xbd93f9,
                accent_end: 0xff79c6,
                accent_ink: 0x221a2d,
                selection: 0x413354,
                selected_line: 0xbd93f9,
                success: 0x50fa7b,
                error: 0xff777c,
                warning: 0xf1fa8c,
            },
            Self::Mocha => Palette {
                base: 0x1e1e2e,
                top: 0x181825,
                depth: 0x11111b,
                card: 0x181825,
                list: 0x1e1e2e,
                control: 0x313244,
                hover: 0x45475a,
                line: 0x45475a,
                text: 0xdce3fb,
                muted: 0xc0c6df,
                accent: 0xcba6f7,
                accent_end: 0xb4befe,
                accent_ink: 0x11111b,
                selection: 0x313244,
                selected_line: 0xb4befe,
                success: 0xa6e3a1,
                error: 0xf38ba8,
                warning: 0xf9e2af,
            },
            Self::NordFrost => Palette {
                base: 0x242933,
                top: 0x2e3440,
                depth: 0x1f242d,
                card: 0x323946,
                list: 0x2e3440,
                control: 0x3b4252,
                hover: 0x5e6a82,
                line: 0x4c566a,
                text: 0xf2f4f8,
                muted: 0xdde3ed,
                accent: 0x88c0d0,
                accent_end: 0x81a1c1,
                accent_ink: 0x1f242d,
                selection: 0x3b4252,
                selected_line: 0x8fbcbb,
                success: 0xa3be8c,
                error: 0xbf616a,
                warning: 0xebcb8b,
            },
            Self::SolarizedDark => Palette {
                base: 0x002b36,
                top: 0x073642,
                depth: 0x00212b,
                card: 0x073642,
                list: 0x002b36,
                control: 0x0c4250,
                hover: 0x124552,
                line: 0x226677,
                // Solarized Base2-inspired foreground for crisp legibility on Base03/Base02.
                text: 0xeae4d3,
                muted: 0xc2cecc,
                accent: 0x268bd2,
                accent_end: 0x2aa198,
                accent_ink: 0x001016,
                selection: 0x0e4756,
                selected_line: 0x2aa198,
                success: 0xa8bc57,
                error: 0xfa8a85,
                warning: 0xe4b840,
            },
            Self::CyberpunkProtanopia => Palette {
                base: 0x101018,
                top: 0x101018,
                depth: 0x0c0e16,
                card: 0x181a28,
                list: 0x161824,
                control: 0x202436,
                hover: 0x29354d,
                line: 0x2d364d,
                text: 0xffffff,
                muted: 0xcfdceb,
                accent: 0x0077bb,
                accent_end: 0x33bbee,
                accent_ink: 0x101018,
                selection: 0x1a3145,
                selected_line: 0xffcc00,
                success: 0x33bbee,
                error: 0xe6a800,
                warning: 0xffcc00,
            },
            Self::ArcaneProtanopia => Palette {
                base: 0x111320,
                top: 0x0c0e18,
                depth: 0x0c0e18,
                card: 0x1e2338,
                list: 0x191d30,
                control: 0x272e47,
                hover: 0x303951,
                line: 0x3a4466,
                text: 0xf6f7fc,
                muted: 0xc8d1e6,
                accent: 0x1e6bb8,
                accent_end: 0x4db8ff,
                accent_ink: 0x0c0e18,
                selection: 0x243953,
                selected_line: 0xe6b84c,
                success: 0x5cc8ff,
                error: 0xe6b84c,
                warning: 0xffcc4d,
            },
            Self::PaulTolMuted => Palette {
                base: 0x151420,
                top: 0x100f18,
                depth: 0x100f18,
                card: 0x222036,
                list: 0x1d1b2c,
                control: 0x2b2842,
                hover: 0x35314d,
                line: 0x3e3a5c,
                text: 0xf2f4fa,
                muted: 0xcad0e3,
                accent: 0x332288,
                accent_end: 0x44aa99,
                accent_ink: 0x100f18,
                selection: 0x302848,
                selected_line: 0x88ccee,
                success: 0x44aa99,
                error: 0xe98ca0,
                warning: 0xddcc77,
            },
            Self::LiquidGlass => Palette {
                base: 0xeefaf5,
                top: 0xedf8f3,
                depth: 0xd8efe5,
                card: 0xf4fcf8,
                list: 0xe2f5ed,
                control: 0xe2f5ed,
                hover: 0x10b981,
                line: 0x0f4c3a,
                text: 0x0a221c,
                muted: 0x2f574b,
                accent: 0x059669,
                accent_end: 0x10b981,
                accent_ink: 0xffffff,
                selection: 0x10b981,
                selected_line: 0x059669,
                success: 0x15803d,
                error: 0xdc2626,
                warning: 0xb45309,
            },
            Self::LiquidGlassDark => Palette {
                base: 0x07110f,
                top: 0x0e201b,
                depth: 0x061410,
                card: 0x122923,
                list: 0x0d201a,
                control: 0x15342b,
                hover: 0x1b3e33,
                line: 0x365b4e,
                text: 0xf2fbf8,
                muted: 0xd0e8df,
                accent: 0x34d399,
                accent_end: 0x10b981,
                accent_ink: 0xeaf7f2,
                selection: 0x183a30,
                selected_line: 0x34d399,
                success: 0x4ade80,
                error: 0xf87171,
                warning: 0xfbbf24,
            },
        }
    }
}

pub(crate) fn rgb(hex: u32) -> Color32 {
    let [_, r, g, b] = hex.to_be_bytes();
    Color32::from_rgb(r, g, b)
}

fn visuals(theme: Theme) -> egui::Visuals {
    let palette = theme.palette();
    let layer = |hex, light, dark| {
        let color = rgb(hex);
        let alpha = match theme {
            Theme::LiquidGlass => light,
            Theme::LiquidGlassDark => dark,
            _ => return color,
        };
        Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
    };
    let mut style = if matches!(theme, Theme::Light | Theme::LiquidGlass) {
        egui::Visuals::light()
    } else {
        egui::Visuals::dark()
    };
    style.panel_fill = rgb(palette.base);
    style.window_fill = layer(palette.card, 214, 84);
    style.window_stroke.color = if theme == Theme::LiquidGlass {
        Color32::from_rgba_unmultiplied(15, 76, 58, 52)
    } else {
        rgb(palette.line)
    };
    style.window_corner_radius = 17.into();
    style.menu_corner_radius = 12.into();
    style.extreme_bg_color = layer(
        if theme == Theme::LiquidGlass {
            palette.control
        } else {
            palette.depth
        },
        170,
        75,
    );
    style.faint_bg_color = layer(
        if theme == Theme::LiquidGlass {
            palette.hover
        } else {
            palette.control
        },
        22,
        54,
    );
    style.override_text_color = Some(rgb(palette.text));
    style.weak_text_color = Some(rgb(palette.muted));
    style.hyperlink_color = theme.link_color();
    style.error_fg_color = rgb(palette.error);
    style.warn_fg_color = rgb(palette.warning);
    style.selection.bg_fill = layer(palette.selection, 36, 90);
    style.selection.stroke = Stroke::new(
        1.0_f32,
        if theme == Theme::LiquidGlass {
            Color32::from_rgba_unmultiplied(5, 150, 105, 115)
        } else {
            rgb(palette.selected_line)
        },
    );
    for (widget, fill, line, light, dark) in [
        (
            &mut style.widgets.inactive,
            palette.control,
            palette.line,
            155,
            60,
        ),
        (
            &mut style.widgets.hovered,
            palette.hover,
            palette.selected_line,
            32,
            79,
        ),
        (
            &mut style.widgets.active,
            palette.selection,
            palette.selected_line,
            48,
            92,
        ),
        (
            &mut style.widgets.open,
            palette.control,
            palette.line,
            185,
            79,
        ),
    ] {
        widget.bg_fill = layer(fill, light, dark);
        widget.weak_bg_fill = widget.bg_fill;
        let border = match theme {
            Theme::LiquidGlass => {
                if fill == palette.hover || fill == palette.selection {
                    Color32::from_rgba_unmultiplied(5, 150, 105, 95)
                } else {
                    Color32::from_rgba_unmultiplied(15, 76, 58, 48)
                }
            }
            Theme::LiquidGlassDark => {
                layer(palette.text, light.saturating_add(30), dark).gamma_multiply(0.75)
            }
            _ => rgb(line),
        };
        widget.bg_stroke = Stroke::new(1.0_f32, border);
        widget.fg_stroke.color = rgb(palette.text);
        widget.corner_radius = 10.into();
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

    fn contrast(foreground: Color32, background: Color32) -> f32 {
        let a = luminance(foreground) + 0.05;
        let b = luminance(background) + 0.05;
        a.max(b) / a.min(b)
    }

    #[test]
    fn theme_preferences_round_trip_and_legacy_nord_migrates() {
        for theme in Theme::ALL {
            assert_eq!(Theme::from_key(theme.key()), Some(theme));
        }
        assert_eq!(Theme::from_key("nord"), Some(Theme::NordFrost));
        assert_eq!(
            Theme::from_key("okabe-ito-protanopia"),
            Some(Theme::CyberpunkProtanopia)
        );
        for (theme, key, labels) in [
            (
                Theme::SolarizedDark,
                "solarized-dark",
                ["Solarized Dark"; 3],
            ),
            (
                Theme::CyberpunkProtanopia,
                "cyberpunk-protanopia",
                [
                    "Cyberpunk (Conforto Protanopia)",
                    "Cyberpunk (Protanopia Comfort)",
                    "Cyberpunk (Confort Protanopia)",
                ],
            ),
            (
                Theme::ArcaneProtanopia,
                "arcane-protanopia",
                [
                    "Arcane (Conforto Protanopia)",
                    "Arcane (Protanopia Comfort)",
                    "Arcane (Confort Protanopia)",
                ],
            ),
            (
                Theme::PaulTolMuted,
                "paul-tol-muted",
                [
                    "Paul Tol – Muted (Conforto Protanopia)",
                    "Paul Tol – Muted (Protanopia Comfort)",
                    "Paul Tol – Muted (Confort Protanopia)",
                ],
            ),
        ] {
            assert_eq!(theme.key(), key);
            for (lang, expected) in Lang::ALL.into_iter().zip(labels) {
                assert_eq!(theme.label(lang), expected);
            }
        }
    }

    #[test]
    fn text_is_readable_in_each_palette() {
        for theme in Theme::ALL
            .into_iter()
            .filter(|theme| *theme != Theme::System && !theme.is_glass())
        {
            let style = visuals(theme);
            let p = theme.palette();
            for color in crate::chrome::primary_colors(theme, 0.0) {
                assert!(
                    contrast(rgb(p.accent_ink), color) >= 4.5,
                    "{} accent",
                    theme.key()
                );
            }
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
                    assert!(
                        contrast(text, background) >= 4.5,
                        "{} {text:?} on {background:?}",
                        theme.key()
                    );
                }
            }
            // Verify readability on the unified canvas gradient (seamless top header sheen & bottom footer).
            let [top_canvas, bottom_canvas] = crate::chrome::backdrop_colors(theme, false);
            let (tint, peak) = crate::chrome::header_sheen(theme);
            let alpha = f32::from(peak) / 255.0;
            let header_top = Color32::from_rgb(
                (f32::from(tint.r()) * alpha + f32::from(top_canvas.r()) * (1.0 - alpha)).round()
                    as u8,
                (f32::from(tint.g()) * alpha + f32::from(top_canvas.g()) * (1.0 - alpha)).round()
                    as u8,
                (f32::from(tint.b()) * alpha + f32::from(top_canvas.b()) * (1.0 - alpha)).round()
                    as u8,
            );
            for background in [header_top, top_canvas, bottom_canvas] {
                for text in [
                    style.text_color(),
                    style.weak_text_color(),
                    style.hyperlink_color,
                ] {
                    assert!(
                        contrast(text, background) >= 4.5,
                        "{} {text:?} on unified canvas {background:?}",
                        theme.key()
                    );
                }
            }
        }
    }

    #[test]
    fn new_themes_keep_buttons_and_statuses_readable() {
        for theme in [
            Theme::SolarizedDark,
            Theme::CyberpunkProtanopia,
            Theme::ArcaneProtanopia,
            Theme::PaulTolMuted,
        ] {
            let p = theme.palette();
            for weight in [0.0, 0.07, 0.13] {
                let [start, end] = crate::chrome::primary_colors(theme, weight);
                for step in 0..=16 {
                    let fill = start.lerp_to_gamma(end, step as f32 / 16.0);
                    let ratio = contrast(rgb(p.accent_ink), fill);
                    assert!(
                        ratio >= 4.5,
                        "{} button state {weight}, contrast {ratio}",
                        theme.key()
                    );
                }
            }
            assert!(contrast(rgb(p.text), rgb(p.hover)) >= 4.5);
            for background in [p.top, p.card, p.list] {
                assert!(contrast(theme.heading_color(), rgb(background)) >= 4.5);
            }
            for text in [p.success, p.warning, p.error] {
                assert!(contrast(rgb(text), rgb(p.control)) >= 4.5);
            }
            for color in theme.progress_colors() {
                assert!(contrast(color, rgb(p.card)) >= 3.0);
            }
        }
        assert!(
            contrast(
                rgb(Theme::SolarizedDark.palette().text),
                rgb(Theme::SolarizedDark.palette().list)
            ) >= 7.0
        );
        assert!(
            contrast(
                rgb(Theme::SolarizedDark.palette().muted),
                rgb(Theme::SolarizedDark.palette().card)
            ) >= 5.5
        );
    }

    #[test]
    fn font_scale_round_trips_and_scales_text_styles() {
        for scale in FontScale::ALL {
            assert_eq!(FontScale::from_key(scale.key()), Some(scale));
        }
        let ctx = egui::Context::default();
        FontScale::ExtraLarge.apply(&ctx);
        let body = ctx
            .global_style()
            .text_styles
            .get(&egui::TextStyle::Body)
            .unwrap()
            .size;
        let base_body = egui::Style::default()
            .text_styles
            .get(&egui::TextStyle::Body)
            .unwrap()
            .size;
        assert!(body > base_body);
    }

    #[test]
    fn glass_layers_keep_contrast_over_the_backdrop_and_fallback() {
        use crate::chrome::{Surface, backdrop_colors, glass_fill};

        let over = |layer: Color32, base: Color32| {
            layer + base.gamma_multiply(1.0 - f32::from(layer.a()) / 255.0)
        };
        for theme in [Theme::LiquidGlass, Theme::LiquidGlassDark] {
            let style = visuals(theme);
            let p = theme.palette();
            assert_eq!(style.dark_mode, theme == Theme::LiquidGlassDark);
            let acrylic_tint = if theme == Theme::LiquidGlass {
                Color32::from_rgba_unmultiplied(0xee, 0xfa, 0xf5, 156)
            } else {
                Color32::from_rgba_unmultiplied(0x14, 0x18, 0x20, 181)
            };
            let backdrops = [rgb(0xf4fbf8), rgb(0x6b7c76), rgb(0x182420)]
                .into_iter()
                .flat_map(|wallpaper| {
                    let material = over(acrylic_tint, wallpaper);
                    backdrop_colors(theme, true).map(|base| over(base, material))
                })
                .chain(backdrop_colors(theme, false));
            for backdrop in backdrops {
                for surface in [
                    Surface::Header,
                    Surface::Card,
                    Surface::List,
                    Surface::Overlay,
                ] {
                    for fill in glass_fill(theme, surface) {
                        let background = over(fill, backdrop);
                        for text in [
                            style.text_color(),
                            style.weak_text_color(),
                            style.hyperlink_color,
                        ] {
                            let ratio = contrast(text, background);
                            assert!(
                                ratio >= 4.5,
                                "{} {text:?} on {background:?} has contrast {ratio}",
                                theme.key()
                            );
                        }
                    }
                }
                for fill in glass_fill(theme, Surface::Action) {
                    let background = over(fill, backdrop);
                    let ratio = contrast(rgb(p.accent_ink), background);
                    assert!(ratio >= 4.5, "{} action ink contrast {ratio}", theme.key());
                }
                let selected_bg = over(style.selection.bg_fill, backdrop);
                assert!(contrast(style.text_color(), selected_bg) >= 4.5);
            }
        }
    }

    #[test]
    fn handles_corrupted_whitespace_and_bom_config_keys() {
        assert_eq!(
            Theme::from_key("\u{feff}  liquid-glass \n"),
            Some(Theme::LiquidGlass)
        );
        assert_eq!(Theme::from_key("\u{feff}nord"), Some(Theme::NordFrost));
        assert_eq!(Theme::from_key("binary\0garbage"), None);
        assert_eq!(Theme::from_key(""), None);

        assert_eq!(
            FontScale::from_key("\u{feff}extra-large\r\n"),
            Some(FontScale::ExtraLarge)
        );
        assert_eq!(FontScale::from_key("corrupt\0scale"), None);
    }
}
