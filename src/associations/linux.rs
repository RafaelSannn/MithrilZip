use super::*;
use std::{
    collections::HashMap,
    env, fs,
    os::unix::fs::PermissionsExt,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const APP_ICON_PNG: &[u8] = include_bytes!(env!("MITHRILZIP_APP_ICON_PNG"));
const DOLPHIN_ARCHIVE_MENU: &str = "mithrilzip-dolphin.desktop";
const DOLPHIN_COMPRESS_MENU: &str = "mithrilzip-dolphin-compress.desktop";

fn desktop_executable() -> Result<PathBuf> {
    resolve_linux_desktop_executable(env::var_os("APPIMAGE"), env::current_exe())
}

fn xdg_config_home() -> Result<PathBuf> {
    if let Some(dir) = env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(dir));
    }
    let home = env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .ok_or_else(|| Error::new("HOME is not set; cannot locate XDG config directory."))?;
    Ok(PathBuf::from(home).join(".config"))
}

fn xdg_data_home() -> Result<PathBuf> {
    if let Some(dir) = env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(dir));
    }
    let home = env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .ok_or_else(|| Error::new("HOME is not set; cannot locate XDG data directory."))?;
    Ok(PathBuf::from(home).join(".local").join("share"))
}

fn desktop_prefixes() -> Vec<String> {
    env::var("XDG_CURRENT_DESKTOP")
        .ok()
        .map(|raw| {
            raw.split(':')
                .map(|part| part.trim().to_ascii_lowercase())
                .filter(|part| !part.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

fn mimeapps_search_paths() -> Vec<PathBuf> {
    let desktops = desktop_prefixes();
    let mut paths = Vec::new();
    let mut push_dir = |dir: PathBuf| {
        for desktop in &desktops {
            paths.push(dir.join(format!("{desktop}-mimeapps.list")));
        }
        paths.push(dir.join("mimeapps.list"));
    };

    if let Ok(config_home) = xdg_config_home() {
        push_dir(config_home);
    }
    let config_dirs = env::var("XDG_CONFIG_DIRS")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| "/etc/xdg".to_owned());
    for dir in config_dirs.split(':').filter(|d| !d.is_empty()) {
        push_dir(PathBuf::from(dir));
    }
    if let Ok(data_home) = xdg_data_home() {
        push_dir(data_home.join("applications"));
    }
    let data_dirs = env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".to_owned());
    for dir in data_dirs.split(':').filter(|d| !d.is_empty()) {
        push_dir(PathBuf::from(dir).join("applications"));
    }
    paths
}

fn desktop_entry_exists() -> bool {
    if let Ok(data_home) = xdg_data_home()
        && data_home
            .join("applications")
            .join(LINUX_DESKTOP_ID)
            .is_file()
    {
        return true;
    }
    [
        Path::new("/usr/local/share/applications"),
        Path::new("/usr/share/applications"),
    ]
    .iter()
    .any(|dir| dir.join(LINUX_DESKTOP_ID).is_file())
}

fn run_command_bounded(program: &str, args: &[&str], timeout_ms: u64) -> Option<String> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if !status.success() {
                    return None;
                }
                let output = child.wait_with_output().ok()?;
                let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
                return (!text.is_empty()).then_some(text);
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                thread::sleep(Duration::from_millis(10));
            }
            Err(_) => return None,
        }
    }
}

fn query_xdg_mime_default(mime: &str) -> Option<String> {
    run_command_bounded("xdg-mime", &["query", "default", mime], 500)
}

fn write_atomic(path: &Path, bytes: &[u8], mode: Option<u32>) -> Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| Error::new("Invalid target path."))?;
    fs::create_dir_all(parent)?;
    let temp = parent.join(format!(
        ".{}.tmp.{}",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("mithrilzip"),
        std::process::id()
    ));
    fs::write(&temp, bytes)?;
    if let Some(mode) = mode {
        fs::set_permissions(&temp, fs::Permissions::from_mode(mode))?;
    }
    if let Err(err) = fs::rename(&temp, path) {
        let _ = fs::remove_file(&temp);
        return Err(err.into());
    }
    Ok(())
}

