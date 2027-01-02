use mithrilzip::archive::{self, Error, Result};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

fn cache(kind: &str) -> PathBuf {
    std::env::temp_dir().join("MithrilZip-Rust").join(kind)
}

pub fn staging(kind: &str) -> Result<tempfile::TempDir> {
    let path = cache(kind);
    fs::create_dir_all(&path)?;
    if !fs::symlink_metadata(&path)?.file_type().is_dir() {
        return Err(Error::new("Invalid temporary directory."));
    }
    archive::temporary(Some(&path))
}

pub fn publish(paths: &[PathBuf], destination: &Path) -> Result<()> {
    let targets = paths
        .iter()
        .map(|source| destination.join(source.file_name().unwrap_or_default()))
        .collect::<Vec<_>>();
    for target in &targets {
        if fs::symlink_metadata(target).is_ok() {
            return Err(Error::new(format!(
                "Destination already contains {}",
                target.display()
            )));
        }
    }
    for (count, (source, target)) in paths.iter().zip(targets).enumerate() {
        if let Err(error) = archive::move_new(source, &target) {
            return Err(Error::new(format!(
                "Moved {count} of {} items. Could not move '{}' to '{}': {error}. Check the destination and retry the remaining items, or choose a new folder.",
                paths.len(),
                source.display(),
                target.display(),
            )));
        }
    }
    Ok(())
}

pub fn validate_entry_name(name: &str) -> Result<()> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed != name {
        return Err(Error::new(
            "Name cannot be empty or have leading/trailing spaces.",
        ));
    }
    if name.contains(['/', '\\', '\0']) || !archive::valid_name(name) {
        return Err(Error::new(format!("Invalid file or folder name: {name}")));
    }
    Ok(())
}

pub fn suggest_unique_name(destination_dir: &Path, name: &str, is_dir: bool) -> String {
    let (stem, ext) = if is_dir {
        (name, "")
    } else {
        let lower = name.to_ascii_lowercase();
        if let Some(compound) = [".tar.gz", ".tar.bz2", ".tar.xz", ".tar.zst"]
            .into_iter()
            .find(|suffix| lower.ends_with(suffix) && name.len() > suffix.len())
        {
            let cut = name.len() - compound.len();
            (&name[..cut], &name[cut..])
        } else if let Some(dot) = name.rfind('.').filter(|&idx| idx > 0) {
            (&name[..dot], &name[dot..])
        } else {
            (name, "")
        }
    };
    for index in 2..=10_000 {
        let candidate = format!("{stem} ({index}){ext}");
        if fs::symlink_metadata(destination_dir.join(&candidate)).is_err() {
            return candidate;
        }
    }
    format!("{stem} (copy){ext}")
}

