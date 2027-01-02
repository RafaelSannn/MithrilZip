use super::{
    Archive, Entry, Error,
    backend::{
        ArchiveBackend, ArchiveListing, BackendError, BackendKind, BackendResult, ExtractReport,
        ExtractRequest, IntegrityReport, PreviewPayload,
    },
    check,
    listing::{disk_key, is_reparse, normalize, safe_path},
    native_tar::{BombPolicy, DEFAULT_BOMB_POLICY},
    parent,
};
use rayon::prelude::*;
use sevenz_rust2::{
    Archive as SevenZArchive, ArchiveEntry as SevenZEntry, Block, BlockDecoder, EncoderMethod,
    Error as SevenZError, NtTime, Password,
};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs::{self, File},
    io::{self, BufReader, BufWriter, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering},
    },
    time::{Duration, SystemTime},
};

const CHUNK_SIZE: usize = 64 * 1024;
const PREVIEW_CHUNK_SIZE: usize = 8 * 1024;
/// Maximum dictionary/header memory allowed in KiB for pure-Rust 7z header parsing (512 MiB).
const HEADER_MEMORY_LIMIT_KB: usize = 512 * 1024;
/// Maximum dictionary memory allowed in KiB per pure-Rust 7z block decoder (512 MiB).
const DECODE_MEMORY_LIMIT_KB: usize = 512 * 1024;
/// Maximum solid-block prefix bytes scanned natively during Quick Preview before falling back
/// to `7zz`. Benchmarks on a 64 MiB solid LZMA2 `.7z` showed pure-Rust LZMA2 at 0.78x of `7zz`
/// (ASM LZMA2) for deep solid scans, while shallow/non-solid previews are 3.6x faster natively.
const SEVENZ_PREVIEW_SCAN_BUDGET: u64 = 4 * 1024 * 1024;
/// Maximum packed size of a single non-solid `.7z` block extracted natively in `Auto` mode.
/// Larger single-block LZMA2 streams delegate to `7zz`'s ASM decoder (matching `.xz`/`.bz2`).
const NATIVE_7Z_MAX_SINGLE_BLOCK_PACKED: u64 = 8 * 1024 * 1024;
const PARALLEL_BLOCK_THRESHOLD: usize = 2;

/// Controls how `.7z` extraction is routed when an archive was opened via `NativeSevenZip`.
///
/// Listing and Quick Preview always run natively in pure Rust (with transparent fallback to
/// `7zz` for encrypted headers/entries, BCJ2, or unsupported codecs/filters).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SevenZipExtractMode {
    /// Benchmark-guided default: delegates solid or large LZMA2 extraction to `7zz` if native
    /// extraction regresses, while keeping eligible fast-paths native.
    #[default]
    Auto,
    /// Forces native pure-Rust `.7z` extraction whenever codecs/filters are supported
    /// (still falling back cleanly on encryption, BCJ2, or unsupported methods).
    Native,
    /// Always delegates `.7z` extraction to `7zz`, keeping only listing and Quick Preview native.
    SevenZip,
}

pub(super) struct NativeSevenZipBackend {
    extract_mode: SevenZipExtractMode,
}

impl NativeSevenZipBackend {
    pub(super) fn new() -> Self {
        Self {
            extract_mode: SevenZipExtractMode::Auto,
        }
    }

    pub(super) fn with_extract_mode(extract_mode: SevenZipExtractMode) -> Self {
        Self { extract_mode }
    }

    fn should_extract_natively(&self, sz_archive: &SevenZArchive, needed_blocks: &[usize]) -> bool {
        match self.extract_mode {
            SevenZipExtractMode::Native => true,
            SevenZipExtractMode::SevenZip => false,
            SevenZipExtractMode::Auto => {
                // Benchmark-calibrated cutoff (AMD Ryzen 7 5700X, 7-Zip 26.06):
                // - Solid LZMA2 (64 MiB): native 484 ms vs 7zz 383 ms (0.79x) -> delegate to 7zz.
                // - Non-solid LZMA2 (500 files, 16 MiB): native 15.1 ms vs 7zz 97.4 ms (6.44x)
                //   -> extract natively unless a single block exceeds 8 MiB packed.
                if sz_archive.is_solid {
                    return false;
                }
                needed_blocks.iter().all(|&idx| {
                    block_packed_size(sz_archive, idx) <= NATIVE_7Z_MAX_SINGLE_BLOCK_PACKED
                })
            }
        }
    }
}

impl ArchiveBackend for NativeSevenZipBackend {
    fn kind(&self) -> BackendKind {
        BackendKind::NativeSevenZip
    }

