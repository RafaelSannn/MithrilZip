use super::{
    Archive, Entry, Error,
    backend::{
        ArchiveBackend, ArchiveListing, BackendError, BackendKind, BackendResult, ExtractReport,
        ExtractRequest, IntegrityReport, PreviewPayload,
    },
    check,
    listing::{disk_key, normalize, safe_path},
    parent,
};
use crc32fast::Hasher as Crc32Hasher;
use rayon::prelude::*;
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{BufReader, Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering},
    },
    time::{Duration, SystemTime},
};
use zip::{
    CompressionMethod, DateTime, ZipArchive,
    read::{ZipArchiveMetadata, ZipReadOptions},
    result::ZipError,
};

const CHUNK_SIZE: usize = 64 * 1024;
const PREVIEW_CHUNK_SIZE: usize = 8 * 1024;
const PARALLEL_FILE_THRESHOLD: usize = 2;

pub(super) struct NativeZipBackend;

impl NativeZipBackend {
    pub(super) fn new() -> Self {
        Self
    }
}

impl ArchiveBackend for NativeZipBackend {
    fn kind(&self) -> BackendKind {
        BackendKind::NativeZip
    }

    fn list(
        &self,
        path: &Path,
        _password: Option<&str>,
        progress: Option<&AtomicU8>,
        cancel: &AtomicBool,
    ) -> BackendResult<ArchiveListing> {
        check(cancel)?;
        let file = File::open(path)?;
        let zip = match ZipArchive::new(BufReader::new(file)) {
            Ok(z) => z,
            Err(_) => return Err(BackendError::Fallback),
        };
        if zip.has_duplicate_names() {
            return Err(BackendError::Fallback);
        }

        let comment = parse_zip_comment(zip.comment());
        let len = zip.len();
        let mut entries = Vec::with_capacity(len);
        let mut hidden = 0usize;
        let last_pct = AtomicU8::new(u8::MAX);

        for idx in 0..len {
            if idx % 1024 == 0 {
                check(cancel)?;
                report_progress(progress, &last_pct, idx as u64, len as u64);
            }
            let zf = zip.by_index_data(idx).map_err(|_| BackendError::Fallback)?;

            // Delegate encrypted entries or exotic compression methods transparently to 7-Zip.
            if zf.encrypted() || !is_supported_compression(zf.compression()) {
                return Err(BackendError::Fallback);
            }

            let raw_cow = zf.name().map_err(|_| BackendError::Fallback)?;
            let raw_name = raw_cow.as_ref();
            let directory = zf.is_dir() || raw_name.ends_with(['/', '\\']);
            let Some(norm_path) = normalize(raw_name) else {
                hidden += 1;
                continue;
            };
            if norm_path.is_empty() {
                if !directory {
                    hidden += 1;
                }
                continue;
            }

            let unix_mode = zf.unix_mode();
            let special = zf.is_symlink() || is_special_unix_mode(unix_mode);
            let crc_val = zf.crc32();
            let crc = if directory && crc_val == 0 {
                String::new()
            } else {
                format!("{crc_val:08X}")
            };
            let modified = zf
                .last_modified()
                .map(format_dos_datetime)
                .unwrap_or_default();
            let method = compression_label(zf.compression()).to_owned();
            let mode = format_zip_mode(unix_mode, directory, zf.external_attributes());
            let stored = raw_name.trim_end_matches(['/', '\\']).to_owned();

            entries.push(Entry {
                path: norm_path,
                directory,
                size: Some(zf.size()),
                packed_size: Some(zf.compressed_size()),
                modified,
                crc,
                method,
                mode,
                encrypted: false,
                stored: Some(stored),
                special,
                native_index: Some(idx),
            });
        }

        let zip_meta = zip.metadata();
        if let Some(p) = progress {
            p.store(100, Ordering::Relaxed);
        }
        Ok(ArchiveListing {
            backend: BackendKind::NativeZip,
            format: "zip".to_owned(),
            entries,
            comment,
            encrypted: false,
            headers: false,
            volumes: false,
            hidden,
            payload: path.to_path_buf(),
            wrapper: None,
            temporary: None,
            zip_meta: Some(zip_meta),
        })
    }

