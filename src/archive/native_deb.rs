use super::{
    Archive, Entry, Error,
    backend::{
        ArchiveBackend, ArchiveListing, BackendError, BackendKind, BackendResult, ExtractReport,
        ExtractRequest, IntegrityReport, PreviewPayload,
    },
    check,
    listing::{disk_key, is_reparse, normalize, safe_path},
    native_tar::{
        Codec, CountingReader, DEFAULT_BOMB_POLICY, SLOW_CODEC_MAX_PACKED_BYTES,
        apply_safe_unix_permissions, extract_tar_entries_map, format_unix_timestamp,
        list_tar_entries_prefixed, open_guarded_decoder, preview_tar_entry_in_seekable,
        preview_tar_entry_in_stream, read_preview_bounded, report_progress, unexpected_eof_error,
        verify_tar_stream,
    },
    parent,
};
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

const AR_MAGIC: &[u8; 8] = b"!<arch>\n";
const AR_HEADER_SIZE: usize = 60;
const CHUNK_SIZE: usize = 64 * 1024;
const MAX_AR_MEMBERS: usize = 1024;

#[derive(Debug, Clone)]
pub(super) struct ArMember {
    pub(super) name: String,
    pub(super) data_offset: u64,
    pub(super) size: u64,
    pub(super) mtime: Option<u64>,
    pub(super) mode: Option<u32>,
}

#[derive(Debug, Clone)]
pub(super) struct DebTarMember {
    pub(super) prefix: &'static str,
    pub(super) member: ArMember,
    pub(super) codec: Option<Codec>,
}

#[derive(Debug, Clone)]
pub struct DebMeta {
    pub(super) tar_members: Vec<DebTarMember>,
    pub(super) raw_members: Vec<ArMember>,
}

pub(super) fn is_ar_magic(head: &[u8]) -> bool {
    head.starts_with(AR_MAGIC)
}

/// Bounded `Read + Seek` view over `[start, start + len)` of a backing `File`,
/// allowing `tar::Archive` and streaming decoders to read `.deb` members directly by `seek`
/// without copying them to temporary files.
struct SectionReader {
    inner: BufReader<File>,
    start: u64,
    len: u64,
    pos: u64,
}

impl SectionReader {
    fn open(path: &Path, start: u64, len: u64) -> io::Result<Self> {
        let mut file = File::open(path)?;
        file.seek(SeekFrom::Start(start))?;
        Ok(Self {
            inner: BufReader::with_capacity(CHUNK_SIZE, file),
            start,
            len,
            pos: 0,
        })
    }
}

impl Read for SectionReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let remaining = self.len.saturating_sub(self.pos);
        if remaining == 0 {
            return Ok(0);
        }
        let max = (remaining as usize).min(buf.len());
        let n = self.inner.read(&mut buf[..max])?;
        self.pos = self.pos.saturating_add(n as u64);
        Ok(n)
    }
}

impl Seek for SectionReader {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let target: i128 = match pos {
            SeekFrom::Start(offset) => offset as i128,
            SeekFrom::Current(delta) => (self.pos as i128) + (delta as i128),
            SeekFrom::End(delta) => (self.len as i128) + (delta as i128),
        };
        if target < 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid seek to a negative position",
            ));
        }
        let clamped = (target as u64).min(self.len);
        self.inner
            .seek(SeekFrom::Start(self.start.saturating_add(clamped)))?;
        self.pos = clamped;
        Ok(self.pos)
    }
}