    fn list(
        &self,
        path: &Path,
        password: Option<&str>,
        progress: Option<&AtomicU8>,
        cancel: &AtomicBool,
    ) -> BackendResult<ArchiveListing> {
        check(cancel)?;
        let file = File::open(path)?;
        let mut reader = BufReader::new(file);
        let sz_archive = SevenZArchive::read_with_memory_limit(
            &mut reader,
            &Password::empty(),
            HEADER_MEMORY_LIMIT_KB,
        )
        .map_err(|_| BackendError::Fallback)?;

        // Anti-items (update deletion markers) are rare; delegate to 7-Zip for exact semantics.
        if sz_archive.files.iter().any(|f| f.is_anti_item) {
            return Err(BackendError::Fallback);
        }

        let len = sz_archive.files.len();
        let mut entries = Vec::with_capacity(len);
        let mut hidden = 0usize;
        let mut any_encrypted = false;
        let last_pct = AtomicU8::new(u8::MAX);

        for (idx, sz_entry) in sz_archive.files.iter().enumerate() {
            if idx % 1024 == 0 {
                check(cancel)?;
                report_progress(progress, &last_pct, idx as u64, len as u64);
            }

            let directory = sz_entry.is_directory || sz_entry.name.ends_with(['/', '\\']);
            let Some(norm_path) = normalize(&sz_entry.name) else {
                hidden += 1;
                continue;
            };
            if norm_path.is_empty() {
                if !directory {
                    hidden += 1;
                }
                continue;
            }

            let encrypted = sz_archive.is_file_encrypted(idx);
            any_encrypted |= encrypted;

            // If caller already supplied a password for encrypted entries, keep native listing
            // (headers are unencrypted); extract/preview/test will cleanly delegate decryption.
            let _ = password;

            let unix_mode = extract_unix_mode(sz_entry);
            let special = is_special_7z_entry(sz_entry, unix_mode);
            let crc = if sz_entry.has_crc && !(directory && sz_entry.crc == 0) {
                format!("{:08X}", sz_entry.crc as u32)
            } else {
                String::new()
            };
            let modified = if sz_entry.has_last_modified_date {
                format_nt_time(sz_entry.last_modified_date)
            } else {
                String::new()
            };
            let method = format_entry_method(&sz_archive, idx);
            let mode = format_7z_mode(sz_entry, unix_mode, directory);
            let stored = sz_entry.name.trim_end_matches(['/', '\\']).to_owned();
            let packed_size = if directory || !sz_entry.has_stream {
                Some(0)
            } else if sz_archive.is_solid {
                None
            } else {
                Some(sz_entry.compressed_size)
            };

            entries.push(Entry {
                path: norm_path,
                directory,
                size: Some(sz_entry.size),
                packed_size,
                modified,
                crc,
                method,
                mode,
                encrypted,
                stored: Some(stored),
                special,
                native_index: Some(idx),
            });
        }

        if let Some(p) = progress {
            p.store(100, Ordering::Relaxed);
        }

        Ok(ArchiveListing {
            backend: BackendKind::NativeSevenZip,
            format: "7z".to_owned(),
            entries,
            comment: None,
            encrypted: any_encrypted,
            headers: false,
            volumes: false,
            hidden,
            payload: path.to_path_buf(),
            wrapper: None,
            temporary: None,
            zip_meta: None,
            sevenz_meta: Some(Arc::new(sz_archive)),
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
        if req.password.is_some() || req.archive.encrypted {
            return Err(BackendError::Fallback);
        }
        let sz_archive = load_sevenz_metadata(req.archive)?;

        // Phase A (sequential): validate all output paths, block traversal / symlinks / conflicts,
        // pre-create directories, and partition selected files by compression block.
        let mut expected_kind: HashMap<&str, bool> = HashMap::with_capacity(req.selected.len());
        let mut dirs_to_create: HashSet<String> = HashSet::new();
        let mut seen_keys: HashSet<String> = HashSet::with_capacity(req.selected.len());
        let mut empty_files: Vec<EmptyFileJob> = Vec::new();
        let mut block_jobs: BTreeMap<usize, Vec<BlockFileJob>> = BTreeMap::new();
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
            if entry.encrypted {
                return Err(BackendError::Fallback);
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

            if !seen_keys.insert(disk_key(&entry.path)) {
                return Err(Error::new(format!("Conflicting output path: {}", entry.path)).into());
            }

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

            let Some(native_idx) = entry.native_index else {
                return Err(BackendError::Fallback);
            };
            let sz_entry = sz_archive
                .files
                .get(native_idx)
                .ok_or(BackendError::Fallback)?;
            if sz_archive.is_file_encrypted(native_idx) {
                return Err(BackendError::Fallback);
            }
            let unix_mode = extract_unix_mode(sz_entry);
            if is_special_7z_entry(sz_entry, unix_mode) {
                return Err(Error::new(format!(
                    "Links and special items cannot be extracted: {}",
                    entry.path
                ))
                .into());
            }

            let mtime = sz_entry
                .has_last_modified_date
                .then(|| nt_time_to_system_time(sz_entry.last_modified_date))
                .flatten();

            if !sz_entry.has_stream || sz_entry.size == 0 {
                empty_files.push(EmptyFileJob {
                    dest_path: target,
                    mtime,
                    unix_mode,
                });
                continue;
            }

            let Some(block_idx) = sz_archive
                .stream_map
                .file_block_index
                .get(native_idx)
                .copied()
                .flatten()
            else {
                return Err(BackendError::Fallback);
            };
            let block = sz_archive
                .blocks
                .get(block_idx)
                .ok_or(BackendError::Fallback)?;
            ensure_block_supported(block)?;

            total_bytes = total_bytes.saturating_add(sz_entry.size);
            block_jobs.entry(block_idx).or_default().push(BlockFileJob {
                native_idx,
                rel_path: entry.path.clone(),
                dest_path: target,
                declared_size: sz_entry.size,
                mtime,
                unix_mode,
            });
        }

        let needed_blocks: Vec<usize> = block_jobs.keys().copied().collect();
        if !needed_blocks.is_empty() && !self.should_extract_natively(&sz_archive, &needed_blocks) {
            return Err(BackendError::Fallback);
        }

        // Pre-validate decompression bomb limits on every needed block before touching disk.
        for &block_idx in &needed_blocks {
            let block = &sz_archive.blocks[block_idx];
            let packed = block_packed_size(&sz_archive, block_idx);
            let declared_unpack = block.get_unpack_size();
            check_7z_bomb(
                declared_unpack,
                packed,
                &DEFAULT_BOMB_POLICY,
                &format!("block#{block_idx}"),
            )?;
        }

        // Create all directories upfront and reject any reparse point along target paths.
        let mut sorted_dirs: Vec<String> = dirs_to_create.into_iter().collect();
        sorted_dirs.sort_unstable();
        for rel_dir in &sorted_dirs {
            check(cancel)?;
            let full = safe_path(req.destination, rel_dir)?;
            if let Ok(meta) = fs::symlink_metadata(&full)
                && is_reparse(&meta)
            {
                return Err(Error::new(format!("Unexpected file link: {rel_dir}")).into());
            }
            fs::create_dir_all(&full)?;
        }

        // Create empty/streamless files directly without spawning any decoder.
        let mut empty_count = 0usize;
        for job in &empty_files {
            check(cancel)?;
            if let Ok(meta) = fs::symlink_metadata(&job.dest_path)
                && is_reparse(&meta)
            {
                return Err(Error::new(format!(
                    "Unexpected file link: {}",
                    job.dest_path.display()
                ))
                .into());
            }
            let file = File::create(&job.dest_path)?;
            if let Some(mtime) = job.mtime {
                let _ = file.set_modified(mtime);
            }
            drop(file);
            apply_safe_unix_permissions(&job.dest_path, job.unix_mode);
            empty_count += 1;
        }

        if block_jobs.is_empty() {
            if let Some(p) = progress {
                p.store(100, Ordering::Relaxed);
            }
            return Ok(ExtractReport {
                files_extracted: empty_count,
                bytes_written: 0,
            });
        }

        let written_bytes = AtomicU64::new(0);
        let files_extracted = AtomicUsize::new(empty_count);
        let last_pct = AtomicU8::new(u8::MAX);
        let aborted = AtomicBool::new(false);
        let fallback_triggered = AtomicBool::new(false);
        let archive_path = &req.archive.payload;

        let jobs_vec: Vec<(usize, Vec<BlockFileJob>)> = block_jobs.into_iter().collect();
        let threads = req
            .threads
            .unwrap_or_else(|| {
                std::thread::available_parallelism()
                    .map(|n| n.get())
                    .unwrap_or(1)
            })
            .max(1);

        let run_block = |(block_idx, jobs): &(usize, Vec<BlockFileJob>)| -> BackendResult<()> {
            if cancel.load(Ordering::Relaxed) || aborted.load(Ordering::Relaxed) {
                return Err(check(cancel)
                    .err()
                    .unwrap_or_else(|| Error::new("Extraction aborted."))
                    .into());
            }
            let res = extract_single_block(
                archive_path,
                &sz_archive,
                *block_idx,
                jobs,
                total_bytes,
                &written_bytes,
                &files_extracted,
                progress,
                &last_pct,
                cancel,
                &aborted,
            );
            match &res {
                Err(BackendError::Fallback) => {
                    fallback_triggered.store(true, Ordering::Relaxed);
                    aborted.store(true, Ordering::Relaxed);
                }
                Err(BackendError::Fatal(_)) => {
                    aborted.store(true, Ordering::Relaxed);
                }
                Ok(()) => {}
            }
            res
        };

        let result: BackendResult<()> = if jobs_vec.len() >= PARALLEL_BLOCK_THRESHOLD && threads > 1
        {
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(threads.min(jobs_vec.len()))
                .build()
                .map_err(|e| Error::new(format!("Failed to create worker pool: {e}")))?;
            pool.install(|| jobs_vec.par_iter().try_for_each(run_block))
        } else {
            jobs_vec.iter().try_for_each(run_block)
        };

        if fallback_triggered.load(Ordering::Relaxed) {
            return Err(BackendError::Fallback);
        }
        result?;

        if let Some(p) = progress {
            p.store(100, Ordering::Relaxed);
        }
        Ok(ExtractReport {
            files_extracted: files_extracted.load(Ordering::Relaxed),
            bytes_written: written_bytes.load(Ordering::Relaxed),
        })
    }

    fn preview_entry(
        &self,
        archive: &Archive,
        entry: &Entry,
        password: Option<&str>,
        max_bytes: usize,
        cancel: &AtomicBool,
    ) -> BackendResult<PreviewPayload> {
        check(cancel)?;
        if password.is_some() || entry.encrypted {
            return Err(BackendError::Fallback);
        }
        if entry.directory {
            return Err(Error::new("Folders cannot be streamed as file previews.").into());
        }
        if entry.special {
            return Err(Error::new(format!(
                "Links and special items cannot be previewed: {}",
                entry.path
            ))
            .into());
        }

        let sz_archive = load_sevenz_metadata(archive)?;
        let Some(native_idx) = entry.native_index else {
            return Err(BackendError::Fallback);
        };
        let sz_entry = sz_archive
            .files
            .get(native_idx)
            .ok_or(BackendError::Fallback)?;
        if sz_archive.is_file_encrypted(native_idx) {
            return Err(BackendError::Fallback);
        }
        let unix_mode = extract_unix_mode(sz_entry);
        if is_special_7z_entry(sz_entry, unix_mode) {
            return Err(Error::new(format!(
                "Links and special items cannot be previewed: {}",
                entry.path
            ))
            .into());
        }
        if !sz_entry.has_stream || sz_entry.size == 0 {
            return Ok(PreviewPayload {
                data: Vec::new(),
                truncated: false,
            });
        }

        let Some(block_idx) = sz_archive
            .stream_map
            .file_block_index
            .get(native_idx)
            .copied()
            .flatten()
        else {
            return Err(BackendError::Fallback);
        };
        let block = sz_archive
            .blocks
            .get(block_idx)
            .ok_or(BackendError::Fallback)?;
        ensure_block_supported(block)?;

        // Check how many decompressed bytes precede our entry inside a solid block.
        let block_start = sz_archive.stream_map.block_first_file_index[block_idx];
        let mut prefix_bytes: u64 = 0;
        for f in &sz_archive.files[block_start..native_idx] {
            if f.has_stream {
                prefix_bytes = prefix_bytes.saturating_add(f.size);
            }
        }
        if prefix_bytes > SEVENZ_PREVIEW_SCAN_BUDGET {
            return Err(BackendError::Fallback);
        }

        let block_packed = block_packed_size(&sz_archive, block_idx);
        let file = File::open(&archive.payload)?;
        let mut reader = BufReader::new(file);
        let empty_password = Password::empty();
        let decoder = BlockDecoder::new_with_memory_limit(
            1,
            DECODE_MEMORY_LIMIT_KB,
            block_idx,
            &sz_archive,
            &empty_password,
            &mut reader,
        );

        let mut data = Vec::with_capacity(max_bytes.min(64 * 1024));
        let mut truncated = false;
        let mut found = false;
        let mut current_idx = block_start;
        let mut block_decompressed: u64 = 0;
        let mut captured_err: Option<BackendError> = None;
        let mut scratch = [0u8; PREVIEW_CHUNK_SIZE];

        let decode_res = decoder.for_each_entries(&mut |cur_entry, entry_reader| {
            let idx = current_idx;
            current_idx += 1;

            if idx < native_idx {
                if !cur_entry.has_stream || cur_entry.size == 0 {
                    return Ok(true);
                }
                loop {
                    if let Err(err) = check(cancel) {
                        captured_err = Some(err.into());
                        return Ok(false);
                    }
                    let n = match entry_reader.read(&mut scratch) {
                        Ok(0) => break,
                        Ok(n) => n,
                        Err(e) => return Err(SevenZError::from(e)),
                    };
                    block_decompressed = block_decompressed.saturating_add(n as u64);
                    if let Err(err) = check_7z_bomb(
                        block_decompressed,
                        block_packed,
                        &DEFAULT_BOMB_POLICY,
                        &entry.path,
                    ) {
                        captured_err = Some(err);
                        return Ok(false);
                    }
                }
                return Ok(true);
            }

            if idx == native_idx {
                found = true;
                let limit = max_bytes.saturating_add(1);
                loop {
                    if let Err(err) = check(cancel) {
                        captured_err = Some(err.into());
                        return Ok(false);
                    }
                    let remaining = limit.saturating_sub(data.len());
                    if remaining == 0 {
                        data.truncate(max_bytes);
                        truncated = true;
                        return Ok(false);
                    }
                    let to_read = remaining.min(scratch.len());
                    let n = match entry_reader.read(&mut scratch[..to_read]) {
                        Ok(0) => break,
                        Ok(n) => n,
                        Err(e) => return Err(SevenZError::from(e)),
                    };
                    block_decompressed = block_decompressed.saturating_add(n as u64);
                    if let Err(err) = check_7z_bomb(
                        block_decompressed,
                        block_packed,
                        &DEFAULT_BOMB_POLICY,
                        &entry.path,
                    ) {
                        captured_err = Some(err);
                        return Ok(false);
                    }
                    data.extend_from_slice(&scratch[..n]);
                    if data.len() > max_bytes {
                        data.truncate(max_bytes);
                        truncated = true;
                        return Ok(false);
                    }
                }
                if !truncated && (data.len() as u64) != cur_entry.size {
                    captured_err = Some(
                        Error::new(format!(
                            "Unexpected end of data in {} (expected {} bytes, got {}).",
                            entry.path,
                            cur_entry.size,
                            data.len()
                        ))
                        .into(),
                    );
                }
                // Stop decoding the rest of the block immediately!
                return Ok(false);
            }

            Ok(false)
        });

        if let Some(err) = captured_err {
            return Err(err);
        }
        if let Err(err) = decode_res {
            return Err(map_sevenz_decode_error(err, &entry.path));
        }
        check(cancel)?;
        if !found {
            return Err(BackendError::Fallback);
        }
        Ok(PreviewPayload { data, truncated })
    }

    fn test_integrity(
        &self,
        archive: &Archive,
        password: Option<&str>,
        progress: Option<&AtomicU8>,
        cancel: &AtomicBool,
    ) -> BackendResult<IntegrityReport> {
        check(cancel)?;
        if password.is_some() || archive.encrypted {
            return Err(BackendError::Fallback);
        }
        let sz_archive = load_sevenz_metadata(archive)?;

        let mut needed_blocks = Vec::new();
        let mut total_bytes = 0u64;
        for (block_idx, block) in sz_archive.blocks.iter().enumerate() {
            ensure_block_supported(block)?;
            let packed = block_packed_size(&sz_archive, block_idx);
            let declared = block.get_unpack_size();
            check_7z_bomb(
                declared,
                packed,
                &DEFAULT_BOMB_POLICY,
                &format!("block#{block_idx}"),
            )?;
            total_bytes = total_bytes.saturating_add(declared);
            needed_blocks.push(block_idx);
        }

        if !needed_blocks.is_empty() && !self.should_extract_natively(&sz_archive, &needed_blocks) {
            return Err(BackendError::Fallback);
        }

        let verified_bytes = AtomicU64::new(0);
        let verified_count = AtomicUsize::new(0);
        let last_pct = AtomicU8::new(u8::MAX);
        let aborted = AtomicBool::new(false);
        let fallback_triggered = AtomicBool::new(false);

        for block_idx in needed_blocks {
            check(cancel)?;
            let block_packed = block_packed_size(&sz_archive, block_idx);
            let file = File::open(&archive.payload)?;
            let mut reader = BufReader::new(file);
            let empty_password = Password::empty();
            let decoder = BlockDecoder::new_with_memory_limit(
                1,
                DECODE_MEMORY_LIMIT_KB,
                block_idx,
                &sz_archive,
                &empty_password,
                &mut reader,
            );
            let mut buf = vec![0u8; CHUNK_SIZE];
            let mut block_decompressed = 0u64;
            let mut captured_err: Option<BackendError> = None;

            let res = decoder.for_each_entries(&mut |cur_entry, entry_reader| {
                if !cur_entry.has_stream {
                    return Ok(true);
                }
                let mut entry_bytes = 0u64;
                loop {
                    if let Err(err) = check(cancel) {
                        captured_err = Some(err.into());
                        aborted.store(true, Ordering::Relaxed);
                        return Ok(false);
                    }
                    let n = match entry_reader.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => n,
                        Err(e) => return Err(SevenZError::from(e)),
                    };
                    entry_bytes = entry_bytes.saturating_add(n as u64);
                    block_decompressed = block_decompressed.saturating_add(n as u64);
                    if let Err(err) = check_7z_bomb(
                        block_decompressed,
                        block_packed,
                        &DEFAULT_BOMB_POLICY,
                        &cur_entry.name,
                    ) {
                        captured_err = Some(err);
                        aborted.store(true, Ordering::Relaxed);
                        return Ok(false);
                    }
                    let done = verified_bytes.fetch_add(n as u64, Ordering::Relaxed) + n as u64;
                    report_progress(progress, &last_pct, done, total_bytes);
                }
                if entry_bytes != cur_entry.size {
                    captured_err = Some(
                        Error::new(format!(
                            "Unexpected end of data in {} (expected {} bytes, got {}).",
                            cur_entry.name, cur_entry.size, entry_bytes
                        ))
                        .into(),
                    );
                    aborted.store(true, Ordering::Relaxed);
                    return Ok(false);
                }
                verified_count.fetch_add(1, Ordering::Relaxed);
                Ok(true)
            });

            if let Some(err) = captured_err {
                return Err(err);
            }
            if let Err(err) = res {
                let mapped = map_sevenz_decode_error(err, &format!("block#{block_idx}"));
                if matches!(mapped, BackendError::Fallback) {
                    fallback_triggered.store(true, Ordering::Relaxed);
                }
                return Err(mapped);
            }
            if aborted.load(Ordering::Relaxed) {
                check(cancel)?;
            }
        }

        if fallback_triggered.load(Ordering::Relaxed) {
            return Err(BackendError::Fallback);
        }
        if let Some(p) = progress {
            p.store(100, Ordering::Relaxed);
        }
        Ok(IntegrityReport {
            entries_verified: verified_count.load(Ordering::Relaxed),
            bytes_verified: verified_bytes.load(Ordering::Relaxed),
        })
    }
}

struct EmptyFileJob {
    dest_path: PathBuf,
    mtime: Option<SystemTime>,
    unix_mode: Option<u32>,
}

struct BlockFileJob {
    native_idx: usize,
    rel_path: String,
    dest_path: PathBuf,
    declared_size: u64,
    mtime: Option<SystemTime>,
    unix_mode: Option<u32>,
}

#[allow(clippy::too_many_arguments)]
fn extract_single_block(
    archive_path: &Path,
    sz_archive: &SevenZArchive,
    block_idx: usize,
    jobs: &[BlockFileJob],
    total_bytes: u64,
    written_bytes: &AtomicU64,
    files_extracted: &AtomicUsize,
    progress: Option<&AtomicU8>,
    last_pct: &AtomicU8,
    cancel: &AtomicBool,
    aborted: &AtomicBool,
) -> BackendResult<()> {
    let mut target_map: HashMap<usize, &BlockFileJob> = HashMap::with_capacity(jobs.len());
    let mut max_target_idx = 0usize;
    for job in jobs {
        target_map.insert(job.native_idx, job);
        max_target_idx = max_target_idx.max(job.native_idx);
    }

    let block_start = sz_archive.stream_map.block_first_file_index[block_idx];
    let block_packed = block_packed_size(sz_archive, block_idx);

    let file = File::open(archive_path)?;
    let mut reader = BufReader::new(file);
    let empty_password = Password::empty();
    let decoder = BlockDecoder::new_with_memory_limit(
        1,
        DECODE_MEMORY_LIMIT_KB,
        block_idx,
        sz_archive,
        &empty_password,
        &mut reader,
    );

    let mut current_idx = block_start;
    let mut block_decompressed: u64 = 0;
    let mut buf = vec![0u8; CHUNK_SIZE];
    let mut captured_err: Option<BackendError> = None;

    let res = decoder.for_each_entries(&mut |cur_entry, entry_reader| {
        let idx = current_idx;
        current_idx += 1;

        if cancel.load(Ordering::Relaxed) || aborted.load(Ordering::Relaxed) {
            captured_err = Some(
                check(cancel)
                    .err()
                    .unwrap_or_else(|| Error::new("Extraction aborted."))
                    .into(),
            );
            return Ok(false);
        }

        if let Some(job) = target_map.remove(&idx) {
            if let Ok(meta) = fs::symlink_metadata(&job.dest_path)
                && is_reparse(&meta)
            {
                captured_err = Some(
                    Error::new(format!("Unexpected file link: {}", job.rel_path)).into(),
                );
                return Ok(false);
            }
            let out_file = match File::create(&job.dest_path) {
                Ok(f) => f,
                Err(e) => {
                    captured_err = Some(BackendError::Fatal(Error::from(e)));
                    return Ok(false);
                }
            };
            let mut out = BufWriter::with_capacity(CHUNK_SIZE, out_file);
            let mut entry_bytes: u64 = 0;

            loop {
                if cancel.load(Ordering::Relaxed) || aborted.load(Ordering::Relaxed) {
                    captured_err = Some(
                        check(cancel)
                            .err()
                            .unwrap_or_else(|| Error::new("Extraction aborted."))
                            .into(),
                    );
                    return Ok(false);
                }
                let n = match entry_reader.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => n,
                    Err(e) => return Err(SevenZError::from(e)),
                };
                entry_bytes = entry_bytes.saturating_add(n as u64);
                block_decompressed = block_decompressed.saturating_add(n as u64);
                if let Err(err) = check_7z_bomb(
                    block_decompressed,
                    block_packed,
                    &DEFAULT_BOMB_POLICY,
                    &job.rel_path,
                ) {
                    captured_err = Some(err);
                    return Ok(false);
                }
                if entry_bytes > job.declared_size {
                    captured_err = Some(
                        Error::new(format!(
                            "Decompressed size exceeds declared header size in {} (possible zip bomb or corrupt header).",
                            job.rel_path
                        ))
                        .into(),
                    );
                    return Ok(false);
                }
                if let Err(e) = out.write_all(&buf[..n]) {
                    captured_err = Some(BackendError::Fatal(Error::from(e)));
                    return Ok(false);
                }
                let done = written_bytes.fetch_add(n as u64, Ordering::Relaxed) + n as u64;
                report_progress(progress, last_pct, done, total_bytes);
            }

            if entry_bytes != job.declared_size {
                captured_err = Some(
                    Error::new(format!(
                        "Unexpected end of data in {} (expected {} bytes, got {}).",
                        job.rel_path, job.declared_size, entry_bytes
                    ))
                    .into(),
                );
                return Ok(false);
            }

            let out_file = match out.into_inner() {
                Ok(f) => f,
                Err(e) => {
                    captured_err = Some(BackendError::Fatal(Error::from(e.into_error())));
                    return Ok(false);
                }
            };
            if let Some(mtime) = job.mtime {
                let _ = out_file.set_modified(mtime);
            }
            drop(out_file);
            apply_safe_unix_permissions(&job.dest_path, job.unix_mode);
            files_extracted.fetch_add(1, Ordering::Relaxed);

            // Stop early once the last selected entry in this solid block is extracted.
            if idx >= max_target_idx {
                return Ok(false);
            }
            return Ok(true);
        }

        // Unselected entry before a selected entry in a solid block: drain it while
        // checking cancel and bomb guardrails.
        if idx < max_target_idx && cur_entry.has_stream && cur_entry.size > 0 {
            loop {
                if cancel.load(Ordering::Relaxed) || aborted.load(Ordering::Relaxed) {
                    captured_err = Some(
                        check(cancel)
                            .err()
                            .unwrap_or_else(|| Error::new("Extraction aborted."))
                            .into(),
                    );
                    return Ok(false);
                }
                let n = match entry_reader.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => n,
                    Err(e) => return Err(SevenZError::from(e)),
                };
                block_decompressed = block_decompressed.saturating_add(n as u64);
                if let Err(err) = check_7z_bomb(
                    block_decompressed,
                    block_packed,
                    &DEFAULT_BOMB_POLICY,
                    &cur_entry.name,
                ) {
                    captured_err = Some(err);
                    return Ok(false);
                }
            }
            return Ok(true);
        }

        Ok(idx < max_target_idx)
    });

    if let Some(err) = captured_err {
        return Err(err);
    }
    if let Err(err) = res {
        return Err(map_sevenz_decode_error(err, &format!("block#{block_idx}")));
    }
    if !target_map.is_empty() {
        return Err(Error::new("Missing extracted item from 7z block.").into());
    }
    Ok(())
}

