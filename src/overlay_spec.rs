// Shared zero-dependency parser for optional `MITHRILZIP_OVERLAY_DIR/edition.toml`.
// Compiled by both `build.rs` and the desktop binary (for unit testing).

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EditionOverlay {
    pub product_name: Option<String>,
    pub theme_id: Option<String>,
    pub theme_label: Option<String>,
    pub theme_light: bool,
    pub default_theme: Option<String>,
    pub update_redirect_url: Option<String>,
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
}

impl Default for OverlayPalette {
    fn default() -> Self {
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
        }
    }
}

pub fn parse_edition_toml(input: &str) -> Result<EditionOverlay, String> {
    let mut overlay = EditionOverlay::default();
    let mut in_palette = false;

    for (index, raw_line) in input.lines().enumerate() {
        let line_no = index + 1;
        let line = strip_toml_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            let section = line[1..line.len() - 1].trim();
            in_palette = section == "palette";
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(format!("edition.toml:{line_no}: expected key = value"));
        };
        let key = key.trim();
        let value = value.trim();
        if in_palette {
            let color = parse_hex_color(value)
                .ok_or_else(|| format!("edition.toml:{line_no}: invalid hex color for {key}"))?;
            match key {
                "base" => overlay.palette.base = color,
                "top" => overlay.palette.top = color,
                "depth" => overlay.palette.depth = color,
                "card" => overlay.palette.card = color,
                "list" => overlay.palette.list = color,
                "control" => overlay.palette.control = color,
                "hover" => overlay.palette.hover = color,
                "line" => overlay.palette.line = color,
                "text" => overlay.palette.text = color,
                "muted" => overlay.palette.muted = color,
                "accent" => overlay.palette.accent = color,
                "accent_end" => overlay.palette.accent_end = color,
                "accent_ink" => overlay.palette.accent_ink = color,
                "selection" => overlay.palette.selection = color,
                "selected_line" => overlay.palette.selected_line = color,
                "success" => overlay.palette.success = color,
                "error" => overlay.palette.error = color,
                "warning" => overlay.palette.warning = color,
                _ => {}
            }
            continue;
        }

        match key {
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
                    if !s
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                    {
                        return Err(format!(
                            "edition.toml:{line_no}: theme_id must be lowercase ASCII/digits/hyphens"
                        ));
                    }
                    overlay.theme_id = Some(s);
                }
            }
            "theme_label" => {
                let s = parse_toml_string(value)
                    .ok_or_else(|| format!("edition.toml:{line_no}: invalid theme_label"))?;
                if !s.is_empty() {
                    overlay.theme_label = Some(s);
                }
            }
            "theme_light" => match value {
                "true" => overlay.theme_light = true,
                "false" => overlay.theme_light = false,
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
    fn parses_edition_toml_fields_and_palette() {
        let sample = r##"
# Optional overlay config
product_name = "MithrilZip Custom"
theme_id = "obsidian-amber"
theme_label = "Obsidian Amber"
theme_light = false
default_theme = "obsidian-amber"
update_redirect_url = "https://ko-fi.com/rafaelsannn"

[palette]
base = "#111215"
accent = "0xf59e0b"
text = "#f8fafc"
"##;
        let parsed = parse_edition_toml(sample).unwrap();
        assert_eq!(parsed.product_name.as_deref(), Some("MithrilZip Custom"));
        assert_eq!(parsed.theme_id.as_deref(), Some("obsidian-amber"));
        assert_eq!(parsed.theme_label.as_deref(), Some("Obsidian Amber"));
        assert!(!parsed.theme_light);
        assert_eq!(parsed.default_theme.as_deref(), Some("obsidian-amber"));
        assert_eq!(
            parsed.update_redirect_url.as_deref(),
            Some("https://ko-fi.com/rafaelsannn")
        );
        assert_eq!(parsed.palette.base, 0x111215);
        assert_eq!(parsed.palette.accent, 0xf59e0b);
        assert_eq!(parsed.palette.text, 0xf8fafc);
        // Unspecified fields keep safe defaults.
        assert_eq!(
            parsed.palette.accent_ink,
            OverlayPalette::default().accent_ink
        );
    }

    #[test]
    fn rejects_non_https_redirect_and_invalid_hex() {
        assert!(parse_edition_toml("update_redirect_url = \"http://example.com\"").is_err());
        assert!(parse_edition_toml("theme_id = \"Has Spaces\"").is_err());
        assert!(parse_edition_toml("[palette]\nbase = \"#zzzzzz\"").is_err());
    }
}
