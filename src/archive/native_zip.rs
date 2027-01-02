use super::{
    Archive, Entry, Error,
    backend::{
        ArchiveBackend, ArchiveListing, BackendError, BackendKind, BackendResult, ExtractReport,
        ExtractRequest, IntegrityReport, PreviewPayload, has_split_zip_sibling,
    },
    check,
    exec::replace,
    listing::{disk_key, is_reparse, normalize, safe_path},
    native_tar::{BombPolicy, DEFAULT_BOMB_POLICY},
    parent, temporary,
};
use crc32fast::Hasher as Crc32Hasher;
use rayon::prelude::*;
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{BufReader, BufWriter, Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering},
    },
    time::{Duration, SystemTime},
};
use zip::{
    CompressionMethod, DateTime, ZipArchive, ZipWriter,
    read::{ZipArchiveMetadata, ZipReadOptions},
    result::ZipError,
    write::SimpleFileOptions,
};

const CHUNK_SIZE: usize = 64 * 1024;
const PREVIEW_CHUNK_SIZE: usize = 8 * 1024;
const PARALLEL_FILE_THRESHOLD: usize = 2;

pub(super) struct NativeZipBackend;

impl NativeZipBackend {
    pub(super) fn new() -> Self {
        Self
    }

    pub(super) fn can_native_edit(archive: &Archive, password: Option<&str>) -> bool {
        archive.backend == BackendKind::NativeZip
            && archive.format == "zip"
            && archive.editable
            && !archive.encrypted
            && !archive.headers
            && password.is_none()
            && archive.duplicates.is_empty()
            && archive.hidden == 0
            && !has_split_zip_sibling(&archive.path)
    }

    /// Removes `selected` entries from a single-volume unencrypted ZIP without decompressing or
    /// recompressing any untouched entries. Writes to an atomic temp file in the same directory.
    pub(super) fn delete_entries(
        &self,
        archive: &Archive,
        selected: &[&Entry],
        cancel: &AtomicBool,
    ) -> BackendResult<()> {
        check(cancel)?;
        archive.check()?;
        let mut remove_indices = HashSet::with_capacity(selected.len());
        for entry in selected {
            if let Some(idx) = entry.native_index {
                remove_indices.insert(idx);
            } else if entry.stored.is_some() {
                return Err(BackendError::Fallback);
            }
        }

        let mut src = open_edit_source(archive)?;
        let comment = src.comment().to_vec();
        let (stage, target, mut writer) = create_atomic_zip_writer(archive, &comment)?;

        for idx in 0..src.len() {
            check(cancel)?;
            if remove_indices.contains(&idx) {
                continue;
            }
            let raw = src.by_index_raw(idx).map_err(|_| BackendError::Fallback)?;
            if raw.encrypted() {
                return Err(BackendError::Fallback);
            }
            writer
                .raw_copy_file(raw)
                .map_err(|_| BackendError::Fallback)?;
        }

        let out = writer.finish().map_err(|_| BackendError::Fallback)?;
        drop(out);
        drop(src);
        check(cancel)?;
        archive.check()?;
        replace(&target, &archive.path)?;
        drop(stage);
        Ok(())
    }

