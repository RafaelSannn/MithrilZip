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
    for bad in ["", " ", "CON", "a/b", r"a\b", "bad:name", "trail.", ".."] {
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
        for (cmd, args) in [
            ("gio", &["trash"][..]),
            ("trash-put", &[][..]),
            ("kioclient5", &["move"][..]),
        ] {
            let mut command = std::process::Command::new(cmd);
            command.args(args).arg(path);
            if cmd == "kioclient5" {
                command.arg("trash:/");
            }
            if let Ok(status) = command.status()
                && status.success()
            {
                return Ok(());
            }
        }
        Err(Error::new(
            "Could not move archive to Trash (no desktop trash utility found).",
        ))
    }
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
