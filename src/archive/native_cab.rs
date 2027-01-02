use super::{
    Archive, Entry, Error,
    backend::{
        ArchiveBackend, ArchiveListing, BackendError, BackendKind, BackendResult, ExtractReport,
        ExtractRequest, IntegrityReport, PreviewPayload,
    },
    check,
    listing::{disk_key, is_reparse, normalize, safe_path},
    native_tar::{
        BombGuardReader, DEFAULT_BOMB_POLICY, read_preview_bounded, report_progress,
        unexpected_eof_error,
    },
    parent,
};
use cab::{Cabinet, CompressionType};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{self, BufReader, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering},
    },
    time::{Duration, SystemTime},
};

const CAB_MAGIC: &[u8; 4] = b"MSCF";
const CAB_HEADER_MIN_LEN: usize = 36;
const FLAG_PREV_CABINET: u16 = 0x0001;
const FLAG_NEXT_CABINET: u16 = 0x0002;
const CHUNK_SIZE: usize = 64 * 1024;
/// Maximum number of selected files in a single compressed (MSZIP/LZX) CAB folder before
/// delegating extraction/verification to `7zz`. In `cab 0.6`, `Cabinet::read_file()` re-decodes
/// the folder from byte 0 per file ($O(N^2)$ on solid folders), while `7zz` streams it once.
/// With a cutoff of `1`, single-file extraction, `Store` folders, listing, and Quick Preview stay
/// 100% native, while extracting `>= 2` files from a compressed solid folder delegates to `7zz`.
const CAB_SOLID_FOLDER_MAX_FILES_NATIVE: usize = 1;

pub(super) fn is_cab_magic(head: &[u8]) -> bool {
    head.starts_with(CAB_MAGIC)
}

/// Validates CAB header magic, spanned/multi-cabinet flags, and declared total cabinet size
/// before opening via `cab::Cabinet`. Multi-cabinet/spanned CABs cleanly fall back to 7-Zip;
/// truncated cabinets fail fast with `UnexpectedEndOfArchive`.
fn preflight_cab_header(path: &Path) -> BackendResult<u64> {
    let mut file = File::open(path)?;
    let file_size = file.metadata()?.len();
    if file_size < CAB_HEADER_MIN_LEN as u64 {
        return Err(unexpected_eof_error(
            "Unexpected end of CAB archive (truncated header).".to_owned(),
        )
        .into());
    }
    let mut hdr = [0u8; CAB_HEADER_MIN_LEN];
    file.read_exact(&mut hdr)?;
    if &hdr[0..4] != CAB_MAGIC {
        return Err(BackendError::Fallback);
    }
    let declared_cab_size = u32::from_le_bytes([hdr[8], hdr[9], hdr[10], hdr[11]]) as u64;
    let flags = u16::from_le_bytes([hdr[30], hdr[31]]);
    if (flags & (FLAG_PREV_CABINET | FLAG_NEXT_CABINET)) != 0 {
        return Err(BackendError::Fallback);
    }
    if declared_cab_size == 0 || file_size < declared_cab_size {
        return Err(unexpected_eof_error(format!(
            "Unexpected end of CAB archive (expected {declared_cab_size} bytes, got {file_size})."
        ))
        .into());
    }
    Ok(file_size)
}

/// `Read + Seek` wrapper that counts raw bytes read from the cabinet file for `BombGuardReader`.
struct CountingSeekReader<R> {
    inner: R,
    counter: Arc<AtomicU64>,
}

impl<R> CountingSeekReader<R> {
    fn new(inner: R, counter: Arc<AtomicU64>) -> Self {
        Self { inner, counter }
    }
}

impl<R: Read> Read for CountingSeekReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.counter.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }
}

impl<R: Seek> Seek for CountingSeekReader<R> {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.inner.seek(pos)
    }
}

fn cab_method_label(compression: CompressionType) -> BackendResult<&'static str> {
    match compression {
        CompressionType::None => Ok("Store"),
        CompressionType::MsZip => Ok("MSZIP"),
        CompressionType::Lzx(_) => Ok("LZX"),
        CompressionType::Quantum(_, _) => Err(BackendError::Fallback),
    }
}