    /// Renames or moves entries (including directory subtrees) in a single-volume unencrypted ZIP
    /// by raw-copying compressed streams verbatim without recompression.
    pub(super) fn rename_entries(
        &self,
        archive: &Archive,
        pairs: &[(String, String)],
        cancel: &AtomicBool,
    ) -> BackendResult<()> {
        check(cancel)?;
        archive.check()?;

        let mut rules: Vec<(String, String)> = Vec::with_capacity(pairs.len());
        for (old_stored, new_path) in pairs {
            let old_norm = normalize(old_stored)
                .filter(|n| !n.is_empty())
                .ok_or_else(|| {
                    Error::new(format!("Unsafe source path in archive: {old_stored}"))
                })?;
            if new_path.starts_with(['/', '\\']) {
                return Err(Error::new(format!("Unsafe destination path: {new_path}")).into());
            }
            let trimmed_new = new_path.trim_end_matches('/');
            let new_norm = normalize(trimmed_new)
                .filter(|n| !n.is_empty() && n == trimmed_new)
                .ok_or_else(|| Error::new(format!("Unsafe destination path: {new_path}")))?;
            safe_path(Path::new(""), &new_norm)?;
            rules.push((old_norm, new_norm));
        }

        let mut src = open_edit_source(archive)?;
        let comment = src.comment().to_vec();
        let (stage, target, mut writer) = create_atomic_zip_writer(archive, &comment)?;
        let mut seen_keys = HashSet::with_capacity(src.len());

        for idx in 0..src.len() {
            check(cancel)?;
            let raw = src.by_index_raw(idx).map_err(|_| BackendError::Fallback)?;
            if raw.encrypted() {
                return Err(BackendError::Fallback);
            }
            let raw_name = raw.name().map_err(|_| BackendError::Fallback)?.into_owned();
            let is_dir = raw.is_dir() || raw_name.ends_with(['/', '\\']);
            let Some(norm) = normalize(&raw_name) else {
                return Err(BackendError::Fallback);
            };
            if norm.is_empty() {
                return Err(BackendError::Fallback);
            }

            let renamed = rules.iter().find_map(|(old_norm, new_norm)| {
                if norm == *old_norm {
                    Some(new_norm.clone())
                } else {
                    norm.strip_prefix(old_norm.as_str())
                        .and_then(|rest| rest.strip_prefix('/'))
                        .map(|rest| format!("{new_norm}/{rest}"))
                }
            });

            if let Some(new_norm) = renamed {
                safe_path(Path::new(""), &new_norm)?;
                if !seen_keys.insert(disk_key(&new_norm)) {
                    return Err(Error::new(format!("Conflicting archive path: {new_norm}")).into());
                }
                let final_name = if is_dir {
                    format!("{new_norm}/")
                } else {
                    new_norm
                };
                writer
                    .raw_copy_file_rename(raw, final_name)
                    .map_err(|_| BackendError::Fallback)?;
            } else {
                if !seen_keys.insert(disk_key(&norm)) {
                    return Err(Error::new(format!("Conflicting archive path: {norm}")).into());
                }
                writer
                    .raw_copy_file(raw)
                    .map_err(|_| BackendError::Fallback)?;
            }
        }

        let out = writer.finish().map_err(|_| BackendError::Fallback)?;
        drop(out);
        drop(src);
        check(cancel)?;
        archive.check()?;
        replace(&target, &archive.path)?;
        drop(stage);
        Ok(())
    }