pub fn replace_path(source: &Path, target: &Path) -> Result<()> {
    let existing = fs::symlink_metadata(target).ok();
    let Some(existing_meta) = existing else {
        archive::move_new(source, target)?;
        return Ok(());
    };
    let parent = target
        .parent()
        .ok_or_else(|| Error::new("Invalid destination path."))?;
    let backup_dir = archive::temporary(Some(parent))?;
    let backup_path = backup_dir
        .path()
        .join(target.file_name().unwrap_or_default());
    archive::move_new(target, &backup_path)?;
    if let Err(err) = archive::move_new(source, target) {
        let _ = archive::move_new(&backup_path, target);
        return Err(err.into());
    }
    if existing_meta.file_type().is_dir() {
        let _ = fs::remove_dir_all(&backup_path);
    } else {
        let _ = fs::remove_file(&backup_path);
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn conflict_helpers_suggest_validate_and_safely_replace_targets() {
    let work = archive::temporary(None).unwrap();
    let existing_file = work.path().join("report.pdf");
    fs::write(&existing_file, b"old").unwrap();
    assert_eq!(
        suggest_unique_name(work.path(), "report.pdf", false),
        "report (2).pdf"
    );
    fs::write(work.path().join("report (2).pdf"), b"two").unwrap();
    assert_eq!(
        suggest_unique_name(work.path(), "report.pdf", false),
        "report (3).pdf"
    );
    let existing_dir = work.path().join("R.E.P.O");
    fs::create_dir(&existing_dir).unwrap();
    assert_eq!(
        suggest_unique_name(work.path(), "R.E.P.O", true),
        "R.E.P.O (2)"
    );
    assert_eq!(
        suggest_unique_name(work.path(), "backup.tar.gz", false),
        "backup (2).tar.gz"
    );

    assert!(validate_entry_name("valid-name (2).zip").is_ok());
    for bad in ["", " ", "a/b", r"a\b", "..", "."] {
        assert!(validate_entry_name(bad).is_err(), "{bad:?} must fail");
    }
    #[cfg(windows)]
    for bad in ["CON", "bad:name", "trail."] {
        assert!(validate_entry_name(bad).is_err(), "{bad:?} must fail");
    }

    let replacement = work.path().join("new.bin");
    fs::write(&replacement, b"fresh").unwrap();
    replace_path(&replacement, &existing_file).unwrap();
    assert_eq!(fs::read(&existing_file).unwrap(), b"fresh");
    assert!(!replacement.exists());
}

#[cfg(test)]
#[test]
fn publish_reports_the_failed_item_and_preserves_earlier_moves() {
    let work = archive::temporary(None).unwrap();
    let destination = archive::temporary(Some(work.path())).unwrap();
    let first = work.path().join("first.txt");
    let missing = work.path().join("missing.txt");
    let last = work.path().join("last.txt");
    fs::write(&first, "already moved").unwrap();
    fs::write(&last, "still at source").unwrap();

    let error = publish(&[first.clone(), missing, last.clone()], destination.path()).unwrap_err();

    assert!(error.detail.contains("Moved 1 of 3 items"));
    assert!(error.detail.contains("missing.txt"));
    assert!(error.detail.contains("retry the remaining items"));
    assert_eq!(
        fs::read_to_string(destination.path().join("first.txt")).unwrap(),
        "already moved"
    );
    assert!(!first.exists());
    assert!(!destination.path().join("missing.txt").exists());
    assert!(!destination.path().join("last.txt").exists());
    assert_eq!(fs::read_to_string(last).unwrap(), "still at source");
}

#[cfg(test)]
#[test]
fn parses_file_uri_list_with_spaces_utf8_and_comments() {
    let raw = "# comment\nfile:///tmp/my%20folder/a%C3%A7%C3%A3o.txt\r\nfile://localhost/var/data.zip\nhttps://ignored.example/x\n";
    let parsed = parse_uri_list(raw);
    assert_eq!(
        parsed,
        vec![
            PathBuf::from("/tmp/my folder/ação.txt"),
            PathBuf::from("/var/data.zip"),
        ]
    );
}

pub fn prune_cache() {
    #[cfg(windows)]
    let clipboard = {
        let _clip = match clipboard_win::Clipboard::new() {
            Ok(clip) => clip,
            Err(_) => return,
        };
        clipboard_win::get::<Vec<PathBuf>, _>(clipboard_win::formats::FileList).unwrap_or_default()
    };
    #[cfg(not(windows))]
    let clipboard: Vec<PathBuf> = Vec::new();
    std::thread::spawn(move || {
        for dir in [cache("clipboard"), cache("open"), cache("update")] {
            if !fs::symlink_metadata(&dir).is_ok_and(|meta| meta.file_type().is_dir()) {
                continue;
            }
            for item in fs::read_dir(&dir).into_iter().flatten().flatten() {
                let path = item.path();
                if !item
                    .file_name()
                    .to_string_lossy()
                    .starts_with("mithrilzip-")
                    || clipboard.iter().any(|file| file.starts_with(&path))
                {
                    continue;
                }
                if fs::symlink_metadata(&path).is_ok_and(|meta| {
                    meta.file_type().is_dir()
                        && meta
                            .created()
                            .or_else(|_| meta.modified())
                            .is_ok_and(|time| {
                                time.elapsed()
                                    .is_ok_and(|age| age > Duration::from_secs(86400))
                            })
                }) {
                    let _ = fs::remove_dir_all(path);
                }
            }
        }
    });
}

#[cfg(windows)]
pub fn open_file_associations() -> Result<()> {
    open(Path::new(
        "ms-settings:defaultapps?registeredAppUser=MithrilZip",
    ))
    .or_else(|_| open(Path::new("ms-settings:defaultapps")))
}

#[cfg(windows)]
pub(crate) fn desktop_acrylic(
    window: &impl raw_window_handle::HasWindowHandle,
    enabled: bool,
    dark: bool,
) -> bool {
    use raw_window_handle::RawWindowHandle;
    let Ok(handle) = window.window_handle() else {
        return false;
    };
    let RawWindowHandle::Win32(window) = handle.as_raw() else {
        return false;
    };
    set_acrylic(window.hwnd.get() as _, enabled, dark)
}

#[cfg(windows)]
pub(crate) fn set_acrylic(
    hwnd: windows_sys::Win32::Foundation::HWND,
    enabled: bool,
    dark: bool,
) -> bool {
    use windows_sys::Win32::{
        Graphics::Dwm::{
            DWMSBT_NONE, DWMSBT_TRANSIENTWINDOW, DWMWA_SYSTEMBACKDROP_TYPE,
            DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
            DwmExtendFrameIntoClientArea, DwmSetWindowAttribute,
        },
        UI::{
            Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
            Controls::MARGINS,
            WindowsAndMessaging::{SPI_GETHIGHCONTRAST, SystemParametersInfoW},
        },
    };

    let set = |attribute: i32, value: i32| unsafe {
        DwmSetWindowAttribute(
            hwnd,
            attribute as u32,
            std::ptr::from_ref(&value).cast(),
            size_of::<i32>() as u32,
        )
    };
    let mut contrast = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    let high_contrast = enabled
        && unsafe {
            SystemParametersInfoW(
                SPI_GETHIGHCONTRAST,
                contrast.cbSize,
                std::ptr::from_mut(&mut contrast).cast(),
                0,
            )
        } != 0
        && contrast.dwFlags & HCF_HIGHCONTRASTON != 0;
    set(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND);
    set(DWMWA_USE_IMMERSIVE_DARK_MODE, i32::from(dark));
    // Extending the native frame across the client also paints its caption buttons
    // below the transparent egui title bar. Keep the native styles for Snap.
    unsafe { DwmExtendFrameIntoClientArea(hwnd, &MARGINS::default()) };
    let active = enabled && !high_contrast;
    const ACCENT_ENABLE_ACRYLICBLURBEHIND: u32 = 4;
    const ACCENT_DISABLED: u32 = 0;
    if active {
        set(DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_NONE);
        // ABGR tint prevents opaque-looking smoke gray in light glass and darkens
        // white wallpaper glow in dark glass without hiding the blur.
        let tint = if dark { 0xb5201814 } else { 0x9cf5faee };
        if accent_policy(hwnd, ACCENT_ENABLE_ACRYLICBLURBEHIND, tint) {
            return true;
        }
    }
    accent_policy(hwnd, ACCENT_DISABLED, 0);
    let material = if active {
        DWMSBT_TRANSIENTWINDOW
    } else {
        DWMSBT_NONE
    };
    set(DWMWA_SYSTEMBACKDROP_TYPE, material) >= 0 && active
}

#[cfg(windows)]
fn accent_policy(hwnd: windows_sys::Win32::Foundation::HWND, state: u32, tint: u32) -> bool {
    use windows_sys::{
        Win32::{
            Foundation::HWND,
            System::LibraryLoader::{GetModuleHandleW, GetProcAddress},
        },
        core::{BOOL, s, w},
    };

    #[repr(C)]
    struct AccentPolicy {
        state: u32,
        flags: u32,
        gradient_color: u32,
        animation_id: u32,
    }

    #[repr(C)]
    struct AttributeData<'a> {
        attribute: i32,
        policy: &'a AccentPolicy,
        size: usize,
    }

    let user32 = unsafe { GetModuleHandleW(w!("user32.dll")) };
    if user32.is_null() {
        return false;
    }
    let Some(address) = (unsafe { GetProcAddress(user32, s!("SetWindowCompositionAttribute")) })
    else {
        return false;
    };
    let set: unsafe extern "system" fn(HWND, *const AttributeData<'_>) -> BOOL =
        unsafe { std::mem::transmute(address) };
    let policy = AccentPolicy {
        state,
        flags: 0,
        gradient_color: tint,
        animation_id: 0,
    };
    // ACCENT_POLICY is a User32 extension. The documented DWM material is the fallback.
    const WCA_ACCENT_POLICY: i32 = 19;
    let data = AttributeData {
        attribute: WCA_ACCENT_POLICY,
        policy: &policy,
        size: size_of::<AccentPolicy>(),
    };
    unsafe { set(hwnd, &data) != 0 }
}

#[cfg(windows)]
pub fn open(path: &Path) -> Result<()> {
    use std::{os::windows::ffi::OsStrExt, ptr::null_mut};
    use windows_sys::{
        Win32::{UI::Shell::ShellExecuteW, UI::WindowsAndMessaging::SW_SHOWNORMAL},
        w,
    };
    let name = path
        .as_os_str()
        .encode_wide()
        .chain([0])
        .collect::<Vec<_>>();
    // ShellExecuteW reads the null-terminated path during the call.
    let result = unsafe {
        ShellExecuteW(
            null_mut(),
            w!("open"),
            name.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if result as usize > 32 {
        Ok(())
    } else {
        Err(Error::new(format!(
            "Windows could not open the item ({}).",
            result as usize
        )))
    }
}

#[cfg(not(windows))]
pub fn open(path: &Path) -> Result<()> {
    std::process::Command::new(if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    })
    .arg(path)
    .spawn()?;
    Ok(())
}

/// Opens the native OS "Open With..." picker for `path` (with clean fallback).
pub fn open_with(path: &Path) -> Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::process::Command::new("rundll32.exe")
            .creation_flags(CREATE_NO_WINDOW)
            .raw_arg("shell32.dll,OpenAs_RunDLL ")
            .raw_arg(path)
            .spawn()?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        for tool in ["kioclient", "kioclient5"] {
            if std::process::Command::new(tool)
                .arg("openWith")
                .arg(path)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .is_ok()
            {
                return Ok(());
            }
        }
        if let Some(app) = rfd::FileDialog::new().set_title("Open With").pick_file() {
            std::process::Command::new(app).arg(path).spawn()?;
            return Ok(());
        }
        Ok(())
    }
}

/// Cached probe for UI menus so opening a context menu does not spawn clipboard
/// helpers on every frame.
pub fn has_os_clipboard_files_cached() -> bool {
    use std::sync::{Mutex, OnceLock};
    use std::time::Instant;

    static CACHE: OnceLock<Mutex<Option<(Instant, bool)>>> = OnceLock::new();
    let lock = CACHE.get_or_init(|| Mutex::new(None));
    let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, value)) = *guard
        && at.elapsed() < Duration::from_millis(500)
    {
        return value;
    }
    let has = !read_os_clipboard_files().is_empty();
    *guard = Some((Instant::now(), has));
    has
}

