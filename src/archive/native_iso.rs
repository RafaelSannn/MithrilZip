use super::{
    Archive, Entry, Error,
    backend::{
        ArchiveBackend, ArchiveListing, BackendError, BackendKind, BackendResult, ExtractReport,
        ExtractRequest, IntegrityReport, PreviewPayload,
    },
    check,
    listing::{disk_key, is_reparse, normalize, safe_path},
    native_tar::{
        DEFAULT_BOMB_POLICY, apply_safe_unix_permissions, format_unix_timestamp, report_progress,
        unexpected_eof_error,
    },
    parent,
};
use hadris_fs::{
    DirCursor, ErrorKind as FsErrorKind, FileType, MountOptions, NodeId, OpenMode, Resolve,
    sync::FileSystem,
};
use hadris_iso::sync::IsoFs;
use hadris_storage::{BlockSize, host::FileDevice};
use hadris_udf::sync::UdfFs;
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{Read, Seek, SeekFrom, Write},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, Ordering},
    },
    time::{Duration, SystemTime},
};

const CHUNK_SIZE: usize = 64 * 1024;
const PREVIEW_CHUNK_SIZE: usize = 8 * 1024;
const ISO_SECTOR_SIZE: u64 = 2048;
/// Maximum directory depth traversed in an ISO/UDF image to guard against cyclic directory graphs.
const MAX_DIR_DEPTH: usize = 128;
/// Maximum total entries listed from an ISO/UDF image to guard against malformed cyclic structures.
const MAX_LISTED_ENTRIES: usize = 1_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum IsoKind {
    Iso9660,
    Udf { block_size: u32 },
}

#[derive(Debug, Clone)]
pub struct IsoMeta {
    pub(super) kind: IsoKind,
}

enum MountedImage {
    Iso(Box<IsoFs<FileDevice>>),
    Udf(Box<UdfFs<FileDevice>>),
}

/// Fast seek-based magic-byte probe for ISO 9660 (`CD001` at sector 16) and UDF
/// (`BEA01`/`NSR02`/`NSR03` at sector 16+, or Anchor Volume Descriptor Pointer tag `0x0002` at
/// sector 256). Performs at most a few tiny seeks and reads without scanning the image.
pub(super) fn iso_or_udf_magic_matches(path: &Path) -> bool {
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    let Ok(len) = file.metadata().map(|m| m.len()) else {
        return false;
    };
    // ISO 9660 Primary Volume Descriptor / UDF Volume Recognition Sequence starts at 32 KiB.
    if len >= 17 * ISO_SECTOR_SIZE {
        let mut sig = [0u8; 6];
        // Scan up to 8 descriptors starting at sector 16 (32 KiB) for CD001 / BEA01 / NSR02 / NSR03.
        for sector in 16u64..24 {
            let offset = sector * ISO_SECTOR_SIZE;
            if offset + 6 > len {
                break;
            }
            if file.seek(SeekFrom::Start(offset)).is_err() || file.read_exact(&mut sig).is_err() {
                break;
            }
            if matches!(
                &sig[1..6],
                b"CD001" | b"BEA01" | b"NSR02" | b"NSR03" | b"TEA01"
            ) {
                return true;
            }
        }
    }
    // Standalone UDF without ISO VRS: check AVDP tag id (0x0002 LE) at sector 256 for 2048 or 512 byte sectors.
    for sector_size in [2048u64, 512u64] {
        let avdp_offset = 256 * sector_size;
        if len >= avdp_offset + 16 {
            let mut tag = [0u8; 2];
            if file.seek(SeekFrom::Start(avdp_offset)).is_ok()
                && file.read_exact(&mut tag).is_ok()
                && u16::from_le_bytes(tag) == 2
            {
                return true;
            }
        }
    }
    false
}

