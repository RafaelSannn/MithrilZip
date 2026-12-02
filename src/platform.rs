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

#[cfg(windows)]
pub fn copy_files(frame: &eframe::Frame, paths: &[PathBuf]) -> Result<()> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let window = frame
        .window_handle()
        .map_err(|error| Error::new(error.to_string()))?;
    let RawWindowHandle::Win32(handle) = window.as_raw() else {
        return Err(Error::new("Window has no Win32 handle."));
    };
    let names = paths
        .iter()
        .map(|path| {
            path.to_str()
                .ok_or_else(|| Error::new("File path is not Unicode."))
        })
        .collect::<Result<Vec<_>>>()?;
    let _clipboard = clipboard_win::Clipboard::new_attempts_for(handle.hwnd.get() as _, 10)
        .map_err(|error| Error::new(error.to_string()))?;
    clipboard_win::raw::set_file_list_with(&names, clipboard_win::options::DoClear)
        .map_err(|error| Error::new(error.to_string()))?;
    if let Some(format) = clipboard_win::raw::register_format("Preferred DropEffect") {
        let _ = clipboard_win::raw::set_without_clear(format.get(), &1_u32.to_le_bytes());
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn copy_files(_: &eframe::Frame, _: &[PathBuf]) -> Result<()> {
    Err(Error::new(
        "File clipboard integration is currently available on Windows.",
    ))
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