fn install_user_icon(data_home: &Path) -> Result<()> {
    let icon_path = data_home
        .join("icons")
        .join("hicolor")
        .join("256x256")
        .join("apps")
        .join("mithrilzip.png");
    write_atomic(&icon_path, APP_ICON_PNG, None)
}

fn blend_pixel(img: &mut image::RgbaImage, x: u32, y: u32, src: [u8; 4]) {
    if x >= img.width() || y >= img.height() || src[3] == 0 {
        return;
    }
    let dst = img.get_pixel_mut(x, y);
    let sa = f32::from(src[3]) / 255.0;
    let da = f32::from(dst[3]) / 255.0;
    let out_a = sa + da * (1.0 - sa);
    if out_a <= 0.0 {
        return;
    }
    for c in 0..3 {
        let v = (f32::from(src[c]) * sa + f32::from(dst[c]) * da * (1.0 - sa)) / out_a;
        dst[c] = v.round().clamp(0.0, 255.0) as u8;
    }
    dst[3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
}

fn fill_circle(img: &mut image::RgbaImage, cx: f32, cy: f32, radius: f32, color: [u8; 4]) {
    let x0 = (cx - radius - 1.0).max(0.0) as u32;
    let y0 = (cy - radius - 1.0).max(0.0) as u32;
    let x1 = ((cx + radius + 1.0).ceil() as u32).min(img.width());
    let y1 = ((cy + radius + 1.0).ceil() as u32).min(img.height());
    for y in y0..y1 {
        for x in x0..x1 {
            let dist = ((x as f32 + 0.5 - cx).hypot(y as f32 + 0.5 - cy)) - radius;
            let cov = (0.5 - dist).clamp(0.0, 1.0);
            if cov > 0.0 {
                let mut c = color;
                c[3] = (f32::from(color[3]) * cov).round() as u8;
                blend_pixel(img, x, y, c);
            }
        }
    }
}

fn fill_rect(img: &mut image::RgbaImage, x0: u32, y0: u32, x1: u32, y1: u32, color: [u8; 4]) {
    for y in y0..y1.min(img.height()) {
        for x in x0..x1.min(img.width()) {
            blend_pixel(img, x, y, color);
        }
    }
}

fn draw_thick_segment(
    img: &mut image::RgbaImage,
    a: (f32, f32),
    b: (f32, f32),
    half_width: f32,
    color: [u8; 4],
) {
    let x0 = (a.0.min(b.0) - half_width - 1.0).max(0.0) as u32;
    let y0 = (a.1.min(b.1) - half_width - 1.0).max(0.0) as u32;
    let x1 = ((a.0.max(b.0) + half_width + 1.0).ceil() as u32).min(img.width());
    let y1 = ((a.1.max(b.1) + half_width + 1.0).ceil() as u32).min(img.height());
    let dx = b.0 - a.0;
    let dy = b.1 - a.1;
    let len_sq = (dx * dx + dy * dy).max(1e-6);
    for y in y0..y1 {
        for x in x0..x1 {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let t = (((px - a.0) * dx + (py - a.1) * dy) / len_sq).clamp(0.0, 1.0);
            let dist = (px - (a.0 + t * dx)).hypot(py - (a.1 + t * dy)) - half_width;
            let cov = (0.5 - dist).clamp(0.0, 1.0);
            if cov > 0.0 {
                let mut c = color;
                c[3] = (f32::from(color[3]) * cov).round() as u8;
                blend_pixel(img, x, y, c);
            }
        }
    }
}

fn render_action_icon_rgba(base: &image::RgbaImage, kind: &str) -> image::RgbaImage {
    let mut img = base.clone();
    let fill = match kind {
        "extract" => [20, 154, 114, 255],
        "folder" => [27, 126, 168, 255],
        "test" => [31, 157, 85, 255],
        "hash" => [59, 104, 168, 255],
        _ => [14, 138, 106, 255],
    };
    let halo = [7, 22, 17, 245];
    let fg = [244, 255, 250, 255];

    fill_circle(&mut img, 184.0, 184.0, 68.0, halo);
    fill_circle(&mut img, 184.0, 184.0, 58.0, fill);

    match kind {
        "extract" => {
            // Upward arrow head + stem + base tray
            for row in 0..32u32 {
                let half = (row * 30) / 31;
                fill_rect(&mut img, 184 - half, 142 + row, 185 + half, 143 + row, fg);
            }
            fill_rect(&mut img, 173, 174, 195, 206, fg);
            fill_rect(&mut img, 152, 212, 216, 226, fg);
        }
        "folder" => {
            fill_rect(&mut img, 148, 154, 184, 174, fg);
            fill_rect(&mut img, 148, 164, 220, 216, fg);
        }
        "test" => {
            draw_thick_segment(&mut img, (152.0, 186.0), (175.0, 210.0), 9.0, fg);
            draw_thick_segment(&mut img, (175.0, 210.0), (218.0, 158.0), 9.0, fg);
        }
        "hash" => {
            fill_rect(&mut img, 164, 148, 178, 220, fg);
            fill_rect(&mut img, 190, 148, 204, 220, fg);
            fill_rect(&mut img, 148, 166, 220, 180, fg);
            fill_rect(&mut img, 148, 190, 220, 204, fg);
        }
        _ => {
            fill_rect(&mut img, 174, 146, 194, 222, fg);
            fill_rect(&mut img, 146, 174, 222, 194, fg);
        }
    }
    img
}

fn encode_png(img: &image::RgbaImage) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut cursor = std::io::Cursor::new(&mut bytes);
    image::DynamicImage::ImageRgba8(img.clone())
        .write_to(&mut cursor, image::ImageFormat::Png)
        .map_err(|err| Error::new(format!("Could not encode action icon PNG: {err}")))?;
    Ok(bytes)
}