fn mount_auto(path: &Path) -> BackendResult<(MountedImage, IsoKind)> {
    // Prefer UDF on hybrid ISO+UDF bridge images (e.g. Windows/DVD ISOs where the ISO 9660 bridge
    // only contains a README stub while UDF holds the actual >4 GiB / full-filename tree).
    for block_size in [2048u32, 512u32, 4096u32] {
        let Some(bs) = BlockSize::new(block_size) else {
            continue;
        };
        let Ok(dev) = FileDevice::open_with_block_size(path, bs) else {
            continue;
        };
        if let Ok(udf) = UdfFs::mount(dev, MountOptions::new()) {
            return Ok((
                MountedImage::Udf(Box::new(udf)),
                IsoKind::Udf { block_size },
            ));
        }
    }

    let bs2048 = BlockSize::new(2048).expect("2048 is a valid block size");
    let dev = FileDevice::open_with_block_size(path, bs2048)?;
    match IsoFs::mount(dev, MountOptions::new()) {
        Ok(iso) => Ok((MountedImage::Iso(Box::new(iso)), IsoKind::Iso9660)),
        Err(_) => Err(BackendError::Fallback),
    }
}

fn mount_kind(path: &Path, kind: IsoKind) -> BackendResult<MountedImage> {
    match kind {
        IsoKind::Iso9660 => {
            let bs = BlockSize::new(2048).expect("2048 is a valid block size");
            let dev = FileDevice::open_with_block_size(path, bs)?;
            IsoFs::mount(dev, MountOptions::new())
                .map(|i| MountedImage::Iso(Box::new(i)))
                .map_err(|_| BackendError::Fallback)
        }
        IsoKind::Udf { block_size } => {
            let bs = BlockSize::new(block_size).ok_or(BackendError::Fallback)?;
            let dev = FileDevice::open_with_block_size(path, bs)?;
            UdfFs::mount(dev, MountOptions::new())
                .map(|u| MountedImage::Udf(Box::new(u)))
                .map_err(|_| BackendError::Fallback)
        }
    }
}

pub(super) struct NativeIsoBackend;

impl NativeIsoBackend {
    pub(super) fn new() -> Self {
        Self
    }
}

impl ArchiveBackend for NativeIsoBackend {
    fn kind(&self) -> BackendKind {
        BackendKind::NativeIso
    }