    fn extract(
        &self,
        req: &ExtractRequest<'_>,
        progress: Option<&AtomicU8>,
        cancel: &AtomicBool,
    ) -> BackendResult<ExtractReport> {
        check(cancel)?;
        let meta = load_zip_metadata(req.archive)?;

        // Phase A (sequential): validate all output paths, block Zip Slip / symlinks / conflicts,
        // and pre-create the full directory tree to eliminate create_dir_all races in Phase B.
        let mut expected_kind: HashMap<&str, bool> = HashMap::with_capacity(req.selected.len());
        let mut dirs_to_create: HashSet<String> = HashSet::new();
        let mut jobs: Vec<FileJob> = Vec::new();
        let mut total_bytes: u64 = 0;

        for entry in req.selected {
            check(cancel)?;
            if entry.special {
                return Err(Error::new(format!(
                    "Links and special items cannot be extracted: {}",
                    entry.path
                ))
                .into());
            }
            if let Some(&prev_is_dir) = expected_kind.get(entry.path.as_str())
                && prev_is_dir != entry.directory
            {
                return Err(Error::new(format!(
                    "Path is both a file and a folder: {}",
                    entry.path
                ))
                .into());
            }
            expected_kind.insert(&entry.path, entry.directory);

            let mut ancestor = parent(&entry.path);
            while !ancestor.is_empty() {
                if expected_kind.get(ancestor) == Some(&false) {
                    return Err(Error::new(format!(
                        "Path is both a file and a folder: {ancestor}"
                    ))
                    .into());
                }
                expected_kind.entry(ancestor).or_insert(true);
                if !dirs_to_create.insert(ancestor.to_owned()) {
                    break;
                }
                ancestor = parent(ancestor);
            }

            let target = safe_path(req.destination, &entry.path)?;
            if entry.directory {
                dirs_to_create.insert(entry.path.clone());
                continue;
            }

            let Some(idx) = entry.native_index else {
                return Err(BackendError::Fallback);
            };
            let zf_entry = meta.entry(idx).map_err(|_| BackendError::Fallback)?;
            if zf_entry.encrypted() || !is_supported_compression(zf_entry.compression()) {
                return Err(BackendError::Fallback);
            }
            if zf_entry.is_symlink() || is_special_unix_mode(zf_entry.unix_mode()) {
                return Err(Error::new(format!(
                    "Links and special items cannot be extracted: {}",
                    entry.path
                ))
                .into());
            }
            let raw_name = zf_entry.name().map_err(|_| BackendError::Fallback)?;
            if normalize(raw_name.as_ref()).is_none() {
                return Err(
                    Error::new(format!("Unsafe path in archive: {}", raw_name.as_ref())).into(),
                );
            }

            let declared_size = zf_entry.size();
            total_bytes = total_bytes.saturating_add(declared_size);
            jobs.push(FileJob {
                index: idx,
                rel_path: entry.path.clone(),
                dest_path: target,
                declared_size,
                expected_crc: zf_entry.crc32(),
                mtime: zf_entry
                    .last_modified()
                    .and_then(dos_datetime_to_system_time),
                unix_mode: zf_entry.unix_mode(),
            });
        }

        // Case-insensitive conflict detection on all planned paths (Windows parity).
        let mut seen_keys = HashSet::with_capacity(expected_kind.len());
        for rel in expected_kind.keys() {
            safe_path(req.destination, rel)?;
            if !seen_keys.insert(disk_key(rel)) {
                return Err(Error::new(format!("Conflicting output path: {rel}")).into());
            }
        }

        // Pre-create all directories sequentially (sorted shallow-to-deep).
        let mut sorted_dirs: Vec<String> = dirs_to_create.into_iter().collect();
        sorted_dirs.sort_unstable_by_key(|d| (d.matches('/').count(), d.len()));
        for dir in &sorted_dirs {
            check(cancel)?;
            fs::create_dir_all(safe_path(req.destination, dir)?)?;
        }

        if jobs.is_empty() {
            if let Some(p) = progress {
                p.store(100, Ordering::Relaxed);
            }
            return Ok(ExtractReport {
                files_extracted: 0,
                bytes_written: 0,
            });
        }

        // Phase B (parallel, lock-free): each worker opens its own read-only File handle and
        // reuses a 64 KiB scratch buffer — zero Mutex<File> contention.
        let archive_path = &req.archive.payload;
        let written_bytes = AtomicU64::new(0);
        let files_done = AtomicUsize::new(0);
        let last_pct = AtomicU8::new(u8::MAX);
        let aborted = AtomicBool::new(false);

        let extract_one = |worker: &mut WorkerState, job: &FileJob| -> BackendResult<()> {
            if cancel.load(Ordering::Relaxed) || aborted.load(Ordering::Relaxed) {
                return Err(check(cancel)
                    .err()
                    .unwrap_or_else(|| Error::new("Extraction aborted."))
                    .into());
            }
            let result = extract_single_entry(
                worker,
                &meta,
                job,
                total_bytes,
                &written_bytes,
                progress,
                &last_pct,
                cancel,
                &aborted,
            );
            if result.is_err() {
                aborted.store(true, Ordering::Relaxed);
                let _ = fs::remove_file(&job.dest_path);
            } else {
                files_done.fetch_add(1, Ordering::Relaxed);
            }
            result
        };

        let result: BackendResult<()> =
            if jobs.len() < PARALLEL_FILE_THRESHOLD || req.threads == Some(1) {
                let mut worker = WorkerState::open(archive_path)?;
                jobs.iter()
                    .try_for_each(|job| extract_one(&mut worker, job))
            } else {
                let run_parallel = || {
                    jobs.par_iter().try_for_each_init(
                        || WorkerState::open(archive_path),
                        |worker_res, job| match worker_res {
                            Ok(worker) => extract_one(worker, job),
                            Err(err) => {
                                aborted.store(true, Ordering::Relaxed);
                                Err(Error::new(err.to_string()).into())
                            }
                        },
                    )
                };

                if let Some(threads) = req.threads
                    && threads < rayon::current_num_threads()
                {
                    let pool = rayon::ThreadPoolBuilder::new()
                        .num_threads(threads.max(1))
                        .build()
                        .map_err(|e| Error::new(format!("Thread pool error: {e}")))?;
                    pool.install(run_parallel)
                } else {
                    run_parallel()
                }
            };

        if let Err(err) = result {
            check(cancel)?;
            return Err(err);
        }
        check(cancel)?;

        if let Some(p) = progress {
            p.store(100, Ordering::Relaxed);
        }

        Ok(ExtractReport {
            files_extracted: files_done.load(Ordering::Relaxed),
            bytes_written: written_bytes.load(Ordering::Relaxed),
        })
    }