fn install_action_icons(data_home: &Path) -> Result<()> {
    let base = image::load_from_memory(APP_ICON_PNG)
        .map_err(|err| Error::new(format!("Could not decode embedded app icon: {err}")))?
        .resize_exact(256, 256, image::imageops::FilterType::Lanczos3)
        .to_rgba8();
    for kind in ["extract", "folder", "test", "hash", "compress"] {
        let full = render_action_icon_rgba(&base, kind);
        let small = image::imageops::resize(&full, 48, 48, image::imageops::FilterType::Lanczos3);
        let file = format!("mithrilzip-action-{kind}.png");
        write_atomic(
            &data_home
                .join("icons")
                .join("hicolor")
                .join("256x256")
                .join("apps")
                .join(&file),
            &encode_png(&full)?,
            None,
        )?;
        write_atomic(
            &data_home
                .join("icons")
                .join("hicolor")
                .join("48x48")
                .join("apps")
                .join(&file),
            &encode_png(&small)?,
            None,
        )?;
    }
    Ok(())
}

fn run_quiet(program: &str, args: &[&str]) {
    let _ = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

fn refresh_desktop_caches(data_home: &Path) {
    let hicolor = data_home.join("icons").join("hicolor");
    if let Some(dir) = hicolor.to_str() {
        run_quiet("gtk-update-icon-cache", &["-f", "-t", dir]);
    }
    let apps_dir = data_home.join("applications");
    if let Some(dir) = apps_dir.to_str() {
        run_quiet("update-desktop-database", &[dir]);
    }
    if Command::new("kbuildsycoca6")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_err()
    {
        run_quiet("kbuildsycoca5", &[]);
    }
    if env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some() {
        run_quiet(
            "dbus-send",
            &[
                "--session",
                "--type=signal",
                "/KIconLoader",
                "org.kde.KIconLoader.iconChanged",
                "int32:0",
            ],
        );
    }
}

pub fn query_statuses() -> Result<Vec<(&'static str, AssociationStatus)>> {
    let mimeapps_files: Vec<String> = mimeapps_search_paths()
        .into_iter()
        .filter_map(|path| fs::read_to_string(path).ok())
        .collect();
    let has_desktop = desktop_entry_exists();
    let mut cache: HashMap<&'static str, Option<String>> = HashMap::new();

    let mut statuses = Vec::with_capacity(FORMAT_SPECS.len());
    for spec in FORMAT_SPECS {
        let primary_mime = spec.mime_types[0];
        let default_handler = cache.entry(primary_mime).or_insert_with(|| {
            mimeapps_files
                .iter()
                .find_map(|contents| parse_mimeapps_default(contents, primary_mime))
                .or_else(|| {
                    has_desktop
                        .then(|| query_xdg_mime_default(primary_mime))
                        .flatten()
                })
        });
        let status = if default_handler
            .as_deref()
            .is_some_and(is_mithrilzip_desktop_id)
        {
            AssociationStatus::Default
        } else {
            AssociationStatus::Unassociated
        };
        statuses.push((spec.extension, status));
    }
    Ok(statuses)
}

pub fn apply_selections(selected: &BTreeSet<String>, _lang: Lang) -> Result<ApplyReport> {
    let exe = desktop_executable()?;
    let data_home = xdg_data_home()?;
    let config_home = xdg_config_home()?;
    let apps_dir = data_home.join("applications");

    install_user_icon(&data_home)?;
    install_action_icons(&data_home)?;
    let desktop_path = apps_dir.join(LINUX_DESKTOP_ID);
    write_atomic(
        &desktop_path,
        render_linux_desktop_entry(&exe).as_bytes(),
        None,
    )?;

    let normalized_selected: BTreeSet<String> = selected
        .iter()
        .filter_map(|ext| normalize_extension(ext))
        .collect();
    let mut wanted_mimes: BTreeSet<&'static str> = BTreeSet::new();
    for spec in FORMAT_SPECS {
        if normalized_selected.contains(spec.extension) {
            wanted_mimes.extend(spec.mime_types.iter().copied());
        }
    }
    let mut unwanted_mimes: BTreeSet<&'static str> = BTreeSet::new();
    for spec in FORMAT_SPECS {
        for &mime in spec.mime_types {
            if !wanted_mimes.contains(mime) {
                unwanted_mimes.insert(mime);
            }
        }
    }

    let mut xdg_mime_applied = false;
    if !wanted_mimes.is_empty() {
        let mut cmd = Command::new("xdg-mime");
        cmd.args(["default", LINUX_DESKTOP_ID]);
        for &mime in &wanted_mimes {
            cmd.arg(mime);
        }
        xdg_mime_applied = cmd
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success());
    }

    let mimeapps_path = config_home.join("mimeapps.list");
    let existing = fs::read_to_string(&mimeapps_path).unwrap_or_default();
    let fallback_adds = if xdg_mime_applied {
        BTreeSet::new()
    } else {
        wanted_mimes
    };
    if !fallback_adds.is_empty() || !unwanted_mimes.is_empty() {
        let updated =
            update_mimeapps_list(&existing, &fallback_adds, &unwanted_mimes, LINUX_DESKTOP_ID);
        if updated != existing && (!updated.is_empty() || mimeapps_path.exists()) {
            write_atomic(&mimeapps_path, updated.as_bytes(), None)?;
        }
    }

    // Best-effort refresh of user desktop, icon, and KDE Plasma caches.
    refresh_desktop_caches(&data_home);

    let statuses = query_statuses()?;
    Ok(ApplyReport {
        statuses,
        needs_windows_confirm: Vec::new(),
    })
}