    fn list(
        &self,
        path: &Path,
        _password: Option<&str>,
        progress: Option<&AtomicU8>,
        cancel: &AtomicBool,
    ) -> BackendResult<ArchiveListing> {
        check(cancel)?;
        let (mut image, kind) = mount_auto(path)?;
        let (format, method, entries, hidden) = match &mut image {
            MountedImage::Iso(fs) => {
                let method = format!("{:?}", fs.namespace());
                let (entries, hidden) = walk_fs_entries(fs, &method, cancel)?;
                ("iso".to_owned(), method, entries, hidden)
            }
            MountedImage::Udf(fs) => {
                let (entries, hidden) = walk_fs_entries(fs, "UDF", cancel)?;
                ("udf".to_owned(), "UDF".to_owned(), entries, hidden)
            }
        };
        let _ = method;
        if let Some(p) = progress {
            p.store(100, Ordering::Relaxed);
        }

        Ok(ArchiveListing {
            backend: BackendKind::NativeIso,
            format,
            entries,
            comment: None,
            encrypted: false,
            headers: false,
            volumes: false,
            hidden,
            payload: path.to_path_buf(),
            wrapper: None,
            temporary: None,
            zip_meta: None,
            sevenz_meta: None,
            iso_meta: Some(Arc::new(IsoMeta { kind })),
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
        let kind = req
            .archive
            .iso_meta()
            .map(|m| m.kind)
            .ok_or(BackendError::Fallback)?;

        // Phase A: validate paths, block special entries / conflicts / bomb limits, create dirs.
        let mut expected_kind: HashMap<&str, bool> = HashMap::with_capacity(req.selected.len());
        let mut dirs_to_create: HashSet<String> = HashSet::new();
        let mut seen_keys: HashSet<String> = HashSet::with_capacity(req.selected.len());
        let mut file_jobs: Vec<(&Entry, std::path::PathBuf)> = Vec::new();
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
            } else {
                total_bytes = total_bytes.saturating_add(entry.size.unwrap_or(0));
                if total_bytes > DEFAULT_BOMB_POLICY.max_bytes {
                    return Err(Error::new(format!(
                        "Decompression bomb detected: output exceeds safety limit ({} bytes)",
                        DEFAULT_BOMB_POLICY.max_bytes
                    ))
                    .into());
                }
                file_jobs.push((entry, target));
            }
        }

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

        if file_jobs.is_empty() {
            if let Some(p) = progress {
                p.store(100, Ordering::Relaxed);
            }
            return Ok(ExtractReport {
                files_extracted: 0,
                bytes_written: 0,
            });
        }

        let mut image = mount_kind(&req.archive.payload, kind)?;
        let report = match &mut image {
            MountedImage::Iso(fs) => {
                extract_fs_files(fs, &file_jobs, total_bytes, progress, cancel)?
            }
            MountedImage::Udf(fs) => {
                extract_fs_files(fs, &file_jobs, total_bytes, progress, cancel)?
            }
        };

        if let Some(p) = progress {
            p.store(100, Ordering::Relaxed);
        }
        Ok(report)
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
        if entry.special {
            return Err(Error::new(format!(
                "Links and special items cannot be previewed: {}",
                entry.path
            ))
            .into());
        }
        let kind = archive
            .iso_meta()
            .map(|m| m.kind)
            .ok_or(BackendError::Fallback)?;
        let stored = entry.stored.as_deref().ok_or(BackendError::Fallback)?;
        let mut image = mount_kind(&archive.payload, kind)?;
        match &mut image {
            MountedImage::Iso(fs) => preview_fs_file(fs, stored, max_bytes, cancel),
            MountedImage::Udf(fs) => preview_fs_file(fs, stored, max_bytes, cancel),
        }
    }

    fn test_integrity(
        &self,
        archive: &Archive,
        _password: Option<&str>,
        progress: Option<&AtomicU8>,
        cancel: &AtomicBool,
    ) -> BackendResult<IntegrityReport> {
        check(cancel)?;
        let kind = archive
            .iso_meta()
            .map(|m| m.kind)
            .ok_or(BackendError::Fallback)?;
        let mut image = mount_kind(&archive.payload, kind)?;
        let files: Vec<&Entry> = archive
            .entries
            .iter()
            .filter(|e| !e.directory && !e.special)
            .collect();
        let total_bytes: u64 = files.iter().map(|e| e.size.unwrap_or(0)).sum();
        let report = match &mut image {
            MountedImage::Iso(fs) => verify_fs_files(fs, &files, total_bytes, progress, cancel)?,
            MountedImage::Udf(fs) => verify_fs_files(fs, &files, total_bytes, progress, cancel)?,
        };
        if let Some(p) = progress {
            p.store(100, Ordering::Relaxed);
        }
        Ok(report)
    }
}

