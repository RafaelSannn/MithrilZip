use crate::{
    chrome::Icon,
    i18n::{Lang, settings_dir},
};
use std::{
    collections::BTreeSet,
    env, fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct VisibilityPolicy {
    pub(super) show_hidden: bool,
    pub(super) show_super_hidden: bool,
}

pub(super) const WIN_FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
const WIN_FILE_ATTRIBUTE_SYSTEM: u32 = 0x4;

pub(super) fn should_show_entry(
    name: &str,
    win_attrs: Option<u32>,
    policy: VisibilityPolicy,
) -> bool {
    if let Some(attrs) = win_attrs {
        let hidden = (attrs & WIN_FILE_ATTRIBUTE_HIDDEN) != 0;
        let system = (attrs & WIN_FILE_ATTRIBUTE_SYSTEM) != 0;
        if hidden && system {
            return policy.show_hidden && policy.show_super_hidden;
        }
        if hidden {
            return policy.show_hidden;
        }
        true
    } else if name.starts_with('.') {
        policy.show_hidden
    } else {
        true
    }
}

#[cfg(windows)]
pub(super) fn load_visibility_policy() -> VisibilityPolicy {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    use windows::core::PCWSTR;

    let read_dword = |value: PCWSTR| -> Option<u32> {
        let mut data = 0u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        let err = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                windows::core::w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced"),
                value,
                RRF_RT_REG_DWORD,
                None,
                Some((&mut data as *mut u32).cast()),
                Some(&mut size),
            )
        };
        err.is_ok().then_some(data)
    };

    VisibilityPolicy {
        show_hidden: read_dword(windows::core::w!("Hidden")) == Some(1),
        show_super_hidden: read_dword(windows::core::w!("ShowSuperHidden")) == Some(1),
    }
}

#[cfg(not(windows))]
pub(super) fn load_visibility_policy() -> VisibilityPolicy {
    VisibilityPolicy::default()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SidebarPlace {
    pub(super) icon: Icon,
    pub(super) label: String,
    pub(super) path: PathBuf,
    pub(super) remapped: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SidebarDrive {
    pub(super) path: PathBuf,
    pub(super) label: String,
}

pub(super) fn home_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        env::var_os("USERPROFILE").map(PathBuf::from)
    } else {
        env::var_os("HOME").map(PathBuf::from)
    }
}

