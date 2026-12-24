use crate::i18n::{Lang, settings_dir};
use eframe::egui::{self, Color32, Stroke, Vec2};
use std::{fs, sync::RwLock};

/// Native OS appearance snapshot (Windows Registry/DWM and Linux XDG Desktop Portal / KDE / GTK).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SystemAppearance {
    pub is_dark: bool,
    pub accent_rgb: Option<[u8; 3]>,
    pub transparency_enabled: bool,
}

impl Default for SystemAppearance {
    fn default() -> Self {
        Self {
            is_dark: true,
            accent_rgb: None,
            transparency_enabled: true,
        }
    }
}

static SYSTEM_APPEARANCE: RwLock<Option<SystemAppearance>> = RwLock::new(None);

impl SystemAppearance {
    pub fn current() -> Self {
        if let Ok(guard) = SYSTEM_APPEARANCE.read()
            && let Some(cached) = *guard
        {
            return cached;
        }
        let queried = Self::query();
        if let Ok(mut guard) = SYSTEM_APPEARANCE.write() {
            return *guard.get_or_insert(queried);
        }
        queried
    }

    pub fn refresh() -> (Self, bool) {
        let next = Self::query();
        if let Ok(mut guard) = SYSTEM_APPEARANCE.write() {
            let changed = *guard != Some(next);
            *guard = Some(next);
            return (next, changed);
        }
        (next, false)
    }

    #[cfg(test)]
    pub(crate) fn set_for_test(appearance: Self) {
        if let Ok(mut guard) = SYSTEM_APPEARANCE.write() {
            *guard = Some(appearance);
        }
    }

    #[cfg(windows)]
    fn query() -> Self {
        use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
        use windows::core::PCWSTR;

        let read_dword = |subkey: PCWSTR, value: PCWSTR| -> Option<u32> {
            let mut data = 0u32;
            let mut size = std::mem::size_of::<u32>() as u32;
            let err = unsafe {
                RegGetValueW(
                    HKEY_CURRENT_USER,
                    subkey,
                    value,
                    RRF_RT_REG_DWORD,
                    None,
                    Some((&mut data as *mut u32).cast()),
                    Some(&mut size),
                )
            };
            err.is_ok().then_some(data)
        };

        let personalize =
            windows::core::w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
        let is_dark = read_dword(personalize, windows::core::w!("AppsUseLightTheme")) != Some(1);
        let transparency_enabled =
            read_dword(personalize, windows::core::w!("EnableTransparency")) != Some(0);

        let accent_rgb = read_dword(
            windows::core::w!(r"Software\Microsoft\Windows\DWM"),
            windows::core::w!("AccentColor"),
        )
        .map(abgr_dword_to_rgb)
        .or_else(dwm_colorization_fallback);

        Self {
            is_dark,
            accent_rgb,
            transparency_enabled,
        }
    }

    #[cfg(not(windows))]
    fn query() -> Self {
        query_linux_appearance()
    }
}

#[cfg(any(not(windows), test))]
fn parse_portal_color_scheme(output: &str) -> Option<bool> {
    // Supports `busctl` ("v u 1"), `gdbus` ("(<<uint32 1>>,)"), and `dbus-send` ("uint32 1").
    let mut prev_uint_marker = false;
    for raw in
        output.split(|ch: char| ch.is_whitespace() || matches!(ch, '(' | ')' | '<' | '>' | ','))
    {
        if raw.is_empty() {
            continue;
        }
        if raw == "u" || raw == "uint32" {
            prev_uint_marker = true;
            continue;
        }
        if prev_uint_marker {
            prev_uint_marker = false;
            if let Ok(value) = raw.parse::<u32>() {
                return match value {
                    1 => Some(true),
                    2 => Some(false),
                    _ => None,
                };
            }
        }
    }
    None
}

#[cfg(any(not(windows), test))]
fn parse_portal_accent_color(output: &str) -> Option<[u8; 3]> {
    // Supports `busctl` ("v (ddd) 0.24 0.68 0.91"), `gdbus` ("(<<(0.24, 0.68, 0.91)>>,)"),
    // and `dbus-send` ("double 0.24\n double 0.68\n double 0.91").
    let mut floats = Vec::with_capacity(3);
    for raw in
        output.split(|ch: char| ch.is_whitespace() || matches!(ch, '(' | ')' | '<' | '>' | ','))
    {
        if raw.is_empty() || !raw.bytes().any(|b| b.is_ascii_digit()) {
            continue;
        }
        if !raw.contains('.')
            && !raw.contains('e')
            && !raw.contains('E')
            && raw != "0"
            && raw != "1"
        {
            continue;
        }
        if let Ok(val) = raw.parse::<f64>()
            && val.is_finite()
        {
            floats.push(val);
            if floats.len() == 3 {
                break;
            }
        }
    }
    if floats.len() != 3 {
        return None;
    }
    if floats.iter().any(|&v| !(0.0..=1.0).contains(&v)) {
        return None;
    }
    Some([
        (floats[0] * 255.0).round().clamp(0.0, 255.0) as u8,
        (floats[1] * 255.0).round().clamp(0.0, 255.0) as u8,
        (floats[2] * 255.0).round().clamp(0.0, 255.0) as u8,
    ])
}