fn walk_fs_entries<F: FileSystem>(
    fs: &mut F,
    method: &str,
    cancel: &AtomicBool,
) -> BackendResult<(Vec<Entry>, usize)> {
    let mut entries = Vec::new();
    let mut hidden = 0usize;
    let mut visited_dirs: HashSet<NodeId> = HashSet::new();
    // Stack holds (dir_node_id, raw_prefix_without_trailing_slash, depth, pinned).
    let root = fs.root();
    visited_dirs.insert(root);
    let mut stack: Vec<(NodeId, String, usize, bool)> = vec![(root, String::new(), 0, false)];

    while let Some((dir_id, prefix, depth, pinned)) = stack.pop() {
        check(cancel)?;
        if depth > MAX_DIR_DEPTH {
            if pinned {
                fs.forget(dir_id, 1);
            }
            return Err(Error::new("ISO/UDF directory depth limit exceeded.").into());
        }

        let mut cursor = DirCursor::START;
        let mut child_dirs: Vec<(NodeId, String, usize, bool)> = Vec::new();
        loop {
            check(cancel)?;
            let next = match fs.readdir(dir_id, cursor) {
                Ok(v) => v,
                Err(err) => {
                    for (id, _, _, is_pinned) in child_dirs {
                        if is_pinned {
                            fs.forget(id, 1);
                        }
                    }
                    if pinned {
                        fs.forget(dir_id, 1);
                    }
                    return Err(map_fs_error("ISO/UDF", err));
                }
            };
            let Some(dir_entry) = next else {
                break;
            };
            cursor = dir_entry.next_cursor();

            let raw_name = String::from_utf8_lossy(dir_entry.name().as_bytes()).into_owned();
            if raw_name.is_empty() || matches!(raw_name.as_str(), "." | "..") {
                continue;
            }
            let raw_rel = if prefix.is_empty() {
                raw_name.clone()
            } else {
                format!("{prefix}/{raw_name}")
            };

            let meta = dir_entry.metadata();
            let file_type = meta.file_type();
            let directory = file_type == FileType::Dir;
            let special = !matches!(file_type, FileType::File | FileType::Dir);

            let Some(norm_path) = normalize(&raw_rel) else {
                hidden += 1;
                continue;
            };
            if norm_path.is_empty() {
                if !directory {
                    hidden += 1;
                }
                continue;
            }

            if entries.len() >= MAX_LISTED_ENTRIES {
                for (id, _, _, is_pinned) in child_dirs {
                    if is_pinned {
                        fs.forget(id, 1);
                    }
                }
                if pinned {
                    fs.forget(dir_id, 1);
                }
                return Err(Error::new("ISO/UDF entry count limit exceeded.").into());
            }

            let modified = meta
                .modified()
                .and_then(|dt| u64::try_from(dt.unix_seconds()).ok())
                .map(format_unix_timestamp)
                .unwrap_or_default();
            let mode = format_iso_mode(file_type, meta.permissions().bits());
            let size = if directory { 0 } else { meta.len() };
            let idx = entries.len();

            entries.push(Entry {
                path: norm_path,
                directory,
                size: Some(size),
                packed_size: Some(size),
                modified,
                crc: String::new(),
                method: method.to_owned(),
                mode,
                encrypted: false,
                stored: Some(raw_rel.clone()),
                special,
                native_index: Some(idx),
            });

            if directory {
                let child_id = dir_entry.node();
                if visited_dirs.insert(child_id) {
                    // Pin child directory via lookup if needed, or traverse directly (readdir node id).
                    match fs.lookup(dir_id, dir_entry.name()) {
                        Ok(pinned_id) => {
                            child_dirs.push((pinned_id, raw_rel, depth + 1, true));
                        }
                        Err(_) => {
                            child_dirs.push((child_id, raw_rel, depth + 1, false));
                        }
                    }
                }
            }
        }

        if pinned {
            fs.forget(dir_id, 1);
        }
        // Push in reverse so traversal preserves directory order.
        for child in child_dirs.into_iter().rev() {
            stack.push(child);
        }
    }

    Ok((entries, hidden))
}

