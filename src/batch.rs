use crate::{
    archive::{self, Archive, Engine, Error, Result},
    performance::Controller,
};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
    thread,
    time::{Duration, Instant},
};

#[derive(Debug)]
pub struct Extraction {
    pub destination: PathBuf,
    pub list_time: Duration,
    pub extract_time: Duration,
    pub publish_time: Duration,
}

pub fn thread_budget(requested: Option<usize>) -> usize {
    let available = thread::available_parallelism().map_or(1, |count| count.get());
    let balanced = available.saturating_sub(if available >= 4 { 2 } else { 1 });
    requested.unwrap_or(balanced).clamp(1, available)
}

pub fn extraction_name(path: &Path) -> String {
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    let lower = name.to_ascii_lowercase();
    let stem = [".tar", ".7z", ".zip"]
        .into_iter()
        .find(|suffix| lower.ends_with(suffix))
        .map_or(name.as_ref(), |suffix| &name[..name.len() - suffix.len()]);
    if archive::valid_name(stem) {
        stem.to_owned()
    } else {
        "extracted".into()
    }
}

pub fn extract_archive(
    engine: &Engine,
    source: &Path,
    destination: &Path,
    password: Option<&str>,
    cancel: &AtomicBool,
) -> Result<Extraction> {
    let prepared = prepare(engine, source, password, cancel)?;
    extract_prepared(engine, &prepared, destination, password, cancel)
}

pub fn extract_pair(
    engine: &Engine,
    sources: [&Path; 2],
    destination: &Path,
    performance: &Controller,
    cancel: &AtomicBool,
) -> [Result<Extraction>; 2] {
    let [a, b] = sources.map(|path| prepare(engine, path, None, cancel));
    let can_run_together = a.as_ref().ok().zip(b.as_ref().ok()).is_some_and(|(a, b)| {
        a.sized
            && b.sized
            && extraction_name(&a.archive.path).to_lowercase()
                != extraction_name(&b.archive.path).to_lowercase()
            && crate::performance::fast_destination(&a.archive.path)
            && crate::performance::fast_destination(&b.archive.path)
            && a.output_bytes
                .checked_add(b.output_bytes)
                .is_some_and(|total| {
                    free_space(destination).is_ok_and(|available| total <= available)
                })
            && performance.plan().parallel
    });
    let extract = |result: Result<Prepared>| {
        result.and_then(|prepared| extract_prepared(engine, &prepared, destination, None, cancel))
    };
    if !can_run_together {
        return [extract(a), extract(b)];
    }
    thread::scope(|scope| {
        let first = scope.spawn(|| extract(a));
        let last = extract(b);
        [
            first
                .join()
                .unwrap_or_else(|_| Err(Error::new("The archive worker ended unexpectedly."))),
            last,
        ]
    })
}

struct Prepared {
    archive: Archive,
    list_time: Duration,
    output_bytes: u64,
    sized: bool,
}

fn prepare(
    engine: &Engine,
    source: &Path,
    password: Option<&str>,
    cancel: &AtomicBool,
) -> Result<Prepared> {
    archive::check(cancel)?;
    let start = Instant::now();
    let archive = engine.open(source, password, cancel)?;
    let list_time = start.elapsed();
    let sized = archive
        .entries
        .iter()
        .all(|entry| entry.directory || entry.size.is_some());
    let output_size = archive
        .entries
        .iter()
        .filter(|item| !item.directory)
        .try_fold(0u64, |total, item| {
            total.checked_add(item.size.unwrap_or(0))
        })
        .ok_or_else(|| Error::new("The reported extraction size is too large."))?;
    Ok(Prepared {
        archive,
        list_time,
        output_bytes: output_size,
        sized,
    })
}

fn extract_prepared(
    engine: &Engine,
    prepared: &Prepared,
    destination: &Path,
    password: Option<&str>,
    cancel: &AtomicBool,
) -> Result<Extraction> {
    archive::check(cancel)?;
    if free_space(destination).is_ok_and(|available| prepared.output_bytes > available) {
        return Err(Error::new(
            "There is not enough free space in the destination.",
        ));
    }
    let stage = archive::temporary(Some(destination))?;
    let start = Instant::now();
    engine.extract(&prepared.archive, stage.path(), None, password, cancel)?;
    let extract_time = start.elapsed();
    let start = Instant::now();
    let name = extraction_name(&prepared.archive.path);
    for index in 1..=10_000 {
        archive::check(cancel)?;
        let folder = if index == 1 {
            name.clone()
        } else {
            format!("{name} ({index})")
        };
        let target = destination.join(folder);
        match archive::move_new(stage.path(), &target) {
            Ok(()) => {
                return Ok(Extraction {
                    destination: target,
                    list_time: prepared.list_time,
                    extract_time,
                    publish_time: start.elapsed(),
                });
            }
            Err(_) if fs::symlink_metadata(&target).is_ok() => continue,
            Err(err) => return Err(err.into()),
        }
    }
    Err(Error::new("No unused output folder name was found."))
}

#[cfg(windows)]
fn free_space(path: &Path) -> io::Result<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

    let path = path
        .as_os_str()
        .encode_wide()
        .chain([0])
        .collect::<Vec<_>>();
    let mut bytes = 0;
    // The path is NUL-terminated and the available-byte count is the only requested output.
    if unsafe {
        GetDiskFreeSpaceExW(
            path.as_ptr(),
            &mut bytes,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(bytes)
}

#[cfg(target_os = "linux")]
fn free_space(path: &Path) -> io::Result<u64> {
    let info = rustix::fs::statvfs(path)?;
    Ok(info.f_bavail.saturating_mul(info.f_frsize))
}

#[cfg(not(any(windows, target_os = "linux")))]
fn free_space(_: &Path) -> io::Result<u64> {
    Err(io::ErrorKind::Unsupported.into())
}