/// Parses the `ar` member table of a `.deb` package purely via `seek` without reading member
/// payloads (except an optional GNU `//` long-filename table).
fn parse_ar_members(path: &Path, cancel: &AtomicBool) -> BackendResult<(Vec<ArMember>, u64)> {
    let mut file = File::open(path)?;
    let file_size = file.metadata()?.len();
    if file_size < AR_MAGIC.len() as u64 {
        return Err(BackendError::Fallback);
    }
    let mut magic = [0u8; 8];
    file.read_exact(&mut magic)?;
    if &magic != AR_MAGIC {
        return Err(BackendError::Fallback);
    }

    let mut members = Vec::new();
    let mut gnu_strtab: Option<Vec<u8>> = None;
    let mut offset = AR_MAGIC.len() as u64;

    while offset < file_size {
        check(cancel)?;
        if members.len() >= MAX_AR_MEMBERS {
            return Err(BackendError::Fallback);
        }
        if file_size - offset < AR_HEADER_SIZE as u64 {
            return Err(unexpected_eof_error(
                "Unexpected end of DEB/ar archive (truncated member header).".to_owned(),
            )
            .into());
        }
        file.seek(SeekFrom::Start(offset))?;
        let mut hdr = [0u8; AR_HEADER_SIZE];
        file.read_exact(&mut hdr)?;
        if &hdr[58..60] != b"`\n" {
            return Err(BackendError::Fallback);
        }

        let raw_name = std::str::from_utf8(&hdr[0..16])
            .map_err(|_| BackendError::Fallback)?
            .trim_end_matches(' ');
        let mtime = std::str::from_utf8(&hdr[16..28])
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .filter(|&t| t > 0);
        let mode = std::str::from_utf8(&hdr[40..48])
            .ok()
            .and_then(|s| u32::from_str_radix(s.trim(), 8).ok());
        let raw_size = std::str::from_utf8(&hdr[48..58])
            .map_err(|_| BackendError::Fallback)?
            .trim()
            .parse::<u64>()
            .map_err(|_| BackendError::Fallback)?;

        let payload_start = offset.saturating_add(AR_HEADER_SIZE as u64);
        let payload_end = payload_start
            .checked_add(raw_size)
            .ok_or(BackendError::Fallback)?;
        if payload_end > file_size {
            return Err(unexpected_eof_error(format!(
                "Unexpected end of DEB/ar archive (member {raw_name} truncated)."
            ))
            .into());
        }

        let mut data_offset = payload_start;
        let mut data_size = raw_size;

        // Handle GNU symbol/long-name tables and BSD `#1/<len>` inline filenames.
        let name = if raw_name == "//" {
            if raw_size > 1024 * 1024 {
                return Err(BackendError::Fallback);
            }
            let mut table = vec![0u8; raw_size as usize];
            file.read_exact(&mut table)?;
            gnu_strtab = Some(table);
            offset = payload_end.saturating_add(raw_size & 1);
            continue;
        } else if raw_name == "/" || raw_name == "/SYM64/" {
            offset = payload_end.saturating_add(raw_size & 1);
            continue;
        } else if let Some(len_str) = raw_name.strip_prefix("#1/") {
            let name_len = len_str
                .parse::<usize>()
                .map_err(|_| BackendError::Fallback)?;
            if name_len as u64 > raw_size || name_len > 4096 {
                return Err(BackendError::Fallback);
            }
            let mut name_buf = vec![0u8; name_len];
            file.read_exact(&mut name_buf)?;
            data_offset = payload_start.saturating_add(name_len as u64);
            data_size = raw_size.saturating_sub(name_len as u64);
            String::from_utf8_lossy(&name_buf)
                .trim_end_matches('\0')
                .to_owned()
        } else if let Some(idx_str) = raw_name.strip_prefix('/') {
            let idx = idx_str
                .parse::<usize>()
                .map_err(|_| BackendError::Fallback)?;
            let table = gnu_strtab.as_deref().ok_or(BackendError::Fallback)?;
            if idx >= table.len() {
                return Err(BackendError::Fallback);
            }
            let slice = &table[idx..];
            let end = slice
                .iter()
                .position(|&b| b == b'\n' || b == b'/')
                .unwrap_or(slice.len());
            String::from_utf8_lossy(&slice[..end]).into_owned()
        } else {
            raw_name.trim_end_matches('/').to_owned()
        };

        members.push(ArMember {
            name,
            data_offset,
            size: data_size,
            mtime,
            mode,
        });

        // `ar` aligns every member header to an even byte offset.
        offset = payload_end.saturating_add(raw_size & 1);
    }

    Ok((members, file_size))
}

