// Shared zero-dependency parser for optional `MITHRILZIP_OVERLAY_DIR/edition.toml`.
// Compiled by both `build.rs` and the desktop binary (for unit testing).

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EditionOverlay {
    pub product_name: Option<String>,
    pub default_theme: Option<String>,
    pub default_dark_theme: Option<String>,
    pub default_light_theme: Option<String>,
    pub update_redirect_url: Option<String>,
    pub themes: Vec<OverlayTheme>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverlayTheme {
    pub id: String,
    pub label: String,
    pub light: bool,
    pub palette: OverlayPalette,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OverlayPalette {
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

impl Default for OverlayPalette {
    fn default() -> Self {
        Self::default_dark()
    }
}

impl OverlayPalette {
    pub fn default_dark() -> Self {
        Self {
            base: 0x10191c,
            top: 0x18272b,
            depth: 0x0b1214,
            card: 0x162428,
            list: 0x121d20,
            control: 0x1d2e33,
            hover: 0x263c42,
            line: 0x324c54,
            text: 0xe8f3f1,
            muted: 0x9eb5b0,
            accent: 0x2ea884,
            accent_end: 0x1b8a6b,
            accent_ink: 0xffffff,
            selection: 0x1f473c,
            selected_line: 0x3ec89e,
            success: 0x2ea884,
            error: 0xe05a6d,
            warning: 0xe0a94c,
            border_accent: None,
            border_subtle: None,
            progress_fill: None,
            link: None,
        }
    }

    pub fn default_light() -> Self {
        Self {
            base: 0xf4f5f7,
            top: 0xebedf0,
            depth: 0xe1e4e8,
            card: 0xfafbfc,
            list: 0xffffff,
            control: 0xe9ecf0,
            hover: 0xdce1e7,
            line: 0xb0b7c0,
            text: 0x1c1e21,
            muted: 0x525760,
            accent: 0x145e45,
            accent_end: 0x0f4c3a,
            accent_ink: 0xffffff,
            selection: 0xd6e6df,
            selected_line: 0x145e45,
            success: 0x176441,
            error: 0xb91c1c,
            warning: 0x8a5200,
            border_accent: None,
            border_subtle: None,
            progress_fill: None,
            link: None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    Root,
    LegacyPalette,
    ThemeEntry,
    Other,
}

#[derive(Default)]
struct ThemeBuilder {
    id: Option<String>,
    label: Option<String>,
    light: Option<bool>,
    palette: OverlayPalette,
    set_fields: Vec<(&'static str, u32)>,
}

impl ThemeBuilder {
    fn finish(self, line_no: usize) -> Result<OverlayTheme, String> {
        let id = self
            .id
            .ok_or_else(|| format!("edition.toml:{line_no}: [[themes]] entry is missing `id`"))?;
        let label = self.label.ok_or_else(|| {
            format!("edition.toml:{line_no}: [[themes]] entry `{id}` is missing `label`")
        })?;
        let light = self.light.unwrap_or(false);
        let mut palette = if light {
            OverlayPalette::default_light()
        } else {
            OverlayPalette::default_dark()
        };
        for (key, color) in self.set_fields {
            apply_palette_key(&mut palette, key, color);
        }
        Ok(OverlayTheme {
            id,
            label,
            light,
            palette,
        })
    }
}

fn validate_theme_id(s: &str, line_no: usize) -> Result<(), String> {
    if !s
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err(format!(
            "edition.toml:{line_no}: theme id `{s}` must be lowercase ASCII/digits/hyphens"
        ));
    }
    Ok(())
}

fn apply_palette_key(palette: &mut OverlayPalette, key: &str, color: u32) -> bool {
    match key {
        "base" => palette.base = color,
        "top" => palette.top = color,
        "depth" => palette.depth = color,
        "card" => palette.card = color,
        "list" => palette.list = color,
        "control" => palette.control = color,
        "hover" => palette.hover = color,
        "line" => palette.line = color,
        "text" => palette.text = color,
        "muted" => palette.muted = color,
        "accent" => palette.accent = color,
        "accent_end" | "accent_hover" => palette.accent_end = color,
        "accent_ink" => palette.accent_ink = color,
        "selection" | "selection_bg" => palette.selection = color,
        "selected_line" | "selection_border" => palette.selected_line = color,
        "success" => palette.success = color,
        "error" => palette.error = color,
        "warning" => palette.warning = color,
        "border_accent" => palette.border_accent = Some(color),
        "border_subtle" => palette.border_subtle = Some(color),
        "progress_fill" => palette.progress_fill = Some(color),
        "link" => palette.link = Some(color),
        _ => return false,
    }
    true
}

fn canonical_palette_key(key: &str) -> Option<&'static str> {
    Some(match key {
        "base" => "base",
        "top" => "top",
        "depth" => "depth",
        "card" => "card",
        "list" => "list",
        "control" => "control",
        "hover" => "hover",
        "line" => "line",
        "text" => "text",
        "muted" => "muted",
        "accent" => "accent",
        "accent_end" | "accent_hover" => "accent_end",
        "accent_ink" => "accent_ink",
        "selection" | "selection_bg" => "selection",
        "selected_line" | "selection_border" => "selected_line",
        "success" => "success",
        "error" => "error",
        "warning" => "warning",
        "border_accent" => "border_accent",
        "border_subtle" => "border_subtle",
        "progress_fill" => "progress_fill",
        "link" => "link",
        _ => return None,
    })
}

pub fn parse_edition_toml(input: &str) -> Result<EditionOverlay, String> {
    let mut overlay = EditionOverlay::default();
    let mut section = Section::Root;
    let mut legacy_theme_id: Option<String> = None;
    let mut legacy_theme_label: Option<String> = None;
    let mut legacy_theme_light = false;
    let mut legacy_palette = OverlayPalette::default_dark();
    let mut current_theme: Option<(usize, ThemeBuilder)> = None;

    for (index, raw_line) in input.lines().enumerate() {
        let line_no = index + 1;
        let line = strip_toml_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with("[[") && line.ends_with("]]") {
            let table = line[2..line.len() - 2].trim();
            if let Some((start_line, builder)) = current_theme.take() {
                overlay.themes.push(builder.finish(start_line)?);
            }
            if table == "themes" {
                section = Section::ThemeEntry;
                current_theme = Some((line_no, ThemeBuilder::default()));
            } else {
                section = Section::Other;
            }
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            let table = line[1..line.len() - 1].trim();
            if let Some((start_line, builder)) = current_theme.take() {
                overlay.themes.push(builder.finish(start_line)?);
            }
            section = if table == "palette" {
                Section::LegacyPalette
            } else {
                Section::Other
            };
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(format!("edition.toml:{line_no}: expected key = value"));
        };
        let key = key.trim();
        let value = value.trim();

        match section {
            Section::LegacyPalette => {
                let color = parse_hex_color(value).ok_or_else(|| {
                    format!("edition.toml:{line_no}: invalid hex color for {key}")
                })?;
                apply_palette_key(&mut legacy_palette, key, color);
            }
            Section::ThemeEntry => {
                let (_, builder) = current_theme.as_mut().expect("active theme builder");
                match key {
                    "id" => {
                        let s = parse_toml_string(value)
                            .ok_or_else(|| format!("edition.toml:{line_no}: invalid theme id"))?;
                        if s.is_empty() {
                            return Err(format!("edition.toml:{line_no}: empty theme id"));
                        }
                        validate_theme_id(&s, line_no)?;
                        builder.id = Some(s);
                    }
                    "label" => {
                        let s = parse_toml_string(value).ok_or_else(|| {
                            format!("edition.toml:{line_no}: invalid theme label")
                        })?;
                        if !s.is_empty() {
                            builder.label = Some(s);
                        }
                    }
                    "mode" => {
                        let s = parse_toml_string(value)
                            .ok_or_else(|| format!("edition.toml:{line_no}: invalid mode"))?;
                        match s.to_ascii_lowercase().as_str() {
                            "light" => builder.light = Some(true),
                            "dark" => builder.light = Some(false),
                            _ => {
                                return Err(format!(
                                    "edition.toml:{line_no}: mode must be \"dark\" or \"light\""
                                ));
                            }
                        }
                    }
                    "light" => match value {
                        "true" => builder.light = Some(true),
                        "false" => builder.light = Some(false),
                        _ => {
                            return Err(format!(
                                "edition.toml:{line_no}: light must be true or false"
                            ));
                        }
                    },
                    other => {
                        if let Some(canon) = canonical_palette_key(other) {
                            let color = parse_hex_color(value).ok_or_else(|| {
                                format!("edition.toml:{line_no}: invalid hex color for {other}")
                            })?;
                            builder.set_fields.push((canon, color));
                            apply_palette_key(&mut builder.palette, canon, color);
                        }
                    }
                }
            }
            Section::Other => {}
            Section::Root => match key {
                "product_name" => {
                    let s = parse_toml_string(value)
                        .ok_or_else(|| format!("edition.toml:{line_no}: invalid product_name"))?;
                    if !s.is_empty() {
                        overlay.product_name = Some(s);
                    }
                }
                "theme_id" => {
                    let s = parse_toml_string(value)
                        .ok_or_else(|| format!("edition.toml:{line_no}: invalid theme_id"))?;
                    if !s.is_empty() {
                        validate_theme_id(&s, line_no)?;
                        legacy_theme_id = Some(s);
                    }
                }
                "theme_label" => {
                    let s = parse_toml_string(value)
                        .ok_or_else(|| format!("edition.toml:{line_no}: invalid theme_label"))?;
                    if !s.is_empty() {
                        legacy_theme_label = Some(s);
                    }
                }
                "theme_light" => match value {
                    "true" => legacy_theme_light = true,
                    "false" => legacy_theme_light = false,
                    _ => {
                        return Err(format!(
                            "edition.toml:{line_no}: theme_light must be true or false"
                        ));
                    }
                },
                "default_theme" => {
                    let s = parse_toml_string(value)
                        .ok_or_else(|| format!("edition.toml:{line_no}: invalid default_theme"))?;
                    if !s.is_empty() {
                        overlay.default_theme = Some(s);
                    }
                }
                "default_dark_theme" => {
                    let s = parse_toml_string(value).ok_or_else(|| {
                        format!("edition.toml:{line_no}: invalid default_dark_theme")
                    })?;
                    if !s.is_empty() {
                        validate_theme_id(&s, line_no)?;
                        overlay.default_dark_theme = Some(s);
                    }
                }
                "default_light_theme" => {
                    let s = parse_toml_string(value).ok_or_else(|| {
                        format!("edition.toml:{line_no}: invalid default_light_theme")
                    })?;
                    if !s.is_empty() {
                        validate_theme_id(&s, line_no)?;
                        overlay.default_light_theme = Some(s);
                    }
                }
                "update_redirect_url" => {
                    let s = parse_toml_string(value).ok_or_else(|| {
                        format!("edition.toml:{line_no}: invalid update_redirect_url")
                    })?;
                    if !s.is_empty() {
                        if !s.starts_with("https://") {
                            return Err(format!(
                                "edition.toml:{line_no}: update_redirect_url must use https://"
                            ));
                        }
                        overlay.update_redirect_url = Some(s);
                    }
                }
                _ => {}
            },
        }
    }

    if let Some((start_line, builder)) = current_theme.take() {
        overlay.themes.push(builder.finish(start_line)?);
    }

    // Legacy single-theme fallback when `[[themes]]` was not used.
    if overlay.themes.is_empty()
        && let (Some(id), Some(label)) = (legacy_theme_id, legacy_theme_label)
    {
        overlay.themes.push(OverlayTheme {
            id,
            label,
            light: legacy_theme_light,
            palette: legacy_palette,
        });
    }

    // Reject duplicate theme IDs.
    for i in 0..overlay.themes.len() {
        for j in (i + 1)..overlay.themes.len() {
            if overlay.themes[i].id == overlay.themes[j].id {
                return Err(format!(
                    "edition.toml: duplicate theme id `{}`",
                    overlay.themes[i].id
                ));
            }
        }
    }

    Ok(overlay)
}

fn strip_toml_comment(line: &str) -> &str {
    let mut in_quotes = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_quotes => escaped = true,
            '"' => in_quotes = !in_quotes,
            '#' if !in_quotes => return &line[..idx],
            _ => {}
        }
    }
    line
}

fn parse_toml_string(raw: &str) -> Option<String> {
    let inner = raw.strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next()? {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                'n' => out.push('\n'),
                't' => out.push('\t'),
                other => {
                    out.push('\\');
                    out.push(other);
                }
            }
        } else {
            out.push(ch);
        }
    }
    Some(out)
}