/// Reads local file/folder paths currently stored in the OS clipboard (Explorer / Dolphin).
pub fn read_os_clipboard_files() -> Vec<PathBuf> {
    #[cfg(windows)]
    {
        let Ok(_clip) = clipboard_win::Clipboard::new() else {
            return Vec::new();
        };
        clipboard_win::get::<Vec<PathBuf>, _>(clipboard_win::formats::FileList)
            .unwrap_or_default()
            .into_iter()
            .filter(|p| fs::symlink_metadata(p).is_ok())
            .collect()
    }
    #[cfg(not(windows))]
    {
        let output = if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            std::process::Command::new("wl-paste")
                .args(["--no-newline", "--type", "text/uri-list"])
                .output()
                .ok()
                .filter(|o| o.status.success())
        } else {
            None
        }
        .or_else(|| {
            if std::env::var_os("DISPLAY").is_some() {
                std::process::Command::new("xclip")
                    .args(["-selection", "clipboard", "-o", "-t", "text/uri-list"])
                    .output()
                    .ok()
                    .filter(|o| o.status.success())
            } else {
                None
            }
        });
        let Some(output) = output else {
            return Vec::new();
        };
        parse_uri_list(&String::from_utf8_lossy(&output.stdout))
            .into_iter()
            .filter(|p| fs::symlink_metadata(p).is_ok())
            .collect()
    }
}

#[cfg(any(not(windows), test))]
fn parse_uri_list(raw: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some(rest) = trimmed
            .strip_prefix("file://localhost/")
            .map(|r| format!("/{r}"))
            .or_else(|| trimmed.strip_prefix("file://").map(str::to_owned))
        else {
            continue;
        };
        if let Some(decoded) = percent_decode_path(&rest) {
            out.push(PathBuf::from(decoded));
        }
    }
    out
}

#[cfg(any(not(windows), test))]
fn percent_decode_path(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok()?;
            let val = u8::from_str_radix(hex, 16).ok()?;
            out.push(val);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

pub fn open_shared_read(path: &Path) -> std::io::Result<std::fs::File> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
        };
        std::fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .open(path)
    }
    #[cfg(not(windows))]
    {
        std::fs::File::open(path)
    }
}