fn deb_tar_prefix(member_name: &str) -> Option<&'static str> {
    let lower = member_name.to_ascii_lowercase();
    if lower == "control.tar" || lower.starts_with("control.tar.") {
        Some("control")
    } else if lower == "data.tar" || lower.starts_with("data.tar.") {
        Some("data")
    } else {
        None
    }
}

fn probe_member_head(path: &Path, member: &ArMember) -> io::Result<Vec<u8>> {
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(member.data_offset))?;
    let to_read = (member.size as usize).min(512);
    let mut buf = vec![0u8; to_read];
    file.read_exact(&mut buf)?;
    Ok(buf)
}

pub(super) struct NativeDebBackend;

impl NativeDebBackend {
    pub(super) fn new() -> Self {
        Self
    }
}

impl ArchiveBackend for NativeDebBackend {
    fn kind(&self) -> BackendKind {
        BackendKind::NativeDeb
    }

    fn list(
        &self,
        path: &Path,
        _password: Option<&str>,
        progress: Option<&AtomicU8>,
        cancel: &AtomicBool,
    ) -> BackendResult<ArchiveListing> {
        check(cancel)?;
        let (members, file_size) = parse_ar_members(path, cancel)?;
        if members.is_empty() {
            return Err(BackendError::Fallback);
        }

        let mut tar_members = Vec::new();
        let mut raw_members = Vec::new();
        let mut entries = Vec::new();
        let mut hidden = 0usize;
        let compressed_read = Arc::new(AtomicU64::new(0));
        let last_pct = AtomicU8::new(u8::MAX);

        for member in members {
            check(cancel)?;
            if let Some(prefix) = deb_tar_prefix(&member.name) {
                let codec =
                    Codec::from_tar_member_name(&member.name).ok_or(BackendError::Fallback)?;
                if let Some(c) = codec {
                    if matches!(c, Codec::Xz | Codec::Bzip2)
                        && member.size > SLOW_CODEC_MAX_PACKED_BYTES
                    {
                        return Err(BackendError::Fallback);
                    }
                    let head = probe_member_head(path, &member)?;
                    if !c.magic_matches(&head) {
                        return Err(BackendError::Fallback);
                    }
                }

                let section = SectionReader::open(path, member.data_offset, member.size)?;
                let counting = CountingReader::new(section, Arc::clone(&compressed_read));
                let (tar_entries, tar_hidden) = match codec {
                    None => list_tar_entries_prefixed(
                        counting,
                        prefix,
                        "Tar",
                        false,
                        file_size,
                        &compressed_read,
                        progress,
                        &last_pct,
                        cancel,
                    )?,
                    Some(c) => {
                        let decoder = open_guarded_decoder(
                            c,
                            counting,
                            &compressed_read,
                            DEFAULT_BOMB_POLICY,
                        )?;
                        list_tar_entries_prefixed(
                            decoder,
                            prefix,
                            c.method(),
                            true,
                            file_size,
                            &compressed_read,
                            progress,
                            &last_pct,
                            cancel,
                        )?
                    }
                };
                entries.extend(tar_entries);
                hidden += tar_hidden;
                tar_members.push(DebTarMember {
                    prefix,
                    member,
                    codec,
                });
            } else {
                let Some(norm_path) = normalize(&member.name) else {
                    hidden += 1;
                    continue;
                };
                if norm_path.is_empty() {
                    hidden += 1;
                    continue;
                }
                let raw_idx = raw_members.len();
                entries.push(Entry {
                    path: norm_path.clone(),
                    directory: false,
                    size: Some(member.size),
                    packed_size: Some(member.size),
                    modified: member.mtime.map(format_unix_timestamp).unwrap_or_default(),
                    crc: String::new(),
                    method: "ar".to_owned(),
                    mode: format_ar_mode(member.mode),
                    encrypted: false,
                    stored: Some(member.name.clone()),
                    special: false,
                    native_index: Some(raw_idx),
                });
                raw_members.push(member);
            }
        }

        if let Some(p) = progress {
            p.store(100, Ordering::Relaxed);
        }

        Ok(ArchiveListing {
            backend: BackendKind::NativeDeb,
            format: "deb".to_owned(),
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
            deb_meta: Some(Arc::new(DebMeta {
                tar_members,
                raw_members,
            })),
        })
    }

