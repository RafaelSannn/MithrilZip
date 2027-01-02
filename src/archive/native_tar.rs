use super::{
    Archive, Entry, Error, ErrorKind,
    backend::{
        ArchiveBackend, ArchiveListing, BackendError, BackendKind, BackendResult, ExtractReport,
        ExtractRequest, IntegrityReport, PreviewPayload,
    },
    check,
    listing::{disk_key, normalize, safe_path},
    parent,
};
use crc32fast::Hasher as Crc32Hasher;
use flate2::read::MultiGzDecoder;
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{self, BufReader, Read, Seek, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering},
    },
    time::{Duration, SystemTime},
};

const CHUNK_SIZE: usize = 64 * 1024;
const PREVIEW_CHUNK_SIZE: usize = 8 * 1024;
/// Maximum decompressed bytes scanned inside a compressed TAR stream during Quick Preview
/// before falling back cleanly so the UI stays responsive on multi-gigabyte `.tar.gz`/`.tar.zst`.
const TAR_PREVIEW_SCAN_BUDGET: u64 = 128 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Codec {
    Gzip,
    Bzip2,
    Xz,
    Zstd,
    Lz4,
    Brotli,
}

impl Codec {
    /// Human-readable method label shown in listings and error messages.
    pub(super) fn method(self) -> &'static str {
        match self {
            Self::Gzip => "GZip",
            Self::Bzip2 => "BZip2",
            Self::Xz => "XZ",
            Self::Zstd => "Zstd",
            Self::Lz4 => "LZ4",
            Self::Brotli => "Brotli",
        }
    }

    pub(super) fn wrapper(self) -> &'static str {
        match self {
            Self::Gzip => "gzip",
            Self::Bzip2 => "bzip2",
            Self::Xz => "xz",
            Self::Zstd => "zstd",
            Self::Lz4 => "lz4",
            Self::Brotli => "brotli",
        }
    }

    fn standalone_suffix(self) -> &'static str {
        match self {
            Self::Gzip => ".gz",
            Self::Bzip2 => ".bz2",
            Self::Xz => ".xz",
            Self::Zstd => ".zst",
            Self::Lz4 => ".lz4",
            Self::Brotli => ".br",
        }
    }

    pub(super) fn magic_matches(self, head: &[u8]) -> bool {
        match self {
            Self::Gzip => head.starts_with(&[0x1f, 0x8b]),
            Self::Bzip2 => head.starts_with(b"BZh"),
            Self::Xz => head.starts_with(&[0xfd, b'7', b'z', b'X', b'Z', 0x00]),
            Self::Zstd => head.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]),
            Self::Lz4 => head.starts_with(&[0x04, 0x22, 0x4d, 0x18]),
            Self::Brotli => brotli_head_looks_valid(head),
        }
    }

    /// Parses an inner `.tar` or `.tar.<ext>` member name (e.g. `data.tar.xz` inside a `.deb`).
    /// Returns `Some(None)` for plain `.tar`, `Some(Some(codec))` for supported compressed TARs,
    /// and `None` for non-TAR or unsupported compression extensions.
    pub(super) fn from_tar_member_name(name: &str) -> Option<Option<Self>> {
        let lower = name.to_ascii_lowercase();
        if lower.ends_with(".tar") {
            return Some(None);
        }
        [
            (".tar.gz", Self::Gzip),
            (".tar.bz2", Self::Bzip2),
            (".tar.xz", Self::Xz),
            (".tar.zst", Self::Zstd),
            (".tar.lz4", Self::Lz4),
            (".tar.br", Self::Brotli),
        ]
        .into_iter()
        .find(|(suffix, _)| lower.ends_with(suffix))
        .map(|(_, codec)| Some(codec))
    }

    /// Wraps `reader` in the pure-Rust streaming decoder for this codec.
    pub(super) fn decoder<'a, R: Read + 'a>(self, reader: R) -> io::Result<Box<dyn Read + 'a>> {
        Ok(match self {
            Self::Gzip => Box::new(MultiGzDecoder::new(reader)),
            Self::Bzip2 => Box::new(bzip2::read::MultiBzDecoder::new(reader)),
            Self::Xz => Box::new(lzma_rust2::XzReader::new(reader, true)),
            Self::Zstd => Box::new(zstd::stream::read::Decoder::new(reader)?),
            Self::Lz4 => Box::new(lz4_flex::frame::FrameDecoder::new(reader)),
            Self::Brotli => Box::new(brotli::Decompressor::new(reader, CHUNK_SIZE)),
        })
    }
}

/// Brotli (RFC 7932) has no fixed magic header, so routing relies on `.br`/`.tar.br`/`.tbr`
/// extensions combined with a lightweight prefix check: reject empty files and known non-Brotli
/// archive signatures, then probe-decode the leading bytes so invalid streams fall back cleanly.
fn brotli_head_looks_valid(head: &[u8]) -> bool {
    if head.is_empty() {
        return false;
    }
    if head.starts_with(b"PK\x03\x04")
        || head.starts_with(b"PK\x05\x06")
        || head.starts_with(b"7z\xbc\xaf\x27\x1c")
        || head.starts_with(b"Rar!")
        || Codec::Gzip.magic_matches(head)
        || Codec::Bzip2.magic_matches(head)
        || Codec::Xz.magic_matches(head)
        || Codec::Zstd.magic_matches(head)
        || Codec::Lz4.magic_matches(head)
    {
        return false;
    }
    let mut probe = brotli::Decompressor::new(head, 4096);
    let mut scratch = [0u8; 64];
    match probe.read_exact(&mut scratch) {
        Ok(()) => true,
        Err(err) => err.kind() == io::ErrorKind::UnexpectedEof,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TarFlavor {
    PlainTar,
    Tar(Codec),
    Standalone(Codec),
}

/// Packed-size ceiling above which `.xz`/`.bz2` streams are delegated to multi-threaded `7zz`.
/// Benchmarks (48 MiB payload) showed the single-threaded pure-Rust XZ/BZip2 decoders at ~3-4x the
/// wall time of `7zz`, while small archives are faster natively (no process spawn).
pub(super) const SLOW_CODEC_MAX_PACKED_BYTES: u64 = 8 * 1024 * 1024;

/// Configurable guardrail against decompression bombs in pure-Rust streaming decoders.
#[derive(Debug, Clone, Copy)]
pub(super) struct BombPolicy {
    /// Minimum decompressed bytes emitted before enforcing `max_ratio`, avoiding false positives
    /// on small/medium legitimate highly-compressible files (e.g. JSON, SQL, logs).
    pub min_bytes_before_ratio_check: u64,
    /// Maximum allowed `decompressed / compressed` ratio once `min_bytes_before_ratio_check` is met.
    pub max_ratio: u64,
    /// Absolute ceiling on decompressed bytes from a single stream.
    pub max_bytes: u64,
}

/// Production default: allows legitimate multi-GB archives (up to 64 GiB) while aborting
/// anomalous >250:1 expansion bombs once past 64 MiB of output.
pub(super) const DEFAULT_BOMB_POLICY: BombPolicy = BombPolicy {
    min_bytes_before_ratio_check: 64 * 1024 * 1024,
    max_ratio: 250,
    max_bytes: 64 * 1024 * 1024 * 1024,
};

pub(super) struct BombGuardReader<R> {
    inner: R,
    compressed_read: Arc<AtomicU64>,
    decompressed: u64,
    policy: BombPolicy,
}

impl<R> BombGuardReader<R> {
    pub(super) fn new(inner: R, compressed_read: Arc<AtomicU64>, policy: BombPolicy) -> Self {
        Self {
            inner,
            compressed_read,
            decompressed: 0,
            policy,
        }
    }
}

impl<R: Read> Read for BombGuardReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        if n == 0 {
            return Ok(0);
        }
        self.decompressed = self.decompressed.saturating_add(n as u64);
        if self.decompressed > self.policy.max_bytes {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "Decompression bomb detected: output exceeds safety limit ({} bytes)",
                    self.policy.max_bytes
                ),
            ));
        }
        if self.decompressed >= self.policy.min_bytes_before_ratio_check {
            let compressed = self.compressed_read.load(Ordering::Relaxed).max(1);
            let allowed = compressed.saturating_mul(self.policy.max_ratio);
            if self.decompressed > allowed {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "Decompression bomb detected: anomalous expansion ratio ({} bytes out from {} bytes in, max {}:1)",
                        self.decompressed, compressed, self.policy.max_ratio
                    ),
                ));
            }
        }
        Ok(n)
    }
}

/// True when `name` (lowercase file name) is a stream/tar-stream format handled natively, the
/// leading `magic` bytes match that codec, and (for slower pure-Rust codecs) the archive is small
/// enough. Everything else falls back to 7-Zip in `probe_backend`.
pub(super) fn stream_magic_matches(name: &str, magic: &[u8], packed_len: u64) -> bool {
    match detect_flavor(Path::new(name)) {
        Some(TarFlavor::Tar(codec) | TarFlavor::Standalone(codec)) => {
            codec.magic_matches(magic)
                && (!matches!(codec, Codec::Xz | Codec::Bzip2)
                    || packed_len <= SLOW_CODEC_MAX_PACKED_BYTES)
        }
        _ => false,
    }
}

#[derive(Debug)]
pub(super) struct DirectExtractResult {
    pub(super) roots: Vec<PathBuf>,
    pub(super) extracted_files: Vec<PathBuf>,
}

pub(super) struct NativeTarBackend;

impl NativeTarBackend {
    pub(super) fn new() -> Self {
        Self
    }

    pub(super) fn extract_all_direct(
        &self,
        path: &Path,
        destination: &Path,
        progress: Option<&AtomicU8>,
        cancel: &AtomicBool,
    ) -> BackendResult<DirectExtractResult> {
        check(cancel)?;
        let flavor = detect_flavor(path).ok_or(BackendError::Fallback)?;
        let file_size = fs::metadata(path)?.len();
        let compressed_read = Arc::new(AtomicU64::new(0));
        let last_pct = AtomicU8::new(u8::MAX);

        match flavor {
            TarFlavor::Standalone(codec) => extract_standalone_direct(
                path,
                destination,
                codec,
                file_size,
                &compressed_read,
                progress,
                &last_pct,
                cancel,
            ),
            TarFlavor::PlainTar => extract_tar_stream_all(
                destination,
                counting_file(path, &compressed_read)?,
                false,
                file_size,
                &compressed_read,
                progress,
                &last_pct,
                cancel,
            ),
            TarFlavor::Tar(codec) => {
                let decoder = open_guarded_decoder(
                    codec,
                    counting_file(path, &compressed_read)?,
                    &compressed_read,
                    DEFAULT_BOMB_POLICY,
                )?;
                extract_tar_stream_all(
                    destination,
                    decoder,
                    true,
                    file_size,
                    &compressed_read,
                    progress,
                    &last_pct,
                    cancel,
                )
            }
        }
    }
}