pub fn trash_or_delete(paths: &[PathBuf]) -> Result<()> {
    if paths.is_empty() {
        return Ok(());
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::UI::Shell::{
            FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT,
            SHFILEOPSTRUCTW, SHFileOperationW,
        };

        let mut wide = Vec::new();
        for path in paths {
            wide.extend(path.as_os_str().encode_wide());
            wide.push(0);
        }
        wide.push(0);
        let mut op = SHFILEOPSTRUCTW {
            hwnd: std::ptr::null_mut(),
            wFunc: FO_DELETE,
            pFrom: wide.as_ptr(),
            pTo: std::ptr::null(),
            fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT) as u16,
            fAnyOperationsAborted: 0,
            hNameMappings: std::ptr::null_mut(),
            lpszProgressTitle: std::ptr::null(),
        };
        let status = unsafe { SHFileOperationW(&mut op) };
        if status == 0 && op.fAnyOperationsAborted == 0 {
            return Ok(());
        }
        if paths.iter().all(|path| fs::symlink_metadata(path).is_err()) {
            return Ok(());
        }
        Err(Error::new(format!(
            "Could not delete the selected items (error {status})."
        )))
    }
    #[cfg(not(windows))]
    {
        for path in paths {
            let meta = match fs::symlink_metadata(path) {
                Ok(meta) => meta,
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
                Err(err) => return Err(err.into()),
            };
            if meta.file_type().is_dir() {
                fs::remove_dir_all(path)?;
            } else {
                fs::remove_file(path)?;
            }
        }
        Ok(())
    }
}

/// Strictly moves `path` to the OS Recycle Bin / Trash — never permanently deletes.
pub fn move_to_recycle_bin(path: &Path) -> Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::UI::Shell::{
            FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT,
            SHFILEOPSTRUCTW, SHFileOperationW,
        };

        let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        let text = abs.to_string_lossy();
        let clean = text.strip_prefix(r"\\?\").unwrap_or(&text);
        let clean_path = PathBuf::from(clean);
        if fs::symlink_metadata(&clean_path).is_err() {
            return Ok(());
        }
        let mut wide: Vec<u16> = clean_path.as_os_str().encode_wide().collect();
        wide.push(0);
        wide.push(0);
        let mut op = SHFILEOPSTRUCTW {
            hwnd: std::ptr::null_mut(),
            wFunc: FO_DELETE,
            pFrom: wide.as_ptr(),
            pTo: std::ptr::null(),
            fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT) as u16,
            fAnyOperationsAborted: 0,
            hNameMappings: std::ptr::null_mut(),
            lpszProgressTitle: std::ptr::null(),
        };
        let status = unsafe { SHFileOperationW(&mut op) };
        if status == 0 && op.fAnyOperationsAborted == 0 {
            return Ok(());
        }
        Err(Error::new(format!(
            "Could not move archive to the Recycle Bin (error {status})."
        )))
    }
    #[cfg(not(windows))]
    {
        freedesktop_trash(path)
    }
}

#[cfg(any(not(windows), test))]
fn percent_encode_trash_path(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for byte in raw.as_bytes() {
        let keep = matches!(
            *byte,
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'.' | b'_' | b'~'
        );
        if keep {
            out.push(*byte as char);
        } else {
            use std::fmt::Write as _;
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

#[cfg(any(not(windows), test))]
fn format_trashinfo(original_path: &str, deletion_date: &str) -> String {
    format!(
        "[Trash Info]\nPath={}\nDeletionDate={deletion_date}\n",
        percent_encode_trash_path(original_path)
    )
}

#[cfg(any(not(windows), test))]
fn trash_candidate_name(original_name: &str, attempt: usize) -> String {
    if attempt == 1 {
        return original_name.to_owned();
    }
    if let Some(dot) = original_name.rfind('.').filter(|&idx| idx > 0) {
        format!(
            "{}.{attempt}{}",
            &original_name[..dot],
            &original_name[dot..]
        )
    } else {
        format!("{original_name}.{attempt}")
    }
}

/// Atomically reserves `info/<name>.trashinfo` via `O_CREAT | O_EXCL` (`create_new(true)`)
/// and writes the FreeDesktop Trash metadata before the caller moves the payload into `files/<name>`.
#[cfg(any(not(windows), test))]
fn reserve_trash_slot(
    trash_dir: &Path,
    original_name: &str,
    info_contents: &str,
) -> std::io::Result<(PathBuf, PathBuf)> {
    use std::io::Write as _;

    let files_dir = trash_dir.join("files");
    let info_dir = trash_dir.join("info");
    fs::create_dir_all(&files_dir)?;
    fs::create_dir_all(&info_dir)?;

    for attempt in 1..=10_000 {
        let candidate = trash_candidate_name(original_name, attempt);
        let file_dest = files_dir.join(&candidate);
        if fs::symlink_metadata(&file_dest).is_ok() {
            continue;
        }
        let info_path = info_dir.join(format!("{candidate}.trashinfo"));
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&info_path)
        {
            Ok(mut info_file) => {
                if let Err(err) = info_file
                    .write_all(info_contents.as_bytes())
                    .and_then(|_| info_file.sync_all())
                {
                    drop(info_file);
                    let _ = fs::remove_file(&info_path);
                    return Err(err);
                }
                return Ok((info_path, file_dest));
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "No available Trash slot found.",
    ))
}

#[cfg(any(not(windows), test))]
fn move_path_to_trash_dir(path: &Path, trash_dir: &Path, deletion_date: &str) -> Result<PathBuf> {
    let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let meta = match fs::symlink_metadata(&abs) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(abs),
        Err(err) => return Err(err.into()),
    };
    let original_name = abs
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .ok_or_else(|| Error::new("Cannot move root path to Trash."))?;
    let info_contents = format_trashinfo(&abs.to_string_lossy(), deletion_date);
    let (info_path, file_dest) = reserve_trash_slot(trash_dir, &original_name, &info_contents)?;

    match fs::rename(&abs, &file_dest) {
        Ok(()) => Ok(file_dest),
        Err(err) if is_cross_device_error(&err) => {
            if meta.file_type().is_file() {
                let copy_res = (|| -> std::io::Result<()> {
                    let copied = fs::copy(&abs, &file_dest)?;
                    let dest_meta = fs::metadata(&file_dest)?;
                    if copied != meta.len() || dest_meta.len() != meta.len() {
                        return Err(std::io::Error::other(
                            "Copied Trash file size did not match source.",
                        ));
                    }
                    fs::remove_file(&abs)
                })();
                match copy_res {
                    Ok(()) => Ok(file_dest),
                    Err(copy_err) => {
                        let _ = fs::remove_file(&file_dest);
                        let _ = fs::remove_file(&info_path);
                        Err(Error::new(format!(
                            "Could not move file across filesystems into Trash: {copy_err}"
                        )))
                    }
                }
            } else {
                let _ = fs::remove_file(&info_path);
                Err(Error::new(
                    "Could not move directory across filesystems into Trash without risking data loss.",
                ))
            }
        }
        Err(err) => {
            let _ = fs::remove_file(&info_path);
            Err(Error::new(format!("Could not move item to Trash: {err}")))
        }
    }
}

#[cfg(any(not(windows), test))]
fn is_cross_device_error(err: &std::io::Error) -> bool {
    err.kind() == std::io::ErrorKind::CrossesDevices || err.raw_os_error() == Some(18)
}

#[cfg(not(windows))]
fn freedesktop_trash_dir() -> Result<PathBuf> {
    if let Some(data_home) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(data_home).join("Trash"));
    }
    let home = std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .ok_or_else(|| Error::new("HOME is not set; cannot locate FreeDesktop Trash directory."))?;
    Ok(PathBuf::from(home)
        .join(".local")
        .join("share")
        .join("Trash"))
}