    fn extract(
        &self,
        req: &ExtractRequest<'_>,
        progress: Option<&AtomicU8>,
        cancel: &AtomicBool,
    ) -> BackendResult<ExtractReport> {
        check(cancel)?;
        let meta = req
            .archive
            .deb_meta()
            .ok_or_else(|| Error::new("Missing DEB metadata for extraction."))?;

        // Phase A: validate paths, reject special items / conflicts, pre-create directories,
        // and bucket selected files by raw ar member vs embedded TAR member (`control` / `data`).
        let mut expected_kind: HashMap<&str, bool> = HashMap::with_capacity(req.selected.len());
        let mut dirs_to_create: HashSet<String> = HashSet::new();
        let mut seen_keys: HashSet<String> = HashSet::with_capacity(req.selected.len());
        let mut raw_jobs: Vec<(&ArMember, PathBuf)> = Vec::new();
        let mut tar_files_by_prefix: HashMap<&'static str, HashMap<String, PathBuf>> =
            HashMap::new();
        let mut tar_all_by_prefix: HashMap<&'static str, HashSet<String>> = HashMap::new();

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
                if let Some((prefix, inner)) = split_deb_tar_path(&entry.path) {
                    tar_all_by_prefix
                        .entry(prefix)
                        .or_default()
                        .insert(inner.to_owned());
                }
                continue;
            }

