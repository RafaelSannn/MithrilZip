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
                "{count}/{} items written. {error}",
                paths.len()
            )));
        }
    }
    Ok(())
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
) -> bool {
    use raw_window_handle::RawWindowHandle;
    let Ok(handle) = window.window_handle() else {
        return false;
    };
    let RawWindowHandle::Win32(window) = handle.as_raw() else {
        return false;
    };
    set_acrylic(window.hwnd.get() as _, enabled)
}

#[cfg(windows)]
pub(crate) fn set_acrylic(hwnd: windows_sys::Win32::Foundation::HWND, enabled: bool) -> bool {
    use windows_sys::Win32::{
        Graphics::Dwm::{
            DWMSBT_NONE, DWMSBT_TRANSIENTWINDOW, DWMWA_SYSTEMBACKDROP_TYPE,
            DwmExtendFrameIntoClientArea, DwmSetWindowAttribute,
        },
        UI::{
            Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
            Controls::MARGINS,
            WindowsAndMessaging::{SPI_GETHIGHCONTRAST, SystemParametersInfoW},
        },
    };

    let set = |material: i32| unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE as u32,
            std::ptr::from_ref(&material).cast(),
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
    if enabled && !high_contrast && set(DWMSBT_TRANSIENTWINDOW) >= 0 {
        let glass = MARGINS {
            cxLeftWidth: -1,
            cxRightWidth: -1,
            cyTopHeight: -1,
            cyBottomHeight: -1,
        };
        if unsafe { DwmExtendFrameIntoClientArea(hwnd, &glass) } >= 0 {
            return true;
        }
    }
    set(DWMSBT_NONE);
    unsafe { DwmExtendFrameIntoClientArea(hwnd, &MARGINS::default()) };
    false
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