pub(super) fn initial_dir() -> PathBuf {
    if let Some(saved) = settings_dir()
        .and_then(|root| fs::read_to_string(root.join("last-dir")).ok())
        .map(|s| PathBuf::from(s.trim()))
        .filter(|path| path.is_dir())
    {
        return saved;
    }
    #[cfg(windows)]
    if let Some(downloads) = known_folder(&windows::Win32::UI::Shell::FOLDERID_Downloads) {
        return downloads;
    }
    if let Some(home) = home_dir() {
        let downloads = home.join("Downloads");
        if downloads.is_dir() {
            return downloads;
        }
        if home.is_dir() {
            return home;
        }
    }
    env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

pub(super) fn save_last_dir(dir: &Path) {
    if let Some(root) = settings_dir()
        && fs::create_dir_all(&root).is_ok()
    {
        let _ = fs::write(root.join("last-dir"), dir.to_string_lossy().as_bytes());
    }
}

pub(super) fn normalize_dir(path: &Path) -> PathBuf {
    let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let text = abs.to_string_lossy();
    if let Some(stripped) = text.strip_prefix(r"\\?\") {
        PathBuf::from(stripped)
    } else {
        abs
    }
}

fn path_compare_key(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let trimmed = if cfg!(windows) {
        let s = raw.trim_end_matches(['\\', '/']);
        if s.is_empty() { raw.as_ref() } else { s }
    } else if raw.len() > 1 {
        raw.trim_end_matches('/')
    } else {
        raw.as_ref()
    };
    if cfg!(windows) {
        trimmed.to_ascii_lowercase()
    } else {
        trimmed.to_owned()
    }
}

pub(super) fn same_path(a: &Path, b: &Path) -> bool {
    path_compare_key(a) == path_compare_key(b)
}

fn is_remapped_outside_profile(path: &Path, profile: Option<&Path>) -> bool {
    let Some(profile) = profile else {
        return false;
    };
    let p_key = path_compare_key(path);
    let root_key = path_compare_key(profile);
    if p_key == root_key {
        return false;
    }
    let sep = if cfg!(windows) { '\\' } else { '/' };
    let Some(rest) = p_key.strip_prefix(&root_key) else {
        return true;
    };
    !rest.starts_with(sep) && !rest.starts_with('/')
}

fn dedupe_sidebar_places(
    standard: Vec<SidebarPlace>,
    pinned: Vec<(String, PathBuf)>,
) -> Vec<SidebarPlace> {
    let mut seen = BTreeSet::new();
    let mut result = Vec::with_capacity(standard.len() + pinned.len());
    for place in standard {
        if seen.insert(path_compare_key(&place.path)) {
            result.push(place);
        }
    }
    for (label, path) in pinned {
        if seen.insert(path_compare_key(&path)) {
            result.push(SidebarPlace {
                icon: Icon::Pin,
                label,
                path,
                remapped: false,
            });
        }
    }
    result
}

#[cfg(any(not(windows), test))]
fn parse_xdg_user_dirs(contents: &str, home: &Path) -> std::collections::BTreeMap<String, PathBuf> {
    let mut map = std::collections::BTreeMap::new();
    for raw_line in contents.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if !key.starts_with("XDG_") || !key.ends_with("_DIR") {
            continue;
        }
        let mut val = value.trim();
        if val.starts_with('"') && val.ends_with('"') && val.len() >= 2 {
            val = &val[1..val.len() - 1];
        }
        let unescaped = val.replace(r#"\""#, "\"").replace(r"\\", r"\");
        let expanded = if unescaped == "$HOME" || unescaped == "${HOME}" {
            home.to_path_buf()
        } else if let Some(rest) = unescaped
            .strip_prefix("$HOME/")
            .or_else(|| unescaped.strip_prefix("${HOME}/"))
        {
            home.join(rest)
        } else if unescaped.is_empty() {
            continue;
        } else {
            PathBuf::from(unescaped)
        };
        map.insert(key.to_owned(), expanded);
    }
    map
}

#[cfg(windows)]
fn known_folder(id: &windows::core::GUID) -> Option<PathBuf> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{KF_FLAG_DEFAULT, SHGetKnownFolderPath};

    let raw = unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()? };
    let text = unsafe { raw.to_string().ok() };
    unsafe { CoTaskMemFree(Some(raw.as_ptr().cast())) };
    let path = PathBuf::from(text?);
    path.is_dir().then(|| normalize_dir(&path))
}

#[cfg(windows)]
fn enumerate_quick_access_pins() -> Vec<(String, PathBuf)> {
    use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
    use windows::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize,
    };
    use windows::Win32::UI::Shell::{
        BHID_EnumItems, IEnumShellItems, IShellItem, SHCreateItemFromParsingName,
        SIGDN_FILESYSPATH, SIGDN_NORMALDISPLAY,
    };

    struct ComGuard(bool);
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let _guard = if hr.is_ok() {
        ComGuard(true)
    } else if hr == RPC_E_CHANGED_MODE {
        ComGuard(false)
    } else {
        return Vec::new();
    };

    let Ok(root) = (unsafe {
        SHCreateItemFromParsingName::<_, _, IShellItem>(
            windows::core::w!("shell:::{679f85cb-0220-4080-b29b-5540cc05aab6}"),
            None,
        )
    }) else {
        return Vec::new();
    };
    let Ok(enum_items) =
        (unsafe { root.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems) })
    else {
        return Vec::new();
    };

    let mut pins = Vec::new();
    loop {
        let mut batch = [None];
        let mut fetched = 0u32;
        if unsafe { enum_items.Next(&mut batch, Some(&mut fetched)) }.is_err() || fetched == 0 {
            break;
        }
        let Some(item) = batch[0].take() else {
            continue;
        };
        let Ok(raw) = (unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }) else {
            continue;
        };
        let text = unsafe { raw.to_string().ok() };
        unsafe { CoTaskMemFree(Some(raw.as_ptr().cast())) };
        let Some(fs_path) = text else {
            continue;
        };
        // Skip UNC / network paths so Explorer Quick Access never stalls on unreachable shares.
        if fs_path.starts_with(r"\\") {
            continue;
        }
        let path = PathBuf::from(&fs_path);
        if !path.is_dir() {
            continue;
        }
        let normalized = normalize_dir(&path);
        let label = normalized
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .filter(|name| !name.is_empty())
            .or_else(|| {
                let raw_disp = unsafe { item.GetDisplayName(SIGDN_NORMALDISPLAY).ok()? };
                let disp = unsafe { raw_disp.to_string().ok() };
                unsafe { CoTaskMemFree(Some(raw_disp.as_ptr().cast())) };
                disp.filter(|s| !s.trim().is_empty())
            })
            .unwrap_or_else(|| drive_label(&normalized));
        pins.push((label, normalized));
    }
    pins
}