fn extract_fs_files<F: FileSystem>(
    fs: &mut F,
    jobs: &[(&Entry, std::path::PathBuf)],
    total_bytes: u64,
    progress: Option<&AtomicU8>,
    cancel: &AtomicBool,
) -> BackendResult<ExtractReport> {
    let mut buf = vec![0u8; CHUNK_SIZE];
    let last_pct = AtomicU8::new(u8::MAX);
    let mut bytes_written = 0u64;
    let mut files_extracted = 0usize;

    for (entry, dest_path) in jobs {
        check(cancel)?;
        if let Ok(meta) = fs::symlink_metadata(dest_path)
            && is_reparse(&meta)
        {
            return Err(
                Error::new(format!("Unexpected file link: {}", dest_path.display())).into(),
            );
        }

        let stored = entry.stored.as_deref().ok_or(BackendError::Fallback)?;
        let abs_path = format!("/{}", stored.trim_start_matches('/'));
        let node = fs
            .resolve(abs_path.as_bytes(), Resolve::Lexical)
            .map_err(|e| map_fs_error("ISO/UDF", e))?;

        let res = (|| -> BackendResult<(u64, Option<SystemTime>, Option<u32>)> {
            let meta = fs.stat(node).map_err(|e| map_fs_error("ISO/UDF", e))?;
            if meta.file_type() != FileType::File {
                return Err(Error::new(format!(
                    "Links and special items cannot be extracted: {}",
                    entry.path
                ))
                .into());
            }
            let declared_size = meta.len();
            let mtime = meta
                .modified()
                .and_then(|dt| u64::try_from(dt.unix_seconds()).ok())
                .and_then(|secs| SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(secs)));
            let unix_mode = Some(meta.permissions().bits());

            fs.open(node, OpenMode::Read)
                .map_err(|e| map_fs_error("ISO/UDF", e))?;

            let mut out = File::create(dest_path)?;
            let mut offset = 0u64;
            let write_res: BackendResult<()> = (|| {
                while offset < declared_size {
                    check(cancel)?;
                    let want = ((declared_size - offset) as usize).min(buf.len());
                    let n = fs
                        .read(node, offset, &mut buf[..want])
                        .map_err(|e| map_fs_error("ISO/UDF", e))?;
                    if n == 0 {
                        return Err(unexpected_eof_error(format!(
                            "Truncated ISO/UDF entry {} (expected {declared_size} bytes, got {offset}).",
                            entry.path
                        ))
                        .into());
                    }
                    out.write_all(&buf[..n])?;
                    offset = offset.saturating_add(n as u64);
                    bytes_written = bytes_written.saturating_add(n as u64);
                    report_progress(progress, &last_pct, bytes_written, total_bytes);
                }
                Ok(())
            })();

            let _ = fs.close(node);
            if let Err(err) = write_res {
                drop(out);
                let _ = fs::remove_file(dest_path);
                return Err(err);
            }
            if let Some(t) = mtime {
                let _ = out.set_modified(t);
            }
            Ok((offset, mtime, unix_mode))
        })();

        fs.forget(node, 1);
        let (_, _, unix_mode) = res?;
        apply_safe_unix_permissions(dest_path, unix_mode);
        files_extracted += 1;
    }

    Ok(ExtractReport {
        files_extracted,
        bytes_written,
    })
}

fn preview_fs_file<F: FileSystem>(
    fs: &mut F,
    stored: &str,
    max_bytes: usize,
    cancel: &AtomicBool,
) -> BackendResult<PreviewPayload> {
    check(cancel)?;
    let abs_path = format!("/{}", stored.trim_start_matches('/'));
    let node = fs
        .resolve(abs_path.as_bytes(), Resolve::Lexical)
        .map_err(|e| map_fs_error("ISO/UDF", e))?;

    let res = (|| -> BackendResult<PreviewPayload> {
        let meta = fs.stat(node).map_err(|e| map_fs_error("ISO/UDF", e))?;
        if meta.file_type() != FileType::File {
            return Err(Error::new(format!(
                "Links and special items cannot be previewed: {stored}"
            ))
            .into());
        }
        let declared_size = meta.len();
        let truncated = declared_size > max_bytes as u64;
        let to_read_total = (declared_size.min(max_bytes as u64)) as usize;

        fs.open(node, OpenMode::Read)
            .map_err(|e| map_fs_error("ISO/UDF", e))?;

        let mut data = Vec::with_capacity(to_read_total.min(64 * 1024));
        let mut buf = [0u8; PREVIEW_CHUNK_SIZE];
        let mut offset = 0u64;

        let read_res: BackendResult<()> = (|| {
            while data.len() < to_read_total {
                check(cancel)?;
                let want = (to_read_total - data.len()).min(buf.len());
                let n = fs
                    .read(node, offset, &mut buf[..want])
                    .map_err(|e| map_fs_error("ISO/UDF", e))?;
                if n == 0 {
                    return Err(unexpected_eof_error(format!(
                        "Truncated ISO/UDF entry {stored} during preview."
                    ))
                    .into());
                }
                data.extend_from_slice(&buf[..n]);
                offset = offset.saturating_add(n as u64);
            }
            Ok(())
        })();

        let _ = fs.close(node);
        read_res?;
        Ok(PreviewPayload { data, truncated })
    })();

    fs.forget(node, 1);
    res
}