#[cfg(not(windows))]
fn local_deletion_timestamp() -> String {
    #[repr(C)]
    struct PosixTm {
        sec: i32,
        min: i32,
        hour: i32,
        mday: i32,
        mon: i32,
        year: i32,
        _rest: [u64; 8],
    }

    unsafe extern "C" {
        fn localtime_r(timep: *const i64, result: *mut PosixTm) -> *mut PosixTm;
    }

    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0i64, |d| d.as_secs() as i64);
    let mut tm = PosixTm {
        sec: 0,
        min: 0,
        hour: 0,
        mday: 1,
        mon: 0,
        year: 70,
        _rest: [0; 8],
    };
    let ok = unsafe { !localtime_r(&secs, &mut tm).is_null() };
    if ok {
        format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
            tm.year + 1900,
            tm.mon + 1,
            tm.mday,
            tm.hour,
            tm.min,
            tm.sec
        )
    } else {
        "1970-01-01T00:00:00".to_owned()
    }
}

#[cfg(not(windows))]
fn freedesktop_trash(path: &Path) -> Result<()> {
    let trash_dir = freedesktop_trash_dir()?;
    let stamp = local_deletion_timestamp();
    move_path_to_trash_dir(path, &trash_dir, &stamp)?;
    Ok(())
}

#[cfg(test)]
#[test]
fn freedesktop_trash_encodes_paths_formats_info_and_resolves_collisions() {
    assert_eq!(
        percent_encode_trash_path("/home/alice/Meus Arquivos/100% café.zip"),
        "/home/alice/Meus%20Arquivos/100%25%20caf%C3%A9.zip"
    );
    let info = format_trashinfo("/home/alice/My Mod.7z", "2026-12-06T17:45:00");
    assert_eq!(
        info,
        "[Trash Info]\nPath=/home/alice/My%20Mod.7z\nDeletionDate=2026-12-06T17:45:00\n"
    );

    let work = tempfile::tempdir().unwrap();
    let trash_dir = work.path().join("Trash");
    let first = work.path().join("archive.zip");
    let second = work.path().join("archive.zip");
    fs::write(&first, b"v1").unwrap();

    let moved1 = move_path_to_trash_dir(&first, &trash_dir, "2026-12-06T17:45:00").unwrap();
    assert!(!first.exists());
    assert_eq!(moved1, trash_dir.join("files").join("archive.zip"));
    assert!(
        trash_dir
            .join("info")
            .join("archive.zip.trashinfo")
            .is_file()
    );

    // Recreate a same-named file and verify atomic collision resolution -> archive.2.zip.
    fs::write(&second, b"v2").unwrap();
    let moved2 = move_path_to_trash_dir(&second, &trash_dir, "2026-12-06T17:45:05").unwrap();
    assert!(!second.exists());
    assert_eq!(moved2, trash_dir.join("files").join("archive.2.zip"));
    assert_eq!(fs::read(&moved2).unwrap(), b"v2");
    let info2 = fs::read_to_string(trash_dir.join("info").join("archive.2.zip.trashinfo")).unwrap();
    assert!(info2.starts_with("[Trash Info]\nPath="));
    assert!(info2.contains("DeletionDate=2026-12-06T17:45:05"));
}

#[cfg(windows)]
pub fn ole_log_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("MITHRILZIP_OLE_LOG").is_some_and(|v| v == "1"))
}

#[cfg(windows)]
pub fn ole_log(event: &str) {
    if !ole_log_enabled() {
        return;
    }
    ole_log_to(&std::env::temp_dir().join("mithrilzip-ole.log"), event);
}

#[cfg(windows)]
pub(crate) fn ole_log_to(path: &Path, event: &str) {
    use std::io::Write;
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let tid = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(file, "[{ms}] tid={tid} {event}");
    }
}

#[cfg(all(test, windows))]
#[test]
fn shared_read_allows_deleting_open_file_and_ole_log_writes_line() {
    let dir = tempfile::tempdir().unwrap();
    let sample = dir.path().join("sample.zip");
    fs::write(&sample, b"pk").unwrap();
    let _handle = open_shared_read(&sample).unwrap();
    fs::remove_file(&sample).unwrap();

    let log_path = dir.path().join("ole.log");
    ole_log_to(&log_path, "test_event");
    let contents = fs::read_to_string(&log_path).unwrap();
    assert!(contents.contains("tid="));
    assert!(contents.contains("test_event"));
}