    /// Adds or replaces entries in a single-volume unencrypted ZIP while raw-copying all
    /// untouched entries verbatim without recompression.
    pub(super) fn add_entries(
        &self,
        archive: &Archive,
        sources: &[PathBuf],
        target_folder: &str,
        cancel: &AtomicBool,
    ) -> BackendResult<()> {
        check(cancel)?;
        archive.check()?;

        if target_folder.starts_with(['/', '\\']) {
            return Err(Error::new(format!("Unsafe target folder: {target_folder}")).into());
        }
        let folder = target_folder.trim_end_matches('/');
        if !folder.is_empty() {
            let norm_folder = normalize(folder)
                .filter(|n| n == folder)
                .ok_or_else(|| Error::new(format!("Unsafe target folder: {target_folder}")))?;
            safe_path(Path::new(""), &norm_folder)?;
        }

        let add_items = collect_add_items(sources, folder, cancel)?;
        let new_keys: HashSet<String> = add_items
            .iter()
            .map(|item| disk_key(&item.rel_path))
            .collect();

        let mut src = open_edit_source(archive)?;
        let comment = src.comment().to_vec();
        let (stage, target, mut writer) = create_atomic_zip_writer(archive, &comment)?;

        // Pass 1: preserve untouched entries byte-for-byte without recompressing.
        for idx in 0..src.len() {
            check(cancel)?;
            let raw = src.by_index_raw(idx).map_err(|_| BackendError::Fallback)?;
            if raw.encrypted() {
                return Err(BackendError::Fallback);
            }
            let raw_name = raw.name().map_err(|_| BackendError::Fallback)?;
            let Some(norm) = normalize(raw_name.as_ref()) else {
                return Err(BackendError::Fallback);
            };
            if new_keys.contains(&disk_key(&norm)) {
                continue;
            }
            writer
                .raw_copy_file(raw)
                .map_err(|_| BackendError::Fallback)?;
        }

        // Pass 2: stream newly added or replacement entries into the archive.
        let mut buf = vec![0u8; CHUNK_SIZE];
        for item in &add_items {
            check(cancel)?;
            if item.is_dir {
                let mut opts =
                    SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
                if let Some(dt) = item.mtime {
                    opts = opts.last_modified_time(dt);
                }
                if let Some(mode) = item.unix_mode {
                    opts = opts.unix_permissions(mode & 0o777);
                }
                writer
                    .add_directory(format!("{}/", item.rel_path), opts)
                    .map_err(|e| Error::new(format!("ZIP directory write error: {e}")))?;
            } else {
                let method = if item.size == 0 {
                    CompressionMethod::Stored
                } else {
                    CompressionMethod::Deflated
                };
                let mut opts = SimpleFileOptions::default().compression_method(method);
                if let Some(dt) = item.mtime {
                    opts = opts.last_modified_time(dt);
                }
                if let Some(mode) = item.unix_mode {
                    opts = opts.unix_permissions(mode & 0o777);
                }
                if item.size >= u64::from(u32::MAX) {
                    opts = opts.large_file(true);
                }
                writer
                    .start_file(&item.rel_path, opts)
                    .map_err(|e| Error::new(format!("ZIP file write error: {e}")))?;
                let mut input = BufReader::with_capacity(CHUNK_SIZE, File::open(&item.source)?);
                loop {
                    check(cancel)?;
                    let n = input.read(&mut buf)?;
                    if n == 0 {
                        break;
                    }
                    writer.write_all(&buf[..n])?;
                }
            }
        }

        let out = writer
            .finish()
            .map_err(|e| Error::new(format!("ZIP finalize error: {e}")))?;
        drop(out);
        drop(src);
        check(cancel)?;
        archive.check()?;
        replace(&target, &archive.path)?;
        drop(stage);
        Ok(())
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
            sevenz_meta: None,
            iso_meta: None,
            deb_meta: None,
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
            let packed_size = zf_entry.compressed_size();
            let compression = zf_entry.compression();
            check_zip_bomb(
                declared_size,
                packed_size,
                &DEFAULT_BOMB_POLICY,
                &entry.path,
            )?;
            total_bytes = total_bytes.saturating_add(declared_size);
            jobs.push(FileJob {
                index: idx,
                rel_path: entry.path.clone(),
                dest_path: target,
                declared_size,
                packed_size,
                compression,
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
        let fallback_triggered = AtomicBool::new(false);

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
            if let Err(ref err) = result {
                if matches!(err, BackendError::Fallback) {
                    fallback_triggered.store(true, Ordering::Relaxed);
                }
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
            if fallback_triggered.load(Ordering::Relaxed) {
                return Err(BackendError::Fallback);
            }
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
        let compression = zf_entry.compression();
        let mut zf = match zf_entry.with_reader(&mut reader, ZipReadOptions::new()) {
            Ok(f) => f,
            Err(ZipError::UnsupportedArchive(_)) => return Err(BackendError::Fallback),
            Err(ZipError::Io(_)) if compression == CompressionMethod::Zstd => {
                return Err(BackendError::Fallback);
            }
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
            let count = match zf.read(&mut buf[..to_read]) {
                Ok(n) => n,
                Err(_) if compression == CompressionMethod::Zstd => {
                    return Err(BackendError::Fallback);
                }
                Err(err) => return Err(err.into()),
            };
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

        let mut jobs: Vec<(usize, String, u64, u64, CompressionMethod, u32)> =
            Vec::with_capacity(meta.len());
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
            let packed = zf.compressed_size();
            check_zip_bomb(size, packed, &DEFAULT_BOMB_POLICY, &name)?;
            total_bytes = total_bytes.saturating_add(size);
            jobs.push((idx, name, size, packed, zf.compression(), zf.crc32()));
        }

        let verified_bytes = AtomicU64::new(0);
        let verified_count = AtomicUsize::new(0);
        let last_pct = AtomicU8::new(u8::MAX);
        let aborted = AtomicBool::new(false);
        let fallback_triggered = AtomicBool::new(false);
        let archive_path = &archive.payload;

        let verify_one = |worker: &mut WorkerState,
                          &(
            idx,
            ref name,
            declared_size,
            packed_size,
            compression,
            expected_crc,
        ): &(usize, String, u64, u64, CompressionMethod, u32)|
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
                packed_size,
                compression,
                expected_crc,
                total_bytes,
                &verified_bytes,
                progress,
                &last_pct,
                cancel,
                &aborted,
            );
            if let Err(ref err) = res {
                if matches!(err, BackendError::Fallback) {
                    fallback_triggered.store(true, Ordering::Relaxed);
                }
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
            if fallback_triggered.load(Ordering::Relaxed) {
                return Err(BackendError::Fallback);
            }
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
    packed_size: u64,
    compression: CompressionMethod,
    expected_crc: u32,
    mtime: Option<SystemTime>,
    unix_mode: Option<u32>,
}

fn check_zip_bomb(
    decompressed: u64,
    packed_size: u64,
    policy: &BombPolicy,
    entry_name: &str,
) -> BackendResult<()> {
    if decompressed > policy.max_bytes {
        return Err(Error::new(format!(
            "Decompression bomb detected in {entry_name}: output exceeds safety limit ({} bytes).",
            policy.max_bytes
        ))
        .into());
    }
    if decompressed >= policy.min_bytes_before_ratio_check {
        let compressed = packed_size.max(1);
        let allowed = compressed.saturating_mul(policy.max_ratio);
        if decompressed > allowed {
            return Err(Error::new(format!(
                "Decompression bomb detected in {entry_name}: anomalous expansion ratio ({decompressed} bytes out from {compressed} bytes in, max {}:1).",
                policy.max_ratio
            ))
            .into());
        }
    }
    Ok(())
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
            ZipError::Io(_) if job.compression == CompressionMethod::Zstd => BackendError::Fallback,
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
        let n = match zf.read(&mut worker.buf) {
            Ok(n) => n,
            Err(_) if job.compression == CompressionMethod::Zstd => {
                return Err(BackendError::Fallback);
            }
            Err(e) => {
                return Err(Error::new(format!(
                    "Corrupt compressed data in {}: {e}",
                    job.rel_path
                ))
                .into());
            }
        };
        if n == 0 {
            break;
        }
        entry_bytes = entry_bytes.saturating_add(n as u64);
        check_zip_bomb(
            entry_bytes,
            job.packed_size,
            &DEFAULT_BOMB_POLICY,
            &job.rel_path,
        )?;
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
    packed_size: u64,
    compression: CompressionMethod,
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
            ZipError::Io(_) if compression == CompressionMethod::Zstd => BackendError::Fallback,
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
        let n = match zf.read(&mut worker.buf) {
            Ok(n) => n,
            Err(_) if compression == CompressionMethod::Zstd => {
                return Err(BackendError::Fallback);
            }
            Err(e) => {
                return Err(Error::new(format!("Corrupt compressed data in {name}: {e}")).into());
            }
        };
        if n == 0 {
            break;
        }
        entry_bytes = entry_bytes.saturating_add(n as u64);
        check_zip_bomb(entry_bytes, packed_size, &DEFAULT_BOMB_POLICY, name)?;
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
    if let Some(meta) = archive.zip_meta() {
        return Ok(Arc::clone(meta));
    }
    let file = File::open(&archive.payload)?;
    let zip = ZipArchive::new(BufReader::new(file)).map_err(|_| BackendError::Fallback)?;
    Ok(zip.metadata())
}

fn open_edit_source(archive: &Archive) -> BackendResult<ZipArchive<BufReader<File>>> {
    let file = File::open(&archive.path)?;
    let zip = ZipArchive::new(BufReader::new(file)).map_err(|_| BackendError::Fallback)?;
    if zip.has_duplicate_names() {
        return Err(BackendError::Fallback);
    }
    Ok(zip)
}

fn create_atomic_zip_writer(
    archive: &Archive,
    comment: &[u8],
) -> BackendResult<(tempfile::TempDir, PathBuf, ZipWriter<BufWriter<File>>)> {
    let stage = temporary(archive.path.parent())?;
    let name = archive
        .path
        .file_name()
        .ok_or_else(|| Error::new("Missing archive name."))?;
    let target = stage.path().join(name);
    let out = BufWriter::with_capacity(CHUNK_SIZE, File::create(&target)?);
    let mut writer = ZipWriter::new(out);
    if !comment.is_empty() {
        writer
            .set_raw_comment(comment.to_vec().into_boxed_slice())
            .map_err(|_| BackendError::Fallback)?;
    }
    Ok((stage, target, writer))
}

struct AddItem {
    source: PathBuf,
    rel_path: String,
    is_dir: bool,
    size: u64,
    mtime: Option<DateTime>,
    unix_mode: Option<u32>,
}

fn collect_add_items(
    sources: &[PathBuf],
    folder: &str,
    cancel: &AtomicBool,
) -> BackendResult<Vec<AddItem>> {
    let mut items = Vec::new();
    let mut seen_keys = HashSet::new();
    for source in sources {
        check(cancel)?;
        let name = source
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| Error::new("Invalid source file name."))?;
        let rel = if folder.is_empty() {
            name.to_owned()
        } else {
            format!("{folder}/{name}")
        };
        collect_add_item_recursive(source, &rel, &mut items, &mut seen_keys, cancel)?;
    }
    Ok(items)
}

fn collect_add_item_recursive(
    source: &Path,
    rel: &str,
    items: &mut Vec<AddItem>,
    seen_keys: &mut HashSet<String>,
    cancel: &AtomicBool,
) -> BackendResult<()> {
    check(cancel)?;
    let meta = fs::symlink_metadata(source)?;
    if is_reparse(&meta) {
        return Err(Error::new(format!(
            "Links and special items cannot be added: {}",
            source.display()
        ))
        .into());
    }
    let norm = normalize(rel)
        .filter(|n| !n.is_empty() && n == rel)
        .ok_or_else(|| Error::new(format!("Unsafe archive path: {rel}")))?;
    safe_path(Path::new(""), &norm)?;
    if !seen_keys.insert(disk_key(&norm)) {
        return Err(Error::new(format!("Conflicting archive path: {norm}")).into());
    }

    let mtime = meta.modified().ok().and_then(system_time_to_dos_datetime);
    #[cfg(unix)]
    let unix_mode = {
        use std::os::unix::fs::PermissionsExt;
        Some(meta.permissions().mode())
    };
    #[cfg(not(unix))]
    let unix_mode = None;

    if meta.is_dir() {
        items.push(AddItem {
            source: source.to_path_buf(),
            rel_path: norm.clone(),
            is_dir: true,
            size: 0,
            mtime,
            unix_mode,
        });
        let mut children: Vec<_> = fs::read_dir(source)?.collect::<std::io::Result<Vec<_>>>()?;
        children.sort_by_key(|entry| entry.file_name());
        for child in children {
            let child_name = child
                .file_name()
                .into_string()
                .map_err(|_| Error::new("Invalid UTF-8 file name in source directory."))?;
            let child_rel = format!("{norm}/{child_name}");
            collect_add_item_recursive(&child.path(), &child_rel, items, seen_keys, cancel)?;
        }
        return Ok(());
    }
    if !meta.is_file() {
        return Err(Error::new(format!("Unsupported source item: {}", source.display())).into());
    }
    items.push(AddItem {
        source: source.to_path_buf(),
        rel_path: norm,
        is_dir: false,
        size: meta.len(),
        mtime,
        unix_mode,
    });
    Ok(())
}

fn system_time_to_dos_datetime(time: SystemTime) -> Option<DateTime> {
    let secs = time.duration_since(SystemTime::UNIX_EPOCH).ok()?.as_secs();
    let days = (secs / 86_400) as i64;
    let rem = (secs % 86_400) as u32;
    let hour = (rem / 3_600) as u8;
    let minute = ((rem % 3_600) / 60) as u8;
    let second = (rem % 60) as u8;

    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u8;
    let month = (if mp < 10 { mp + 3 } else { mp - 9 }) as u8;
    let year = (y + i64::from(month <= 2)).clamp(1980, 2107) as u16;
    DateTime::from_date_and_time(year, month, day, hour, minute, second).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::listing::index;

    fn build_archive_handle(path: &Path) -> Archive {
        let stop = AtomicBool::new(false);
        let listing = NativeZipBackend::new()
            .list(path, None, None, &stop)
            .expect("list native zip");
        let meta = fs::metadata(path).unwrap();
        let file_count = listing.entries.iter().filter(|e| !e.directory).count();
        let (entries, folders, duplicates) = index(listing.entries);
        Archive {
            path: path.to_path_buf(),
            redirected_from: None,
            backend: listing.backend,
            format: listing.format,
            bytes: meta.len(),
            file_count,
            encrypted: listing.encrypted,
            editable: true,
            read_only_reason: None,
            comment: listing.comment,
            hidden: listing.hidden,
            entries,
            folders,
            duplicates,
            payload: listing.payload,
            stamp: meta.modified().unwrap(),
            headers: listing.headers,
            _temporary: listing.temporary,
            native_meta: listing
                .zip_meta
                .map(super::super::NativeMeta::Zip)
                .map(Arc::new),
        }
    }

    fn read_raw_entry_bytes(zip_path: &Path, entry_name: &str) -> (CompressionMethod, Vec<u8>) {
        let mut za = ZipArchive::new(BufReader::new(File::open(zip_path).unwrap())).unwrap();
        let idx = za.index_for_name(entry_name).expect("entry exists");
        let mut raw = za.by_index_raw(idx).unwrap();
        let method = raw.compression();
        let mut bytes = Vec::new();
        raw.read_to_end(&mut bytes).unwrap();
        (method, bytes)
    }

    #[test]
    fn zstd_zip_extract_preview_and_corrupt_stream_fallback() {
        let dir = temporary(None).unwrap();
        let zip_path = dir.path().join("zstd_sample.zip");
        let payload = b"MithrilZip Phase 3 Zstd-in-ZIP payload! ".repeat(128);

        {
            let mut zw = ZipWriter::new(File::create(&zip_path).unwrap());
            let zstd_opts = SimpleFileOptions::default()
                .compression_method(CompressionMethod::Zstd)
                .unix_permissions(0o644);
            zw.start_file("data/zstd.txt", zstd_opts).unwrap();
            zw.write_all(&payload).unwrap();
            zw.finish().unwrap();
        }

        let stop = AtomicBool::new(false);
        let archive = build_archive_handle(&zip_path);
        let zstd_entry = archive
            .entries
            .iter()
            .find(|e| e.path == "data/zstd.txt")
            .unwrap();
        assert_eq!(zstd_entry.method, "Zstd");

        // 1. Valid Zstd extraction, preview, and integrity check succeed natively.
        let out_dir = dir.path().join("out");
        fs::create_dir_all(&out_dir).unwrap();
        let selected: Vec<&Entry> = archive.entries.iter().collect();
        let req = ExtractRequest {
            archive: &archive,
            destination: &out_dir,
            selected: &selected,
            password: None,
            threads: Some(1),
        };
        NativeZipBackend::new()
            .extract(&req, None, &stop)
            .expect("native zstd extract");
        assert_eq!(fs::read(out_dir.join("data/zstd.txt")).unwrap(), payload);

        let preview = NativeZipBackend::new()
            .preview_entry(&archive, zstd_entry, None, 32, &stop)
            .expect("native zstd preview");
        assert_eq!(preview.data, &payload[..32]);
        assert!(preview.truncated);

        NativeZipBackend::new()
            .test_integrity(&archive, None, None, &stop)
            .expect("native zstd verify");

        // 2. Corrupt the Zstd frame magic inside the ZIP payload -> must return Fallback.
        let mut raw_zip = fs::read(&zip_path).unwrap();
        let zstd_magic = [0x28u8, 0xb5, 0x2f, 0xfd];
        let pos = raw_zip
            .windows(4)
            .position(|w| w == zstd_magic)
            .expect("zstd frame magic present in zip");
        raw_zip[pos..pos + 4].copy_from_slice(&[0xff, 0xff, 0xff, 0xff]);
        let corrupt_path = dir.path().join("corrupt_zstd.zip");
        fs::write(&corrupt_path, &raw_zip).unwrap();

        let corrupt_archive = build_archive_handle(&corrupt_path);
        let corrupt_entry = corrupt_archive
            .entries
            .iter()
            .find(|e| e.path == "data/zstd.txt")
            .unwrap();
        let corrupt_out = dir.path().join("corrupt_out");
        fs::create_dir_all(&corrupt_out).unwrap();
        let corrupt_selected: Vec<&Entry> = corrupt_archive.entries.iter().collect();
        let corrupt_req = ExtractRequest {
            archive: &corrupt_archive,
            destination: &corrupt_out,
            selected: &corrupt_selected,
            password: None,
            threads: Some(1),
        };
        assert!(matches!(
            NativeZipBackend::new().extract(&corrupt_req, None, &stop),
            Err(BackendError::Fallback)
        ));
        assert!(matches!(
            NativeZipBackend::new().preview_entry(&corrupt_archive, corrupt_entry, None, 32, &stop),
            Err(BackendError::Fallback)
        ));
        assert!(matches!(
            NativeZipBackend::new().test_integrity(&corrupt_archive, None, None, &stop),
            Err(BackendError::Fallback)
        ));
    }

    #[test]
    fn zip_bomb_guard_blocks_anomalous_ratio_and_oversized_entry() {
        // Legitimate small file below threshold passes even with high compression ratio.
        assert!(check_zip_bomb(10 * 1024 * 1024, 1024, &DEFAULT_BOMB_POLICY, "logs.txt").is_ok());
        // >= 64 MiB with > 250:1 ratio is rejected as a decompression bomb.
        assert!(matches!(
            check_zip_bomb(
                64 * 1024 * 1024,
                16 * 1024,
                &DEFAULT_BOMB_POLICY,
                "bomb.bin"
            ),
            Err(BackendError::Fatal(_))
        ));
        // Output above absolute 64 GiB cap is rejected.
        assert!(matches!(
            check_zip_bomb(
                DEFAULT_BOMB_POLICY.max_bytes + 1,
                DEFAULT_BOMB_POLICY.max_bytes,
                &DEFAULT_BOMB_POLICY,
                "huge.bin"
            ),
            Err(BackendError::Fatal(_))
        ));
    }

    #[test]
    fn native_zip_edit_delete_rename_add_preserves_raw_compressed_bytes_and_comment() {
        let dir = temporary(None).unwrap();
        let zip_path = dir.path().join("editable.zip");
        let zstd_payload = b"zstd untouched entry content! ".repeat(64);
        let deflate_payload = b"deflate untouched entry content! ".repeat(64);

        {
            let mut zw = ZipWriter::new(File::create(&zip_path).unwrap());
            zw.set_comment("Phase 3 Zero-Recompress Comment").unwrap();

            zw.start_file(
                "keep_zstd.txt",
                SimpleFileOptions::default().compression_method(CompressionMethod::Zstd),
            )
            .unwrap();
            zw.write_all(&zstd_payload).unwrap();

            zw.start_file(
                "keep_deflate.txt",
                SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
            )
            .unwrap();
            zw.write_all(&deflate_payload).unwrap();

            zw.start_file(
                "replace_me.txt",
                SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
            )
            .unwrap();
            zw.write_all(b"old stored content").unwrap();

            zw.start_file(
                "remove_me.txt",
                SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
            )
            .unwrap();
            zw.write_all(b"to be deleted").unwrap();

            zw.add_directory(
                "folder/",
                SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
            )
            .unwrap();
            zw.start_file(
                "folder/nested.txt",
                SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
            )
            .unwrap();
            zw.write_all(b"nested file inside folder").unwrap();

            zw.finish().unwrap();
        }

        let (orig_zstd_method, orig_zstd_raw) = read_raw_entry_bytes(&zip_path, "keep_zstd.txt");
        let (orig_deflate_method, orig_deflate_raw) =
            read_raw_entry_bytes(&zip_path, "keep_deflate.txt");
        let (orig_nested_method, orig_nested_raw) =
            read_raw_entry_bytes(&zip_path, "folder/nested.txt");
        assert_eq!(orig_zstd_method, CompressionMethod::Zstd);
        assert_eq!(orig_deflate_method, CompressionMethod::Deflated);

        let stop = AtomicBool::new(false);

        // 1. Delete `remove_me.txt`.
        let archive = build_archive_handle(&zip_path);
        let remove_entry = archive
            .entries
            .iter()
            .find(|e| e.path == "remove_me.txt")
            .unwrap();
        NativeZipBackend::new()
            .delete_entries(&archive, &[remove_entry], &stop)
            .expect("native delete");

        // 2. Rename `folder` -> `renamed_folder` (must rename directory + nested descendant).
        let archive = build_archive_handle(&zip_path);
        NativeZipBackend::new()
            .rename_entries(
                &archive,
                &[("folder".to_owned(), "renamed_folder".to_owned())],
                &stop,
            )
            .expect("native rename");

        // 3. Add `added.txt` and replace `replace_me.txt`.
        let added_src = dir.path().join("added.txt");
        fs::write(&added_src, b"brand new file").unwrap();
        let replace_src = dir.path().join("replace_me.txt");
        fs::write(&replace_src, b"updated replacement content").unwrap();

        let archive = build_archive_handle(&zip_path);
        NativeZipBackend::new()
            .add_entries(&archive, &[added_src, replace_src], "", &stop)
            .expect("native add/replace");

        // Verify comment, structure, and byte-for-byte preservation of untouched compressed streams.
        let final_archive = build_archive_handle(&zip_path);
        assert_eq!(
            final_archive.comment.as_deref(),
            Some("Phase 3 Zero-Recompress Comment")
        );
        assert!(
            final_archive
                .entries
                .iter()
                .all(|e| e.path != "remove_me.txt")
        );
        assert!(
            final_archive
                .entries
                .iter()
                .any(|e| e.path == "renamed_folder/nested.txt")
        );
        assert!(final_archive.entries.iter().any(|e| e.path == "added.txt"));

        let (after_zstd_method, after_zstd_raw) = read_raw_entry_bytes(&zip_path, "keep_zstd.txt");
        let (after_deflate_method, after_deflate_raw) =
            read_raw_entry_bytes(&zip_path, "keep_deflate.txt");
        let (after_nested_method, after_nested_raw) =
            read_raw_entry_bytes(&zip_path, "renamed_folder/nested.txt");

        assert_eq!(after_zstd_method, orig_zstd_method);
        assert_eq!(after_zstd_raw, orig_zstd_raw);
        assert_eq!(after_deflate_method, orig_deflate_method);
        assert_eq!(after_deflate_raw, orig_deflate_raw);
        assert_eq!(after_nested_method, orig_nested_method);
        assert_eq!(after_nested_raw, orig_nested_raw);

        // Verify replaced and newly added entries extract with expected contents.
        let verify_out = dir.path().join("verify_out");
        fs::create_dir_all(&verify_out).unwrap();
        let all: Vec<&Entry> = final_archive.entries.iter().collect();
        let req = ExtractRequest {
            archive: &final_archive,
            destination: &verify_out,
            selected: &all,
            password: None,
            threads: Some(1),
        };
        NativeZipBackend::new()
            .extract(&req, None, &stop)
            .expect("extract edited zip");
        assert_eq!(
            fs::read(verify_out.join("replace_me.txt")).unwrap(),
            b"updated replacement content"
        );
        assert_eq!(
            fs::read(verify_out.join("added.txt")).unwrap(),
            b"brand new file"
        );
        assert_eq!(
            fs::read(verify_out.join("keep_zstd.txt")).unwrap(),
            zstd_payload
        );
    }

    #[test]
    fn native_zip_edit_rejects_path_traversal_and_gates_unsafe_archives() {
        let dir = temporary(None).unwrap();
        let zip_path = dir.path().join("guard.zip");
        {
            let mut zw = ZipWriter::new(File::create(&zip_path).unwrap());
            zw.start_file(
                "safe.txt",
                SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
            )
            .unwrap();
            zw.write_all(b"safe").unwrap();
            zw.finish().unwrap();
        }

        let stop = AtomicBool::new(false);
        let archive = build_archive_handle(&zip_path);
        assert!(NativeZipBackend::can_native_edit(&archive, None));

        // Path traversal in rename must fail fatally.
        assert!(matches!(
            NativeZipBackend::new().rename_entries(
                &archive,
                &[("safe.txt".to_owned(), "../escape.txt".to_owned())],
                &stop
            ),
            Err(BackendError::Fatal(_))
        ));
        assert!(matches!(
            NativeZipBackend::new().rename_entries(
                &archive,
                &[("safe.txt".to_owned(), "/abs/escape.txt".to_owned())],
                &stop
            ),
            Err(BackendError::Fatal(_))
        ));

        // Path traversal in target_folder for add must fail fatally.
        let extra = dir.path().join("extra.txt");
        fs::write(&extra, b"x").unwrap();
        assert!(matches!(
            NativeZipBackend::new().add_entries(&archive, &[extra], "../evil", &stop),
            Err(BackendError::Fatal(_))
        ));

        // Encrypted archive or password present must not use native edit.
        let mut encrypted_archive = build_archive_handle(&zip_path);
        encrypted_archive.encrypted = true;
        assert!(!NativeZipBackend::can_native_edit(&encrypted_archive, None));
        assert!(!NativeZipBackend::can_native_edit(&archive, Some("secret")));

        // Split ZIP sibling (.z01) disables native edit.
        let split_z01 = dir.path().join("guard.z01");
        fs::write(&split_z01, b"PK\x07\x08").unwrap();
        assert!(!NativeZipBackend::can_native_edit(&archive, None));
    }
}