#[cfg(windows)]
pub(super) fn build_sidebar_places(lang: Lang) -> Vec<SidebarPlace> {
    use windows::Win32::UI::Shell::{
        FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music,
        FOLDERID_Pictures, FOLDERID_Profile, FOLDERID_Videos,
    };

    let profile = known_folder(&FOLDERID_Profile)
        .or_else(|| home_dir().filter(|p| p.is_dir()).map(|p| normalize_dir(&p)));
    let mut standard = Vec::with_capacity(7);
    if let Some(home) = profile.clone() {
        standard.push(SidebarPlace {
            icon: Icon::Home,
            label: lang.home_place().to_owned(),
            path: home,
            remapped: false,
        });
    }
    let known = [
        (Icon::Desktop, lang.desktop_place(), &FOLDERID_Desktop),
        (Icon::Extract, lang.downloads_place(), &FOLDERID_Downloads),
        (Icon::Folder, lang.documents_place(), &FOLDERID_Documents),
        (Icon::Pictures, lang.pictures_place(), &FOLDERID_Pictures),
        (Icon::Music, lang.music_place(), &FOLDERID_Music),
        (Icon::Videos, lang.videos_place(), &FOLDERID_Videos),
    ];
    for (icon, label, folder_id) in known {
        if let Some(path) = known_folder(folder_id) {
            let remapped = is_remapped_outside_profile(&path, profile.as_deref());
            standard.push(SidebarPlace {
                icon,
                label: label.to_owned(),
                path,
                remapped,
            });
        }
    }
    dedupe_sidebar_places(standard, enumerate_quick_access_pins())
}