fn load_sevenz_metadata(archive: &Archive) -> BackendResult<Arc<SevenZArchive>> {
    if let Some(meta) = archive.sevenz_meta() {
        return Ok(Arc::clone(meta));
    }
    let file = File::open(&archive.payload)?;
    let mut reader = BufReader::new(file);
    let sz = SevenZArchive::read_with_memory_limit(
        &mut reader,
        &Password::empty(),
        HEADER_MEMORY_LIMIT_KB,
    )
    .map_err(|_| BackendError::Fallback)?;
    Ok(Arc::new(sz))
}

fn ensure_block_supported(block: &Block) -> BackendResult<()> {
    if block.coders.is_empty() {
        return Err(BackendError::Fallback);
    }
    for coder in &block.coders {
        if !is_supported_coder_id(coder.encoder_method_id()) {
            return Err(BackendError::Fallback);
        }
    }
    Ok(())
}

fn is_supported_coder_id(id: &[u8]) -> bool {
    matches!(
        id,
        EncoderMethod::ID_COPY
            | EncoderMethod::ID_LZMA
            | EncoderMethod::ID_LZMA2
            | EncoderMethod::ID_BZIP2
            | EncoderMethod::ID_DEFLATE
            | EncoderMethod::ID_ZSTD
            | EncoderMethod::ID_BROTLI
            | EncoderMethod::ID_DELTA
            | EncoderMethod::ID_BCJ_X86
            | EncoderMethod::ID_BCJ_PPC
            | EncoderMethod::ID_BCJ_IA64
            | EncoderMethod::ID_BCJ_ARM
            | EncoderMethod::ID_BCJ_ARM64
            | EncoderMethod::ID_BCJ_ARM_THUMB
            | EncoderMethod::ID_BCJ_SPARC
            | EncoderMethod::ID_BCJ_RISCV
    )
}