fn verify_fs_files<F: FileSystem>(
    fs: &mut F,
    files: &[&Entry],
    total_bytes: u64,
    progress: Option<&AtomicU8>,
    cancel: &AtomicBool,
) -> BackendResult<IntegrityReport> {
    let mut buf = vec![0u8; CHUNK_SIZE];
    let last_pct = AtomicU8::new(u8::MAX);
    let mut entries_verified = 0usize;
    let mut bytes_verified = 0u64;

    for entry in files {
        check(cancel)?;
        let stored = entry.stored.as_deref().ok_or(BackendError::Fallback)?;
        let abs_path = format!("/{}", stored.trim_start_matches('/'));
        let node = fs
            .resolve(abs_path.as_bytes(), Resolve::Lexical)
            .map_err(|e| map_fs_error("ISO/UDF", e))?;

        let res = (|| -> BackendResult<()> {
            let meta = fs.stat(node).map_err(|e| map_fs_error("ISO/UDF", e))?;
            if meta.file_type() != FileType::File {
                return Ok(());
            }
            let declared_size = meta.len();
            fs.open(node, OpenMode::Read)
                .map_err(|e| map_fs_error("ISO/UDF", e))?;

            let mut offset = 0u64;
            let read_res: BackendResult<()> = (|| {
                while offset < declared_size {
                    check(cancel)?;
                    let want = ((declared_size - offset) as usize).min(buf.len());
                    let n = fs
                        .read(node, offset, &mut buf[..want])
                        .map_err(|e| map_fs_error("ISO/UDF", e))?;
                    if n == 0 {
                        return Err(unexpected_eof_error(format!(
                            "Truncated ISO/UDF entry {} (expected {declared_size} bytes, got {offset}).",
                            entry.path
                        ))
                        .into());
                    }
                    offset = offset.saturating_add(n as u64);
                    bytes_verified = bytes_verified.saturating_add(n as u64);
                    report_progress(progress, &last_pct, bytes_verified, total_bytes);
                }
                Ok(())
            })();

            let _ = fs.close(node);
            read_res
        })();

        fs.forget(node, 1);
        res?;
        entries_verified += 1;
    }

    Ok(IntegrityReport {
        entries_verified,
        bytes_verified,
    })
}

fn map_fs_error<E: std::fmt::Display>(format: &str, err: hadris_fs::Error<E>) -> BackendError {
    match err.kind() {
        FsErrorKind::InvalidInput => BackendError::Fatal(unexpected_eof_error(format!(
            "Unexpected end of {format} image: {err}"
        ))),
        FsErrorKind::NotRecognized | FsErrorKind::Unsupported => BackendError::Fallback,
        _ => BackendError::Fatal(Error::new(format!("{format} image error: {err}"))),
    }
}

fn format_iso_mode(file_type: FileType, bits: u32) -> String {
    let kind = match file_type {
        FileType::Dir => 'd',
        FileType::Symlink => 'l',
        FileType::File => '-',
        _ => '?',
    };
    let mut s = String::with_capacity(10);
    s.push(kind);
    for shift in [6, 3, 0] {
        let perm = (bits >> shift) & 0o7;
        s.push(if perm & 4 != 0 { 'r' } else { '-' });
        s.push(if perm & 2 != 0 { 'w' } else { '-' });
        s.push(if perm & 1 != 0 { 'x' } else { '-' });
    }
    s
}