    fn preview_entry(
        &self,
        archive: &Archive,
        entry: &Entry,
        _password: Option<&str>,
        max_bytes: usize,
        cancel: &AtomicBool,
    ) -> BackendResult<PreviewPayload> {
        check(cancel)?;
        let Some(idx) = entry.native_index else {
            return Err(BackendError::Fallback);
        };
        let meta = load_zip_metadata(archive)?;
        let mut reader =
            BufReader::with_capacity(PREVIEW_CHUNK_SIZE * 2, File::open(&archive.payload)?);
        let zf_entry = meta.entry(idx).map_err(|_| BackendError::Fallback)?;
        let mut zf = match zf_entry.with_reader(&mut reader, ZipReadOptions::new()) {
            Ok(f) => f,
            Err(ZipError::UnsupportedArchive(_)) => return Err(BackendError::Fallback),
            Err(err) => return Err(Error::new(format!("ZIP preview error: {err}")).into()),
        };

        let mut data = Vec::with_capacity(max_bytes.min(64 * 1024));
        let mut buf = [0u8; PREVIEW_CHUNK_SIZE];
        let limit = max_bytes.saturating_add(1);
        let mut truncated = false;

        loop {
            check(cancel)?;
            let remaining = limit.saturating_sub(data.len());
            if remaining == 0 {
                data.truncate(max_bytes);
                truncated = true;
                break;
            }
            let to_read = remaining.min(buf.len());
            let count = zf.read(&mut buf[..to_read])?;
            if count == 0 {
                break;
            }
            data.extend_from_slice(&buf[..count]);
            if data.len() > max_bytes {
                data.truncate(max_bytes);
                truncated = true;
                break;
            }
        }

        Ok(PreviewPayload { data, truncated })
    }