            if entry.method == "ar" {
                let idx = entry.native_index.ok_or_else(|| {
                    Error::new(format!("Missing DEB ar member index: {}", entry.path))
                })?;
                let member = meta.raw_members.get(idx).ok_or_else(|| {
                    Error::new(format!("DEB ar member not found: {}", entry.path))
                })?;
                raw_jobs.push((member, target));
            } else if let Some((prefix, inner)) = split_deb_tar_path(&entry.path) {
                tar_files_by_prefix
                    .entry(prefix)
                    .or_default()
                    .insert(inner.to_owned(), target);
                tar_all_by_prefix
                    .entry(prefix)
                    .or_default()
                    .insert(inner.to_owned());
            } else {
                return Err(
                    Error::new(format!("Unsupported DEB entry path: {}", entry.path)).into(),
                );
            }
        }

        let mut sorted_dirs: Vec<String> = dirs_to_create.into_iter().collect();
        sorted_dirs.sort_unstable();
        for rel_dir in &sorted_dirs {
            check(cancel)?;
            let full = safe_path(req.destination, rel_dir)?;
            if let Ok(m) = fs::symlink_metadata(&full)
                && is_reparse(&m)
            {
                return Err(Error::new(format!("Unexpected file link: {rel_dir}")).into());
            }
            fs::create_dir_all(&full)?;
        }

        let mut total_files = 0usize;
        let mut total_bytes = 0u64;
        let file_size = fs::metadata(&req.archive.payload)?.len();
        let compressed_read = Arc::new(AtomicU64::new(0));
        let last_pct = AtomicU8::new(u8::MAX);

        // Extract direct `ar` members via seek.
        let mut buf = vec![0u8; CHUNK_SIZE];
        for (member, dest_path) in raw_jobs {
            check(cancel)?;
            if let Ok(m) = fs::symlink_metadata(&dest_path)
                && is_reparse(&m)
            {
                return Err(
                    Error::new(format!("Unexpected file link: {}", dest_path.display())).into(),
                );
            }
            let mut section =
                SectionReader::open(&req.archive.payload, member.data_offset, member.size)?;
            let mut out = File::create(&dest_path)?;
            let mut written = 0u64;
            loop {
                check(cancel)?;
                let n = section.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                out.write_all(&buf[..n])?;
                written = written.saturating_add(n as u64);
                compressed_read.fetch_add(n as u64, Ordering::Relaxed);
                report_progress(
                    progress,
                    &last_pct,
                    compressed_read.load(Ordering::Relaxed),
                    file_size,
                );
            }
            if written != member.size {
                drop(out);
                let _ = fs::remove_file(&dest_path);
                return Err(unexpected_eof_error(format!(
                    "Truncated DEB member {} (expected {} bytes, got {written}).",
                    member.name, member.size
                ))
                .into());
            }
            if let Some(secs) = member.mtime
                && let Some(t) = SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(secs))
            {
                let _ = out.set_modified(t);
            }
            drop(out);
            apply_safe_unix_permissions(&dest_path, member.mode);
            total_files += 1;
            total_bytes = total_bytes.saturating_add(written);
        }

        // Extract only the embedded TAR members that have selected files, reusing `native_tar`.
        for tar_member in &meta.tar_members {
            let Some(selected_files) = tar_files_by_prefix.get(tar_member.prefix) else {
                continue;
            };
            if selected_files.is_empty() {
                continue;
            }
            let selected_all = tar_all_by_prefix
                .get(tar_member.prefix)
                .cloned()
                .unwrap_or_default();
            let section = SectionReader::open(
                &req.archive.payload,
                tar_member.member.data_offset,
                tar_member.member.size,
            )?;
            let counting = CountingReader::new(section, Arc::clone(&compressed_read));
            let report = match tar_member.codec {
                None => extract_tar_entries_map(
                    counting,
                    selected_files,
                    &selected_all,
                    false,
                    file_size,
                    &compressed_read,
                    progress,
                    &last_pct,
                    cancel,
                )?,
                Some(codec) => {
                    let decoder = open_guarded_decoder(
                        codec,
                        counting,
                        &compressed_read,
                        DEFAULT_BOMB_POLICY,
                    )?;
                    extract_tar_entries_map(
                        decoder,
                        selected_files,
                        &selected_all,
                        true,
                        file_size,
                        &compressed_read,
                        progress,
                        &last_pct,
                        cancel,
                    )?
                }
            };
            total_files += report.files_extracted;
            total_bytes = total_bytes.saturating_add(report.bytes_written);
        }

        if let Some(p) = progress {
            p.store(100, Ordering::Relaxed);
        }
        Ok(ExtractReport {
            files_extracted: total_files,
            bytes_written: total_bytes,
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
        let meta = archive
            .deb_meta()
            .ok_or_else(|| Error::new("Missing DEB metadata for preview."))?;
        if entry.method == "ar" {
            let idx = entry.native_index.ok_or_else(|| {
                Error::new(format!("Missing DEB ar member index: {}", entry.path))
            })?;
            let member = meta
                .raw_members
                .get(idx)
                .ok_or_else(|| Error::new(format!("DEB ar member not found: {}", entry.path)))?;
            let mut section =
                SectionReader::open(&archive.payload, member.data_offset, member.size)?;
            return read_preview_bounded(&mut section, max_bytes, cancel);
        }

        let (prefix, inner_path) = split_deb_tar_path(&entry.path)
            .ok_or_else(|| Error::new(format!("Unsupported DEB entry path: {}", entry.path)))?;
        let tar_member = meta
            .tar_members
            .iter()
            .find(|m| m.prefix == prefix)
            .ok_or_else(|| Error::new(format!("DEB TAR member not found for {prefix}.")))?;
        let section = SectionReader::open(
            &archive.payload,
            tar_member.member.data_offset,
            tar_member.member.size,
        )?;
        match tar_member.codec {
            None => preview_tar_entry_in_seekable(
                section,
                inner_path,
                entry.native_index,
                max_bytes,
                cancel,
            ),
            Some(codec) => {
                let compressed_read = Arc::new(AtomicU64::new(0));
                let decoder = open_guarded_decoder(
                    codec,
                    CountingReader::new(section, Arc::clone(&compressed_read)),
                    &compressed_read,
                    DEFAULT_BOMB_POLICY,
                )?;
                preview_tar_entry_in_stream(
                    decoder,
                    inner_path,
                    entry.native_index,
                    max_bytes,
                    cancel,
                )
            }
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
        let meta = archive
            .deb_meta()
            .ok_or_else(|| Error::new("Missing DEB metadata for integrity test."))?;
        let file_size = fs::metadata(&archive.payload)?.len();
        let compressed_read = Arc::new(AtomicU64::new(0));
        let last_pct = AtomicU8::new(u8::MAX);
        let mut entries_verified = 0usize;
        let mut bytes_verified = 0u64;

        let mut buf = vec![0u8; CHUNK_SIZE];
        for member in &meta.raw_members {
            check(cancel)?;
            let mut section =
                SectionReader::open(&archive.payload, member.data_offset, member.size)?;
            let mut total = 0u64;
            loop {
                check(cancel)?;
                let n = section.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                total = total.saturating_add(n as u64);
                compressed_read.fetch_add(n as u64, Ordering::Relaxed);
                report_progress(
                    progress,
                    &last_pct,
                    compressed_read.load(Ordering::Relaxed),
                    file_size,
                );
            }
            if total != member.size {
                return Err(unexpected_eof_error(format!(
                    "Truncated DEB member {} (expected {} bytes, got {total}).",
                    member.name, member.size
                ))
                .into());
            }
            entries_verified += 1;
            bytes_verified = bytes_verified.saturating_add(total);
        }

        for tar_member in &meta.tar_members {
            check(cancel)?;
            let section = SectionReader::open(
                &archive.payload,
                tar_member.member.data_offset,
                tar_member.member.size,
            )?;
            let counting = CountingReader::new(section, Arc::clone(&compressed_read));
            let report = match tar_member.codec {
                None => verify_tar_stream(
                    counting,
                    false,
                    file_size,
                    &compressed_read,
                    progress,
                    &last_pct,
                    cancel,
                )?,
                Some(codec) => {
                    let decoder = open_guarded_decoder(
                        codec,
                        counting,
                        &compressed_read,
                        DEFAULT_BOMB_POLICY,
                    )?;
                    verify_tar_stream(
                        decoder,
                        true,
                        file_size,
                        &compressed_read,
                        progress,
                        &last_pct,
                        cancel,
                    )?
                }
            };
            entries_verified += report.entries_verified;
            bytes_verified = bytes_verified.saturating_add(report.bytes_verified);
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

fn split_deb_tar_path(path: &str) -> Option<(&'static str, &str)> {
    if let Some(rest) = path.strip_prefix("control/") {
        Some(("control", rest))
    } else if let Some(rest) = path.strip_prefix("data/") {
        Some(("data", rest))
    } else {
        None
    }
}

fn format_ar_mode(mode: Option<u32>) -> String {
    let Some(bits) = mode else {
        return String::new();
    };
    let mut s = String::with_capacity(10);
    s.push('-');
    for shift in [6, 3, 0] {
        let perm = (bits >> shift) & 0o7;
        s.push(if perm & 4 != 0 { 'r' } else { '-' });
        s.push(if perm & 2 != 0 { 'w' } else { '-' });
        s.push(if perm & 1 != 0 { 'x' } else { '-' });
    }
    s
}