#[cfg(any(not(windows), test))]
fn unescape_xml_entities(input: &str) -> String {
    input
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

#[cfg(any(not(windows), test))]
fn decode_file_uri(uri: &str) -> Option<PathBuf> {
    let raw = uri
        .strip_prefix("file://localhost")
        .or_else(|| uri.strip_prefix("file://"))?;
    let raw = raw.split(['?', '#']).next().unwrap_or(raw);
    if !raw.starts_with('/') {
        return None;
    }
    let bytes = raw.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut idx = 0;
    while idx < bytes.len() {
        if bytes[idx] == b'%'
            && idx + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (
                (bytes[idx + 1] as char).to_digit(16),
                (bytes[idx + 2] as char).to_digit(16),
            )
        {
            decoded.push(((hi << 4) | lo) as u8);
            idx += 3;
            continue;
        }
        decoded.push(bytes[idx]);
        idx += 1;
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        Some(PathBuf::from(std::ffi::OsString::from_vec(decoded)))
    }
    #[cfg(not(unix))]
    {
        Some(PathBuf::from(
            String::from_utf8_lossy(&decoded).into_owned(),
        ))
    }
}

#[cfg(any(not(windows), test))]
fn parse_kde_user_places(xml: &str) -> Vec<(String, PathBuf)> {
    let mut pins = Vec::new();
    let mut rest = xml;
    while let Some(start) = rest.find("<bookmark ") {
        let block_rest = &rest[start..];
        let Some(end) = block_rest.find("</bookmark>") else {
            break;
        };
        let block = &block_rest[..end];
        rest = &block_rest[end + "</bookmark>".len()..];

        if block.contains("<isHidden>true</isHidden>")
            || block.contains("<isSystemItem>true</isSystemItem>")
        {
            continue;
        }
        let Some(href_start) = block.find("href=\"") else {
            continue;
        };
        let after_href = &block[href_start + "href=\"".len()..];
        let Some(href_end) = after_href.find('"') else {
            continue;
        };
        let href = unescape_xml_entities(&after_href[..href_end]);
        let Some(path) = decode_file_uri(&href) else {
            continue;
        };
        let label = block
            .find("<title>")
            .and_then(|t_start| {
                let after = &block[t_start + "<title>".len()..];
                after
                    .find("</title>")
                    .map(|t_end| unescape_xml_entities(after[..t_end].trim()))
            })
            .filter(|title| !title.is_empty())
            .unwrap_or_else(|| drive_label(&path));
        pins.push((label, path));
    }
    pins
}

#[cfg(any(not(windows), test))]
fn parse_gtk_bookmarks(text: &str) -> Vec<(String, PathBuf)> {
    let mut pins = Vec::new();
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let (uri, custom_label) = match line.split_once(' ') {
            Some((u, label)) => (u, label.trim()),
            None => (line, ""),
        };
        let Some(path) = decode_file_uri(uri) else {
            continue;
        };
        let label = if custom_label.is_empty() {
            drive_label(&path)
        } else {
            custom_label.to_owned()
        };
        pins.push((label, path));
    }
    pins
}

#[cfg(not(windows))]
fn enumerate_linux_bookmarks(home: &Path, config_dir: &Path) -> Vec<(String, PathBuf)> {
    let data_home = env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local").join("share"));
    let mut raw = Vec::new();
    if let Ok(xml) = fs::read_to_string(data_home.join("user-places.xbel")) {
        raw.extend(parse_kde_user_places(&xml));
    }
    for rel in ["gtk-3.0/bookmarks", "gtk-4.0/bookmarks"] {
        if let Ok(text) = fs::read_to_string(config_dir.join(rel)) {
            raw.extend(parse_gtk_bookmarks(&text));
        }
    }
    raw.into_iter()
        .filter_map(|(label, path)| path.is_dir().then(|| (label, normalize_dir(&path))))
        .collect()
}

#[cfg(not(windows))]
pub(super) fn build_sidebar_places(lang: Lang) -> Vec<SidebarPlace> {
    let Some(home) = home_dir().filter(|p| p.is_dir()).map(|p| normalize_dir(&p)) else {
        return Vec::new();
    };
    let config_dir = env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".config"));
    let parsed = fs::read_to_string(config_dir.join("user-dirs.dirs"))
        .map(|text| parse_xdg_user_dirs(&text, &home))
        .unwrap_or_default();

    let mut standard = vec![SidebarPlace {
        icon: Icon::Home,
        label: lang.home_place().to_owned(),
        path: home.clone(),
        remapped: false,
    }];
    let defs = [
        (
            Icon::Desktop,
            lang.desktop_place(),
            "XDG_DESKTOP_DIR",
            "Desktop",
        ),
        (
            Icon::Extract,
            lang.downloads_place(),
            "XDG_DOWNLOAD_DIR",
            "Downloads",
        ),
        (
            Icon::Folder,
            lang.documents_place(),
            "XDG_DOCUMENTS_DIR",
            "Documents",
        ),
        (
            Icon::Pictures,
            lang.pictures_place(),
            "XDG_PICTURES_DIR",
            "Pictures",
        ),
        (Icon::Music, lang.music_place(), "XDG_MUSIC_DIR", "Music"),
        (
            Icon::Videos,
            lang.videos_place(),
            "XDG_VIDEOS_DIR",
            "Videos",
        ),
    ];
    for (icon, label, xdg_key, fallback_name) in defs {
        let candidate = env::var_os(xdg_key)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| parsed.get(xdg_key).cloned())
            .unwrap_or_else(|| home.join(fallback_name));
        if candidate.is_dir() {
            let path = normalize_dir(&candidate);
            let remapped = is_remapped_outside_profile(&path, Some(&home));
            standard.push(SidebarPlace {
                icon,
                label: label.to_owned(),
                path,
                remapped,
            });
        }
    }
    dedupe_sidebar_places(standard, enumerate_linux_bookmarks(&home, &config_dir))
}