#[cfg(any(not(windows), test))]
fn parse_rgb_triplet(value: &str) -> Option<[u8; 3]> {
    let mut parts = value.split(',').map(|part| part.trim().parse::<u8>().ok());
    let r = parts.next()??;
    let g = parts.next()??;
    let b = parts.next()??;
    Some([r, g, b])
}

#[cfg(any(not(windows), test))]
fn parse_kdeglobals(contents: &str) -> (Option<bool>, Option<[u8; 3]>) {
    let mut section = "";
    let mut color_scheme_dark: Option<bool> = None;
    let mut window_bg_dark: Option<bool> = None;
    let mut general_accent: Option<[u8; 3]> = None;
    let mut selection_accent: Option<[u8; 3]> = None;

    for raw_line in contents.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = &line[1..line.len() - 1];
            continue;
        }
        let Some((key, val)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let val = val.trim();
        match (section, key) {
            ("General", "AccentColor") => {
                if let Some(rgb_val) = parse_rgb_triplet(val) {
                    general_accent = Some(rgb_val);
                }
            }
            ("General", "ColorScheme") => {
                let lower = val.to_ascii_lowercase();
                if lower.contains("dark") {
                    color_scheme_dark = Some(true);
                } else if lower.contains("light") {
                    color_scheme_dark = Some(false);
                }
            }
            ("Colors:Selection", "BackgroundNormal") => {
                if let Some(rgb_val) = parse_rgb_triplet(val) {
                    selection_accent = Some(rgb_val);
                }
            }
            ("Colors:Window", "BackgroundNormal") => {
                if let Some([r, g, b]) = parse_rgb_triplet(val) {
                    let lum = relative_luminance(Color32::from_rgb(r, g, b));
                    window_bg_dark = Some(lum < 0.35);
                }
            }
            _ => {}
        }
    }

    let is_dark = color_scheme_dark.or(window_bg_dark);
    let accent = general_accent.or(selection_accent);
    (is_dark, accent)
}

#[cfg(any(not(windows), test))]
fn parse_gtk_polarity(raw: &str) -> Option<bool> {
    let lower = raw
        .trim()
        .trim_matches('\'')
        .trim_matches('"')
        .to_ascii_lowercase();
    if lower.is_empty() {
        return None;
    }
    if lower.contains("dark") {
        Some(true)
    } else if lower.contains("light") || lower == "default" {
        Some(false)
    } else {
        None
    }
}

#[cfg(not(windows))]
fn run_cmd_timeout(program: &str, args: &[&str], timeout_ms: u64) -> Option<String> {
    use std::io::Read as _;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(8)),
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    if !status.success() {
        return None;
    }
    let mut stdout = child.stdout.take()?;
    let mut out = String::new();
    stdout.read_to_string(&mut out).ok()?;
    Some(out)
}

#[cfg(not(windows))]
fn query_portal_setting(key: &str) -> Option<String> {
    // Try systemd busctl first, then gdbus, then dbus-send with a tight timeout.
    run_cmd_timeout(
        "busctl",
        &[
            "--user",
            "--timeout=1",
            "call",
            "org.freedesktop.portal.Desktop",
            "/org/freedesktop/portal/desktop",
            "org.freedesktop.portal.Settings",
            "Read",
            "ss",
            "org.freedesktop.appearance",
            key,
        ],
        350,
    )
    .or_else(|| {
        run_cmd_timeout(
            "gdbus",
            &[
                "call",
                "--session",
                "--timeout=1",
                "--dest",
                "org.freedesktop.portal.Desktop",
                "--object-path",
                "/org/freedesktop/portal/desktop",
                "--method",
                "org.freedesktop.portal.Settings.Read",
                "org.freedesktop.appearance",
                key,
            ],
            350,
        )
    })
    .or_else(|| {
        run_cmd_timeout(
            "dbus-send",
            &[
                "--session",
                "--print-reply=literal",
                "--reply-timeout=350",
                "--dest=org.freedesktop.portal.Desktop",
                "/org/freedesktop/portal/desktop",
                "org.freedesktop.portal.Settings.Read",
                "string:org.freedesktop.appearance",
                &format!("string:{key}"),
            ],
            350,
        )
    })
}