pub fn dolphin_kio_available() -> bool {
    xdg_data_home().is_ok_and(|dir| dir.join("kio").is_dir())
        || desktop_prefixes().iter().any(|part| part.contains("kde"))
}

fn is_executable_file(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

pub fn dolphin_service_menu_installed() -> bool {
    xdg_data_home().is_ok_and(|dir| {
        let menus = dir.join("kio").join("servicemenus");
        is_executable_file(&menus.join(DOLPHIN_ARCHIVE_MENU))
            && is_executable_file(&menus.join(DOLPHIN_COMPRESS_MENU))
    })
}

pub fn install_dolphin_service_menu() -> Result<PathBuf> {
    let exe = desktop_executable()?;
    let data_home = xdg_data_home()?;
    install_user_icon(&data_home)?;
    install_action_icons(&data_home)?;
    let menus = data_home.join("kio").join("servicemenus");
    let target = menus.join(DOLPHIN_ARCHIVE_MENU);
    // KDE Plasma 6 KIO requires user servicemenus to be executable (0755).
    write_atomic(
        &target,
        render_dolphin_service_menu(&exe).as_bytes(),
        Some(0o755),
    )?;
    write_atomic(
        &menus.join(DOLPHIN_COMPRESS_MENU),
        render_dolphin_compress_service_menu(&exe).as_bytes(),
        Some(0o755),
    )?;
    refresh_desktop_caches(&data_home);
    Ok(target)
}
