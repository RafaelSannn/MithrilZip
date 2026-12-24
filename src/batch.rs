use crate::{
    archive::{self, Archive, Engine, Error, Result},
    performance::{self, Controller, Plan},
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
    let stem = if let Some((prefix, digits)) = lower.rsplit_once(".part")
        && !prefix.is_empty()
        && !digits.is_empty()
        && digits.bytes().all(|b| b.is_ascii_digit())
    {
        &name[..prefix.len()]
    } else {
        [".tar", ".7z", ".zip", ".rar"]
            .into_iter()
            .find(|suffix| lower.ends_with(suffix))
            .map_or(name.as_ref(), |suffix| &name[..name.len() - suffix.len()])
    };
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

pub fn extract_archive_to(
    engine: &Engine,
    source: &Path,
    target_folder: &Path,
    overwrite: bool,
    password: Option<&str>,
    cancel: &AtomicBool,
) -> Result<Extraction> {
    let prepared = prepare(engine, source, password, cancel)?;
    archive::check(cancel)?;
    let parent = target_folder
        .parent()
        .ok_or_else(|| Error::new("Invalid destination folder."))?;
    if free_space(parent).is_ok_and(|available| prepared.output_bytes > available) {
        return Err(Error::new(
            "There is not enough free space in the destination.",
        ));
    }
    let stage = archive::temporary(Some(parent))?;
    let start = Instant::now();
    engine.extract(&prepared.archive, stage.path(), None, password, cancel)?;
    let extract_time = start.elapsed();
    let start = Instant::now();
    if overwrite && let Ok(existing_meta) = fs::symlink_metadata(target_folder) {
        let backup_dir = archive::temporary(Some(parent))?;
        let backup_path = backup_dir
            .path()
            .join(target_folder.file_name().unwrap_or_default());
        archive::move_new(target_folder, &backup_path)?;
        if let Err(err) = archive::move_new(stage.path(), target_folder) {
            let _ = archive::move_new(&backup_path, target_folder);
            return Err(err.into());
        }
        if existing_meta.file_type().is_dir() {
            let _ = fs::remove_dir_all(&backup_path);
        } else {
            let _ = fs::remove_file(&backup_path);
        }
    } else {
        archive::move_new(stage.path(), target_folder)?;
    }
    Ok(Extraction {
        destination: target_folder.to_path_buf(),
        list_time: prepared.list_time,
        extract_time,
        publish_time: start.elapsed(),
    })
}

pub fn extract_pair(
    engine: &Engine,
    sources: [&Path; 2],
    destination: &Path,
    performance: &Controller,
    cancel: &AtomicBool,
) -> [Result<Extraction>; 2] {
    let prepared = sources.map(|path| prepare(engine, path, None, cancel));
    extract_prepared_pair(
        engine,
        prepared,
        destination,
        performance.plan(),
        performance::fast_destination,
        |engine, prepared| extract_prepared(engine, prepared, destination, None, cancel),
    )
}

fn extract_prepared_pair(
    engine: &Engine,
    [a, b]: [Result<Prepared>; 2],
    destination: &Path,
    plan: Plan,
    fast_storage: impl Fn(&Path) -> bool,
    extract: impl Fn(&Engine, &Prepared) -> Result<Extraction> + Sync,
) -> [Result<Extraction>; 2] {
    let can_run_together = a.as_ref().ok().zip(b.as_ref().ok()).is_some_and(|(a, b)| {
        a.sized
            && b.sized
            && archive::supports_extract_threads(&a.archive.format)
            && archive::supports_extract_threads(&b.archive.format)
            && extraction_name(&a.archive.path).to_lowercase()
                != extraction_name(&b.archive.path).to_lowercase()
            && fast_storage(destination)
            && fast_storage(&a.archive.path)
            && fast_storage(&b.archive.path)
            && a.output_bytes
                .checked_add(b.output_bytes)
                .is_some_and(|total| {
                    free_space(destination).is_ok_and(|available| total <= available)
                })
    });
    let run = |result: Result<Prepared>, engine: &Engine| {
        result.and_then(|prepared| extract(engine, &prepared))
    };
    let Some([first_threads, last_threads]) = plan.paired_threads().filter(|_| can_run_together)
    else {
        return [run(a, engine), run(b, engine)];
    };
    thread::scope(|scope| {
        let first = scope.spawn(|| run(a, &engine.clone().with_extract_threads(first_threads)));
        let last = run(b, &engine.clone().with_extract_threads(last_threads));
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

#[cfg(test)]
#[test]
fn extract_pair_runs_two_workers_within_one_thread_budget() {
    use crate::{
        archive::{CreateOptions, FORMATS},
        performance::{Load, Profile},
    };
    use std::sync::{Condvar, Mutex};

    let engine = Engine::discover().expect("set MITHRILZIP_7ZIP to the complete 7-Zip CLI");
    let work = archive::temporary(None).unwrap();
    let destination = archive::temporary(None).unwrap();
    let cancel = AtomicBool::new(false);
    let input = work.path().join("sample.txt");
    fs::write(&input, "parallel extraction").unwrap();
    let prepared = ["first.zip", "second.zip"].map(|name| {
        let source = work.path().join(name);
        engine
            .create(
                &source,
                std::slice::from_ref(&input),
                CreateOptions {
                    format: FORMATS[0],
                    level: 1,
                    password: None,
                    headers: false,
                },
                &cancel,
            )
            .unwrap();
        prepare(&engine, &source, None, &cancel)
    });
    let logical_cpus = 9;
    let plan = performance::plan(
        Profile::Turbo,
        logical_cpus,
        Load {
            cpu_percent: Some(5),
            available_ram: Some(8 << 30),
            total_ram: Some(16 << 30),
        },
    );
    let started = Mutex::new(Vec::new());
    let both_started = Condvar::new();
    let results = extract_prepared_pair(
        &engine,
        prepared,
        destination.path(),
        plan,
        |_| true,
        |worker, item| {
            let threads = worker
                .extract_thread_budget()
                .expect("each worker should have a budget");
            let mut workers = started.lock().unwrap();
            workers.push((thread::current().id(), threads));
            both_started.notify_all();
            let (workers, timeout) = both_started
                .wait_timeout_while(workers, Duration::from_secs(3), |workers| workers.len() < 2)
                .unwrap();
            assert!(
                !timeout.timed_out(),
                "both workers should be active together"
            );
            drop(workers);
            extract_prepared(worker, item, destination.path(), None, &cancel)
        },
    );
    let workers = started.into_inner().unwrap();
    assert_ne!(workers[0].0, workers[1].0);
    let mut threads = [workers[0].1, workers[1].1];
    threads.sort_unstable();
    assert_eq!(threads, [3, 4]);
    assert_eq!(threads.iter().sum::<usize>(), plan.threads);
    assert_eq!(plan.threads, logical_cpus - 2);
    for result in results {
        assert_eq!(
            fs::read_to_string(result.unwrap().destination.join("sample.txt")).unwrap(),
            "parallel extraction"
        );
    }
}

#[cfg(test)]
#[test]
fn extraction_name_strips_composite_and_multivolume_suffixes() {
    assert_eq!(extraction_name(Path::new("/tmp/app.tar.gz")), "app");
    assert_eq!(extraction_name(Path::new("/tmp/backup.tar.zst")), "backup");
    assert_eq!(extraction_name(Path::new("/tmp/Game.part1.rar")), "Game");
    assert_eq!(extraction_name(Path::new("/tmp/Mod.PART001.RAR")), "Mod");
    assert_eq!(extraction_name(Path::new("/tmp/bundle.7z.001")), "bundle");
    assert_eq!(extraction_name(Path::new("/tmp/pack.zip.001")), "pack");
    assert_eq!(extraction_name(Path::new("/tmp/set.rar.001")), "set");
    assert_eq!(extraction_name(Path::new("/tmp/plain.zip")), "plain");
}