/// Dynamically discovers existing Windows font files to use as fallback fonts without
/// hardcoding any CJK typeface or filename.
///
/// Order of candidates:
/// 1. Current UI font faces reported by `SystemParametersInfoW(SPI_GETNONCLIENTMETRICS)`.
/// 2. The system substitute font face `FontSubstitutes\MS Shell Dlg 2`.
///
/// For each candidate face, this resolves matching entries from the `HKCU`/`HKLM` `Fonts`
/// registry keys and appends its `FontLink\SystemLink` fallback chain. Returned paths are
/// deduplicated (ASCII case-insensitive) and filtered to existing files.
#[cfg(windows)]
pub fn system_fallback_font_paths() -> Vec<PathBuf> {
    use std::collections::HashSet;

    let Some(fonts_dir) = windows_fonts_dir() else {
        return Vec::new();
    };
    let resolve = |entry: &str| -> Option<PathBuf> {
        let trimmed = entry.trim().trim_matches('"');
        if trimmed.is_empty() {
            return None;
        }
        let path = Path::new(trimmed);
        let full = if path.is_absolute() {
            path.to_path_buf()
        } else {
            fonts_dir.join(path)
        };
        full.is_file().then_some(full)
    };

    let mut face_candidates = windows_ui_font_faces();
    if let Some(shell_dlg) = windows_reg_string(
        windows::Win32::System::Registry::HKEY_LOCAL_MACHINE,
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\FontSubstitutes",
        "MS Shell Dlg 2",
    ) {
        face_candidates.push(shell_dlg);
    }

    let font_entries = windows_registered_fonts();
    let mut seen_faces = HashSet::new();
    let mut seen_paths = HashSet::new();
    let mut result = Vec::new();

    let mut push_path = |path: PathBuf| {
        let key = path.to_string_lossy().to_ascii_lowercase();
        if seen_paths.insert(key) {
            result.push(path);
        }
    };

    for face in face_candidates {
        let face_key = face.trim().to_ascii_lowercase();
        if face_key.is_empty() || !seen_faces.insert(face_key.clone()) {
            continue;
        }
        for (reg_name, reg_value) in &font_entries {
            if reg_value_matches_face(reg_name, &face_key)
                && let Some(path) = resolve(reg_value)
            {
                push_path(path);
            }
        }
        for link in windows_reg_multi_sz(
            windows::Win32::System::Registry::HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\FontLink\SystemLink",
            &face,
        ) {
            if let Some(file_part) = link.split(',').next()
                && let Some(path) = resolve(file_part)
            {
                push_path(path);
            }
        }
    }

    result
}

/// Checks whether a Windows `Fonts` registry value name matches the target face name.
/// Strips trailing format suffixes such as `(TrueType)` and splits multi-face entries
/// separated by `&` (e.g. `"Microsoft YaHei & Microsoft YaHei UI (TrueType)"`).
/// `target_face_lower` must already be trimmed and lowercased.
#[cfg(windows)]
fn reg_value_matches_face(reg_name: &str, target_face_lower: &str) -> bool {
    let base = reg_name
        .split('(')
        .next()
        .unwrap_or(reg_name)
        .to_ascii_lowercase();
    base.split('&').any(|part| part.trim() == target_face_lower)
}

/// Returns the system `Fonts` directory (e.g. `C:\Windows\Fonts`) via `GetWindowsDirectoryW`, avoiding a hardcoded drive letter.
#[cfg(windows)]
fn windows_fonts_dir() -> Option<PathBuf> {
    use windows_sys::Win32::System::SystemInformation::GetWindowsDirectoryW;

    let mut buf = [0u16; 260];
    let len = unsafe { GetWindowsDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if len == 0 || len >= buf.len() {
        return None;
    }
    Some(PathBuf::from(String::from_utf16_lossy(&buf[..len])).join("Fonts"))
}

/// Queries the active Windows UI font face names via `SystemParametersInfoW(SPI_GETNONCLIENTMETRICS)`.
#[cfg(windows)]
fn windows_ui_font_faces() -> Vec<String> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        NONCLIENTMETRICSW, SPI_GETNONCLIENTMETRICS, SystemParametersInfoW,
    };

    let mut ncm: NONCLIENTMETRICSW = unsafe { std::mem::zeroed() };
    ncm.cbSize = std::mem::size_of::<NONCLIENTMETRICSW>() as u32;
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETNONCLIENTMETRICS,
            ncm.cbSize,
            (&mut ncm as *mut NONCLIENTMETRICSW).cast(),
            0,
        )
    };
    if ok == 0 {
        return Vec::new();
    }
    let to_string = |raw: &[u16]| {
        let end = raw.iter().position(|&c| c == 0).unwrap_or(raw.len());
        String::from_utf16_lossy(&raw[..end]).trim().to_string()
    };
    // should be the same as the `lfMessageFont`, but we include all four for completeness
    [
        to_string(&ncm.lfMessageFont.lfFaceName),
        to_string(&ncm.lfCaptionFont.lfFaceName),
        to_string(&ncm.lfMenuFont.lfFaceName),
        to_string(&ncm.lfStatusFont.lfFaceName),
    ]
    .into_iter()
    .filter(|s| !s.is_empty())
    .collect()
}