    fn test_integrity(
        &self,
        archive: &Archive,
        _password: Option<&str>,
        progress: Option<&AtomicU8>,
        cancel: &AtomicBool,
    ) -> BackendResult<IntegrityReport> {
        check(cancel)?;
        let meta = load_zip_metadata(archive)?;

        let mut jobs: Vec<(usize, String, u64, u32)> = Vec::with_capacity(meta.len());
        let mut total_bytes = 0u64;
        for idx in 0..meta.len() {
            let zf = meta.entry(idx).map_err(|_| BackendError::Fallback)?;
            if zf.encrypted() || !is_supported_compression(zf.compression()) {
                return Err(BackendError::Fallback);
            }
            if zf.is_dir() {
                continue;
            }
            let name = zf
                .name()
                .map(|s| s.into_owned())
                .unwrap_or_else(|_| format!("entry#{idx}"));
            let size = zf.size();
            total_bytes = total_bytes.saturating_add(size);
            jobs.push((idx, name, size, zf.crc32()));
        }

        let verified_bytes = AtomicU64::new(0);
        let verified_count = AtomicUsize::new(0);
        let last_pct = AtomicU8::new(u8::MAX);
        let aborted = AtomicBool::new(false);
        let archive_path = &archive.payload;

        let verify_one =
            |worker: &mut WorkerState,
             &(idx, ref name, declared_size, expected_crc): &(usize, String, u64, u32)|
             -> BackendResult<()> {
                if cancel.load(Ordering::Relaxed) || aborted.load(Ordering::Relaxed) {
                    return Err(check(cancel)
                        .err()
                        .unwrap_or_else(|| Error::new("Verification aborted."))
                        .into());
                }
                let res = verify_single_entry(
                    worker,
                    &meta,
                    idx,
                    name,
                    declared_size,
                    expected_crc,
                    total_bytes,
                    &verified_bytes,
                    progress,
                    &last_pct,
                    cancel,
                    &aborted,
                );
                if res.is_err() {
                    aborted.store(true, Ordering::Relaxed);
                } else {
                    verified_count.fetch_add(1, Ordering::Relaxed);
                }
                res
            };

        let result: BackendResult<()> = if jobs.len() < PARALLEL_FILE_THRESHOLD {
            let mut worker = WorkerState::open(archive_path)?;
            jobs.iter().try_for_each(|job| verify_one(&mut worker, job))
        } else {
            jobs.par_iter().try_for_each_init(
                || WorkerState::open(archive_path),
                |worker_res, job| match worker_res {
                    Ok(worker) => verify_one(worker, job),
                    Err(err) => {
                        aborted.store(true, Ordering::Relaxed);
                        Err(Error::new(err.to_string()).into())
                    }
                },
            )
        };

        if let Err(err) = result {
            check(cancel)?;
            return Err(err);
        }
        check(cancel)?;

        if let Some(p) = progress {
            p.store(100, Ordering::Relaxed);
        }
        Ok(IntegrityReport {
            entries_verified: verified_count.load(Ordering::Relaxed),
            bytes_verified: verified_bytes.load(Ordering::Relaxed),
        })
    }
}

struct FileJob {
    index: usize,
    rel_path: String,
    dest_path: PathBuf,
    declared_size: u64,
    expected_crc: u32,
    mtime: Option<SystemTime>,
    unix_mode: Option<u32>,
}

struct WorkerState {
    reader: BufReader<File>,
    buf: Vec<u8>,
}

impl WorkerState {
    fn open(archive_path: &Path) -> std::io::Result<Self> {
        let file = File::open(archive_path)?;
        Ok(Self {
            reader: BufReader::with_capacity(CHUNK_SIZE, file),
            buf: vec![0u8; CHUNK_SIZE],
        })
    }
}