fn counting_file(
    path: &Path,
    counter: &Arc<AtomicU64>,
) -> io::Result<CountingReader<BufReader<File>>> {
    Ok(CountingReader::new(
        BufReader::with_capacity(CHUNK_SIZE, File::open(path)?),
        Arc::clone(counter),
    ))
}

fn open_decoder<'a, R: Read + 'a>(codec: Codec, reader: R) -> BackendResult<Box<dyn Read + 'a>> {
    codec
        .decoder(reader)
        .map_err(|e| map_stream_io_error(codec.method(), e))
}

pub(super) fn open_guarded_decoder<'a, R: Read + 'a>(
    codec: Codec,
    reader: R,
    compressed_read: &Arc<AtomicU64>,
    policy: BombPolicy,
) -> BackendResult<Box<dyn Read + 'a>> {
    let raw = open_decoder(codec, reader)?;
    Ok(Box::new(BombGuardReader::new(
        raw,
        Arc::clone(compressed_read),
        policy,
    )))
}

impl ArchiveBackend for NativeTarBackend {
    fn kind(&self) -> BackendKind {
        BackendKind::NativeTar
    }

    fn list(
        &self,
        path: &Path,
        _password: Option<&str>,
        progress: Option<&AtomicU8>,
        cancel: &AtomicBool,
    ) -> BackendResult<ArchiveListing> {
        check(cancel)?;
        let flavor = detect_flavor(path).ok_or(BackendError::Fallback)?;
        let file_size = fs::metadata(path)?.len();
        let compressed_read = Arc::new(AtomicU64::new(0));
        let last_pct = AtomicU8::new(u8::MAX);

        let listing = match flavor {
            TarFlavor::PlainTar => list_plain_tar(path, file_size, progress, &last_pct, cancel)?,
            TarFlavor::Tar(codec) => {
                let decoder = open_guarded_decoder(
                    codec,
                    counting_file(path, &compressed_read)?,
                    &compressed_read,
                    DEFAULT_BOMB_POLICY,
                )?;
                list_tar_stream(
                    path,
                    decoder,
                    Some(codec.wrapper()),
                    codec.method(),
                    file_size,
                    &compressed_read,
                    progress,
                    &last_pct,
                    cancel,
                )?
            }
            TarFlavor::Standalone(codec) => list_standalone(
                path,
                codec,
                file_size,
                &compressed_read,
                progress,
                &last_pct,
                cancel,
            )?,
        };
        if let Some(p) = progress {
            p.store(100, Ordering::Relaxed);
        }
        Ok(listing)
    }