pub(super) struct NativeCabBackend;

impl NativeCabBackend {
    pub(super) fn new() -> Self {
        Self
    }
}

impl ArchiveBackend for NativeCabBackend {
    fn kind(&self) -> BackendKind {
        BackendKind::NativeCab
    }

    fn list(
        &self,
        path: &Path,
        _password: Option<&str>,
        progress: Option<&AtomicU8>,
        cancel: &AtomicBool,
    ) -> BackendResult<ArchiveListing> {
        check(cancel)?;
        let _file_size = preflight_cab_header(path)?;
        let reader = BufReader::with_capacity(CHUNK_SIZE, File::open(path)?);
        let cabinet = Cabinet::new(reader).map_err(map_cab_open_error)?;

        let mut entries = Vec::new();
        let mut hidden = 0usize;

        for folder in cabinet.folder_entries() {
            check(cancel)?;
            // If any folder uses an unsupported compression (e.g. Quantum), delegate to 7-Zip.
            let method = cab_method_label(folder.compression_type())?;

            for file in folder.file_entries() {
                check(cancel)?;
                let raw_name = file.name();
                let Some(norm_path) = normalize(raw_name) else {
                    hidden += 1;
                    continue;
                };
                if norm_path.is_empty() {
                    hidden += 1;
                    continue;
                }
                let size = u64::from(file.uncompressed_size());
                let modified = file
                    .datetime()
                    .map(|dt| {
                        format!(
                            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
                            dt.year(),
                            dt.month() as u8,
                            dt.day(),
                            dt.hour(),
                            dt.minute(),
                            dt.second()
                        )
                    })
                    .unwrap_or_default();
                let mode = format_cab_attrs(file);
                let idx = entries.len();
                entries.push(Entry {
                    path: norm_path,
                    directory: false,
                    size: Some(size),
                    packed_size: None,
                    modified,
                    crc: String::new(),
                    method: method.to_owned(),
                    mode,
                    encrypted: false,
                    stored: Some(raw_name.to_owned()),
                    special: false,
                    native_index: Some(idx),
                });
            }
        }

        if let Some(p) = progress {
            p.store(100, Ordering::Relaxed);
        }

        Ok(ArchiveListing {
            backend: BackendKind::NativeCab,
            format: "cab".to_owned(),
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
        let _file_size = preflight_cab_header(&req.archive.payload)?;

        // Phase A: validate paths, check conflicts & bomb limits, create directories.
        let mut expected_kind: HashMap<&str, bool> = HashMap::with_capacity(req.selected.len());
        let mut dirs_to_create: HashSet<String> = HashSet::new();
        let mut seen_keys: HashSet<String> = HashSet::with_capacity(req.selected.len());
        let mut file_jobs: Vec<(&Entry, PathBuf)> = Vec::new();
        let mut total_bytes = 0u64;

        for entry in req.selected {
            check(cancel)?;
            if entry.special {
                return Err(Error::new(format!(
                    "Links and special items cannot be extracted: {}",
                    entry.path
                ))
                .into());
            }
            if let Some(&prev) = expected_kind.get(entry.path.as_str())
                && prev != entry.directory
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

        let compressed_read = Arc::new(AtomicU64::new(0));
        let reader = CountingSeekReader::new(
            BufReader::with_capacity(CHUNK_SIZE, File::open(&req.archive.payload)?),
            Arc::clone(&compressed_read),
        );
        let mut cabinet = Cabinet::new(reader).map_err(map_cab_open_error)?;

        // Guard against O(N^2) re-decompression on solid compressed folders with many files.
        let selected_names: HashSet<&str> = file_jobs
            .iter()
            .filter_map(|(entry, _)| entry.stored.as_deref())
            .collect();
        if exceeds_solid_folder_budget(&cabinet, &selected_names) {
            return Err(BackendError::Fallback);
        }

        let mut buf = vec![0u8; CHUNK_SIZE];
        let last_pct = AtomicU8::new(u8::MAX);
        let mut bytes_written = 0u64;
        let mut files_extracted = 0usize;

        for (entry, dest_path) in file_jobs {
            check(cancel)?;
            if let Ok(meta) = fs::symlink_metadata(&dest_path)
                && is_reparse(&meta)
            {
                return Err(
                    Error::new(format!("Unexpected file link: {}", dest_path.display())).into(),
                );
            }
            let stored = entry.stored.as_deref().ok_or(BackendError::Fallback)?;
            let (declared_size, mtime) = cabinet
                .get_file_entry(stored)
                .map(|f| (u64::from(f.uncompressed_size()), cab_file_mtime(f)))
                .ok_or(BackendError::Fallback)?;

            // Reset per-file compressed byte counter so earlier files cannot dilute BombGuard.
            compressed_read.store(0, Ordering::Relaxed);
            let file_reader = cabinet
                .read_file(stored)
                .map_err(|e| map_cab_io_error("extract", e))?;
            let mut guarded = BombGuardReader::new(
                file_reader,
                Arc::clone(&compressed_read),
                DEFAULT_BOMB_POLICY,
            );

            let mut out = File::create(&dest_path)?;
            let mut entry_written = 0u64;
            loop {
                check(cancel)?;
                let n = match guarded.read(&mut buf) {
                    Ok(n) => n,
                    Err(e) => {
                        drop(out);
                        let _ = fs::remove_file(&dest_path);
                        return Err(map_cab_io_error("extract", e));
                    }
                };
                if n == 0 {
                    break;
                }
                if let Err(err) = out.write_all(&buf[..n]) {
                    drop(out);
                    let _ = fs::remove_file(&dest_path);
                    return Err(err.into());
                }
                entry_written = entry_written.saturating_add(n as u64);
                bytes_written = bytes_written.saturating_add(n as u64);
                report_progress(progress, &last_pct, bytes_written, total_bytes);
            }

            if entry_written != declared_size {
                drop(out);
                let _ = fs::remove_file(&dest_path);
                return Err(unexpected_eof_error(format!(
                    "Truncated CAB entry {} (expected {declared_size} bytes, got {entry_written}).",
                    entry.path
                ))
                .into());
            }
            if let Some(t) = mtime {
                let _ = out.set_modified(t);
            }
            files_extracted += 1;
        }

        if let Some(p) = progress {
            p.store(100, Ordering::Relaxed);
        }
        Ok(ExtractReport {
            files_extracted,
            bytes_written,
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
        let _file_size = preflight_cab_header(&archive.payload)?;
        let stored = entry.stored.as_deref().ok_or(BackendError::Fallback)?;

        let compressed_read = Arc::new(AtomicU64::new(0));
        let reader = CountingSeekReader::new(
            BufReader::with_capacity(CHUNK_SIZE, File::open(&archive.payload)?),
            Arc::clone(&compressed_read),
        );
        let mut cabinet = Cabinet::new(reader).map_err(map_cab_open_error)?;
        compressed_read.store(0, Ordering::Relaxed);
        let file_reader = cabinet
            .read_file(stored)
            .map_err(|e| map_cab_io_error("preview", e))?;
        let mut guarded = BombGuardReader::new(
            file_reader,
            Arc::clone(&compressed_read),
            DEFAULT_BOMB_POLICY,
        );
        read_preview_bounded(&mut guarded, max_bytes, cancel)
    }

    fn test_integrity(
        &self,
        archive: &Archive,
        _password: Option<&str>,
        progress: Option<&AtomicU8>,
        cancel: &AtomicBool,
    ) -> BackendResult<IntegrityReport> {
        check(cancel)?;
        let _file_size = preflight_cab_header(&archive.payload)?;
        let compressed_read = Arc::new(AtomicU64::new(0));
        let reader = CountingSeekReader::new(
            BufReader::with_capacity(CHUNK_SIZE, File::open(&archive.payload)?),
            Arc::clone(&compressed_read),
        );
        let mut cabinet = Cabinet::new(reader).map_err(map_cab_open_error)?;

        let files: Vec<(String, u64)> = archive
            .entries
            .iter()
            .filter(|e| !e.directory && !e.special)
            .filter_map(|e| Some((e.stored.clone()?, e.size.unwrap_or(0))))
            .collect();
        let selected_names: HashSet<&str> = files.iter().map(|(s, _)| s.as_str()).collect();
        if exceeds_solid_folder_budget(&cabinet, &selected_names) {
            return Err(BackendError::Fallback);
        }
        let total_bytes: u64 = files.iter().map(|(_, sz)| *sz).sum();

        let mut buf = vec![0u8; CHUNK_SIZE];
        let last_pct = AtomicU8::new(u8::MAX);
        let mut entries_verified = 0usize;
        let mut bytes_verified = 0u64;

        for (stored, declared_size) in files {
            check(cancel)?;
            compressed_read.store(0, Ordering::Relaxed);
            let file_reader = cabinet
                .read_file(&stored)
                .map_err(|e| map_cab_io_error("verify", e))?;
            let mut guarded = BombGuardReader::new(
                file_reader,
                Arc::clone(&compressed_read),
                DEFAULT_BOMB_POLICY,
            );
            let mut read_total = 0u64;
            loop {
                check(cancel)?;
                let n = guarded
                    .read(&mut buf)
                    .map_err(|e| map_cab_io_error("verify", e))?;
                if n == 0 {
                    break;
                }
                read_total = read_total.saturating_add(n as u64);
                bytes_verified = bytes_verified.saturating_add(n as u64);
                report_progress(progress, &last_pct, bytes_verified, total_bytes);
            }
            if read_total != declared_size {
                return Err(unexpected_eof_error(format!(
                    "Truncated CAB entry {stored} (expected {declared_size} bytes, got {read_total})."
                ))
                .into());
            }
            entries_verified += 1;
        }

        if let Some(p) = progress {
            p.store(100, Ordering::Relaxed);
        }
        Ok(IntegrityReport {
            entries_verified,
            bytes_verified,
        })
    }
}

fn map_cab_open_error(err: io::Error) -> BackendError {
    if err.kind() == io::ErrorKind::UnexpectedEof {
        return BackendError::Fatal(unexpected_eof_error(format!(
            "Unexpected end of CAB archive: {err}"
        )));
    }
    BackendError::Fallback
}

fn map_cab_io_error(context: &str, err: io::Error) -> BackendError {
    if err.kind() == io::ErrorKind::UnexpectedEof {
        return BackendError::Fatal(unexpected_eof_error(format!(
            "Unexpected end of CAB archive during {context}: {err}"
        )));
    }
    let msg = err.to_string();
    if msg.contains("Quantum") || msg.contains("not supported") || msg.contains("Unsupported") {
        return BackendError::Fallback;
    }
    BackendError::Fatal(Error::new(format!("CAB {context} error: {msg}")))
}

fn exceeds_solid_folder_budget<R: Read + Seek>(
    cabinet: &Cabinet<R>,
    selected: &HashSet<&str>,
) -> bool {
    for folder in cabinet.folder_entries() {
        if folder.compression_type() == CompressionType::None {
            continue;
        }
        let count = folder
            .file_entries()
            .filter(|f| selected.contains(f.name()))
            .count();
        if count > CAB_SOLID_FOLDER_MAX_FILES_NATIVE {
            return true;
        }
    }
    false
}

fn cab_file_mtime(file: &cab::FileEntry) -> Option<SystemTime> {
    let ts = file.datetime()?.assume_utc().unix_timestamp();
    let secs = u64::try_from(ts).ok()?;
    SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(secs))
}

fn format_cab_attrs(file: &cab::FileEntry) -> String {
    let mut s = String::with_capacity(4);
    if file.is_read_only() {
        s.push('R');
    }
    if file.is_hidden() {
        s.push('H');
    }
    if file.is_system() {
        s.push('S');
    }
    if file.is_archive() {
        s.push('A');
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::native_tar::BombPolicy;
    use std::io::Cursor;

    #[test]
    fn cab_bomb_guard_is_not_diluted_by_preceding_normal_file() {
        // Folder 0: 128 KiB of incompressible-ish data; Folder 1: 512 KiB of zeros (MSZIP bomb).
        let decoy: Vec<u8> = (0u32..(128 * 1024))
            .map(|i| ((i.wrapping_mul(131) ^ (i >> 3)) & 0xFF) as u8)
            .collect();
        let bomb = vec![0u8; 512 * 1024];

        let mut builder = cab::CabinetBuilder::new();
        builder
            .add_folder(CompressionType::None)
            .add_file("decoy.bin");
        builder
            .add_folder(CompressionType::MsZip)
            .add_file("bomb.bin");
        let mut writer = builder.build(Cursor::new(Vec::new())).unwrap();
        let mut idx = 0;
        while let Some(mut w) = writer.next_file().unwrap() {
            w.write_all(if idx == 0 { &decoy } else { &bomb }).unwrap();
            idx += 1;
        }
        let cab_bytes = writer.finish().unwrap().into_inner();

        let tight = BombPolicy {
            min_bytes_before_ratio_check: 64 * 1024,
            max_ratio: 50,
            max_bytes: 2 * 1024 * 1024,
        };
        let compressed_read = Arc::new(AtomicU64::new(0));
        let reader = CountingSeekReader::new(Cursor::new(cab_bytes), Arc::clone(&compressed_read));
        let mut cabinet = Cabinet::new(reader).unwrap();

        // Read decoy first, then reset compressed_read (exact behavior of NativeCabBackend).
        let mut sink = Vec::new();
        compressed_read.store(0, Ordering::Relaxed);
        let mut decoy_reader = BombGuardReader::new(
            cabinet.read_file("decoy.bin").unwrap(),
            Arc::clone(&compressed_read),
            tight,
        );
        decoy_reader.read_to_end(&mut sink).unwrap();
        assert_eq!(sink.len(), decoy.len());
        drop(decoy_reader);

        // Now read the bomb file with reset counter: must trip the expansion ratio guard.
        compressed_read.store(0, Ordering::Relaxed);
        let mut bomb_reader = BombGuardReader::new(
            cabinet.read_file("bomb.bin").unwrap(),
            Arc::clone(&compressed_read),
            tight,
        );
        let err = bomb_reader.read_to_end(&mut Vec::new()).unwrap_err();
        assert!(
            err.to_string().contains("Decompression bomb detected"),
            "expected bomb error, got: {err}"
        );
    }

    #[test]
    fn solid_folder_budget_allows_single_compressed_and_multi_store_but_delegates_two_compressed() {
        let mut builder = cab::CabinetBuilder::new();
        {
            let store = builder.add_folder(CompressionType::None);
            store.add_file("s1.txt");
            store.add_file("s2.txt");
            store.add_file("s3.txt");
        }
        {
            let mszip = builder.add_folder(CompressionType::MsZip);
            mszip.add_file("c1.txt");
            mszip.add_file("c2.txt");
        }
        let mut writer = builder.build(Cursor::new(Vec::new())).unwrap();
        while let Some(mut w) = writer.next_file().unwrap() {
            w.write_all(b"payload").unwrap();
        }
        let cab_bytes = writer.finish().unwrap().into_inner();
        let cabinet = Cabinet::new(Cursor::new(cab_bytes)).unwrap();

        // Store folder with multiple files always stays native.
        let store_all: HashSet<&str> = ["s1.txt", "s2.txt", "s3.txt"].into_iter().collect();
        assert!(!exceeds_solid_folder_budget(&cabinet, &store_all));

        // Single file selected in a compressed solid folder stays native.
        let one_compressed: HashSet<&str> = ["c1.txt"].into_iter().collect();
        assert!(!exceeds_solid_folder_budget(&cabinet, &one_compressed));

        // Store files + 1 compressed file still stays native.
        let store_plus_one: HashSet<&str> = ["s1.txt", "s2.txt", "c1.txt"].into_iter().collect();
        assert!(!exceeds_solid_folder_budget(&cabinet, &store_plus_one));

        // >= 2 files selected in the same compressed solid folder delegates to 7zz.
        let two_compressed: HashSet<&str> = ["c1.txt", "c2.txt"].into_iter().collect();
        assert!(exceeds_solid_folder_budget(&cabinet, &two_compressed));
    }
}