/// Reads a `REG_SZ` or `REG_EXPAND_SZ` string value from the Windows registry.
///
/// Performs a two-step `RegQueryValueExW` query (size first, then payload), trims at the
/// first NUL UTF-16 code unit, and expands `%VAR%` environment references when the value
/// type is `REG_EXPAND_SZ`. Returns `None` if the key/value is missing, unreadable, or of
/// another type.
#[cfg(windows)]
fn windows_reg_string(
    root: windows::Win32::System::Registry::HKEY,
    subkey: &str,
    value_name: &str,
) -> Option<String> {
    use windows::Win32::System::Registry::{
        KEY_READ, REG_EXPAND_SZ, REG_SZ, REG_VALUE_TYPE, RegCloseKey, RegOpenKeyExW,
        RegQueryValueExW,
    };
    use windows_core::PCWSTR;

    let subkey_w: Vec<u16> = subkey.encode_utf16().chain(std::iter::once(0)).collect();
    let value_w: Vec<u16> = value_name
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mut hkey = Default::default();
    if unsafe { RegOpenKeyExW(root, PCWSTR(subkey_w.as_ptr()), None, KEY_READ, &mut hkey) }.is_err()
    {
        return None;
    }
    let mut ty = REG_VALUE_TYPE::default();
    let mut size = 0u32;
    let queried = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(value_w.as_ptr()),
            None,
            Some(&mut ty),
            None,
            Some(&mut size),
        )
    };
    if queried.is_err() || size < 2 || (ty != REG_SZ && ty != REG_EXPAND_SZ) {
        let _ = unsafe { RegCloseKey(hkey) };
        return None;
    }
    let mut buf = vec![0u8; size as usize];
    let ok = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(value_w.as_ptr()),
            None,
            Some(&mut ty),
            Some(buf.as_mut_ptr()),
            Some(&mut size),
        )
    }
    .is_ok();
    let _ = unsafe { RegCloseKey(hkey) };
    if !ok {
        return None;
    }
    let wide: Vec<u16> = buf[..(size as usize & !1)]
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    let end = wide.iter().position(|&c| c == 0).unwrap_or(wide.len());
    let value = String::from_utf16_lossy(&wide[..end]);
    Some(if ty == REG_EXPAND_SZ {
        expand_windows_env_vars(&value)
    } else {
        value
    })
}

/// Expands `%VAR%` environment variable placeholders in a Windows registry string without
/// calling `ExpandEnvironmentStringsW` (keeping `Cargo.toml` free of extra Windows crate features).
///
/// Semantics:
/// - Known variables are replaced via `std::env::var` (case-insensitive on Windows).
/// - Unknown variables are preserved verbatim as `%VAR%`.
/// - `%%` unescapes to a literal `%`; a trailing unmatched `%` is kept as-is.
#[cfg(windows)]
fn expand_windows_env_vars(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after_start = &rest[start + 1..];
        let Some(end) = after_start.find('%') else {
            out.push('%');
            out.push_str(after_start);
            return out;
        };
        let var_name = &after_start[..end];
        if var_name.is_empty() {
            out.push('%');
        } else if let Ok(val) = std::env::var(var_name) {
            out.push_str(&val);
        } else {
            out.push('%');
            out.push_str(var_name);
            out.push('%');
        }
        rest = &after_start[end + 1..];
    }
    out.push_str(rest);
    out
}

/// Reads a `REG_MULTI_SZ` value from the Windows registry and splits it into non-empty strings.
///
/// Uses a two-step `RegQueryValueExW` call and splits the resulting UTF-16 buffer on NUL
/// terminators. Returns an empty `Vec` if the key/value does not exist, fails to read, or
/// is not `REG_MULTI_SZ`.
#[cfg(windows)]
fn windows_reg_multi_sz(
    root: windows::Win32::System::Registry::HKEY,
    subkey: &str,
    value_name: &str,
) -> Vec<String> {
    use windows::Win32::System::Registry::{
        KEY_READ, REG_MULTI_SZ, REG_VALUE_TYPE, RegCloseKey, RegOpenKeyExW, RegQueryValueExW,
    };
    use windows_core::PCWSTR;

    let subkey_w: Vec<u16> = subkey.encode_utf16().chain(std::iter::once(0)).collect();
    let value_w: Vec<u16> = value_name
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mut hkey = Default::default();
    if unsafe { RegOpenKeyExW(root, PCWSTR(subkey_w.as_ptr()), None, KEY_READ, &mut hkey) }.is_err()
    {
        return Vec::new();
    }
    let mut ty = REG_VALUE_TYPE::default();
    let mut size = 0u32;
    let queried = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(value_w.as_ptr()),
            None,
            Some(&mut ty),
            None,
            Some(&mut size),
        )
    };
    if queried.is_err() || size < 2 || ty != REG_MULTI_SZ {
        let _ = unsafe { RegCloseKey(hkey) };
        return Vec::new();
    }
    let mut buf = vec![0u8; size as usize];
    let ok = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(value_w.as_ptr()),
            None,
            Some(&mut ty),
            Some(buf.as_mut_ptr()),
            Some(&mut size),
        )
    }
    .is_ok();
    let _ = unsafe { RegCloseKey(hkey) };
    if !ok {
        return Vec::new();
    }
    let wide: Vec<u16> = buf[..(size as usize & !1)]
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    wide.split(|&c| c == 0)
        .filter(|slice| !slice.is_empty())
        .map(String::from_utf16_lossy)
        .collect()
}