    fn extract(
        &self,
        req: &ExtractRequest<'_>,
        progress: Option<&AtomicU8>,
        cancel: &AtomicBool,
    ) -> BackendResult<ExtractReport> {
        check(cancel)?;
        let flavor = detect_flavor(&req.archive.payload).ok_or(BackendError::Fallback)?;
        let file_size = fs::metadata(&req.archive.payload)?.len();
        let compressed_read = Arc::new(AtomicU64::new(0));
        let last_pct = AtomicU8::new(u8::MAX);

        match flavor {
            TarFlavor::Standalone(codec) => extract_standalone(
                req,
                codec,
                file_size,
                &compressed_read,
                progress,
                &last_pct,
                cancel,
            ),
            TarFlavor::PlainTar => extract_tar_stream(
                req,
                counting_file(&req.archive.payload, &compressed_read)?,
                false,
                file_size,
                &compressed_read,
                progress,
                &last_pct,
                cancel,
            ),
            TarFlavor::Tar(codec) => {
                let decoder = open_guarded_decoder(
                    codec,
                    counting_file(&req.archive.payload, &compressed_read)?,
                    &compressed_read,
                    DEFAULT_BOMB_POLICY,
                )?;
                extract_tar_stream(
                    req,
                    decoder,
                    true,
                    file_size,
                    &compressed_read,
                    progress,
                    &last_pct,
                    cancel,
                )
            }
        }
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
        let flavor = detect_flavor(&archive.payload).ok_or(BackendError::Fallback)?;
        let file = BufReader::with_capacity(CHUNK_SIZE, File::open(&archive.payload)?);
        match flavor {
            TarFlavor::Standalone(codec) => {
                let mut decoder = open_decoder(codec, file)?;
                read_preview_bounded(&mut decoder, max_bytes, cancel)
            }
            TarFlavor::PlainTar => preview_plain_tar(file, entry, max_bytes, cancel),
            TarFlavor::Tar(codec) => {
                preview_tar_stream(open_decoder(codec, file)?, entry, max_bytes, cancel)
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
        let flavor = detect_flavor(&archive.payload).ok_or(BackendError::Fallback)?;
        let file_size = fs::metadata(&archive.payload)?.len();
        let compressed_read = Arc::new(AtomicU64::new(0));
        let last_pct = AtomicU8::new(u8::MAX);
        let reader = counting_file(&archive.payload, &compressed_read)?;

        let report = match flavor {
            TarFlavor::Standalone(codec) => {
                let mut decoder =
                    open_guarded_decoder(codec, reader, &compressed_read, DEFAULT_BOMB_POLICY)?;
                let bytes = drain_counting(
                    &mut decoder,
                    file_size,
                    &compressed_read,
                    progress,
                    &last_pct,
                    cancel,
                )
                .map_err(|e| map_stream_io_error(codec.method(), e))?;
                IntegrityReport {
                    entries_verified: 1,
                    bytes_verified: bytes,
                }
            }
            TarFlavor::PlainTar => verify_tar_stream(
                reader,
                false,
                file_size,
                &compressed_read,
                progress,
                &last_pct,
                cancel,
            )?,
            TarFlavor::Tar(codec) => verify_tar_stream(
                open_guarded_decoder(codec, reader, &compressed_read, DEFAULT_BOMB_POLICY)?,
                true,
                file_size,
                &compressed_read,
                progress,
                &last_pct,
                cancel,
            )?,
        };

        if let Some(p) = progress {
            p.store(100, Ordering::Relaxed);
        }
        Ok(report)
    }
}

fn detect_flavor(path: &Path) -> Option<TarFlavor> {
    let name = path
        .file_name()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    const TAR_STREAMS: [(&str, Codec); 13] = [
        (".tar.gz", Codec::Gzip),
        (".tgz", Codec::Gzip),
        (".tar.bz2", Codec::Bzip2),
        (".tbz2", Codec::Bzip2),
        (".tbz", Codec::Bzip2),
        (".tar.xz", Codec::Xz),
        (".txz", Codec::Xz),
        (".tar.zst", Codec::Zstd),
        (".tzst", Codec::Zstd),
        (".tar.lz4", Codec::Lz4),
        (".tlz4", Codec::Lz4),
        (".tar.br", Codec::Brotli),
        (".tbr", Codec::Brotli),
    ];
    if let Some((_, codec)) = TAR_STREAMS.iter().find(|(s, _)| name.ends_with(s)) {
        return Some(TarFlavor::Tar(*codec));
    }
    if name.ends_with(".tar") {
        return Some(TarFlavor::PlainTar);
    }
    [
        Codec::Gzip,
        Codec::Bzip2,
        Codec::Xz,
        Codec::Zstd,
        Codec::Lz4,
        Codec::Brotli,
    ]
    .into_iter()
    .find(|codec| name.ends_with(codec.standalone_suffix()))
    .map(TarFlavor::Standalone)
}

fn list_plain_tar(
    path: &Path,
    file_size: u64,
    progress: Option<&AtomicU8>,
    last_pct: &AtomicU8,
    cancel: &AtomicBool,
) -> BackendResult<ArchiveListing> {
    let file = BufReader::with_capacity(CHUNK_SIZE, File::open(path)?);
    let mut tar = tar::Archive::new(file);
    let mut entries = Vec::new();
    let mut hidden = 0usize;
    let iter = tar
        .entries_with_seek()
        .map_err(|e| map_stream_io_error("TAR", e))?;
    for (idx, item) in iter.enumerate() {
        if idx.is_multiple_of(512) {
            check(cancel)?;
        }
        let item = item.map_err(|e| map_stream_io_error("TAR", e))?;
        let end_pos = item.raw_file_position().saturating_add(item.size());
        if end_pos > file_size {
            return Err(unexpected_eof_error(
                "Unexpected end of TAR archive (entry payload truncated).".to_owned(),
            )
            .into());
        }
        if idx.is_multiple_of(64) {
            report_progress(progress, last_pct, end_pos, file_size);
        }
        push_tar_entry(&item, idx, "Tar", &mut entries, &mut hidden);
    }

    Ok(ArchiveListing {
        backend: BackendKind::NativeTar,
        format: "tar".to_owned(),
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

#[allow(clippy::too_many_arguments)]
fn list_tar_stream<R: Read>(
    path: &Path,
    reader: R,
    wrapper: Option<&str>,
    method: &str,
    file_size: u64,
    compressed_read: &AtomicU64,
    progress: Option<&AtomicU8>,
    last_pct: &AtomicU8,
    cancel: &AtomicBool,
) -> BackendResult<ArchiveListing> {
    let mut tar = tar::Archive::new(reader);
    let mut entries = Vec::new();
    let mut hidden = 0usize;
    {
        let iter = tar.entries().map_err(|e| map_stream_io_error(method, e))?;
        for (idx, item) in iter.enumerate() {
            if idx.is_multiple_of(256) {
                check(cancel)?;
            }
            let item = item.map_err(|e| map_stream_io_error(method, e))?;
            report_progress(
                progress,
                last_pct,
                compressed_read.load(Ordering::Relaxed),
                file_size,
            );
            push_tar_entry(&item, idx, method, &mut entries, &mut hidden);
        }
    }

    // Drain any trailing compressed bytes so GZIP/ZSTD footer checksums and truncation are verified.
    let mut inner = tar.into_inner();
    drain_to_eof(&mut inner, cancel).map_err(|e| map_stream_io_error(method, e))?;

    Ok(ArchiveListing {
        backend: BackendKind::NativeTar,
        format: "tar".to_owned(),
        entries,
        comment: None,
        encrypted: false,
        headers: false,
        volumes: false,
        hidden,
        payload: path.to_path_buf(),
        wrapper: wrapper.map(str::to_owned),
        temporary: None,
        zip_meta: None,
        sevenz_meta: None,
        iso_meta: None,
        deb_meta: None,
    })
}

fn list_standalone(
    path: &Path,
    codec: Codec,
    packed_size: u64,
    compressed_read: &Arc<AtomicU64>,
    progress: Option<&AtomicU8>,
    last_pct: &AtomicU8,
    cancel: &AtomicBool,
) -> BackendResult<ArchiveListing> {
    let mut decoder = open_guarded_decoder(
        codec,
        counting_file(path, compressed_read)?,
        compressed_read,
        DEFAULT_BOMB_POLICY,
    )?;

    let mut hasher = Crc32Hasher::new();
    let mut size = 0u64;
    let mut buf = [0u8; CHUNK_SIZE];
    loop {
        check(cancel)?;
        let n = decoder
            .read(&mut buf)
            .map_err(|e| map_stream_io_error(codec.method(), e))?;
        if n == 0 {
            break;
        }
        size = size.saturating_add(n as u64);
        hasher.update(&buf[..n]);
        report_progress(
            progress,
            last_pct,
            compressed_read.load(Ordering::Relaxed),
            packed_size,
        );
    }

    let raw_name = standalone_entry_name(path, codec);
    let norm = normalize(&raw_name).unwrap_or_else(|| "data".to_owned());
    let modified = fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map(|d| format_unix_timestamp(d.as_secs()))
        .unwrap_or_default();

    let entry = Entry {
        path: norm.clone(),
        directory: false,
        size: Some(size),
        packed_size: Some(packed_size),
        modified,
        crc: format!("{:08X}", hasher.finalize()),
        method: codec.method().to_owned(),
        mode: String::new(),
        encrypted: false,
        stored: Some(norm),
        special: false,
        native_index: Some(0),
    };

    Ok(ArchiveListing {
        backend: BackendKind::NativeTar,
        format: codec.wrapper().to_owned(),
        entries: vec![entry],
        comment: None,
        encrypted: false,
        headers: false,
        volumes: false,
        hidden: 0,
        payload: path.to_path_buf(),
        wrapper: None,
        temporary: None,
        zip_meta: None,
        sevenz_meta: None,
        iso_meta: None,
        deb_meta: None,
    })
}

fn push_tar_entry<R: Read>(
    item: &tar::Entry<'_, R>,
    idx: usize,
    method: &str,
    entries: &mut Vec<Entry>,
    hidden: &mut usize,
) {
    let header = item.header();
    let entry_type = header.entry_type();

    // Safely skip device nodes (char/block) and FIFOs.
    if entry_type.is_character_special()
        || entry_type.is_block_special()
        || entry_type.is_fifo()
        || entry_type.is_pax_global_extensions()
        || entry_type.is_pax_local_extensions()
        || entry_type.is_gnu_longname()
        || entry_type.is_gnu_longlink()
    {
        return;
    }

    let raw_bytes = item.path_bytes();
    let raw = String::from_utf8_lossy(&raw_bytes);
    let directory = entry_type.is_dir() || raw.ends_with(['/', '\\']);
    let Some(norm_path) = normalize(&raw) else {
        *hidden += 1;
        return;
    };
    if norm_path.is_empty() {
        if !directory {
            *hidden += 1;
        }
        return;
    }

    let is_link = entry_type.is_symlink() || entry_type.is_hard_link();
    let special =
        is_link || !(entry_type.is_file() || entry_type.is_dir() || entry_type.is_contiguous());
    let mode_bits = header.mode().ok();
    let mtime = header.mtime().ok().filter(|&t| t > 0);
    let size = if directory { 0 } else { item.size() };
    let stored = raw.trim_end_matches(['/', '\\']).to_owned();

    entries.push(Entry {
        path: norm_path,
        directory,
        size: Some(size),
        packed_size: None,
        modified: mtime.map(format_unix_timestamp).unwrap_or_default(),
        crc: String::new(),
        method: method.to_owned(),
        mode: format_tar_mode(mode_bits, entry_type),
        encrypted: false,
        stored: Some(stored),
        special,
        native_index: Some(idx),
    });
}

enum TarEntryAction {
    Skip,
    ExtractFile(PathBuf),
}

/// Shared single-pass TAR stream extraction core used by both selective (`extract_tar_stream`)
/// and direct (`extract_tar_stream_all`) extraction. Enforces path normalization, link-escape
/// blocking, truncation checks, metadata restoration, trailer draining, and progress reporting.
#[allow(clippy::too_many_arguments)]
fn stream_extract_tar<R, F>(
    reader: R,
    drain_trailer: bool,
    file_size: u64,
    compressed_read: &AtomicU64,
    progress: Option<&AtomicU8>,
    last_pct: &AtomicU8,
    cancel: &AtomicBool,
    mut on_entry: F,
) -> BackendResult<ExtractReport>
where
    R: Read,
    F: FnMut(&str, tar::EntryType, bool) -> BackendResult<TarEntryAction>,
{
    let mut tar = tar::Archive::new(reader);
    let mut buf = vec![0u8; CHUNK_SIZE];
    let mut files_extracted = 0usize;
    let mut bytes_written = 0u64;

    {
        let iter = tar.entries().map_err(|e| map_stream_io_error("TAR", e))?;
        for item in iter {
            check(cancel)?;
            let mut item = item.map_err(|e| map_stream_io_error("TAR", e))?;
            let entry_type = item.header().entry_type();

            // Safely ignore device nodes, FIFOs, and TAR metadata headers.
            if entry_type.is_character_special()
                || entry_type.is_block_special()
                || entry_type.is_fifo()
                || entry_type.is_pax_global_extensions()
                || entry_type.is_pax_local_extensions()
                || entry_type.is_gnu_longname()
                || entry_type.is_gnu_longlink()
            {
                continue;
            }

            let raw_bytes = item.path_bytes();
            let raw = String::from_utf8_lossy(&raw_bytes).into_owned();
            let is_dir = entry_type.is_dir() || raw.ends_with(['/', '\\']);
            let Some(norm_path) = normalize(&raw) else {
                return Err(Error::new(format!("Unsafe path in TAR archive: {raw}")).into());
            };
            if norm_path.is_empty() {
                if !is_dir {
                    return Err(Error::new(format!("Unsafe path in TAR archive: {raw}")).into());
                }
                continue;
            }

            // Strictly block symlinks and hardlinks whose target escapes the extraction root.
            if (entry_type.is_symlink() || entry_type.is_hard_link())
                && let Some(link_bytes) = item.link_name_bytes()
            {
                let target = String::from_utf8_lossy(&link_bytes);
                if is_link_target_escaping(&norm_path, &target, entry_type.is_hard_link()) {
                    return Err(Error::new(format!(
                        "Blocked unsafe link escaping destination: {norm_path} -> {target}"
                    ))
                    .into());
                }
            }

            let dest_path = match on_entry(&norm_path, entry_type, is_dir)? {
                TarEntryAction::Skip => continue,
                TarEntryAction::ExtractFile(path) => path,
            };

            let mode_bits = item.header().mode().ok();
            let mtime = item
                .header()
                .mtime()
                .ok()
                .filter(|&t| t > 0)
                .and_then(|secs| SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(secs)));

            let declared_size = item.size();
            let mut entry_written = 0u64;
            let mut out = File::create(&dest_path)?;
            loop {
                check(cancel)?;
                let n = match item.read(&mut buf) {
                    Ok(n) => n,
                    Err(e) => {
                        drop(out);
                        let _ = fs::remove_file(&dest_path);
                        return Err(map_stream_io_error("TAR", e));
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
                report_progress(
                    progress,
                    last_pct,
                    compressed_read.load(Ordering::Relaxed),
                    file_size,
                );
            }
            if entry_written != declared_size {
                drop(out);
                let _ = fs::remove_file(&dest_path);
                return Err(unexpected_eof_error(format!(
                    "Truncated TAR entry {norm_path} (expected {declared_size} bytes, got {entry_written})."
                ))
                .into());
            }

            if let Some(t) = mtime {
                let _ = out.set_modified(t);
            }
            drop(out);
            apply_safe_unix_permissions(&dest_path, mode_bits);
            files_extracted += 1;
        }
    }

    if drain_trailer {
        let mut inner = tar.into_inner();
        drain_to_eof(&mut inner, cancel).map_err(|e| map_stream_io_error("TAR", e))?;
    }

    if let Some(p) = progress {
        p.store(100, Ordering::Relaxed);
    }

    Ok(ExtractReport {
        files_extracted,
        bytes_written,
    })
}

#[allow(clippy::too_many_arguments)]
fn extract_tar_stream<R: Read>(
    req: &ExtractRequest<'_>,
    reader: R,
    drain_trailer: bool,
    file_size: u64,
    compressed_read: &AtomicU64,
    progress: Option<&AtomicU8>,
    last_pct: &AtomicU8,
    cancel: &AtomicBool,
) -> BackendResult<ExtractReport> {
    // Phase A: validate selected paths and build lookup map.
    let mut selected_files: HashMap<&str, PathBuf> = HashMap::new();
    let mut dirs_to_create: HashSet<String> = HashSet::new();
    let mut expected_kind: HashMap<&str, bool> = HashMap::with_capacity(req.selected.len());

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
            return Err(
                Error::new(format!("Path is both a file and a folder: {}", entry.path)).into(),
            );
        }
        expected_kind.insert(&entry.path, entry.directory);

        let mut ancestor = parent(&entry.path);
        while !ancestor.is_empty() {
            if expected_kind.get(ancestor) == Some(&false) {
                return Err(
                    Error::new(format!("Path is both a file and a folder: {ancestor}")).into(),
                );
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
            selected_files.insert(&entry.path, target);
        }
    }

    let mut seen_keys = HashSet::with_capacity(expected_kind.len());
    for rel in expected_kind.keys() {
        safe_path(req.destination, rel)?;
        if !seen_keys.insert(disk_key(rel)) {
            return Err(Error::new(format!("Conflicting output path: {rel}")).into());
        }
    }

    let mut sorted_dirs: Vec<String> = dirs_to_create.into_iter().collect();
    sorted_dirs.sort_unstable_by_key(|d| (d.matches('/').count(), d.len()));
    for dir in &sorted_dirs {
        check(cancel)?;
        fs::create_dir_all(safe_path(req.destination, dir)?)?;
    }

    // Phase B: single-pass streaming extraction.
    stream_extract_tar(
        reader,
        drain_trailer,
        file_size,
        compressed_read,
        progress,
        last_pct,
        cancel,
        |norm_path, entry_type, is_dir| {
            if entry_type.is_symlink() || entry_type.is_hard_link() {
                if expected_kind.contains_key(norm_path) {
                    return Err(Error::new(format!(
                        "Links and special items cannot be extracted: {norm_path}"
                    ))
                    .into());
                }
                return Ok(TarEntryAction::Skip);
            }
            if is_dir || !(entry_type.is_file() || entry_type.is_contiguous()) {
                return Ok(TarEntryAction::Skip);
            }
            Ok(match selected_files.get(norm_path) {
                Some(dest_path) => TarEntryAction::ExtractFile(dest_path.clone()),
                None => TarEntryAction::Skip,
            })
        },
    )
}

#[allow(clippy::too_many_arguments)]
fn extract_standalone_to_path(
    archive_path: &Path,
    dest_path: &Path,
    codec: Codec,
    file_size: u64,
    compressed_read: &Arc<AtomicU64>,
    progress: Option<&AtomicU8>,
    last_pct: &AtomicU8,
    cancel: &AtomicBool,
) -> BackendResult<u64> {
    if let Some(dir) = dest_path.parent() {
        fs::create_dir_all(dir)?;
    }

    let mut decoder = open_guarded_decoder(
        codec,
        counting_file(archive_path, compressed_read)?,
        compressed_read,
        DEFAULT_BOMB_POLICY,
    )?;
    let mut out = File::create(dest_path)?;
    let mut buf = vec![0u8; CHUNK_SIZE];
    let mut bytes_written = 0u64;

    loop {
        check(cancel)?;
        let n = match decoder.read(&mut buf) {
            Ok(n) => n,
            Err(e) => {
                drop(out);
                let _ = fs::remove_file(dest_path);
                return Err(map_stream_io_error(codec.method(), e));
            }
        };
        if n == 0 {
            break;
        }
        if let Err(err) = out.write_all(&buf[..n]) {
            drop(out);
            let _ = fs::remove_file(dest_path);
            return Err(err.into());
        }
        bytes_written = bytes_written.saturating_add(n as u64);
        report_progress(
            progress,
            last_pct,
            compressed_read.load(Ordering::Relaxed),
            file_size,
        );
    }

    if let Some(p) = progress {
        p.store(100, Ordering::Relaxed);
    }

    Ok(bytes_written)
}

fn extract_standalone(
    req: &ExtractRequest<'_>,
    codec: Codec,
    file_size: u64,
    compressed_read: &Arc<AtomicU64>,
    progress: Option<&AtomicU8>,
    last_pct: &AtomicU8,
    cancel: &AtomicBool,
) -> BackendResult<ExtractReport> {
    let Some(entry) = req.selected.iter().copied().find(|e| !e.directory) else {
        return Ok(ExtractReport::default());
    };
    let dest_path = safe_path(req.destination, &entry.path)?;
    let bytes_written = extract_standalone_to_path(
        &req.archive.payload,
        &dest_path,
        codec,
        file_size,
        compressed_read,
        progress,
        last_pct,
        cancel,
    )?;

    Ok(ExtractReport {
        files_extracted: 1,
        bytes_written,
    })
}

#[allow(clippy::too_many_arguments)]
fn extract_tar_stream_all<R: Read>(
    destination: &Path,
    reader: R,
    drain_trailer: bool,
    file_size: u64,
    compressed_read: &AtomicU64,
    progress: Option<&AtomicU8>,
    last_pct: &AtomicU8,
    cancel: &AtomicBool,
) -> BackendResult<DirectExtractResult> {
    let mut seen_kind: HashMap<String, bool> = HashMap::new();
    let mut seen_keys: HashMap<String, String> = HashMap::new();
    let mut explicit_entries: HashSet<String> = HashSet::new();
    let mut root_names: HashSet<String> = HashSet::new();
    let mut roots: Vec<PathBuf> = Vec::new();
    let mut extracted_files: Vec<PathBuf> = Vec::new();

    stream_extract_tar(
        reader,
        drain_trailer,
        file_size,
        compressed_read,
        progress,
        last_pct,
        cancel,
        |norm_path, entry_type, is_dir| {
            // Strictly block symlinks, hardlinks, and other special items.
            if entry_type.is_symlink()
                || entry_type.is_hard_link()
                || !(is_dir || entry_type.is_file() || entry_type.is_contiguous())
            {
                return Err(Error::new(format!(
                    "Links and special items cannot be extracted: {norm_path}"
                ))
                .into());
            }

            let dest_path = safe_path(destination, norm_path)?;

            // On-the-fly file/folder conflict, duplicate, and case-insensitive collision checks.
            if let Some(&prev_is_dir) = seen_kind.get(norm_path) {
                if prev_is_dir != is_dir {
                    return Err(Error::new(format!(
                        "Path is both a file and a folder: {norm_path}"
                    ))
                    .into());
                }
            } else {
                let key = disk_key(norm_path);
                if seen_keys.contains_key(&key) {
                    return Err(Error::new(format!("Conflicting output path: {norm_path}")).into());
                }
                seen_keys.insert(key, norm_path.to_owned());
                seen_kind.insert(norm_path.to_owned(), is_dir);
            }
            if !explicit_entries.insert(norm_path.to_owned()) {
                return Err(Error::new(format!("Duplicate archive entry: {norm_path}")).into());
            }

            let mut ancestor = parent(norm_path);
            while !ancestor.is_empty() {
                if let Some(&prev_is_dir) = seen_kind.get(ancestor) {
                    if !prev_is_dir {
                        return Err(Error::new(format!(
                            "Path is both a file and a folder: {ancestor}"
                        ))
                        .into());
                    }
                    break;
                }
                let key = disk_key(ancestor);
                if seen_keys.contains_key(&key) {
                    return Err(Error::new(format!("Conflicting output path: {ancestor}")).into());
                }
                seen_keys.insert(key, ancestor.to_owned());
                seen_kind.insert(ancestor.to_owned(), true);
                ancestor = parent(ancestor);
            }

            let root_name = norm_path.split('/').next().unwrap_or(norm_path);
            if root_names.insert(root_name.to_owned()) {
                roots.push(safe_path(destination, root_name)?);
            }

            if is_dir {
                fs::create_dir_all(&dest_path)?;
                report_progress(
                    progress,
                    last_pct,
                    compressed_read.load(Ordering::Relaxed),
                    file_size,
                );
                return Ok(TarEntryAction::Skip);
            }

            if let Some(dir) = dest_path.parent() {
                fs::create_dir_all(dir)?;
            }
            extracted_files.push(dest_path.clone());
            Ok(TarEntryAction::ExtractFile(dest_path))
        },
    )?;

    Ok(DirectExtractResult {
        roots,
        extracted_files,
    })
}

#[allow(clippy::too_many_arguments)]
fn extract_standalone_direct(
    path: &Path,
    destination: &Path,
    codec: Codec,
    file_size: u64,
    compressed_read: &Arc<AtomicU64>,
    progress: Option<&AtomicU8>,
    last_pct: &AtomicU8,
    cancel: &AtomicBool,
) -> BackendResult<DirectExtractResult> {
    let raw_name = standalone_entry_name(path, codec);
    let norm = normalize(&raw_name).unwrap_or_else(|| "data".to_owned());
    let dest_path = safe_path(destination, &norm)?;
    extract_standalone_to_path(
        path,
        &dest_path,
        codec,
        file_size,
        compressed_read,
        progress,
        last_pct,
        cancel,
    )?;

    Ok(DirectExtractResult {
        roots: vec![dest_path.clone()],
        extracted_files: vec![dest_path],
    })
}

fn preview_plain_tar<R: Read + Seek>(
    reader: R,
    target: &Entry,
    max_bytes: usize,
    cancel: &AtomicBool,
) -> BackendResult<PreviewPayload> {
    let mut tar = tar::Archive::new(reader);
    let iter = tar
        .entries_with_seek()
        .map_err(|e| map_stream_io_error("TAR", e))?;
    for (idx, item) in iter.enumerate() {
        if idx.is_multiple_of(256) {
            check(cancel)?;
        }
        let mut item = item.map_err(|e| map_stream_io_error("TAR", e))?;
        if matches_tar_target(&item, idx, target) {
            return read_preview_bounded(&mut item, max_bytes, cancel);
        }
    }
    Err(Error::new(format!("Entry not found in TAR archive: {}", target.path)).into())
}

fn preview_tar_stream<R: Read>(
    reader: R,
    target: &Entry,
    max_bytes: usize,
    cancel: &AtomicBool,
) -> BackendResult<PreviewPayload> {
    let mut tar = tar::Archive::new(reader);
    let iter = tar.entries().map_err(|e| map_stream_io_error("TAR", e))?;
    let mut scanned_bytes = 0u64;

    for (idx, item) in iter.enumerate() {
        check(cancel)?;
        let mut item = item.map_err(|e| map_stream_io_error("TAR", e))?;
        if matches_tar_target(&item, idx, target) {
            return read_preview_bounded(&mut item, max_bytes, cancel);
        }
        scanned_bytes = scanned_bytes.saturating_add(item.size().saturating_add(512));
        if scanned_bytes > TAR_PREVIEW_SCAN_BUDGET {
            return Err(Error::new(
                "Entry is beyond the quick preview scan limit for compressed TAR streams.",
            )
            .into());
        }
    }

    Err(Error::new(format!("Entry not found in TAR archive: {}", target.path)).into())
}

/// Reusable TAR listing core for embedded TAR streams (e.g. `control.tar.*` / `data.tar.*`
/// inside `.deb`). Prefixes every normalized entry path with `prefix` (when non-empty).
#[allow(clippy::too_many_arguments)]
pub(super) fn list_tar_entries_prefixed<R: Read>(
    reader: R,
    prefix: &str,
    method: &str,
    drain_trailer: bool,
    file_size: u64,
    compressed_read: &AtomicU64,
    progress: Option<&AtomicU8>,
    last_pct: &AtomicU8,
    cancel: &AtomicBool,
) -> BackendResult<(Vec<Entry>, usize)> {
    let mut tar = tar::Archive::new(reader);
    let mut entries = Vec::new();
    let mut hidden = 0usize;
    {
        let iter = tar.entries().map_err(|e| map_stream_io_error(method, e))?;
        for (idx, item) in iter.enumerate() {
            if idx.is_multiple_of(256) {
                check(cancel)?;
            }
            let item = item.map_err(|e| map_stream_io_error(method, e))?;
            report_progress(
                progress,
                last_pct,
                compressed_read.load(Ordering::Relaxed),
                file_size,
            );
            let before = entries.len();
            push_tar_entry(&item, idx, method, &mut entries, &mut hidden);
            if !prefix.is_empty() && entries.len() > before {
                let entry = &mut entries[before];
                entry.path = format!("{prefix}/{}", entry.path);
            }
        }
    }

    if drain_trailer {
        let mut inner = tar.into_inner();
        drain_to_eof(&mut inner, cancel).map_err(|e| map_stream_io_error(method, e))?;
    }

    Ok((entries, hidden))
}

/// Reusable TAR extraction core for embedded TAR streams (e.g. `.deb`).
/// `selected_files` maps inner normalized TAR paths (without the container prefix) to target
/// filesystem paths; `selected_all` tracks every inner path (files + dirs) to reject links.
#[allow(clippy::too_many_arguments)]
pub(super) fn extract_tar_entries_map<R: Read>(
    reader: R,
    selected_files: &HashMap<String, PathBuf>,
    selected_all: &HashSet<String>,
    drain_trailer: bool,
    file_size: u64,
    compressed_read: &AtomicU64,
    progress: Option<&AtomicU8>,
    last_pct: &AtomicU8,
    cancel: &AtomicBool,
) -> BackendResult<ExtractReport> {
    stream_extract_tar(
        reader,
        drain_trailer,
        file_size,
        compressed_read,
        progress,
        last_pct,
        cancel,
        |norm_path, entry_type, is_dir| {
            if entry_type.is_symlink() || entry_type.is_hard_link() {
                if selected_all.contains(norm_path) {
                    return Err(Error::new(format!(
                        "Links and special items cannot be extracted: {norm_path}"
                    ))
                    .into());
                }
                return Ok(TarEntryAction::Skip);
            }
            if is_dir || !(entry_type.is_file() || entry_type.is_contiguous()) {
                return Ok(TarEntryAction::Skip);
            }
            Ok(match selected_files.get(norm_path) {
                Some(dest_path) => TarEntryAction::ExtractFile(dest_path.clone()),
                None => TarEntryAction::Skip,
            })
        },
    )
}

pub(super) fn preview_tar_entry_in_seekable<R: Read + Seek>(
    reader: R,
    inner_path: &str,
    inner_index: Option<usize>,
    max_bytes: usize,
    cancel: &AtomicBool,
) -> BackendResult<PreviewPayload> {
    let mut tar = tar::Archive::new(reader);
    let iter = tar
        .entries_with_seek()
        .map_err(|e| map_stream_io_error("TAR", e))?;
    for (idx, item) in iter.enumerate() {
        if idx.is_multiple_of(256) {
            check(cancel)?;
        }
        let mut item = item.map_err(|e| map_stream_io_error("TAR", e))?;
        if matches_tar_target_by_path(&item, idx, inner_path, inner_index) {
            return read_preview_bounded(&mut item, max_bytes, cancel);
        }
    }
    Err(Error::new(format!("Entry not found in TAR archive: {inner_path}")).into())
}

pub(super) fn preview_tar_entry_in_stream<R: Read>(
    reader: R,
    inner_path: &str,
    inner_index: Option<usize>,
    max_bytes: usize,
    cancel: &AtomicBool,
) -> BackendResult<PreviewPayload> {
    let mut tar = tar::Archive::new(reader);
    let iter = tar.entries().map_err(|e| map_stream_io_error("TAR", e))?;
    let mut scanned_bytes = 0u64;

    for (idx, item) in iter.enumerate() {
        check(cancel)?;
        let mut item = item.map_err(|e| map_stream_io_error("TAR", e))?;
        if matches_tar_target_by_path(&item, idx, inner_path, inner_index) {
            return read_preview_bounded(&mut item, max_bytes, cancel);
        }
        scanned_bytes = scanned_bytes.saturating_add(item.size().saturating_add(512));
        if scanned_bytes > TAR_PREVIEW_SCAN_BUDGET {
            return Err(Error::new(
                "Entry is beyond the quick preview scan limit for compressed TAR streams.",
            )
            .into());
        }
    }

    Err(Error::new(format!("Entry not found in TAR archive: {inner_path}")).into())
}

fn matches_tar_target_by_path<R: Read>(
    item: &tar::Entry<'_, R>,
    idx: usize,
    inner_path: &str,
    inner_index: Option<usize>,
) -> bool {
    if inner_index == Some(idx) {
        return true;
    }
    let raw_bytes = item.path_bytes();
    let raw = String::from_utf8_lossy(&raw_bytes);
    normalize(&raw).is_some_and(|p| p == inner_path)
}

pub(super) fn verify_tar_stream<R: Read>(
    reader: R,
    drain_trailer: bool,
    file_size: u64,
    compressed_read: &AtomicU64,
    progress: Option<&AtomicU8>,
    last_pct: &AtomicU8,
    cancel: &AtomicBool,
) -> BackendResult<IntegrityReport> {
    let mut tar = tar::Archive::new(reader);
    let mut buf = vec![0u8; CHUNK_SIZE];
    let mut entries_verified = 0usize;
    let mut bytes_verified = 0u64;

    {
        let iter = tar.entries().map_err(|e| map_stream_io_error("TAR", e))?;
        for item in iter {
            check(cancel)?;
            let mut item = item.map_err(|e| map_stream_io_error("TAR", e))?;
            let entry_type = item.header().entry_type();
            if entry_type.is_file() || entry_type.is_contiguous() {
                let declared = item.size();
                let mut read_total = 0u64;
                loop {
                    check(cancel)?;
                    let n = item
                        .read(&mut buf)
                        .map_err(|e| map_stream_io_error("TAR", e))?;
                    if n == 0 {
                        break;
                    }
                    read_total = read_total.saturating_add(n as u64);
                    bytes_verified = bytes_verified.saturating_add(n as u64);
                    report_progress(
                        progress,
                        last_pct,
                        compressed_read.load(Ordering::Relaxed),
                        file_size,
                    );
                }
                if read_total != declared {
                    return Err(unexpected_eof_error(format!(
                        "Truncated TAR entry (expected {declared} bytes, got {read_total})."
                    ))
                    .into());
                }
                entries_verified += 1;
            }
        }
    }

    if drain_trailer {
        let mut inner = tar.into_inner();
        drain_to_eof(&mut inner, cancel).map_err(|e| map_stream_io_error("TAR", e))?;
    }

    Ok(IntegrityReport {
        entries_verified,
        bytes_verified,
    })
}

fn matches_tar_target<R: Read>(item: &tar::Entry<'_, R>, idx: usize, target: &Entry) -> bool {
    if target.native_index == Some(idx) {
        return true;
    }
    let raw_bytes = item.path_bytes();
    let raw = String::from_utf8_lossy(&raw_bytes);
    normalize(&raw).is_some_and(|p| p == target.path)
}

pub(super) fn read_preview_bounded(
    input: &mut impl Read,
    max_bytes: usize,
    cancel: &AtomicBool,
) -> BackendResult<PreviewPayload> {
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
        let n = input
            .read(&mut buf[..to_read])
            .map_err(|e| map_stream_io_error("TAR", e))?;
        if n == 0 {
            break;
        }
        data.extend_from_slice(&buf[..n]);
        if data.len() > max_bytes {
            data.truncate(max_bytes);
            truncated = true;
            break;
        }
    }

    Ok(PreviewPayload { data, truncated })
}

fn drain_to_eof(reader: &mut impl Read, cancel: &AtomicBool) -> io::Result<()> {
    let mut buf = [0u8; CHUNK_SIZE];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "canceled"));
        }
        let n = reader.read(&mut buf)?;
        if n == 0 {
            return Ok(());
        }
    }
}