#[allow(clippy::too_many_arguments)]
fn extract_single_entry(
    worker: &mut WorkerState,
    meta: &zip::read::ZipArchiveMetadata,
    job: &FileJob,
    total_bytes: u64,
    written_bytes: &AtomicU64,
    progress: Option<&AtomicU8>,
    last_pct: &AtomicU8,
    cancel: &AtomicBool,
    aborted: &AtomicBool,
) -> BackendResult<()> {
    let zf_entry = meta
        .entry(job.index)
        .map_err(|e| Error::new(format!("ZIP metadata error for {}: {e}", job.rel_path)))?;
    let mut zf = zf_entry
        .with_reader(&mut worker.reader, ZipReadOptions::new().ignore_crc32(true))
        .map_err(|e| match e {
            ZipError::UnsupportedArchive(_) => BackendError::Fallback,
            other => Error::new(format!("ZIP read error for {}: {other}", job.rel_path)).into(),
        })?;

    let mut out = File::create(&job.dest_path)?;
    let mut hasher = Crc32Hasher::new();
    let mut entry_bytes: u64 = 0;

    loop {
        if cancel.load(Ordering::Relaxed) || aborted.load(Ordering::Relaxed) {
            return Err(check(cancel)
                .err()
                .unwrap_or_else(|| Error::new("Extraction aborted."))
                .into());
        }
        let n = zf
            .read(&mut worker.buf)
            .map_err(|e| Error::new(format!("Corrupt compressed data in {}: {e}", job.rel_path)))?;
        if n == 0 {
            break;
        }
        entry_bytes = entry_bytes.saturating_add(n as u64);
        if entry_bytes > job.declared_size {
            return Err(Error::new(format!(
                "Decompressed size exceeds declared header size in {} (possible zip bomb or corrupt header).",
                job.rel_path
            ))
            .into());
        }
        hasher.update(&worker.buf[..n]);
        out.write_all(&worker.buf[..n])?;

        let done = written_bytes.fetch_add(n as u64, Ordering::Relaxed) + n as u64;
        report_progress(progress, last_pct, done, total_bytes);
    }

    if entry_bytes != job.declared_size {
        return Err(Error::new(format!(
            "Unexpected end of data in {} (expected {} bytes, got {}).",
            job.rel_path, job.declared_size, entry_bytes
        ))
        .into());
    }
    let actual_crc = hasher.finalize();
    if actual_crc != job.expected_crc {
        return Err(Error::new(format!(
            "CRC-32 mismatch in {} (expected {:08X}, got {:08X}).",
            job.rel_path, job.expected_crc, actual_crc
        ))
        .into());
    }

    if let Some(mtime) = job.mtime {
        let _ = out.set_modified(mtime);
    }
    drop(out);

    apply_safe_unix_permissions(&job.dest_path, job.unix_mode);
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn verify_single_entry(
    worker: &mut WorkerState,
    meta: &zip::read::ZipArchiveMetadata,
    idx: usize,
    name: &str,
    declared_size: u64,
    expected_crc: u32,
    total_bytes: u64,
    verified_bytes: &AtomicU64,
    progress: Option<&AtomicU8>,
    last_pct: &AtomicU8,
    cancel: &AtomicBool,
    aborted: &AtomicBool,
) -> BackendResult<()> {
    let zf_entry = meta
        .entry(idx)
        .map_err(|e| Error::new(format!("ZIP metadata error for {name}: {e}")))?;
    let mut zf = zf_entry
        .with_reader(&mut worker.reader, ZipReadOptions::new().ignore_crc32(true))
        .map_err(|e| match e {
            ZipError::UnsupportedArchive(_) => BackendError::Fallback,
            other => Error::new(format!("ZIP verify error for {name}: {other}")).into(),
        })?;

    let mut hasher = Crc32Hasher::new();
    let mut entry_bytes: u64 = 0;

    loop {
        if cancel.load(Ordering::Relaxed) || aborted.load(Ordering::Relaxed) {
            return Err(check(cancel)
                .err()
                .unwrap_or_else(|| Error::new("Verification aborted."))
                .into());
        }
        let n = zf
            .read(&mut worker.buf)
            .map_err(|e| Error::new(format!("Corrupt compressed data in {name}: {e}")))?;
        if n == 0 {
            break;
        }
        entry_bytes = entry_bytes.saturating_add(n as u64);
        if entry_bytes > declared_size {
            return Err(Error::new(format!(
                "Decompressed size exceeds declared header size in {name}."
            ))
            .into());
        }
        hasher.update(&worker.buf[..n]);
        let done = verified_bytes.fetch_add(n as u64, Ordering::Relaxed) + n as u64;
        report_progress(progress, last_pct, done, total_bytes);
    }

    if entry_bytes != declared_size {
        return Err(Error::new(format!(
            "Unexpected end of data in {name} (expected {declared_size} bytes, got {entry_bytes})."
        ))
        .into());
    }
    let actual_crc = hasher.finalize();
    if actual_crc != expected_crc {
        return Err(Error::new(format!(
            "CRC-32 mismatch in {name} (expected {expected_crc:08X}, got {actual_crc:08X})."
        ))
        .into());
    }
    Ok(())
}

#[inline]
fn report_progress(progress: Option<&AtomicU8>, last_pct: &AtomicU8, done: u64, total: u64) {
    let Some(target) = progress else {
        return;
    };
    if total == 0 {
        return;
    }
    let pct = ((done.saturating_mul(100)) / total).min(99) as u8;
    if last_pct.load(Ordering::Relaxed) != pct {
        last_pct.store(pct, Ordering::Relaxed);
        target.store(pct, Ordering::Relaxed);
    }
}

fn is_supported_compression(method: CompressionMethod) -> bool {
    matches!(
        method,
        CompressionMethod::Stored | CompressionMethod::Deflated | CompressionMethod::Zstd
    )
}

fn compression_label(method: CompressionMethod) -> &'static str {
    match method {
        CompressionMethod::Stored => "Store",
        CompressionMethod::Deflated => "Deflate",
        CompressionMethod::Zstd => "Zstd",
        _ => "Other",
    }
}