fn drive_label(path: &Path) -> String {
    if path == Path::new("/") {
        return "/".to_owned();
    }
    if let Some(name) = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.trim().is_empty())
    {
        return name;
    }
    let text = path.to_string_lossy();
    text.strip_suffix('\\').unwrap_or(&text).to_owned()
}

#[cfg(any(windows, test))]
fn format_drive_label(letter: char, volume_name: Option<&str>) -> String {
    match volume_name.map(str::trim).filter(|name| !name.is_empty()) {
        Some(name) => format!("{name} ({letter}:)"),
        None => format!("{letter}:"),
    }
}

#[cfg(windows)]
pub(super) fn enumerate_drives() -> Vec<SidebarDrive> {
    use windows_sys::Win32::Storage::FileSystem::{
        GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
    };
    use windows_sys::Win32::System::Diagnostics::Debug::{
        SEM_FAILCRITICALERRORS, SetThreadErrorMode,
    };
    use windows_sys::Win32::System::WindowsProgramming::{
        DRIVE_NO_ROOT_DIR, DRIVE_REMOTE, DRIVE_UNKNOWN,
    };

    let mask = unsafe { GetLogicalDrives() };
    let mut prev_mode = 0u32;
    let error_mode_changed =
        unsafe { SetThreadErrorMode(SEM_FAILCRITICALERRORS, &mut prev_mode) } != 0;

    let mut drives = Vec::new();
    for bit in 0..26u32 {
        if mask & (1 << bit) == 0 {
            continue;
        }
        let letter = (b'A' + bit as u8) as char;
        let wide_root = [letter as u16, b':' as u16, b'\\' as u16, 0];
        let kind = unsafe { GetDriveTypeW(wide_root.as_ptr()) };
        if kind == DRIVE_UNKNOWN || kind == DRIVE_NO_ROOT_DIR {
            continue;
        }
        let vol_name = if kind == DRIVE_REMOTE {
            None
        } else {
            let mut buf = [0u16; 261];
            let ok = unsafe {
                GetVolumeInformationW(
                    wide_root.as_ptr(),
                    buf.as_mut_ptr(),
                    buf.len() as u32,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    0,
                )
            };
            if ok != 0 {
                let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                Some(String::from_utf16_lossy(&buf[..len]))
            } else {
                None
            }
        };
        drives.push(SidebarDrive {
            path: PathBuf::from(format!("{letter}:\\")),
            label: format_drive_label(letter, vol_name.as_deref()),
        });
    }

    if error_mode_changed {
        unsafe {
            SetThreadErrorMode(prev_mode, std::ptr::null_mut());
        }
    }
    drives
}