fn map_sevenz_decode_error(err: SevenZError, context: &str) -> BackendError {
    match err {
        SevenZError::PasswordRequired
        | SevenZError::UnsupportedCompressionMethod(_)
        | SevenZError::Unsupported(_)
        | SevenZError::ExternalUnsupported
        | SevenZError::MaxMemLimited { .. }
        | SevenZError::UnsupportedVersion { .. } => BackendError::Fallback,
        SevenZError::ChecksumVerificationFailed => {
            Error::new(format!("CRC-32 mismatch in {context}.")).into()
        }
        SevenZError::Io(io_err, _) if io_err.kind() == io::ErrorKind::UnexpectedEof => {
            Error::new(format!("Unexpected end of archive data in {context}.")).into()
        }
        other => Error::new(format!("7z decode error in {context}: {other}")).into(),
    }
}

fn block_packed_size(sz_archive: &SevenZArchive, block_idx: usize) -> u64 {
    let Some(&first_pack) = sz_archive
        .stream_map
        .block_first_pack_stream_index()
        .get(block_idx)
    else {
        return 0;
    };
    let count = sz_archive
        .blocks
        .get(block_idx)
        .map_or(0, |b| b.packed_streams().len());
    sz_archive
        .pack_sizes()
        .get(first_pack..first_pack.saturating_add(count))
        .map(|slice| slice.iter().copied().fold(0u64, u64::saturating_add))
        .unwrap_or(0)
}