#[cfg(not(windows))]
fn query_linux_appearance() -> SystemAppearance {
    let mut is_dark =
        query_portal_setting("color-scheme").and_then(|out| parse_portal_color_scheme(&out));
    let mut accent_rgb =
        query_portal_setting("accent-color").and_then(|out| parse_portal_accent_color(&out));

    // Lightweight fallback: read KDE kdeglobals if either value is missing.
    if is_dark.is_none() || accent_rgb.is_none() {
        let config_root = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(std::path::PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .filter(|v| !v.is_empty())
                    .map(|home| std::path::PathBuf::from(home).join(".config"))
            });
        if let Some(kde_path) = config_root.map(|root| root.join("kdeglobals"))
            && let Ok(text) = fs::read_to_string(kde_path)
        {
            let (kde_dark, kde_accent) = parse_kdeglobals(&text);
            if is_dark.is_none() {
                is_dark = kde_dark;
            }
            if accent_rgb.is_none() {
                accent_rgb = kde_accent;
            }
        }
    }

    // Lightweight GTK/GNOME fallback for polarity.
    if is_dark.is_none() {
        is_dark = run_cmd_timeout(
            "gsettings",
            &["get", "org.gnome.desktop.interface", "color-scheme"],
            250,
        )
        .and_then(|out| parse_gtk_polarity(&out))
        .or_else(|| {
            std::env::var("GTK_THEME")
                .ok()
                .and_then(|val| parse_gtk_polarity(&val))
        });
    }

    SystemAppearance {
        is_dark: is_dark.unwrap_or(true),
        accent_rgb,
        transparency_enabled: true,
    }
}

/// Windows stores `HKCU\Software\Microsoft\Windows\DWM\AccentColor` in `AABBGGRR` (ABGR) order.
#[cfg(any(windows, test))]
pub(crate) fn abgr_dword_to_rgb(dword: u32) -> [u8; 3] {
    [
        (dword & 0xff) as u8,
        ((dword >> 8) & 0xff) as u8,
        ((dword >> 16) & 0xff) as u8,
    ]
}

#[cfg(windows)]
fn dwm_colorization_fallback() -> Option<[u8; 3]> {
    use windows_sys::Win32::Graphics::Dwm::DwmGetColorizationColor;
    let mut color = 0u32;
    let mut opaque = 0i32;
    let hr = unsafe { DwmGetColorizationColor(&mut color, &mut opaque) };
    // DwmGetColorizationColor returns AARRGGBB.
    (hr >= 0).then_some([
        ((color >> 16) & 0xff) as u8,
        ((color >> 8) & 0xff) as u8,
        (color & 0xff) as u8,
    ])
}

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

pub(crate) mod overlay {
    include!(concat!(env!("OUT_DIR"), "/overlay_config.rs"));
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
    #[cfg(mithrilzip_overlay_theme)]
    Overlay(usize),
}

#[allow(dead_code)]
#[derive(Clone, Copy)]
pub(crate) struct OverlayThemeSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub light: bool,
    pub palette: Palette,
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
    pub border_accent: Option<u32>,
    pub border_subtle: Option<u32>,
    pub progress_fill: Option<u32>,
    pub link: Option<u32>,
}

fn order_themes<T>(
    system: T,
    overlay: impl IntoIterator<Item = T>,
    builtins: impl IntoIterator<Item = T>,
) -> Vec<T> {
    let mut ordered = vec![system];
    ordered.extend(overlay);
    ordered.extend(builtins);
    ordered
}

fn system_overlay_spec(is_dark: bool) -> Option<&'static OverlayThemeSpec> {
    let wanted = if is_dark {
        overlay::DEFAULT_DARK_THEME
    } else {
        overlay::DEFAULT_LIGHT_THEME
    }?;
    overlay::THEMES.iter().find(|spec| spec.id == wanted)
}