#[cfg(not(windows))]
pub(super) fn enumerate_drives() -> Vec<SidebarDrive> {
    let mut mounts = vec![PathBuf::from("/")];
    for base in ["/mnt", "/media"] {
        if let Ok(read) = fs::read_dir(base) {
            for item in read.flatten() {
                let path = item.path();
                if path.is_dir() {
                    mounts.push(path);
                }
            }
        }
    }
    if let Some(user) = env::var_os("USER") {
        let user_media = PathBuf::from("/run/media").join(user);
        if let Ok(read) = fs::read_dir(user_media) {
            for item in read.flatten() {
                let path = item.path();
                if path.is_dir() {
                    mounts.push(path);
                }
            }
        }
    }
    mounts[1..].sort_by(|a, b| a.file_name().cmp(&b.file_name()).then_with(|| a.cmp(b)));
    mounts
        .into_iter()
        .map(|path| {
            let label = drive_label(&path);
            SidebarDrive { path, label }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_xdg_user_dirs_dedupes_places_and_formats_drive_labels() {
        let home = Path::new("/home/alice");
        let parsed = parse_xdg_user_dirs(
            r#"
            # Comment line
            XDG_DESKTOP_DIR="$HOME/Área de Trabalho"
            XDG_DOWNLOAD_DIR="/mnt/fast/Downloads"
            XDG_DOCUMENTS_DIR="${HOME}/Documentos"
            XDG_PICTURES_DIR="$HOME/Imagens"
            XDG_MUSIC_DIR="$HOME/Músicas"
            XDG_VIDEOS_DIR="$HOME/Vídeos"
            "#,
            home,
        );
        assert_eq!(
            parsed.get("XDG_DESKTOP_DIR").map(PathBuf::as_path),
            Some(Path::new("/home/alice/Área de Trabalho"))
        );
        assert_eq!(
            parsed.get("XDG_DOWNLOAD_DIR").map(PathBuf::as_path),
            Some(Path::new("/mnt/fast/Downloads"))
        );
        assert_eq!(
            parsed.get("XDG_DOCUMENTS_DIR").map(PathBuf::as_path),
            Some(Path::new("/home/alice/Documentos"))
        );

        // Volume label formatting (Windows) and mount basename formatting (Linux/Unix).
        assert_eq!(format_drive_label('B', Some("SSD 120GB")), "SSD 120GB (B:)");
        assert_eq!(format_drive_label('C', Some("   ")), "C:");
        assert_eq!(format_drive_label('D', None), "D:");
        assert_eq!(drive_label(Path::new("/")), "/");
        assert_eq!(
            drive_label(Path::new("/run/media/rafael/HD_SEAGATE_SAFE")),
            "HD_SEAGATE_SAFE"
        );
        assert_eq!(drive_label(Path::new("/mnt/backup")), "backup");

        // Remapped folder detection & deduplication between standard and pinned places.
        let profile = Path::new(if cfg!(windows) {
            r"C:\Users\Alice"
        } else {
            "/home/alice"
        });
        let desktop = profile.join("Desktop");
        let remapped_downloads = PathBuf::from(if cfg!(windows) {
            r"H:\Downloads"
        } else {
            "/mnt/fast/Downloads"
        });
        let pinned_work = PathBuf::from(if cfg!(windows) {
            r"D:\Projetos\MithrilZip"
        } else {
            "/srv/work/MithrilZip"
        });
        assert!(!is_remapped_outside_profile(&desktop, Some(profile)));
        assert!(is_remapped_outside_profile(
            &remapped_downloads,
            Some(profile)
        ));

        let standard = vec![
            SidebarPlace {
                icon: Icon::Desktop,
                label: "Área de Trabalho".into(),
                path: desktop.clone(),
                remapped: false,
            },
            SidebarPlace {
                icon: Icon::Extract,
                label: "Downloads".into(),
                path: remapped_downloads.clone(),
                remapped: true,
            },
        ];
        let dup_downloads = if cfg!(windows) {
            PathBuf::from(r"h:\downloads\")
        } else {
            PathBuf::from("/mnt/fast/Downloads/")
        };
        let merged = dedupe_sidebar_places(
            standard,
            vec![
                ("Downloads".into(), dup_downloads),
                ("MithrilZip".into(), pinned_work.clone()),
            ],
        );
        assert_eq!(merged.len(), 3);
        assert_eq!(merged[0].icon, Icon::Desktop);
        assert_eq!(merged[1].icon, Icon::Extract);
        assert_eq!(merged[2].icon, Icon::Pin);
        assert_eq!(merged[2].path, pinned_work);

        // Tooltip appears only when truncated or remapped outside user profile.
        assert_eq!(
            super::super::sidebar_tooltip("Área de Trabalho", Some(&desktop), false, false),
            None
        );
        assert_eq!(
            super::super::sidebar_tooltip("Downloads", Some(&remapped_downloads), false, true),
            Some(remapped_downloads.display().to_string())
        );
        assert_eq!(
            super::super::sidebar_tooltip(
                "SSD Corporativo Enorme (B:)",
                Some(Path::new("B:\\")),
                true,
                false
            ),
            Some("SSD Corporativo Enorme (B:)\nB:\\".to_owned())
        );

        // KDE user-places.xbel and GTK bookmarks parsing (Linux Quick Access pins).
        let xbel = r#"
        <xbel>
         <bookmark href="file:///home/alice">
          <title>Home</title>
          <info><metadata owner="http://www.kde.org"><isSystemItem>true</isSystemItem></metadata></info>
         </bookmark>
         <bookmark href="file:///home/alice/Hidden%20Dir">
          <title>Hidden</title>
          <info><metadata owner="http://www.kde.org"><isHidden>true</isHidden></metadata></info>
         </bookmark>
         <bookmark href="trash:/">
          <title>Trash</title>
         </bookmark>
         <bookmark href="file:///home/alice/Meus%20Projetos/A%20%26%20B">
          <title>Projetos &amp; Labs</title>
         </bookmark>
        </xbel>
        "#;
        let kde_pins = parse_kde_user_places(xbel);
        assert_eq!(
            kde_pins,
            vec![(
                "Projetos & Labs".to_owned(),
                PathBuf::from("/home/alice/Meus Projetos/A & B")
            )]
        );

        let gtk = "\
file:///home/alice/Games/Switch
file:///home/alice/My%20Work%20Dir Trabalho
smb://server/share
";
        let gtk_pins = parse_gtk_bookmarks(gtk);
        assert_eq!(
            gtk_pins,
            vec![
                (
                    "Switch".to_owned(),
                    PathBuf::from("/home/alice/Games/Switch")
                ),
                (
                    "Trabalho".to_owned(),
                    PathBuf::from("/home/alice/My Work Dir")
                ),
            ]
        );
    }

    #[test]
    fn visibility_policy_respects_windows_attributes_and_never_filters_plain_ini() {
        const ARCHIVE: u32 = 0x20;
        let super_hidden = WIN_FILE_ATTRIBUTE_HIDDEN | WIN_FILE_ATTRIBUTE_SYSTEM;
        let hidden_only = WIN_FILE_ATTRIBUTE_HIDDEN;

        let default_win = VisibilityPolicy {
            show_hidden: false,
            show_super_hidden: false,
        };
        let hidden_enabled = VisibilityPolicy {
            show_hidden: true,
            show_super_hidden: false,
        };
        let all_enabled = VisibilityPolicy {
            show_hidden: true,
            show_super_hidden: true,
        };
        let super_without_hidden = VisibilityPolicy {
            show_hidden: false,
            show_super_hidden: true,
        };

        // Protected OS files (desktop.ini, Thumbs.db, $RECYCLE.BIN) require BOTH flags.
        assert!(!should_show_entry(
            "desktop.ini",
            Some(super_hidden),
            default_win
        ));
        assert!(!should_show_entry(
            "desktop.ini",
            Some(super_hidden),
            hidden_enabled
        ));
        assert!(!should_show_entry(
            "desktop.ini",
            Some(super_hidden),
            super_without_hidden
        ));
        assert!(should_show_entry(
            "desktop.ini",
            Some(super_hidden),
            all_enabled
        ));

        // Regular .ini files (e.g. Skyrim configs) without HIDDEN are ALWAYS visible.
        for policy in [
            default_win,
            hidden_enabled,
            all_enabled,
            super_without_hidden,
        ] {
            for name in ["Skyrim.ini", "SkyrimPrefs.ini", "SkyrimCustom.ini"] {
                assert!(should_show_entry(name, Some(ARCHIVE), policy));
            }
        }

        // Hidden-only items respect show_hidden.
        assert!(!should_show_entry(
            "secret.txt",
            Some(hidden_only),
            default_win
        ));
        assert!(should_show_entry(
            "secret.txt",
            Some(hidden_only),
            hidden_enabled
        ));
        assert!(should_show_entry(
            "secret.txt",
            Some(hidden_only),
            all_enabled
        ));

        // Non-Windows fallback hides dotfiles by default without hiding plain .ini files.
        assert!(!should_show_entry(".gitignore", None, default_win));
        assert!(should_show_entry(".gitignore", None, hidden_enabled));
        assert!(should_show_entry("Skyrim.ini", None, default_win));
    }
}