fn parse_hex_color(raw: &str) -> Option<u32> {
    let s = parse_toml_string(raw).unwrap_or_else(|| raw.to_owned());
    let hex = s
        .trim()
        .strip_prefix('#')
        .or_else(|| s.trim().strip_prefix("0x"))
        .or_else(|| s.trim().strip_prefix("0X"))?;
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(hex, 16).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_legacy_single_theme_edition_toml() {
        let sample = r##"
# Optional overlay config
product_name = "MithrilZip Custom"
theme_id = "obsidian-amber"
theme_label = "Obsidian Amber"
theme_light = false
default_theme = "obsidian-amber"
update_redirect_url = "https://example.com/updates"

[palette]
base = "#111215"
accent = "0xf59e0b"
text = "#f8fafc"
"##;
        let parsed = parse_edition_toml(sample).unwrap();
        assert_eq!(parsed.product_name.as_deref(), Some("MithrilZip Custom"));
        assert_eq!(parsed.default_theme.as_deref(), Some("obsidian-amber"));
        assert_eq!(
            parsed.update_redirect_url.as_deref(),
            Some("https://example.com/updates")
        );
        assert_eq!(parsed.themes.len(), 1);
        let theme = &parsed.themes[0];
        assert_eq!(theme.id, "obsidian-amber");
        assert_eq!(theme.label, "Obsidian Amber");
        assert!(!theme.light);
        assert_eq!(theme.palette.base, 0x111215);
        assert_eq!(theme.palette.accent, 0xf59e0b);
        assert_eq!(theme.palette.text, 0xf8fafc);
        assert_eq!(
            theme.palette.accent_ink,
            OverlayPalette::default_dark().accent_ink
        );
    }

    #[test]
    fn parses_multi_theme_array_with_auto_dark_light_and_accent_borders() {
        let sample = r##"
product_name = "MithrilZip Studio"
default_dark_theme = "slate-dark"
default_light_theme = "alabaster-light"
update_redirect_url = "https://example.com/studio"

[[themes]]
id = "slate-dark"
label = "Slate Dark"
mode = "dark"
base = "#141517"
card = "#1B1C20"
text = "#ECEAE4"
muted = "#9C9A93"
accent = "#4EA8DE"
accent_end = "#74C0FC"
accent_ink = "#111214"
border_accent = "#4EA8DE"
border_subtle = "#2A2C32"
selection_bg = "#1D2A33"
selection_border = "#4EA8DE"
progress_fill = "#74C0FC"

[[themes]]
id = "alabaster-light"
label = "Alabaster Light"
mode = "light"
base = "#F6F5F1"
card = "#ECEAE3"
text = "#1F1E1B"
muted = "#5E5B52"
accent = "#1D6FA5"
link = "#155480"
border_accent = "#2B7CB3"
selection_bg = "#DCEAF4"
selection_border = "#1D6FA5"
"##;
        let parsed = parse_edition_toml(sample).unwrap();
        assert_eq!(parsed.product_name.as_deref(), Some("MithrilZip Studio"));
        assert_eq!(parsed.default_dark_theme.as_deref(), Some("slate-dark"));
        assert_eq!(
            parsed.default_light_theme.as_deref(),
            Some("alabaster-light")
        );
        assert_eq!(parsed.themes.len(), 2);

        let dark = &parsed.themes[0];
        assert_eq!(dark.id, "slate-dark");
        assert!(!dark.light);
        assert_eq!(dark.palette.border_accent, Some(0x4EA8DE));
        assert_eq!(dark.palette.border_subtle, Some(0x2A2C32));
        assert_eq!(dark.palette.selection, 0x1D2A33);
        assert_eq!(dark.palette.selected_line, 0x4EA8DE);
        assert_eq!(dark.palette.progress_fill, Some(0x74C0FC));

        let light = &parsed.themes[1];
        assert_eq!(light.id, "alabaster-light");
        assert!(light.light);
        assert_eq!(light.palette.link, Some(0x155480));
        assert_eq!(light.palette.border_accent, Some(0x2B7CB3));
        assert_eq!(light.palette.selection, 0xDCEAF4);
        assert_eq!(light.palette.selected_line, 0x1D6FA5);
    }

    #[test]
    fn rejects_invalid_config_values_and_duplicate_theme_ids() {
        assert!(parse_edition_toml("update_redirect_url = \"http://example.com\"").is_err());
        assert!(parse_edition_toml("theme_id = \"Has Spaces\"").is_err());
        assert!(parse_edition_toml("[palette]\nbase = \"#zzzzzz\"").is_err());
        assert!(
            parse_edition_toml("[[themes]]\nid = \"a\"\nlabel = \"A\"\nmode = \"neon\"").is_err()
        );
        assert!(
            parse_edition_toml(
                "[[themes]]\nid = \"dup\"\nlabel = \"One\"\n[[themes]]\nid = \"dup\"\nlabel = \"Two\""
            )
            .is_err()
        );
    }
}
