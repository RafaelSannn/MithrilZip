#[path = "src/overlay_spec.rs"]
mod overlay_spec;

use std::{
    env, fs,
    path::{Path, PathBuf},
};

fn escape_rust_str(value: &str) -> String {
    format!("{value:?}")
}

fn escape_rc_path(path: &Path) -> String {
    path.to_string_lossy()
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
}

fn opt_str_code(value: Option<&str>) -> String {
    value
        .map(|s| format!("Some({})", escape_rust_str(s)))
        .unwrap_or_else(|| "None".to_owned())
}

fn opt_hex_code(value: Option<u32>) -> String {
    value
        .map(|v| format!("Some(0x{v:06x})"))
        .unwrap_or_else(|| "None".to_owned())
}

fn main() {
    println!("cargo:rustc-check-cfg=cfg(mithrilzip_overlay_theme)");
    println!("cargo:rustc-check-cfg=cfg(mithrilzip_overlay_ext)");
    println!("cargo:rerun-if-changed=integration/windows/mithrilzip.rc");
    println!("cargo:rerun-if-changed=assets/mithrilzip.ico");
    println!("cargo:rerun-if-changed=assets/mithrilzip.png");
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-env-changed=CARGO_PKG_VERSION");
    println!("cargo:rerun-if-env-changed=MITHRILZIP_OVERLAY_DIR");

    let manifest_dir =
        PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR is set"));

    let overlay_dir = env::var_os("MITHRILZIP_OVERLAY_DIR")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from);

    let mut overlay = overlay_spec::EditionOverlay::default();
    let mut overlay_ico: Option<PathBuf> = None;
    let mut app_icon_png = manifest_dir.join("assets").join("mithrilzip.png");
    let mut has_ext_mod = false;

    if let Some(dir) = &overlay_dir {
        let edition_toml = dir.join("edition.toml");
        println!("cargo:rerun-if-changed={}", edition_toml.display());
        if edition_toml.is_file() {
            let contents = fs::read_to_string(&edition_toml)
                .expect("Could not read MITHRILZIP_OVERLAY_DIR/edition.toml");
            overlay = overlay_spec::parse_edition_toml(&contents)
                .unwrap_or_else(|err| panic!("Invalid overlay config: {err}"));
        }

        let ico_candidate = dir.join("assets").join("mithrilzip.ico");
        println!("cargo:rerun-if-changed={}", ico_candidate.display());
        if ico_candidate.is_file() {
            overlay_ico = Some(ico_candidate);
        }

        let png_candidate = dir.join("assets").join("mithrilzip.png");
        println!("cargo:rerun-if-changed={}", png_candidate.display());
        if png_candidate.is_file() {
            app_icon_png = png_candidate;
        }

        let ext_candidate = dir.join("ext").join("mod.rs");
        println!("cargo:rerun-if-changed={}", ext_candidate.display());
        if ext_candidate.is_file() {
            let ext_src = fs::read_to_string(&ext_candidate)
                .expect("Could not read MITHRILZIP_OVERLAY_DIR/ext/mod.rs");
            fs::write(out_dir.join("overlay_ext.rs"), ext_src)
                .expect("Could not write OUT_DIR/overlay_ext.rs");
            has_ext_mod = true;
            println!("cargo:rustc-cfg=mithrilzip_overlay_ext");
        }
    }

    println!(
        "cargo:rustc-env=MITHRILZIP_APP_ICON_PNG={}",
        app_icon_png.display()
    );

    if !overlay.themes.is_empty() {
        println!("cargo:rustc-cfg=mithrilzip_overlay_theme");
    }

    let product_name_code = opt_str_code(overlay.product_name.as_deref());
    let default_theme_code = opt_str_code(overlay.default_theme.as_deref());
    let default_dark_code = opt_str_code(overlay.default_dark_theme.as_deref());
    let default_light_code = opt_str_code(overlay.default_light_theme.as_deref());
    let redirect_url_code = opt_str_code(overlay.update_redirect_url.as_deref());

    let mut themes_entries = String::new();
    for theme in &overlay.themes {
        let p = theme.palette;
        themes_entries.push_str(&format!(
            "    crate::theme::OverlayThemeSpec {{\n\
                 id: {},\n\
                 label: {},\n\
                 light: {},\n\
                 palette: crate::theme::Palette {{\n\
                     base: 0x{:06x},\n\
                     top: 0x{:06x},\n\
                     depth: 0x{:06x},\n\
                     card: 0x{:06x},\n\
                     list: 0x{:06x},\n\
                     control: 0x{:06x},\n\
                     hover: 0x{:06x},\n\
                     line: 0x{:06x},\n\
                     text: 0x{:06x},\n\
                     muted: 0x{:06x},\n\
                     accent: 0x{:06x},\n\
                     accent_end: 0x{:06x},\n\
                     accent_ink: 0x{:06x},\n\
                     selection: 0x{:06x},\n\
                     selected_line: 0x{:06x},\n\
                     success: 0x{:06x},\n\
                     error: 0x{:06x},\n\
                     warning: 0x{:06x},\n\
                     border_accent: {},\n\
                     border_subtle: {},\n\
                     progress_fill: {},\n\
                     link: {},\n\
                 }},\n\
             }},\n",
            escape_rust_str(&theme.id),
            escape_rust_str(&theme.label),
            theme.light,
            p.base,
            p.top,
            p.depth,
            p.card,
            p.list,
            p.control,
            p.hover,
            p.line,
            p.text,
            p.muted,
            p.accent,
            p.accent_end,
            p.accent_ink,
            p.selection,
            p.selected_line,
            p.success,
            p.error,
            p.warning,
            opt_hex_code(p.border_accent),
            opt_hex_code(p.border_subtle),
            opt_hex_code(p.progress_fill),
            opt_hex_code(p.link),
        ));
    }

    let ext_block = if has_ext_mod {
        "#[allow(dead_code)]\npub mod ext {\n    include!(concat!(env!(\"OUT_DIR\"), \"/overlay_ext.rs\"));\n}\n"
    } else {
        "#[allow(dead_code)]\npub mod ext {\n    pub fn on_startup() {}\n    pub fn paint_window_accent(_ui: &eframe::egui::Ui, _theme: crate::theme::Theme) {}\n}\n"
    };

    let overlay_rs = format!(
        "#[allow(dead_code)]\n\
         pub const PRODUCT_NAME: Option<&str> = {product_name_code};\n\
         #[allow(dead_code)]\n\
         pub const DEFAULT_THEME: Option<&str> = {default_theme_code};\n\
         #[allow(dead_code)]\n\
         pub const DEFAULT_DARK_THEME: Option<&str> = {default_dark_code};\n\
         #[allow(dead_code)]\n\
         pub const DEFAULT_LIGHT_THEME: Option<&str> = {default_light_code};\n\
         #[allow(dead_code)]\n\
         pub const UPDATE_REDIRECT_URL: Option<&str> = {redirect_url_code};\n\
         #[allow(dead_code)]\n\
         pub const THEMES: &[crate::theme::OverlayThemeSpec] = &[\n\
         {themes_entries}\
         ];\n\
         {ext_block}"
    );
    fs::write(out_dir.join("overlay_config.rs"), overlay_rs)
        .expect("Could not write overlay_config.rs");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && env::var_os("CARGO_FEATURE_DESKTOP").is_some()
    {
        let major: u16 = env::var("CARGO_PKG_VERSION_MAJOR")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let minor: u16 = env::var("CARGO_PKG_VERSION_MINOR")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let patch: u16 = env::var("CARGO_PKG_VERSION_PATCH")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let icon_path = overlay_ico
            .as_deref()
            .map(escape_rc_path)
            .unwrap_or_else(|| "assets\\\\mithrilzip.ico".to_owned());
        let product_rc = overlay
            .product_name
            .as_deref()
            .unwrap_or("MithrilZip")
            .replace('\\', "\\\\")
            .replace('"', "\\\"");
        let version_header = out_dir.join("mithrilzip-version.h");
        let header_contents = format!(
            "#define MITHRILZIP_VER_NUMERIC {major},{minor},{patch},0\n\
             #define MITHRILZIP_VER_STRING \"{major}.{minor}.{patch}.0\\0\"\n\
             #define MITHRILZIP_ICON_PATH \"{icon_path}\"\n\
             #define MITHRILZIP_PRODUCT_NAME \"{product_rc}\\0\"\n"
        );
        fs::write(&version_header, header_contents).expect("Could not write mithrilzip-version.h");

        embed_resource::compile_for(
            "integration/windows/mithrilzip.rc",
            ["mithrilzip"],
            embed_resource::ParamsIncludeDirs([out_dir.as_path()]),
        )
        .manifest_optional()
        .expect("Could not embed the MithrilZip Windows icon and version metadata");
    }
}
