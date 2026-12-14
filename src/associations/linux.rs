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