fn drain_counting(
    reader: &mut impl Read,
    file_size: u64,
    compressed_read: &AtomicU64,
    progress: Option<&AtomicU8>,
    last_pct: &AtomicU8,
    cancel: &AtomicBool,
) -> io::Result<u64> {
    let mut buf = [0u8; CHUNK_SIZE];
    let mut total = 0u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "canceled"));
        }
        let n = reader.read(&mut buf)?;
        if n == 0 {
            return Ok(total);
        }
        total = total.saturating_add(n as u64);
        report_progress(
            progress,
            last_pct,
            compressed_read.load(Ordering::Relaxed),
            file_size,
        );
    }
}

/// Checks whether a TAR symlink or hardlink target resolves outside the extraction root.
/// Hardlinks resolve relative to the archive root; symlinks resolve relative to their parent folder.
pub(super) fn is_link_target_escaping(
    entry_rel_path: &str,
    link_target: &str,
    is_hard_link: bool,
) -> bool {
    if link_target.is_empty()
        || link_target.starts_with(['/', '\\'])
        || link_target.chars().any(char::is_control)
    {
        return true;
    }
    let bytes = link_target.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return true;
    }
    let mut depth: isize = if is_hard_link {
        0
    } else {
        entry_rel_path
            .rsplit_once('/')
            .map(|(dir, _)| dir.split('/').filter(|p| !p.is_empty()).count() as isize)
            .unwrap_or(0)
    };
    for part in link_target.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                depth -= 1;
                if depth < 0 {
                    return true;
                }
            }
            _ => depth += 1,
        }
    }
    false
}