impl Theme {
    const BUILTIN: [Self; 12] = [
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

    pub fn all() -> Vec<Self> {
        #[cfg(mithrilzip_overlay_theme)]
        {
            order_themes(
                Self::System,
                (0..overlay::THEMES.len()).map(Self::Overlay),
                Self::BUILTIN.iter().copied().skip(1),
            )
        }
        #[cfg(not(mithrilzip_overlay_theme))]
        {
            order_themes(
                Self::System,
                std::iter::empty(),
                Self::BUILTIN.iter().copied().skip(1),
            )
        }
    }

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
            #[cfg(mithrilzip_overlay_theme)]
            Self::Overlay(idx) => overlay::THEMES[idx].label,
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
            #[cfg(mithrilzip_overlay_theme)]
            Self::Overlay(idx) => overlay::THEMES[idx].id,
        }
    }

    pub(crate) fn from_key(key: &str) -> Option<Self> {
        match key.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}') {
            "nord" => Some(Self::NordFrost),
            "okabe-ito-protanopia" => Some(Self::CyberpunkProtanopia),
            key => Self::all().into_iter().find(|theme| theme.key() == key),
        }
    }

    pub fn load() -> Self {
        settings_dir()
            .and_then(|root| fs::read_to_string(root.join("theme")).ok())
            .and_then(|value| Self::from_key(&value))
            .or_else(|| overlay::DEFAULT_THEME.and_then(Self::from_key))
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
        let appearance = SystemAppearance::current();
        ctx.data_mut(|data| data.insert_temp(egui::Id::new("mithrilzip-theme"), self));
        match self {
            Self::System => {
                let light_palette = system_overlay_spec(false)
                    .map(|spec| spec.palette)
                    .unwrap_or_else(|| system_palette(false, appearance.accent_rgb));
                let dark_palette = system_overlay_spec(true)
                    .map(|spec| spec.palette)
                    .unwrap_or_else(|| system_palette(true, appearance.accent_rgb));
                ctx.set_visuals_of(
                    EguiTheme::Light,
                    visuals_for_palette(Self::System, light_palette, false),
                );
                ctx.set_visuals_of(
                    EguiTheme::Dark,
                    visuals_for_palette(Self::System, dark_palette, true),
                );
                let (pref, sys) = if appearance.is_dark {
                    (ThemePreference::Dark, egui::SystemTheme::Dark)
                } else {
                    (ThemePreference::Light, egui::SystemTheme::Light)
                };
                ctx.set_theme(pref);
                ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(sys));
            }
            other => {
                ctx.set_visuals_of(EguiTheme::Light, visuals(other));
                ctx.set_visuals_of(EguiTheme::Dark, visuals(other));
                let is_light = other.is_light_mode();
                ctx.set_theme(if is_light {
                    ThemePreference::Light
                } else {
                    ThemePreference::Dark
                });
                ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(if is_light {
                    egui::SystemTheme::Light
                } else {
                    egui::SystemTheme::Dark
                }));
            }
        }
        ctx.global_style_mut(|style| {
            style.spacing.item_spacing = Vec2::new(8.0, 4.0);
            style.spacing.button_padding = Vec2::new(10.0, 5.0);
        });
    }

    pub(crate) fn current(ui: &egui::Ui) -> Self {
        ui.ctx()
            .data(|data| data.get_temp::<Self>(egui::Id::new("mithrilzip-theme")))
            .unwrap_or_default()
    }

    pub(crate) fn is_light_mode(self) -> bool {
        match self {
            Self::Light | Self::LiquidGlass => true,
            Self::System => !SystemAppearance::current().is_dark,
            #[cfg(mithrilzip_overlay_theme)]
            Self::Overlay(idx) => overlay::THEMES[idx].light,
            _ => false,
        }
    }

    pub fn success_color(self, visuals: &egui::Visuals) -> Color32 {
        match self {
            Self::System => {
                let p = system_overlay_spec(visuals.dark_mode)
                    .map(|spec| spec.palette)
                    .unwrap_or_else(|| {
                        system_palette(visuals.dark_mode, SystemAppearance::current().accent_rgb)
                    });
                rgb(p.success)
            }
            theme => rgb(theme.palette().success),
        }
    }

    #[cfg(test)]
    pub(crate) fn heading_color(self) -> Color32 {
        rgb(self.palette().text)
    }

    pub(crate) fn link_color(self) -> Color32 {
        let p = self.palette();
        if let Some(link) = p.link {
            return rgb(link);
        }
        match self {
            Self::System => rgb(p.selected_line),
            Self::SolarizedDark => rgb(0x71c8f6),
            Self::CyberpunkProtanopia => rgb(0x33bbee),
            Self::ArcaneProtanopia => rgb(0x5cc8ff),
            Self::PaulTolMuted => rgb(0x88ccee),
            Self::LiquidGlass => rgb(0x04583f),
            Self::LiquidGlassDark => rgb(0xa0f0d3),
            _ => rgb(p.accent),
        }
    }

    pub(crate) fn progress_colors(self) -> [Color32; 2] {
        let p = self.palette();
        if let Some(fill) = p.progress_fill {
            return [rgb(fill), rgb(p.accent_end)];
        }
        match self {
            Self::System => [rgb(p.selected_line), rgb(p.accent)],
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
            Self::System => {
                let appearance = SystemAppearance::current();
                system_overlay_spec(appearance.is_dark)
                    .map(|spec| spec.palette)
                    .unwrap_or_else(|| system_palette(appearance.is_dark, appearance.accent_rgb))
            }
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
                border_accent: None,
                border_subtle: None,
                progress_fill: None,
                link: None,
            },
            Self::Dark => Palette {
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
                border_accent: None,
                border_subtle: None,
                progress_fill: None,
                link: None,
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
                border_accent: None,
                border_subtle: None,
                progress_fill: None,
                link: None,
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
                border_accent: None,
                border_subtle: None,
                progress_fill: None,
                link: None,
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
                border_accent: None,
                border_subtle: None,
                progress_fill: None,
                link: None,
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
                border_accent: None,
                border_subtle: None,
                progress_fill: None,
                link: None,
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
                border_accent: None,
                border_subtle: None,
                progress_fill: None,
                link: None,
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
                border_accent: None,
                border_subtle: None,
                progress_fill: None,
                link: None,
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
                border_accent: None,
                border_subtle: None,
                progress_fill: None,
                link: None,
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
                border_accent: None,
                border_subtle: None,
                progress_fill: None,
                link: None,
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
                border_accent: None,
                border_subtle: None,
                progress_fill: None,
                link: None,
            },
            #[cfg(mithrilzip_overlay_theme)]
            Self::Overlay(idx) => overlay::THEMES[idx].palette,
        }
    }
}