fn is_special_unix_mode(unix_mode: Option<u32>) -> bool {
    unix_mode.is_some_and(|mode| {
        let kind = mode & 0o170_000;
        matches!(
            kind,
            0o120_000 | 0o060_000 | 0o020_000 | 0o010_000 | 0o140_000
        )
    })
}

fn parse_zip_comment(raw: &[u8]) -> Option<String> {
    if raw.is_empty() {
        return None;
    }
    let text = String::from_utf8_lossy(raw);
    let trimmed = text.trim_matches(['\0', '\r', '\n', ' ', '\t']);
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn format_dos_datetime(dt: DateTime) -> String {
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        dt.year(),
        dt.month(),
        dt.day(),
        dt.hour(),
        dt.minute(),
        dt.second()
    )
}

fn dos_datetime_to_system_time(dt: DateTime) -> Option<SystemTime> {
    let month = dt.month();
    let day = dt.day();
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let y = i64::from(dt.year()) - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400) as u64;
    let m = u64::from(month);
    let d = u64::from(day);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe as i64 - 719_468;
    let secs = days * 86_400
        + i64::from(dt.hour()) * 3_600
        + i64::from(dt.minute()) * 60
        + i64::from(dt.second());
    if secs >= 0 {
        SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(secs as u64))
    } else {
        SystemTime::UNIX_EPOCH.checked_sub(Duration::from_secs(secs.unsigned_abs()))
    }
}

fn format_zip_mode(unix_mode: Option<u32>, directory: bool, external_attrs: u32) -> String {
    if let Some(mode) = unix_mode
        && mode != 0
    {
        let kind = match mode & 0o170_000 {
            0o040_000 => 'd',
            0o120_000 => 'l',
            _ if directory => 'd',
            _ => '-',
        };
        let mut s = String::with_capacity(10);
        s.push(kind);
        for shift in [6, 3, 0] {
            let bits = (mode >> shift) & 0o7;
            s.push(if bits & 4 != 0 { 'r' } else { '-' });
            s.push(if bits & 2 != 0 { 'w' } else { '-' });
            s.push(if bits & 1 != 0 { 'x' } else { '-' });
        }
        return s;
    }
    let dos = external_attrs & 0xFF;
    let mut out = String::new();
    if directory || dos & 0x10 != 0 {
        out.push('D');
    }
    if dos & 0x01 != 0 {
        out.push('R');
    }
    if dos & 0x02 != 0 {
        out.push('H');
    }
    if dos & 0x04 != 0 {
        out.push('S');
    }
    if dos & 0x20 != 0 {
        out.push('A');
    }
    out
}

#[cfg(unix)]
fn apply_safe_unix_permissions(path: &Path, unix_mode: Option<u32>) {
    use std::os::unix::fs::PermissionsExt;
    if let Some(mode) = unix_mode {
        // Mask out setuid/setgid/sticky bits and keep standard rwxrwxrwx bits only.
        let safe = mode & 0o777;
        if safe != 0 {
            let _ = fs::set_permissions(path, fs::Permissions::from_mode(safe));
        }
    }
}

#[cfg(not(unix))]
fn apply_safe_unix_permissions(_path: &Path, _unix_mode: Option<u32>) {}

fn load_zip_metadata(archive: &Archive) -> BackendResult<Arc<ZipArchiveMetadata>> {
    if let Some(meta) = &archive.zip_meta {
        return Ok(Arc::clone(meta));
    }
    let file = File::open(&archive.payload)?;
    let zip = ZipArchive::new(BufReader::new(file)).map_err(|_| BackendError::Fallback)?;
    Ok(zip.metadata())
}