fn standalone_entry_name(path: &Path, codec: Codec) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let lower = name.to_ascii_lowercase();
    if let Some(stripped) = lower.strip_suffix(codec.standalone_suffix()) {
        let keep = stripped.len();
        if keep > 0 {
            return name[..keep].to_owned();
        }
    }
    format!("{name}~")
}

fn map_stream_io_error(format: &str, err: io::Error) -> BackendError {
    if err.kind() == io::ErrorKind::Interrupted && err.to_string() == "canceled" {
        return BackendError::Fatal(Error {
            detail: String::new(),
            needs_password: false,
            canceled: true,
            kind: ErrorKind::Generic,
        });
    }
    if err.kind() == io::ErrorKind::UnexpectedEof {
        return BackendError::Fatal(unexpected_eof_error(format!(
            "Unexpected end of {format} archive: {err}"
        )));
    }
    BackendError::Fatal(Error::new(format!("{format} archive error: {err}")))
}

pub(super) fn unexpected_eof_error(detail: String) -> Error {
    Error {
        detail,
        needs_password: false,
        canceled: false,
        kind: ErrorKind::UnexpectedEndOfArchive,
    }
}

pub(super) struct CountingReader<R> {
    inner: R,
    counter: Arc<AtomicU64>,
}

impl<R> CountingReader<R> {
    pub(super) fn new(inner: R, counter: Arc<AtomicU64>) -> Self {
        Self { inner, counter }
    }
}