/// Enumerates `(value_name, font_path)` entries under `HKCU` and `HKLM`
/// `SOFTWARE\Microsoft\Windows NT\CurrentVersion\Fonts`.
///
/// Implementation details:
/// - Queries `RegQueryInfoKeyW` before each enumeration to size buffers dynamically for the
///   key's longest value name/data (falling back to `1024`/`2048` if the query fails) and
///   pre-reserves the output vector with `value_count`.
/// - Reuses `name_buf`, `data_buf`, and `wide_buf` across iterations to avoid per-entry
///   heap allocations on machines with hundreds or thousands of installed fonts.
/// - Clamps lengths passed to `RegEnumValueW` with `.min(u32::MAX as usize) as u32` to
///   prevent silent truncation on 64-bit targets.
/// - Keeps only `REG_SZ` and `REG_EXPAND_SZ` values, expanding `%VAR%` placeholders for
///   `REG_EXPAND_SZ`.
/// - Intentionally skips rare concurrent `ERROR_MORE_DATA` errors instead of adding a
///   retry/grow state machine, which is unnecessary for best-effort fallback discovery.
#[cfg(windows)]
fn windows_registered_fonts() -> Vec<(String, String)> {
    use windows::Win32::Foundation::ERROR_NO_MORE_ITEMS;
    use windows::Win32::System::Registry::{
        HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, REG_EXPAND_SZ, REG_SZ, REG_VALUE_TYPE,
        RegCloseKey, RegEnumValueW, RegOpenKeyExW, RegQueryInfoKeyW,
    };
    use windows_core::PCWSTR;

    let subkey = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Fonts";
    let subkey_w: Vec<u16> = subkey.encode_utf16().chain(std::iter::once(0)).collect();
    let mut out = Vec::new();
    let mut name_buf = Vec::new();
    let mut data_buf = Vec::new();
    let mut wide_buf = Vec::new();
    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        let mut hkey = Default::default();
        if unsafe { RegOpenKeyExW(root, PCWSTR(subkey_w.as_ptr()), None, KEY_READ, &mut hkey) }
            .is_err()
        {
            continue;
        }
        let mut value_count = 0u32;
        let mut max_name_len = 0u32;
        let mut max_data_len = 0u32;
        let info_ok = unsafe {
            RegQueryInfoKeyW(
                hkey,
                None,
                None,
                None,
                None,
                None,
                None,
                Some(&mut value_count),
                Some(&mut max_name_len),
                Some(&mut max_data_len),
                None,
                None,
            )
        }
        .is_ok();
        let needed_name = if info_ok {
            (max_name_len as usize).saturating_add(1).max(256)
        } else {
            1024
        };
        let needed_data = if info_ok {
            (max_data_len as usize).saturating_add(2).max(512)
        } else {
            2048
        };
        if name_buf.len() < needed_name {
            name_buf.resize(needed_name, 0u16);
        }
        if data_buf.len() < needed_data {
            data_buf.resize(needed_data, 0u8);
        }
        if info_ok {
            out.reserve(value_count as usize);
        }

        let mut index = 0u32;
        loop {
            let mut name_len = name_buf.len().min(u32::MAX as usize) as u32;
            let mut ty = 0u32;
            let mut data_len = data_buf.len().min(u32::MAX as usize) as u32;
            let status = unsafe {
                RegEnumValueW(
                    hkey,
                    index,
                    Some(windows_core::PWSTR(name_buf.as_mut_ptr())),
                    &mut name_len,
                    None,
                    Some(&mut ty),
                    Some(data_buf.as_mut_ptr()),
                    Some(&mut data_len),
                )
            };
            if status == ERROR_NO_MORE_ITEMS {
                break;
            }
            index += 1;
            if status.is_err() {
                continue;
            }
            let ty = REG_VALUE_TYPE(ty);
            if ty != REG_SZ && ty != REG_EXPAND_SZ {
                continue;
            }
            let name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
            wide_buf.clear();
            wide_buf.extend(
                data_buf[..(data_len as usize & !1)]
                    .chunks_exact(2)
                    .map(|c| u16::from_le_bytes([c[0], c[1]])),
            );
            let end = wide_buf
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(wide_buf.len());
            let raw_value = String::from_utf16_lossy(&wide_buf[..end]);
            let value = if ty == REG_EXPAND_SZ {
                expand_windows_env_vars(&raw_value)
            } else {
                raw_value
            };
            out.push((name, value));
        }
        let _ = unsafe { RegCloseKey(hkey) };
    }
    out
}

/// Dynamically discovers system fallback font files on non-Windows platforms via `fc-match`
/// without hardcoding any concrete font name.
#[cfg(not(windows))]
pub fn system_fallback_font_paths() -> Vec<PathBuf> {
    use std::collections::HashSet;
    use std::process::Command;

    let mut seen = HashSet::new();
    let mut out = Vec::new();
    // sans-serif and monospace are Generic Family Aliases.
    for pattern in [
        "sans-serif",
        "sans-serif:lang=zh-cn",
        "sans-serif:lang=zh-tw",
        "sans-serif:lang=ja",
        "sans-serif:lang=ko",
        "monospace",
    ] {
        let Ok(output) = Command::new("fc-match")
            .args(["-f", "%{file}\n", pattern])
            .output()
        else {
            continue;
        };
        if !output.status.success() {
            continue;
        }
        let text = String::from_utf8_lossy(&output.stdout);
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let path = PathBuf::from(trimmed);
            if path.is_file() && seen.insert(trimmed.to_string()) {
                out.push(path);
            }
        }
    }
    out
}

#[cfg(all(test, windows))]
#[test]
fn reg_value_matches_single_and_combined_face_names() {
    assert!(reg_value_matches_face(
        "Microsoft YaHei & Microsoft YaHei UI (TrueType)",
        "microsoft yahei ui"
    ));
    assert!(reg_value_matches_face("Segoe UI (TrueType)", "segoe ui"));
    assert!(!reg_value_matches_face(
        "Segoe UI Bold (TrueType)",
        "segoe ui"
    ));
}

#[cfg(all(test, windows))]
#[test]
fn expand_windows_env_vars_expands_known_and_keeps_unknown() {
    let sysroot = std::env::var("SystemRoot").unwrap();
    assert_eq!(
        expand_windows_env_vars(r"%SystemRoot%\Fonts\test.ttf"),
        format!(r"{sysroot}\Fonts\test.ttf")
    );
    assert_eq!(
        expand_windows_env_vars(r"%MITHRILZIP_NO_SUCH_VAR_12345%\a.ttf"),
        r"%MITHRILZIP_NO_SUCH_VAR_12345%\a.ttf"
    );
    assert_eq!(
        expand_windows_env_vars(r"plain\path.ttf"),
        r"plain\path.ttf"
    );
    assert_eq!(expand_windows_env_vars("100%"), "100%");
    assert_eq!(expand_windows_env_vars("a%%b"), "a%b");
}