fn check_7z_bomb(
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

fn extract_unix_mode(entry: &SevenZEntry) -> Option<u32> {
    if !entry.has_windows_attributes {
        return None;
    }
    let high = (entry.windows_attributes >> 16) & 0xFFFF;
    (high != 0).then_some(high)
}

fn is_special_7z_entry(entry: &SevenZEntry, unix_mode: Option<u32>) -> bool {
    if entry.has_windows_attributes && (entry.windows_attributes & 0x0400) != 0 {
        return true;
    }
    if let Some(mode) = unix_mode {
        let file_type = mode & 0o170000;
        if matches!(
            file_type,
            0o120000 | 0o060000 | 0o020000 | 0o010000 | 0o140000
        ) {
            return true;
        }
    }
    false
}

fn format_entry_method(sz_archive: &SevenZArchive, file_idx: usize) -> String {
    let Some(block_idx) = sz_archive
        .stream_map
        .file_block_index
        .get(file_idx)
        .copied()
        .flatten()
    else {
        return String::new();
    };
    let Some(block) = sz_archive.blocks.get(block_idx) else {
        return String::new();
    };
    let mut parts = Vec::with_capacity(block.coders.len());
    for coder in &block.coders {
        if let Some(m) = EncoderMethod::by_id(coder.encoder_method_id()) {
            parts.push(m.name());
        } else {
            parts.push("Unknown");
        }
    }
    parts.join(" ")
}

fn format_7z_mode(entry: &SevenZEntry, unix_mode: Option<u32>, directory: bool) -> String {
    if let Some(mode) = unix_mode {
        let kind = match mode & 0o170000 {
            0o040000 => 'd',
            0o120000 => 'l',
            0o060000 => 'b',
            0o020000 => 'c',
            0o010000 => 'p',
            0o140000 => 's',
            _ if directory => 'd',
            _ => '-',
        };
        let mut s = String::with_capacity(10);
        s.push(kind);
        for shift in [6, 3, 0] {
            let perm = (mode >> shift) & 0o7;
            s.push(if perm & 4 != 0 { 'r' } else { '-' });
            s.push(if perm & 2 != 0 { 'w' } else { '-' });
            s.push(if perm & 1 != 0 { 'x' } else { '-' });
        }
        return s;
    }
    if !entry.has_windows_attributes {
        return if directory {
            "D".to_owned()
        } else {
            String::new()
        };
    }
    let dos = entry.windows_attributes & 0xFFFF;
    let mut s = String::with_capacity(5);
    if directory || (dos & 0x10) != 0 {
        s.push('D');
    }
    if (dos & 0x01) != 0 {
        s.push('R');
    }
    if (dos & 0x02) != 0 {
        s.push('H');
    }
    if (dos & 0x04) != 0 {
        s.push('S');
    }
    if (dos & 0x20) != 0 {
        s.push('A');
    }
    s
}

fn nt_time_to_unix_secs(nt: NtTime) -> Option<(u64, u32)> {
    let raw: u64 = nt.into();
    let epoch: u64 = NtTime::UNIX_EPOCH.into();
    let diff = raw.checked_sub(epoch)?;
    let secs = diff / 10_000_000;
    let nanos = ((diff % 10_000_000) * 100) as u32;
    Some((secs, nanos))
}

fn nt_time_to_system_time(nt: NtTime) -> Option<SystemTime> {
    let (secs, nanos) = nt_time_to_unix_secs(nt)?;
    SystemTime::UNIX_EPOCH.checked_add(Duration::new(secs, nanos))
}

fn format_nt_time(nt: NtTime) -> String {
    let Some((secs, _)) = nt_time_to_unix_secs(nt) else {
        return String::new();
    };
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let hour = rem / 3_600;
    let min = (rem % 3_600) / 60;
    let sec = rem % 60;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    format!("{year:04}-{m:02}-{d:02} {hour:02}:{min:02}:{sec:02}")
}

fn report_progress(target: Option<&AtomicU8>, last: &AtomicU8, done: u64, total: u64) {
    let Some(target) = target else { return };
    if total == 0 {
        return;
    }
    let pct = ((done.saturating_mul(100)) / total).min(100) as u8;
    let prev = last.load(Ordering::Relaxed);
    if pct != prev {
        last.store(pct, Ordering::Relaxed);
        target.store(pct, Ordering::Relaxed);
    }
}

#[cfg(unix)]
fn apply_safe_unix_permissions(path: &Path, unix_mode: Option<u32>) {
    use std::os::unix::fs::PermissionsExt;
    if let Some(mode) = unix_mode {
        let safe = mode & 0o777;
        if safe != 0 {
            let _ = fs::set_permissions(path, fs::Permissions::from_mode(safe));
        }
    }
}

#[cfg(not(unix))]
fn apply_safe_unix_permissions(_path: &Path, _unix_mode: Option<u32>) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supported_coder_ids_reject_encrypted_bcj2_and_ppmd() {
        assert!(is_supported_coder_id(EncoderMethod::ID_COPY));
        assert!(is_supported_coder_id(EncoderMethod::ID_LZMA));
        assert!(is_supported_coder_id(EncoderMethod::ID_LZMA2));
        assert!(is_supported_coder_id(EncoderMethod::ID_BZIP2));
        assert!(is_supported_coder_id(EncoderMethod::ID_DEFLATE));
        assert!(is_supported_coder_id(EncoderMethod::ID_ZSTD));
        assert!(is_supported_coder_id(EncoderMethod::ID_BROTLI));
        assert!(is_supported_coder_id(EncoderMethod::ID_BCJ_X86));
        assert!(is_supported_coder_id(EncoderMethod::ID_DELTA));

        assert!(!is_supported_coder_id(EncoderMethod::ID_AES256_SHA256));
        assert!(!is_supported_coder_id(EncoderMethod::ID_BCJ2));
        assert!(!is_supported_coder_id(EncoderMethod::ID_PPMD));
        assert!(!is_supported_coder_id(EncoderMethod::ID_LZ4));
    }

    #[test]
    fn bomb_check_flags_anomalous_ratio_and_max_bytes() {
        let policy = BombPolicy {
            min_bytes_before_ratio_check: 1024,
            max_ratio: 10,
            max_bytes: 100_000,
        };
        assert!(check_7z_bomb(500, 1, &policy, "small.bin").is_ok());
        assert!(check_7z_bomb(2000, 500, &policy, "ok.bin").is_ok());
        assert!(matches!(
            check_7z_bomb(20_000, 100, &policy, "bomb.bin"),
            Err(BackendError::Fatal(_))
        ));
        assert!(matches!(
            check_7z_bomb(200_000, 200_000, &policy, "huge.bin"),
            Err(BackendError::Fatal(_))
        ));
    }

    #[test]
    fn special_entry_detects_windows_reparse_and_unix_symlink() {
        let mut e = SevenZEntry::new_file("link");
        e.has_windows_attributes = true;
        e.windows_attributes = 0x0400;
        assert!(is_special_7z_entry(&e, extract_unix_mode(&e)));

        let mut u = SevenZEntry::new_file("symlink");
        u.has_windows_attributes = true;
        u.windows_attributes = (0o120777u32 << 16) | 0x8000 | 0x20;
        assert!(is_special_7z_entry(&u, extract_unix_mode(&u)));

        let mut reg = SevenZEntry::new_file("normal.txt");
        reg.has_windows_attributes = true;
        reg.windows_attributes = (0o100644u32 << 16) | 0x8000 | 0x20;
        assert!(!is_special_7z_entry(&reg, extract_unix_mode(&reg)));
    }
}