pub(crate) fn rgb(hex: u32) -> Color32 {
    let [_, r, g, b] = hex.to_be_bytes();
    Color32::from_rgb(r, g, b)
}

fn pack_rgb([r, g, b]: [u8; 3]) -> u32 {
    (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b)
}

fn relative_luminance(color: Color32) -> f32 {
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

fn wcag_contrast(foreground: Color32, background: Color32) -> f32 {
    let a = relative_luminance(foreground) + 0.05;
    let b = relative_luminance(background) + 0.05;
    a.max(b) / a.min(b)
}

fn rgb_to_hsl([r, g, b]: [u8; 3]) -> (f32, f32, f32) {
    let rf = f32::from(r) / 255.0;
    let gf = f32::from(g) / 255.0;
    let bf = f32::from(b) / 255.0;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let delta = max - min;
    let l = (max + min) * 0.5;
    if delta <= 1e-6 {
        return (0.0, 0.0, l);
    }
    let s = delta / (1.0 - (2.0 * l - 1.0).abs());
    let mut h = if (max - rf).abs() <= 1e-6 {
        ((gf - bf) / delta) % 6.0
    } else if (max - gf).abs() <= 1e-6 {
        (bf - rf) / delta + 2.0
    } else {
        (rf - gf) / delta + 4.0
    };
    if h < 0.0 {
        h += 6.0;
    }
    (h * 60.0, s.clamp(0.0, 1.0), l.clamp(0.0, 1.0))
}

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> [u8; 3] {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = (h.rem_euclid(360.0)) / 60.0;
    let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
    let (r1, g1, b1) = if hp < 1.0 {
        (c, x, 0.0)
    } else if hp < 2.0 {
        (x, c, 0.0)
    } else if hp < 3.0 {
        (0.0, c, x)
    } else if hp < 4.0 {
        (0.0, x, c)
    } else if hp < 5.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    let m = l - c * 0.5;
    [
        ((r1 + m).clamp(0.0, 1.0) * 255.0).round() as u8,
        ((g1 + m).clamp(0.0, 1.0) * 255.0).round() as u8,
        ((b1 + m).clamp(0.0, 1.0) * 255.0).round() as u8,
    ]
}

fn blend_hex(base: u32, tint: [u8; 3], amount: f32) -> u32 {
    let [_, br, bg, bb] = base.to_be_bytes();
    let mix = |a: u8, b: u8| -> u8 {
        (f32::from(a) * (1.0 - amount) + f32::from(b) * amount)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    pack_rgb([mix(br, tint[0]), mix(bg, tint[1]), mix(bb, tint[2])])
}

/// Blends `tint` into `base` at up to `max_amount`, scaling back automatically for extreme
/// accents (e.g. neon yellow in dark mode) so `muted` text keeps WCAG contrast >= 4.6:1.
fn safe_selection_bg(base: u32, tint: [u8; 3], max_amount: f32, muted: Color32) -> u32 {
    let mut amount = max_amount;
    while amount > 0.02 {
        let cand = blend_hex(base, tint, amount);
        if wcag_contrast(muted, rgb(cand)) >= 4.6 {
            return cand;
        }
        amount -= 0.02;
    }
    base
}

/// Adjusts lightness in HSL (preserving the user's hue) until `min_contrast >= target`
/// across every background surface in `backgrounds`.
fn ensure_contrast_against(
    raw: [u8; 3],
    backgrounds: &[Color32],
    move_lighter: bool,
    target: f32,
) -> [u8; 3] {
    let min_ratio = |rgb_arr: [u8; 3]| -> f32 {
        let fg = Color32::from_rgb(rgb_arr[0], rgb_arr[1], rgb_arr[2]);
        backgrounds
            .iter()
            .map(|&bg| wcag_contrast(fg, bg))
            .fold(f32::INFINITY, f32::min)
    };
    if min_ratio(raw) >= target {
        return raw;
    }
    let (h, s, l) = rgb_to_hsl(raw);
    let (mut lo, mut hi) = if move_lighter { (l, 1.0) } else { (0.0, l) };
    let mut best = hsl_to_rgb(h, s, if move_lighter { 1.0 } else { 0.0 });
    for _ in 0..20 {
        let mid = (lo + hi) * 0.5;
        let cand = hsl_to_rgb(h, s, mid);
        if min_ratio(cand) >= target {
            best = cand;
            if move_lighter {
                hi = mid;
            } else {
                lo = mid;
            }
        } else if move_lighter {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    best
}

fn system_button_colors(raw: [u8; 3], is_dark: bool) -> (u32, u32, u32) {
    let white = Color32::from_rgb(0xff, 0xff, 0xff);
    let dark_ink = Color32::from_rgb(0x11, 0x11, 0x14);
    let raw_color = Color32::from_rgb(raw[0], raw[1], raw[2]);
    let use_white_ink = wcag_contrast(white, raw_color) >= wcag_contrast(dark_ink, raw_color);
    let (ink_color, ink_hex) = if use_white_ink {
        (white, 0xffffff)
    } else {
        (dark_ink, 0x111114)
    };
    // Target 6.0 at rest so hover/pressed states (mixed up to 13% toward ink) stay >= 4.5:1.
    let fill_rgb = ensure_contrast_against(raw, &[ink_color], !use_white_ink, 6.0);
    let (h, s, l) = rgb_to_hsl(fill_rgb);
    let shifted_l = if is_dark {
        (l + 0.06).min(0.92)
    } else {
        (l - 0.06).max(0.12)
    };
    let end_candidate = hsl_to_rgb(h, s, shifted_l);
    let end_rgb = ensure_contrast_against(end_candidate, &[ink_color], !use_white_ink, 6.0);
    (pack_rgb(fill_rgb), pack_rgb(end_rgb), ink_hex)
}

pub(crate) fn system_palette(is_dark: bool, accent_rgb: Option<[u8; 3]>) -> Palette {
    // Default Windows 11 Fluent blue when no OS accent is reported.
    let raw = accent_rgb.unwrap_or([0x00, 0x78, 0xd4]);
    let (accent, accent_end, accent_ink) = system_button_colors(raw, is_dark);

    if is_dark {
        let base = 0x1c1c1e;
        let top = 0x222225;
        let depth = 0x141416;
        let card = 0x252528;
        let list = 0x1f1f22;
        let control = 0x2e2e32;
        let hover = 0x38383d;
        let line = 0x45454b;
        let muted = 0xc8c8ce;
        let selection = safe_selection_bg(control, raw, 0.22, rgb(muted));
        let fg_accent = ensure_contrast_against(
            raw,
            &[
                rgb(base),
                rgb(top),
                rgb(card),
                rgb(list),
                rgb(control),
                rgb(selection),
            ],
            true,
            4.6,
        );
        Palette {
            base,
            top,
            depth,
            card,
            list,
            control,
            hover,
            line,
            text: 0xf3f3f5,
            muted,
            accent,
            accent_end,
            accent_ink,
            selection,
            selected_line: pack_rgb(fg_accent),
            success: 0x6ccb5f,
            error: 0xff99a4,
            warning: 0xf7d76e,
            border_accent: None,
            border_subtle: None,
            progress_fill: None,
            link: None,
        }
    } else {
        let base = 0xf3f3f3;
        let top = 0xebebed;
        let depth = 0xe2e2e6;
        let card = 0xfafafb;
        let list = 0xffffff;
        let control = 0xeaecef;
        let hover = 0xdce0e5;
        let line = 0xadb2ba;
        let muted = 0x4b4f56;
        let selection = safe_selection_bg(control, raw, 0.16, rgb(muted));
        let fg_accent = ensure_contrast_against(
            raw,
            &[
                rgb(base),
                rgb(top),
                rgb(card),
                rgb(list),
                rgb(control),
                rgb(selection),
            ],
            false,
            4.6,
        );
        Palette {
            base,
            top,
            depth,
            card,
            list,
            control,
            hover,
            line,
            text: 0x1b1b1d,
            muted,
            accent,
            accent_end,
            accent_ink,
            selection,
            selected_line: pack_rgb(fg_accent),
            success: 0x0f7b0f,
            error: 0xc42b1c,
            warning: 0x8a5200,
            border_accent: None,
            border_subtle: None,
            progress_fill: None,
            link: None,
        }
    }
}

fn visuals(theme: Theme) -> egui::Visuals {
    visuals_for_palette(theme, theme.palette(), !theme.is_light_mode())
}

fn visuals_for_palette(theme: Theme, palette: Palette, is_dark: bool) -> egui::Visuals {
    let layer = |hex, light, dark| {
        let color = rgb(hex);
        let alpha = match theme {
            Theme::LiquidGlass => light,
            Theme::LiquidGlassDark => dark,
            _ => return color,
        };
        Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
    };
    let mut style = if is_dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    style.panel_fill = rgb(palette.base);
    style.window_fill = layer(palette.card, 214, 84);
    style.window_stroke.color = if theme == Theme::LiquidGlass {
        Color32::from_rgba_unmultiplied(15, 76, 58, 52)
    } else {
        rgb(palette.border_subtle.unwrap_or(palette.line))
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
    style.hyperlink_color = if let Some(link) = palette.link {
        rgb(link)
    } else if theme == Theme::System {
        rgb(palette.selected_line)
    } else {
        theme.link_color()
    };
    style.error_fg_color = rgb(palette.error);
    style.warn_fg_color = rgb(palette.warning);
    style.selection.bg_fill = layer(palette.selection, 36, 90);
    let accent_border = palette.border_accent.unwrap_or(palette.selected_line);
    let subtle_border = palette.border_subtle.unwrap_or(palette.line);
    style.selection.stroke = Stroke::new(
        1.0_f32,
        if theme == Theme::LiquidGlass {
            Color32::from_rgba_unmultiplied(5, 150, 105, 115)
        } else {
            rgb(accent_border)
        },
    );
    for (widget, fill, line, light, dark) in [
        (
            &mut style.widgets.inactive,
            palette.control,
            subtle_border,
            155,
            60,
        ),
        (
            &mut style.widgets.hovered,
            palette.hover,
            accent_border,
            32,
            79,
        ),
        (
            &mut style.widgets.active,
            palette.selection,
            accent_border,
            48,
            92,
        ),
        (
            &mut style.widgets.open,
            palette.control,
            subtle_border,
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
    fn system_theme_mirrors_fluent_neutral_surfaces_distinct_from_mithrilzip_themes() {
        for is_dark in [false, true] {
            let appearance = SystemAppearance {
                is_dark,
                accent_rgb: Some([0x00, 0x78, 0xd4]),
                transparency_enabled: true,
            };
            SystemAppearance::set_for_test(appearance);
            let ctx = egui::Context::default();
            Theme::System.apply(&ctx);
            let expected = system_overlay_spec(is_dark)
                .map(|spec| spec.palette)
                .unwrap_or_else(|| system_palette(is_dark, appearance.accent_rgb));
            let expected_link = expected.link.unwrap_or(expected.selected_line);
            let mithril = if is_dark {
                Theme::Dark.palette()
            } else {
                Theme::Light.palette()
            };
            // System uses neutral Fluent surfaces (or the overlay dark/light pair), distinct from MithrilZip's own Light/Dark emerald.
            assert_ne!(expected.base, mithril.base);
            assert_ne!(expected.accent, mithril.accent);

            let input = egui::RawInput {
                system_theme: Some(if is_dark {
                    egui::Theme::Dark
                } else {
                    egui::Theme::Light
                }),
                ..Default::default()
            };
            let _ = ctx.run_ui(input, |ui| {
                assert_eq!(ui.visuals().dark_mode, is_dark);
                assert_eq!(ui.visuals().panel_fill, rgb(expected.base));
                assert_eq!(ui.visuals().hyperlink_color, rgb(expected_link));
            });
        }
        let _ = SystemAppearance::refresh();
    }

    #[test]
    fn abgr_conversion_and_wcag_contrast_hold_for_extreme_system_accents() {
        // Windows DWM AccentColor stores AABBGGRR (ABGR): e.g. 0xFFD47800 -> RGB (0x00, 0x78, 0xD4).
        assert_eq!(abgr_dword_to_rgb(0xff_d4_78_00), [0x00, 0x78, 0xd4]);
        assert_eq!(abgr_dword_to_rgb(0xff_00_ff_ff), [0xff, 0xff, 0x00]);
        assert_eq!(abgr_dword_to_rgb(0xff_2c_0f_0a), [0x0a, 0x0f, 0x2c]);

        // Extreme user accents: neon yellow, near-black navy, and mid neutral gray.
        let extreme_accents = [
            ("neon-yellow", [0xff, 0xff, 0x00]),
            ("near-black-navy", [0x0a, 0x0f, 0x2c]),
            ("neutral-gray", [0x80, 0x80, 0x80]),
        ];
        for (name, accent) in extreme_accents {
            for is_dark in [false, true] {
                let p = system_palette(is_dark, Some(accent));
                let style = visuals_for_palette(Theme::System, p, is_dark);
                // Primary button ink contrast >= 4.5:1 across start & end gradient + pressed mix.
                for fill in [rgb(p.accent), rgb(p.accent_end)] {
                    let rest = contrast(rgb(p.accent_ink), fill);
                    assert!(
                        rest >= 4.5,
                        "{name} dark={is_dark} button rest contrast {rest}"
                    );
                    let pressed = fill.lerp_to_gamma(rgb(p.accent_ink), 0.13);
                    let pressed_ratio = contrast(rgb(p.accent_ink), pressed);
                    assert!(
                        pressed_ratio >= 4.5,
                        "{name} dark={is_dark} button pressed contrast {pressed_ratio}"
                    );
                }
                // Link/focus accent and text over every surface >= 4.5:1.
                for bg in [
                    style.panel_fill,
                    style.window_fill,
                    style.faint_bg_color,
                    style.selection.bg_fill,
                    rgb(p.list),
                ] {
                    for fg in [
                        style.text_color(),
                        style.weak_text_color(),
                        style.hyperlink_color,
                    ] {
                        let ratio = contrast(fg, bg);
                        assert!(
                            ratio >= 4.5,
                            "{name} dark={is_dark} fg={fg:?} on bg={bg:?} contrast {ratio}"
                        );
                    }
                }
            }
        }
    }

    fn contrast(foreground: Color32, background: Color32) -> f32 {
        wcag_contrast(foreground, background)
    }

    #[test]
    fn theme_preferences_round_trip_and_legacy_nord_migrates() {
        for theme in Theme::all() {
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
        for theme in Theme::all()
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

    #[test]
    fn parses_linux_portal_and_kde_gtk_appearance_settings() {
        // XDG Desktop Portal color-scheme across busctl, gdbus, and dbus-send formats.
        assert_eq!(parse_portal_color_scheme("v u 1"), Some(true));
        assert_eq!(parse_portal_color_scheme("(<<uint32 2>>,)"), Some(false));
        assert_eq!(
            parse_portal_color_scheme("   variant       uint32 1"),
            Some(true)
        );
        assert_eq!(parse_portal_color_scheme("v u 0"), None);

        // XDG Desktop Portal accent-color (ddd) floats 0.0..=1.0 + out-of-range rejection.
        assert_eq!(
            parse_portal_accent_color("v (ddd) 0.239216 0.682353 0.913725"),
            Some([61, 174, 233])
        );
        assert_eq!(
            parse_portal_accent_color("(<<(0.0, 0.470588, 0.831373)>>,)"),
            Some([0, 120, 212])
        );
        assert_eq!(parse_portal_accent_color("v (ddd) -1.0 -1.0 -1.0"), None);

        // KDE kdeglobals: explicit AccentColor + ColorScheme + dark window luminance fallback.
        let kde = r#"
[General]
ColorScheme=BreezeDark
AccentColor=61,174,233

[Colors:Selection]
BackgroundNormal=41,128,185

[Colors:Window]
BackgroundNormal=35,38,41
"#;
        assert_eq!(parse_kdeglobals(kde), (Some(true), Some([61, 174, 233])));

        let kde_light = r#"
[Colors:Selection]
BackgroundNormal=0,120,212

[Colors:Window]
BackgroundNormal=239,240,241
"#;
        assert_eq!(
            parse_kdeglobals(kde_light),
            (Some(false), Some([0, 120, 212]))
        );

        // GTK / gsettings polarity fallback.
        assert_eq!(parse_gtk_polarity("'prefer-dark'\n"), Some(true));
        assert_eq!(parse_gtk_polarity("'prefer-light'"), Some(false));
        assert_eq!(parse_gtk_polarity("'default'"), Some(false));
        assert_eq!(parse_gtk_polarity("Adwaita:dark"), Some(true));
    }

    #[test]
    fn theme_order_places_overlay_themes_immediately_after_system() {
        // Generic ordering helper: System -> overlay themes -> built-in themes.
        assert_eq!(
            order_themes(
                "system",
                ["overlay-dark", "overlay-light"],
                ["light", "dark"]
            ),
            vec!["system", "overlay-dark", "overlay-light", "light", "dark"]
        );
        assert_eq!(
            order_themes("system", std::iter::empty::<&str>(), ["light", "dark"]),
            vec!["system", "light", "dark"]
        );

        let all = Theme::all();
        assert_eq!(all.first().copied(), Some(Theme::System));
        #[cfg(mithrilzip_overlay_theme)]
        {
            let overlay_count = overlay::THEMES.len();
            assert!(overlay_count > 0);
            for idx in 0..overlay_count {
                assert_eq!(all[1 + idx], Theme::Overlay(idx));
            }
            assert_eq!(all[1 + overlay_count], Theme::Light);
        }
        #[cfg(not(mithrilzip_overlay_theme))]
        {
            assert_eq!(all[1], Theme::Light);
        }
    }
}