impl<R: Read> Read for CountingReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.counter.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }
}

#[inline]
pub(super) fn report_progress(
    progress: Option<&AtomicU8>,
    last_pct: &AtomicU8,
    done: u64,
    total: u64,
) {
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

pub(super) fn format_unix_timestamp(secs: u64) -> String {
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

fn format_tar_mode(mode: Option<u32>, entry_type: tar::EntryType) -> String {
    let kind = if entry_type.is_dir() {
        'd'
    } else if entry_type.is_symlink() {
        'l'
    } else if entry_type.is_hard_link() {
        'h'
    } else {
        '-'
    };
    let Some(bits) = mode else {
        return String::new();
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

#[cfg(unix)]
pub(super) fn apply_safe_unix_permissions(path: &Path, unix_mode: Option<u32>) {
    use std::os::unix::fs::PermissionsExt;
    if let Some(mode) = unix_mode {
        let safe = mode & 0o777;
        if safe != 0 {
            let _ = fs::set_permissions(path, fs::Permissions::from_mode(safe));
        }
    }
}

#[cfg(not(unix))]
pub(super) fn apply_safe_unix_permissions(_path: &Path, _unix_mode: Option<u32>) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_escape_detector_blocks_absolute_and_parent_traversal() {
        assert!(is_link_target_escaping("out", "/tmp", false));
        assert!(is_link_target_escaping(
            "a/b/link",
            "../../../etc/passwd",
            false
        ));
        assert!(is_link_target_escaping("link", "..", false));
        assert!(is_link_target_escaping(
            "link",
            r"C:\Windows\System32",
            false
        ));
        assert!(!is_link_target_escaping("a/b/link", "../c.txt", false));
        assert!(!is_link_target_escaping("a/link", "sibling.txt", false));
        // Hardlinks resolve from archive root, so `../` escapes even from nested folders.
        assert!(is_link_target_escaping("a/b/hlink", "../outside.txt", true));
        assert!(!is_link_target_escaping("a/b/hlink", "a/target.txt", true));
    }

    #[test]
    fn stream_routing_requires_magic_and_delegates_large_xz_bz2_to_sevenzip() {
        let xz = [0xfd, b'7', b'z', b'X', b'Z', 0x00];
        let small = SLOW_CODEC_MAX_PACKED_BYTES;
        let large = SLOW_CODEC_MAX_PACKED_BYTES + 1;
        assert!(stream_magic_matches("a.xz", &xz, small));
        assert!(stream_magic_matches("a.tar.xz", &xz, small));
        assert!(!stream_magic_matches("a.xz", &xz, large));
        assert!(!stream_magic_matches("a.txz", &xz, large));
        assert!(stream_magic_matches("a.bz2", b"BZh9", small));
        assert!(!stream_magic_matches("a.tar.bz2", b"BZh9", large));
        // Gzip/Zstd stay native at any size; mismatched magic never routes natively.
        assert!(stream_magic_matches("a.gz", &[0x1f, 0x8b], u64::MAX));
        assert!(stream_magic_matches(
            "a.tar.zst",
            &[0x28, 0xb5, 0x2f, 0xfd],
            u64::MAX
        ));
        assert!(!stream_magic_matches("a.bz2", &[0x1f, 0x8b], small));
        assert!(!stream_magic_matches("a.zip", &[0x1f, 0x8b], small));

        // LZ4 requires frame magic `04 22 4D 18` and stays native at any size.
        let lz4_magic = [0x04, 0x22, 0x4d, 0x18, 0x60, 0x40];
        assert!(stream_magic_matches("a.lz4", &lz4_magic, u64::MAX));
        assert!(stream_magic_matches("a.tar.lz4", &lz4_magic, u64::MAX));
        assert!(stream_magic_matches("a.tlz4", &lz4_magic, u64::MAX));
        assert!(!stream_magic_matches("a.lz4", b"not-lz4", small));
        assert!(!stream_magic_matches("a.txt", &lz4_magic, small));

        // Brotli requires `.br`/`.tar.br`/`.tbr` + valid prefix (no false positives on empty/other formats).
        let br_sample = encode_brotli(b"hello brotli routing");
        assert!(stream_magic_matches("a.br", &br_sample, u64::MAX));
        assert!(stream_magic_matches("a.tar.br", &br_sample, u64::MAX));
        assert!(stream_magic_matches("a.tbr", &br_sample, u64::MAX));
        assert!(!stream_magic_matches("a.txt", &br_sample, small));
        assert!(!stream_magic_matches("a.br", &[], small));
        assert!(!stream_magic_matches("a.br", b"PK\x03\x04rest", small));
        assert!(!stream_magic_matches(
            "a.br",
            &[0x1f, 0x8b, 0x08, 0x00],
            small
        ));
    }

    #[test]
    fn bomb_guard_blocks_anomalous_ratio_and_allows_normal_streams() {
        use flate2::{Compression, write::GzEncoder};

        // 1. Compress 512 KiB of zeros (~600 bytes packed -> >800:1 ratio) and ensure guard trips.
        let mut bomb_enc = GzEncoder::new(Vec::new(), Compression::best());
        bomb_enc.write_all(&vec![0u8; 512 * 1024]).unwrap();
        let bomb_gz = bomb_enc.finish().unwrap();
        assert!(bomb_gz.len() < 2048);

        let tight_policy = BombPolicy {
            min_bytes_before_ratio_check: 64 * 1024,
            max_ratio: 50,
            max_bytes: 2 * 1024 * 1024,
        };
        let counter = Arc::new(AtomicU64::new(0));
        let counting = CountingReader::new(io::Cursor::new(bomb_gz), Arc::clone(&counter));
        let mut guarded =
            open_guarded_decoder(Codec::Gzip, counting, &counter, tight_policy).unwrap();
        let mut sink = Vec::new();
        let err = guarded.read_to_end(&mut sink).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert!(
            err.to_string().contains("Decompression bomb detected"),
            "unexpected error: {err}"
        );

        // 2. Normal incompressible-ish payload stays well under ratio limit and succeeds.
        let normal_payload: Vec<u8> = (0u32..32_768)
            .map(|i| ((i.wrapping_mul(2_654_435_761)) >> 24) as u8)
            .collect();
        let mut normal_enc = GzEncoder::new(Vec::new(), Compression::fast());
        normal_enc.write_all(&normal_payload).unwrap();
        let normal_gz = normal_enc.finish().unwrap();

        let counter2 = Arc::new(AtomicU64::new(0));
        let counting2 = CountingReader::new(io::Cursor::new(normal_gz), Arc::clone(&counter2));
        let mut guarded2 =
            open_guarded_decoder(Codec::Gzip, counting2, &counter2, tight_policy).unwrap();
        let mut out = Vec::new();
        guarded2.read_to_end(&mut out).unwrap();
        assert_eq!(out, normal_payload);
    }

    #[test]
    fn unix_timestamp_formats_epoch_and_modern_dates() {
        assert_eq!(format_unix_timestamp(0), "1970-01-01 00:00:00");
        assert_eq!(format_unix_timestamp(1_700_000_000), "2023-11-14 22:13:20");
    }

    fn append_raw_tar_entry(
        out: &mut Vec<u8>,
        path: &str,
        entry_type: tar::EntryType,
        link_target: Option<&str>,
        data: &[u8],
    ) {
        let mut header = tar::Header::new_ustar();
        header.set_entry_type(entry_type);
        header.set_size(data.len() as u64);
        header.set_mode(if entry_type.is_dir() { 0o755 } else { 0o644 });
        header.set_mtime(1_700_000_000);
        let raw = header.as_mut_bytes();
        let path_bytes = path.as_bytes();
        assert!(path_bytes.len() <= 100);
        raw[..path_bytes.len()].copy_from_slice(path_bytes);
        if let Some(target) = link_target {
            let link_bytes = target.as_bytes();
            assert!(link_bytes.len() <= 100);
            raw[157..157 + link_bytes.len()].copy_from_slice(link_bytes);
        }
        header.set_cksum();
        out.extend_from_slice(header.as_bytes());
        out.extend_from_slice(data);
        let rem = data.len() % 512;
        if rem != 0 {
            out.extend(std::iter::repeat_n(0u8, 512 - rem));
        }
    }

    fn finish_raw_tar_zst(raw_tar: &[u8]) -> Vec<u8> {
        let mut full = raw_tar.to_vec();
        full.extend(std::iter::repeat_n(0u8, 1024));
        zstd::stream::encode_all(io::Cursor::new(full), 3).unwrap()
    }

    fn encode_lz4(data: &[u8]) -> Vec<u8> {
        let mut enc = lz4_flex::frame::FrameEncoder::new(Vec::new());
        enc.write_all(data).unwrap();
        enc.finish().unwrap()
    }

    fn finish_raw_tar_lz4(raw_tar: &[u8]) -> Vec<u8> {
        let mut full = raw_tar.to_vec();
        full.extend(std::iter::repeat_n(0u8, 1024));
        encode_lz4(&full)
    }

    fn encode_brotli(data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut enc = brotli::CompressorWriter::new(&mut out, 4096, 5, 22);
            enc.write_all(data).unwrap();
            enc.flush().unwrap();
        }
        out
    }

    fn finish_raw_tar_br(raw_tar: &[u8]) -> Vec<u8> {
        let mut full = raw_tar.to_vec();
        full.extend(std::iter::repeat_n(0u8, 1024));
        encode_brotli(&full)
    }

    #[test]
    fn single_pass_tar_zst_and_standalone_extract_direct() {
        let work = tempfile::tempdir().unwrap();
        let mut raw_tar = Vec::new();
        append_raw_tar_entry(&mut raw_tar, "pkg/", tar::EntryType::Directory, None, &[]);
        append_raw_tar_entry(
            &mut raw_tar,
            "pkg/hello.txt",
            tar::EntryType::Regular,
            None,
            b"hello single-pass",
        );
        append_raw_tar_entry(
            &mut raw_tar,
            "pkg/sub/data.bin",
            tar::EntryType::Regular,
            None,
            b"\x01\x02\x03\x04",
        );
        append_raw_tar_entry(
            &mut raw_tar,
            "README.md",
            tar::EntryType::Regular,
            None,
            b"# MithrilZip\n",
        );
        let archive_path = work.path().join("sample.tar.zst");
        fs::write(&archive_path, finish_raw_tar_zst(&raw_tar)).unwrap();

        let dest = work.path().join("out");
        fs::create_dir(&dest).unwrap();
        let cancel = AtomicBool::new(false);
        let progress = Arc::new(AtomicU8::new(0));
        let engine = super::super::Engine::new(PathBuf::from("nonexistent-7zz"))
            .with_extract_progress(progress.clone());

        let roots = engine
            .extract_direct(&archive_path, &dest, None, &cancel)
            .expect("single-pass tar.zst extraction should succeed without 7zz");
        assert_eq!(progress.load(Ordering::Relaxed), 100);
        assert_eq!(roots, vec![dest.join("pkg"), dest.join("README.md")]);
        assert_eq!(
            fs::read(dest.join("pkg/hello.txt")).unwrap(),
            b"hello single-pass"
        );
        assert_eq!(
            fs::read(dest.join("pkg/sub/data.bin")).unwrap(),
            b"\x01\x02\x03\x04"
        );
        assert_eq!(fs::read(dest.join("README.md")).unwrap(), b"# MithrilZip\n");

        // Non-empty destination must be rejected.
        let err = engine
            .extract_direct(&archive_path, &dest, None, &cancel)
            .unwrap_err();
        assert!(err.detail.contains("not empty"), "unexpected error: {err}");

        // Standalone `.zst` also extracts cleanly in a single pass.
        let standalone_path = work.path().join("notes.txt.zst");
        let zst_bytes = zstd::stream::encode_all(io::Cursor::new(b"standalone ok"), 3).unwrap();
        fs::write(&standalone_path, zst_bytes).unwrap();
        let standalone_dest = work.path().join("out-standalone");
        fs::create_dir(&standalone_dest).unwrap();
        let standalone_roots = engine
            .extract_direct(&standalone_path, &standalone_dest, None, &cancel)
            .expect("standalone zst extract_direct should succeed");
        assert_eq!(standalone_roots, vec![standalone_dest.join("notes.txt")]);
        assert_eq!(
            fs::read(standalone_dest.join("notes.txt")).unwrap(),
            b"standalone ok"
        );
    }

    #[test]
    fn single_pass_blocks_path_traversal() {
        let work = tempfile::tempdir().unwrap();
        let mut raw_tar = Vec::new();
        append_raw_tar_entry(
            &mut raw_tar,
            "../escaped.txt",
            tar::EntryType::Regular,
            None,
            b"pwned",
        );
        let archive_path = work.path().join("traversal.tar.zst");
        fs::write(&archive_path, finish_raw_tar_zst(&raw_tar)).unwrap();

        let dest = work.path().join("out");
        fs::create_dir(&dest).unwrap();
        let cancel = AtomicBool::new(false);
        let err =
            match NativeTarBackend::new().extract_all_direct(&archive_path, &dest, None, &cancel) {
                Err(BackendError::Fatal(err)) => err,
                other => panic!("expected fatal traversal error, got {other:?}"),
            };
        assert!(
            err.detail.contains("Unsafe path in TAR archive"),
            "unexpected error: {err}"
        );
        assert!(!work.path().join("escaped.txt").exists());
    }

    #[test]
    fn single_pass_blocks_symlinks_and_hardlinks() {
        let work = tempfile::tempdir().unwrap();
        let cancel = AtomicBool::new(false);

        // 1. Escaping symlink
        let mut sym_tar = Vec::new();
        append_raw_tar_entry(
            &mut sym_tar,
            "a/evil_sym",
            tar::EntryType::Symlink,
            Some("../../etc/passwd"),
            &[],
        );
        let sym_path = work.path().join("sym.tar.zst");
        fs::write(&sym_path, finish_raw_tar_zst(&sym_tar)).unwrap();
        let dest1 = work.path().join("out1");
        fs::create_dir(&dest1).unwrap();
        let err1 =
            match NativeTarBackend::new().extract_all_direct(&sym_path, &dest1, None, &cancel) {
                Err(BackendError::Fatal(err)) => err,
                other => panic!("expected fatal escaping symlink error, got {other:?}"),
            };
        assert!(
            err1.detail
                .contains("Blocked unsafe link escaping destination"),
            "unexpected error: {err1}"
        );

        // 2. Escaping hardlink
        let mut hard_tar = Vec::new();
        append_raw_tar_entry(
            &mut hard_tar,
            "a/evil_hard",
            tar::EntryType::Link,
            Some("../outside.txt"),
            &[],
        );
        let hard_path = work.path().join("hard.tar.zst");
        fs::write(&hard_path, finish_raw_tar_zst(&hard_tar)).unwrap();
        let dest2 = work.path().join("out2");
        fs::create_dir(&dest2).unwrap();
        let err2 =
            match NativeTarBackend::new().extract_all_direct(&hard_path, &dest2, None, &cancel) {
                Err(BackendError::Fatal(err)) => err,
                other => panic!("expected fatal escaping hardlink error, got {other:?}"),
            };
        assert!(
            err2.detail
                .contains("Blocked unsafe link escaping destination"),
            "unexpected error: {err2}"
        );

        // 3. Non-escaping symlink is still rejected as a special item
        let mut local_sym_tar = Vec::new();
        append_raw_tar_entry(
            &mut local_sym_tar,
            "a/local_sym",
            tar::EntryType::Symlink,
            Some("sibling.txt"),
            &[],
        );
        let local_sym_path = work.path().join("local_sym.tar.zst");
        fs::write(&local_sym_path, finish_raw_tar_zst(&local_sym_tar)).unwrap();
        let dest3 = work.path().join("out3");
        fs::create_dir(&dest3).unwrap();
        let err3 = match NativeTarBackend::new().extract_all_direct(
            &local_sym_path,
            &dest3,
            None,
            &cancel,
        ) {
            Err(BackendError::Fatal(err)) => err,
            other => panic!("expected fatal link error, got {other:?}"),
        };
        assert!(
            err3.detail
                .contains("Links and special items cannot be extracted"),
            "unexpected error: {err3}"
        );
    }

    #[test]
    fn single_pass_blocks_file_and_folder_conflicts() {
        let work = tempfile::tempdir().unwrap();
        let cancel = AtomicBool::new(false);

        // 1. File `item` followed by `item/child.txt`
        let mut raw1 = Vec::new();
        append_raw_tar_entry(&mut raw1, "item", tar::EntryType::Regular, None, b"file");
        append_raw_tar_entry(
            &mut raw1,
            "item/child.txt",
            tar::EntryType::Regular,
            None,
            b"child",
        );
        let path1 = work.path().join("conflict1.tar.zst");
        fs::write(&path1, finish_raw_tar_zst(&raw1)).unwrap();
        let dest1 = work.path().join("out1");
        fs::create_dir(&dest1).unwrap();
        let err1 = match NativeTarBackend::new().extract_all_direct(&path1, &dest1, None, &cancel) {
            Err(BackendError::Fatal(err)) => err,
            other => panic!("expected fatal file/folder conflict, got {other:?}"),
        };
        assert!(
            err1.detail.contains("Path is both a file and a folder"),
            "unexpected error: {err1}"
        );

        // 2. `item/child.txt` followed by file `item`
        let mut raw2 = Vec::new();
        append_raw_tar_entry(
            &mut raw2,
            "item/child.txt",
            tar::EntryType::Regular,
            None,
            b"child",
        );
        append_raw_tar_entry(&mut raw2, "item", tar::EntryType::Regular, None, b"file");
        let path2 = work.path().join("conflict2.tar.zst");
        fs::write(&path2, finish_raw_tar_zst(&raw2)).unwrap();
        let dest2 = work.path().join("out2");
        fs::create_dir(&dest2).unwrap();
        let err2 = match NativeTarBackend::new().extract_all_direct(&path2, &dest2, None, &cancel) {
            Err(BackendError::Fatal(err)) => err,
            other => panic!("expected fatal file/folder conflict, got {other:?}"),
        };
        assert!(
            err2.detail.contains("Path is both a file and a folder"),
            "unexpected error: {err2}"
        );
    }

    #[test]
    fn single_pass_enforces_bomb_guard() {
        let work = tempfile::tempdir().unwrap();
        let dest = work.path().join("out");
        fs::create_dir(&dest).unwrap();

        let mut raw_tar = Vec::new();
        append_raw_tar_entry(
            &mut raw_tar,
            "zeros.bin",
            tar::EntryType::Regular,
            None,
            &vec![0u8; 512 * 1024],
        );
        let bomb_zst = finish_raw_tar_zst(&raw_tar);
        assert!(bomb_zst.len() < 2048);

        let tight_policy = BombPolicy {
            min_bytes_before_ratio_check: 64 * 1024,
            max_ratio: 50,
            max_bytes: 2 * 1024 * 1024,
        };
        let counter = Arc::new(AtomicU64::new(0));
        let counting = CountingReader::new(io::Cursor::new(bomb_zst.clone()), Arc::clone(&counter));
        let decoder = open_guarded_decoder(Codec::Zstd, counting, &counter, tight_policy).unwrap();
        let last_pct = AtomicU8::new(u8::MAX);
        let cancel = AtomicBool::new(false);

        let err = match extract_tar_stream_all(
            &dest,
            decoder,
            true,
            bomb_zst.len() as u64,
            &counter,
            None,
            &last_pct,
            &cancel,
        ) {
            Err(BackendError::Fatal(err)) => err,
            other => panic!("expected fatal BombGuard error, got {other:?}"),
        };
        assert!(
            err.detail.contains("Decompression bomb detected"),
            "unexpected error: {err}"
        );
        assert!(
            !dest.join("zeros.bin").exists(),
            "partial bomb output file must be cleaned up"
        );
    }

    #[test]
    fn roundtrip_tar_lz4_and_standalone_lz4_via_direct_and_open_extract() {
        let work = tempfile::tempdir().unwrap();
        let mut raw_tar = Vec::new();
        append_raw_tar_entry(&mut raw_tar, "pkg/", tar::EntryType::Directory, None, &[]);
        append_raw_tar_entry(
            &mut raw_tar,
            "pkg/hello.txt",
            tar::EntryType::Regular,
            None,
            b"hello lz4 tar",
        );
        append_raw_tar_entry(
            &mut raw_tar,
            "README.md",
            tar::EntryType::Regular,
            None,
            b"# LZ4 Archive\n",
        );
        let tar_lz4 = work.path().join("sample.tar.lz4");
        fs::write(&tar_lz4, finish_raw_tar_lz4(&raw_tar)).unwrap();

        let cancel = AtomicBool::new(false);
        let engine = super::super::Engine::new(PathBuf::from("nonexistent-7zz"));

        // 1. `.tar.lz4` via extract_direct
        let direct_dest = work.path().join("out-tar-direct");
        fs::create_dir(&direct_dest).unwrap();
        let roots = engine
            .extract_direct(&tar_lz4, &direct_dest, None, &cancel)
            .expect("tar.lz4 extract_direct should succeed without 7zz");
        assert_eq!(
            roots,
            vec![direct_dest.join("pkg"), direct_dest.join("README.md")]
        );
        assert_eq!(
            fs::read(direct_dest.join("pkg/hello.txt")).unwrap(),
            b"hello lz4 tar"
        );
        assert_eq!(
            fs::read(direct_dest.join("README.md")).unwrap(),
            b"# LZ4 Archive\n"
        );

        // 2. `.tar.lz4` via open + extract + test
        let arc = engine.open(&tar_lz4, None, &cancel).unwrap();
        assert_eq!(arc.backend, BackendKind::NativeTar);
        assert_eq!(arc.format, "tar + lz4");
        assert!(!arc.editable);
        let open_dest = work.path().join("out-tar-open");
        fs::create_dir(&open_dest).unwrap();
        engine
            .extract(&arc, &open_dest, None, None, &cancel)
            .unwrap();
        assert_eq!(
            fs::read(open_dest.join("pkg/hello.txt")).unwrap(),
            b"hello lz4 tar"
        );
        engine.test(&arc, None, &cancel).unwrap();

        // 3. Standalone `.lz4` via extract_direct and open + extract
        let standalone_lz4 = work.path().join("notes.txt.lz4");
        fs::write(&standalone_lz4, encode_lz4(b"standalone lz4 payload")).unwrap();

        let s_direct = work.path().join("out-standalone-direct");
        fs::create_dir(&s_direct).unwrap();
        let s_roots = engine
            .extract_direct(&standalone_lz4, &s_direct, None, &cancel)
            .unwrap();
        assert_eq!(s_roots, vec![s_direct.join("notes.txt")]);
        assert_eq!(
            fs::read(s_direct.join("notes.txt")).unwrap(),
            b"standalone lz4 payload"
        );

        let s_arc = engine.open(&standalone_lz4, None, &cancel).unwrap();
        assert_eq!(s_arc.backend, BackendKind::NativeTar);
        assert_eq!(s_arc.format, "lz4");
        assert_eq!(s_arc.file_count, 1);
        let s_open = work.path().join("out-standalone-open");
        fs::create_dir(&s_open).unwrap();
        engine
            .extract(&s_arc, &s_open, None, None, &cancel)
            .unwrap();
        assert_eq!(
            fs::read(s_open.join("notes.txt")).unwrap(),
            b"standalone lz4 payload"
        );
        engine.test(&s_arc, None, &cancel).unwrap();
    }

    #[test]
    fn roundtrip_tar_br_and_standalone_br_via_direct_and_open_extract() {
        let work = tempfile::tempdir().unwrap();
        let mut raw_tar = Vec::new();
        append_raw_tar_entry(&mut raw_tar, "pkg/", tar::EntryType::Directory, None, &[]);
        append_raw_tar_entry(
            &mut raw_tar,
            "pkg/hello.txt",
            tar::EntryType::Regular,
            None,
            b"hello brotli tar",
        );
        append_raw_tar_entry(
            &mut raw_tar,
            "README.md",
            tar::EntryType::Regular,
            None,
            b"# Brotli Archive\n",
        );
        let tar_br = work.path().join("sample.tar.br");
        fs::write(&tar_br, finish_raw_tar_br(&raw_tar)).unwrap();

        let cancel = AtomicBool::new(false);
        let engine = super::super::Engine::new(PathBuf::from("nonexistent-7zz"));

        // 1. `.tar.br` via extract_direct
        let direct_dest = work.path().join("out-tar-direct");
        fs::create_dir(&direct_dest).unwrap();
        let roots = engine
            .extract_direct(&tar_br, &direct_dest, None, &cancel)
            .expect("tar.br extract_direct should succeed without 7zz");
        assert_eq!(
            roots,
            vec![direct_dest.join("pkg"), direct_dest.join("README.md")]
        );
        assert_eq!(
            fs::read(direct_dest.join("pkg/hello.txt")).unwrap(),
            b"hello brotli tar"
        );
        assert_eq!(
            fs::read(direct_dest.join("README.md")).unwrap(),
            b"# Brotli Archive\n"
        );

        // 2. `.tar.br` via open + extract + test
        let arc = engine.open(&tar_br, None, &cancel).unwrap();
        assert_eq!(arc.backend, BackendKind::NativeTar);
        assert_eq!(arc.format, "tar + brotli");
        assert!(!arc.editable);
        let open_dest = work.path().join("out-tar-open");
        fs::create_dir(&open_dest).unwrap();
        engine
            .extract(&arc, &open_dest, None, None, &cancel)
            .unwrap();
        assert_eq!(
            fs::read(open_dest.join("pkg/hello.txt")).unwrap(),
            b"hello brotli tar"
        );
        engine.test(&arc, None, &cancel).unwrap();

        // 3. Standalone `.br` via extract_direct and open + extract
        let standalone_br = work.path().join("notes.txt.br");
        fs::write(&standalone_br, encode_brotli(b"standalone brotli payload")).unwrap();

        let s_direct = work.path().join("out-standalone-direct");
        fs::create_dir(&s_direct).unwrap();
        let s_roots = engine
            .extract_direct(&standalone_br, &s_direct, None, &cancel)
            .unwrap();
        assert_eq!(s_roots, vec![s_direct.join("notes.txt")]);
        assert_eq!(
            fs::read(s_direct.join("notes.txt")).unwrap(),
            b"standalone brotli payload"
        );

        let s_arc = engine.open(&standalone_br, None, &cancel).unwrap();
        assert_eq!(s_arc.backend, BackendKind::NativeTar);
        assert_eq!(s_arc.format, "brotli");
        assert_eq!(s_arc.file_count, 1);
        let s_open = work.path().join("out-standalone-open");
        fs::create_dir(&s_open).unwrap();
        engine
            .extract(&s_arc, &s_open, None, None, &cancel)
            .unwrap();
        assert_eq!(
            fs::read(s_open.join("notes.txt")).unwrap(),
            b"standalone brotli payload"
        );
        engine.test(&s_arc, None, &cancel).unwrap();
    }

    #[test]
    fn lz4_and_brotli_block_path_traversal_and_enforce_bomb_guard_and_truncation() {
        let work = tempfile::tempdir().unwrap();
        let cancel = AtomicBool::new(false);

        // 1. Path traversal blocked in `.tar.lz4` and `.tar.br`.
        let mut trav_tar = Vec::new();
        append_raw_tar_entry(
            &mut trav_tar,
            "../escaped.txt",
            tar::EntryType::Regular,
            None,
            b"pwned",
        );
        for (name, bytes) in [
            ("traversal.tar.lz4", finish_raw_tar_lz4(&trav_tar)),
            ("traversal.tar.br", finish_raw_tar_br(&trav_tar)),
        ] {
            let path = work.path().join(name);
            fs::write(&path, bytes).unwrap();
            let dest = work.path().join(format!("out-{name}"));
            fs::create_dir(&dest).unwrap();
            let err = match NativeTarBackend::new().extract_all_direct(&path, &dest, None, &cancel)
            {
                Err(BackendError::Fatal(err)) => err,
                other => panic!("expected fatal traversal error for {name}, got {other:?}"),
            };
            assert!(
                err.detail.contains("Unsafe path in TAR archive"),
                "unexpected error for {name}: {err}"
            );
            assert!(!work.path().join("escaped.txt").exists());
        }

        // 2. BombGuard trips on highly-compressible LZ4 and Brotli streams.
        let tight_policy = BombPolicy {
            min_bytes_before_ratio_check: 64 * 1024,
            max_ratio: 50,
            max_bytes: 2 * 1024 * 1024,
        };
        let zeros = vec![0u8; 512 * 1024];
        for (codec, payload) in [
            (Codec::Lz4, encode_lz4(&zeros)),
            (Codec::Brotli, encode_brotli(&zeros)),
        ] {
            let counter = Arc::new(AtomicU64::new(0));
            let counting = CountingReader::new(io::Cursor::new(payload), Arc::clone(&counter));
            let mut guarded =
                open_guarded_decoder(codec, counting, &counter, tight_policy).unwrap();
            let mut sink = Vec::new();
            let err = guarded.read_to_end(&mut sink).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::InvalidData);
            assert!(
                err.to_string().contains("Decompression bomb detected"),
                "unexpected bomb error for {codec:?}: {err}"
            );
        }

        // 3. Truncated and corrupted `.lz4` and `.br` streams fail cleanly without leaving partial files.
        let payload = b"MithrilZip integrity payload 0123456789abcdef\n".repeat(400);
        let full_lz4 = encode_lz4(&payload);
        let full_br = encode_brotli(&payload);

        let trunc_lz4 = work.path().join("trunc.txt.lz4");
        fs::write(&trunc_lz4, &full_lz4[..full_lz4.len() / 2]).unwrap();
        let trunc_br = work.path().join("trunc.txt.br");
        fs::write(&trunc_br, &full_br[..full_br.len() / 2]).unwrap();

        let mut corrupt_lz4_bytes = full_lz4.clone();
        let mid_lz4 = corrupt_lz4_bytes.len() / 2;
        corrupt_lz4_bytes[mid_lz4] ^= 0xff;
        let corrupt_lz4 = work.path().join("corrupt.txt.lz4");
        fs::write(&corrupt_lz4, &corrupt_lz4_bytes).unwrap();

        let mut corrupt_br_bytes = full_br.clone();
        let mid_br = corrupt_br_bytes.len() / 2;
        corrupt_br_bytes[mid_br] ^= 0xff;
        let corrupt_br = work.path().join("corrupt.txt.br");
        fs::write(&corrupt_br, &corrupt_br_bytes).unwrap();

        for (label, path, expected_out_name) in [
            ("trunc_lz4", &trunc_lz4, "trunc.txt"),
            ("trunc_br", &trunc_br, "trunc.txt"),
            ("corrupt_lz4", &corrupt_lz4, "corrupt.txt"),
            ("corrupt_br", &corrupt_br, "corrupt.txt"),
        ] {
            let dest = work.path().join(format!("out-{label}"));
            fs::create_dir(&dest).unwrap();
            let res = NativeTarBackend::new().extract_all_direct(path, &dest, None, &cancel);
            assert!(
                matches!(res, Err(BackendError::Fatal(_))),
                "expected fatal error for {label}, got {res:?}"
            );
            assert!(
                !dest.join(expected_out_name).exists(),
                "partial output file must be cleaned up for {label}"
            );
        }
    }
}
