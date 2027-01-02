use super::{
    Archive, Engine, Entry, Error,
    listing::{Listing, arg, is_regular, is_tar_stream, safe_path, stream, write_list},
    temporary,
};
use std::{
    fs,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8},
    },
};
use tempfile::TempDir;
use zip::read::ZipArchiveMetadata;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackendKind {
    NativeZip,
    NativeTar,
    NativeSevenZip,
    NativeIso,
    NativeDeb,
    NativeCab,
    SevenZip,
}

#[derive(Debug)]
pub enum BackendError {
    /// Recoverable mismatch (e.g. unsupported compression method, encrypted entry,
    /// multi-disk archive, or non-standard header) that should transparently fall back to 7-Zip.
    Fallback,
    /// Hard error (canceled, wrong password, security violation, CRC mismatch, I/O error)
    /// that must be reported directly without falling back.
    Fatal(Error),
}

impl From<Error> for BackendError {
    fn from(error: Error) -> Self {
        Self::Fatal(error)
    }
}

impl From<std::io::Error> for BackendError {
    fn from(error: std::io::Error) -> Self {
        Self::Fatal(Error::from(error))
    }
}

pub type BackendResult<T> = std::result::Result<T, BackendError>;

pub struct ArchiveListing {
    pub backend: BackendKind,
    pub format: String,
    pub entries: Vec<Entry>,
    pub comment: Option<String>,
    pub encrypted: bool,
    pub headers: bool,
    pub volumes: bool,
    pub hidden: usize,
    pub payload: PathBuf,
    pub wrapper: Option<String>,
    pub temporary: Option<TempDir>,
    pub zip_meta: Option<Arc<ZipArchiveMetadata>>,
    pub sevenz_meta: Option<Arc<sevenz_rust2::Archive>>,
    pub(super) iso_meta: Option<Arc<super::native_iso::IsoMeta>>,
    pub(super) deb_meta: Option<Arc<super::native_deb::DebMeta>>,
}

pub struct ExtractRequest<'a> {
    pub archive: &'a Archive,
    pub destination: &'a Path,
    pub selected: &'a [&'a Entry],
    pub password: Option<&'a str>,
    pub threads: Option<usize>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ExtractReport {
    pub files_extracted: usize,
    pub bytes_written: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewPayload {
    pub data: Vec<u8>,
    pub truncated: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct IntegrityReport {
    pub entries_verified: usize,
    pub bytes_verified: u64,
}

pub trait ArchiveBackend {
    fn kind(&self) -> BackendKind;

    fn list(
        &self,
        path: &Path,
        password: Option<&str>,
        progress: Option<&AtomicU8>,
        cancel: &AtomicBool,
    ) -> BackendResult<ArchiveListing>;

    fn extract(
        &self,
        req: &ExtractRequest<'_>,
        progress: Option<&AtomicU8>,
        cancel: &AtomicBool,
    ) -> BackendResult<ExtractReport>;

    fn preview_entry(
        &self,
        archive: &Archive,
        entry: &Entry,
        password: Option<&str>,
        max_bytes: usize,
        cancel: &AtomicBool,
    ) -> BackendResult<PreviewPayload>;

    fn test_integrity(
        &self,
        archive: &Archive,
        password: Option<&str>,
        progress: Option<&AtomicU8>,
        cancel: &AtomicBool,
    ) -> BackendResult<IntegrityReport>;
}

/// Known ZIP-based container extensions (mobile packages, Java, ebooks, comics, office suites, NuGet).
fn is_zip_container_ext(ext: &str) -> bool {
    matches!(
        ext,
        "zip"
            | "apk"
            | "jar"
            | "epub"
            | "cbz"
            | "docx"
            | "xlsx"
            | "pptx"
            | "odt"
            | "ods"
            | "odp"
            | "nupkg"
    )
}

pub(super) fn has_split_zip_sibling(path: &Path) -> bool {
    path.with_extension("z01").is_file() || path.with_extension("Z01").is_file()
}

/// Scans the trailing EOCD window (up to 65,557 bytes) for a valid single-disk ZIP
/// End of Central Directory record (`PK\x05\x06`), rejecting multi-disk/spanned archives.
fn has_zip_eocd(path: &Path) -> bool {
    const MIN_EOCD_LEN: usize = 22;
    const MAX_EOCD_WINDOW: u64 = 65_557;
    let Ok(mut file) = fs::File::open(path) else {
        return false;
    };
    let Ok(len) = file.metadata().map(|m| m.len()) else {
        return false;
    };
    if len < MIN_EOCD_LEN as u64 {
        return false;
    }
    let start = len.saturating_sub(MAX_EOCD_WINDOW);
    if file.seek(SeekFrom::Start(start)).is_err() {
        return false;
    }
    let mut tail = Vec::with_capacity((len - start) as usize);
    if file.read_to_end(&mut tail).is_err() || tail.len() < MIN_EOCD_LEN {
        return false;
    }
    for pos in (0..=tail.len() - MIN_EOCD_LEN).rev() {
        if &tail[pos..pos + 4] != b"PK\x05\x06" {
            continue;
        }
        let comment_len = u16::from_le_bytes([tail[pos + 20], tail[pos + 21]]) as usize;
        if pos + MIN_EOCD_LEN + comment_len != tail.len() {
            continue;
        }
        let disk_num = u16::from_le_bytes([tail[pos + 4], tail[pos + 5]]);
        let cd_disk = u16::from_le_bytes([tail[pos + 6], tail[pos + 7]]);
        // Single-disk archive or ZIP64 sentinel (0xFFFF).
        if (disk_num == 0 && cd_disk == 0) || (disk_num == u16::MAX && cd_disk == u16::MAX) {
            return true;
        }
    }
    false
}

/// Probes magic bytes + file extension + multi-volume patterns to select the fastest
/// safe backend for `path` without requiring user configuration.
pub fn probe_backend(path: &Path) -> BackendKind {
    let name = path
        .file_name()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();

    // Multi-volume archives always route to 7-Zip.
    let is_part_rar = name
        .strip_suffix(".rar")
        .or_else(|| name.strip_suffix(".exe"))
        .and_then(|stem| stem.rsplit_once(".part"))
        .is_some_and(|(_, num)| !num.is_empty() && num.bytes().all(|b| b.is_ascii_digit()));
    let ext = name.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    let is_numeric_volume = ext.len() == 3 && ext.bytes().all(|b| b.is_ascii_digit());
    let is_split_zip_or_rar = ext.len() == 3
        && matches!(ext.as_bytes()[0], b'z' | b'r')
        && ext.as_bytes()[1..].iter().all(u8::is_ascii_digit);
    if is_part_rar || is_numeric_volume || is_split_zip_or_rar {
        return BackendKind::SevenZip;
    }

    // Read up to 512 bytes for magic-byte verification (TAR "ustar" lives at offset 257).
    let mut header = [0u8; 512];
    let n = fs::File::open(path)
        .and_then(|mut f| f.read(&mut header))
        .unwrap_or(0);
    let magic = &header[..n];

    let has_split_sibling = has_split_zip_sibling(path);
    let has_zip_magic =
        magic.len() >= 4 && (magic.starts_with(b"PK\x03\x04") || magic.starts_with(b"PK\x05\x06"));

    // Single-volume .zip and known ZIP-based containers (.apk, .jar, .epub, .cbz, Office, .nupkg):
    // require ZIP local-header / empty-EOCD magic or a valid single-disk EOCD, explicitly
    // excluding spanned/split marker PK\x07\x08 and sibling .z01 volumes.
    if ext == "zip" {
        if !has_split_sibling && (has_zip_magic || has_zip_eocd(path)) {
            return BackendKind::NativeZip;
        }
        return BackendKind::SevenZip;
    }
    if is_zip_container_ext(ext) && !has_split_sibling && (has_zip_magic || has_zip_eocd(path)) {
        return BackendKind::NativeZip;
    }

    // Pure-Rust streams (.gz/.bz2/.xz/.zst/.lz4/.br and their .tar.* / .t* aliases) routed only
    // when the leading bytes match the codec. Large `.xz`/`.bz2` (> 8 MiB packed) go to
    // multi-threaded 7-Zip, which benchmarked ~3-4x faster.
    if super::native_tar::stream_magic_matches(
        &name,
        magic,
        fs::metadata(path).map_or(0, |m| m.len()),
    ) {
        return BackendKind::NativeTar;
    }

    // Plain .tar (USTAR / PAX / GNU tar header or empty tar)
    if ext == "tar" {
        let has_ustar = magic.len() >= 263 && &magic[257..262] == b"ustar";
        let is_zero_tar = magic.len() >= 512 && magic.iter().all(|&b| b == 0);
        if has_ustar || is_zero_tar || n == 0 {
            return BackendKind::NativeTar;
        }
    }

    // Single-volume .7z archives with valid 6-byte signature (`7z\xbc\xaf\x27\x1c`) route to
    // NativeSevenZip for instant pure-Rust listing and Quick Preview (with transparent fallback
    // to 7-Zip for encrypted headers/entries, BCJ2, unsupported filters, or solid extraction).
    if ext == "7z" && magic.starts_with(b"7z\xbc\xaf\x27\x1c") {
        return BackendKind::NativeSevenZip;
    }

    // Debian binary packages (`.deb`) with Unix `ar` magic (`!<arch>\n`) route to NativeDeb,
    // which seeks directly to members and reuses NativeTar for `control.tar.*` / `data.tar.*`.
    if ext == "deb" && super::native_deb::is_ar_magic(magic) {
        return BackendKind::NativeDeb;
    }

    // Microsoft Cabinet (`.cab`) with `MSCF` magic routes to NativeCab (None/MSZIP/LZX native;
    // Quantum and multi-cabinet/spanned CABs transparently fall back to 7-Zip).
    if ext == "cab" && super::native_cab::is_cab_magic(magic) {
        return BackendKind::NativeCab;
    }

    // ISO 9660 / UDF optical disc images (`.iso`, `.udf`) verified via seek-based sector 16 /
    // AVDP magic probe route to NativeIso.
    if matches!(ext, "iso" | "udf") && super::native_iso::iso_or_udf_magic_matches(path) {
        return BackendKind::NativeIso;
    }

    // Extension-agnostic magic-byte fast-path for renamed ZIP archives: require both a ZIP
    // leading signature and a valid single-disk EOCD to avoid false positives on truncated headers.
    if !has_split_sibling && has_zip_magic && has_zip_eocd(path) {
        return BackendKind::NativeZip;
    }

    BackendKind::SevenZip
}

pub(super) struct SevenZipBackend<'a> {
    engine: &'a Engine,
}

impl<'a> SevenZipBackend<'a> {
    pub(super) fn new(engine: &'a Engine) -> Self {
        Self { engine }
    }
}

impl ArchiveBackend for SevenZipBackend<'_> {
    fn kind(&self) -> BackendKind {
        BackendKind::SevenZip
    }

    fn list(
        &self,
        path: &Path,
        password: Option<&str>,
        _progress: Option<&AtomicU8>,
        cancel: &AtomicBool,
    ) -> BackendResult<ArchiveListing> {
        let args = [arg("-slt"), arg("--"), path.to_path_buf().into_os_string()];
        let outer = Listing::parse(&self.engine.run("l", &args, password, None, cancel)?, path)?;
        let mut payload = path.to_path_buf();
        let mut wrapper = None;
        let mut cache = None;
        let mut listing = outer;

        if stream(&listing.format)
            && let [entry] = listing.entries.as_slice()
            && !entry.special
            && !entry.directory
            && is_tar_stream(entry, path)
        {
            let staging = temporary(None)?;
            let inner = safe_path(staging.path(), &entry.path)?;
            self.engine.extract_files(
                path,
                staging.path(),
                None,
                &listing.format,
                password,
                cancel,
            )?;
            if !is_regular(&fs::symlink_metadata(&inner)?) {
                return Err(Error::new("Unexpected inner TAR item.").into());
            }
            let tar_args = [
                arg("-slt"),
                arg("-ttar"),
                arg("--"),
                inner.clone().into_os_string(),
            ];
            match self.engine.run("l", &tar_args, None, None, cancel) {
                Ok(data) => {
                    let tar = Listing::parse(&data, &inner)?;
                    wrapper = Some(listing.format);
                    listing = tar;
                    cache = Some(staging);
                    payload = inner;
                }
                Err(error) if error.canceled => return Err(error.into()),
                Err(_) => {} // A stream can contain an ordinary file with a TAR-like extension.
            }
        }

        Ok(ArchiveListing {
            backend: BackendKind::SevenZip,
            format: listing.format,
            entries: listing.entries,
            comment: listing.comment,
            encrypted: listing.encrypted,
            headers: listing.headers,
            volumes: listing.volumes,
            hidden: listing.hidden,
            payload,
            wrapper,
            temporary: cache,
            zip_meta: None,
            sevenz_meta: None,
            iso_meta: None,
            deb_meta: None,
        })
    }

    fn extract(
        &self,
        req: &ExtractRequest<'_>,
        _progress: Option<&AtomicU8>,
        cancel: &AtomicBool,
    ) -> BackendResult<ExtractReport> {
        let mut names = Vec::new();
        let mut total_bytes = 0u64;
        for entry in req.selected {
            if !entry.directory {
                if req.archive.backend == BackendKind::NativeCab {
                    // `NativeCab` keeps raw backslash paths in `stored` for `cab::Cabinet`,
                    // whereas `7zz` on POSIX matches normalized `/` paths in listfiles.
                    names.push(entry.path.as_str());
                } else {
                    names.extend(entry.stored.as_deref());
                }
                total_bytes = total_bytes.saturating_add(entry.size.unwrap_or(0));
            }
        }
        let files_extracted = names.len();
        if !names.is_empty() {
            let stage = temporary(None)?;
            let list = write_list(stage.path(), names.into_iter())?;
            self.engine.extract_files(
                &req.archive.payload,
                req.destination,
                Some(&list),
                &req.archive.format,
                req.password,
                cancel,
            )?;
        }
        Ok(ExtractReport {
            files_extracted,
            bytes_written: total_bytes,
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
        let bytes = self
            .engine
            .read_entry_bytes_7z(archive, entry, password, max_bytes, cancel)?;
        Ok(PreviewPayload {
            data: bytes.data,
            truncated: bytes.truncated,
        })
    }

    fn test_integrity(
        &self,
        archive: &Archive,
        password: Option<&str>,
        _progress: Option<&AtomicU8>,
        cancel: &AtomicBool,
    ) -> BackendResult<IntegrityReport> {
        for path in
            [&archive.path, &archive.payload]
                .into_iter()
                .take(if archive.path == archive.payload {
                    1
                } else {
                    2
                })
        {
            self.engine.run(
                "t",
                &[arg("-y"), arg("--"), path.clone().into_os_string()],
                password,
                None,
                cancel,
            )?;
        }
        Ok(IntegrityReport {
            entries_verified: archive.file_count,
            bytes_verified: archive
                .entries
                .iter()
                .filter(|e| !e.directory)
                .map(|e| e.size.unwrap_or(0))
                .sum(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_backend_selects_native_or_sevenzip_by_magic_and_extension() {
        let dir = temporary(None).unwrap();

        let zip = dir.path().join("sample.zip");
        fs::write(&zip, b"PK\x03\x04rest").unwrap();
        assert_eq!(probe_backend(&zip), BackendKind::NativeZip);

        // Split zip sibling (.z01) forces SevenZip.
        let split_zip = dir.path().join("split.zip");
        let split_z01 = dir.path().join("split.z01");
        fs::write(&split_zip, b"PK\x03\x04rest").unwrap();
        fs::write(&split_z01, b"PK\x07\x08rest").unwrap();
        assert_eq!(probe_backend(&split_zip), BackendKind::SevenZip);
        assert_eq!(probe_backend(&split_z01), BackendKind::SevenZip);

        // Multi-volume patterns always route to SevenZip.
        let part1 = dir.path().join("game.part1.rar");
        fs::write(&part1, b"Rar!\x1a\x07\x01\x00").unwrap();
        assert_eq!(probe_backend(&part1), BackendKind::SevenZip);

        let vol = dir.path().join("bundle.zip.001");
        fs::write(&vol, b"PK\x03\x04rest").unwrap();
        assert_eq!(probe_backend(&vol), BackendKind::SevenZip);

        // GZIP magic for .tar.gz and .tgz.
        let tgz = dir.path().join("pkg.tar.gz");
        fs::write(&tgz, [0x1f, 0x8b, 0x08, 0x00]).unwrap();
        assert_eq!(probe_backend(&tgz), BackendKind::NativeTar);

        // ZSTD magic for .tar.zst and standalone .zst.
        let tzst = dir.path().join("pkg.tar.zst");
        fs::write(&tzst, [0x28, 0xb5, 0x2f, 0xfd, 0x00]).unwrap();
        assert_eq!(probe_backend(&tzst), BackendKind::NativeTar);

        let zst = dir.path().join("dump.bin.zst");
        fs::write(&zst, [0x28, 0xb5, 0x2f, 0xfd, 0x00]).unwrap();
        assert_eq!(probe_backend(&zst), BackendKind::NativeTar);

        // LZ4 frame magic for .tar.lz4 and standalone .lz4.
        let tlz4 = dir.path().join("pkg.tar.lz4");
        fs::write(&tlz4, [0x04, 0x22, 0x4d, 0x18, 0x60, 0x40]).unwrap();
        assert_eq!(probe_backend(&tlz4), BackendKind::NativeTar);

        let lz4 = dir.path().join("dump.bin.lz4");
        fs::write(&lz4, [0x04, 0x22, 0x4d, 0x18, 0x60, 0x40]).unwrap();
        assert_eq!(probe_backend(&lz4), BackendKind::NativeTar);

        let bad_lz4 = dir.path().join("fake.lz4");
        fs::write(&bad_lz4, b"not-lz4-frame").unwrap();
        assert_eq!(probe_backend(&bad_lz4), BackendKind::SevenZip);

        // Brotli (.tar.br / .br) routes natively on valid prefix and falls back on non-Brotli magic.
        let br = dir.path().join("notes.txt.br");
        fs::write(&br, [0x06]).unwrap(); // valid empty Brotli stream
        assert_eq!(probe_backend(&br), BackendKind::NativeTar);

        let fake_br = dir.path().join("actually_zip.br");
        fs::write(&fake_br, b"PK\x03\x04rest").unwrap();
        assert_eq!(probe_backend(&fake_br), BackendKind::SevenZip);

        // Plain USTAR .tar.
        let mut tar_header = [0u8; 512];
        tar_header[257..262].copy_from_slice(b"ustar");
        let tar = dir.path().join("plain.tar");
        fs::write(&tar, tar_header).unwrap();
        assert_eq!(probe_backend(&tar), BackendKind::NativeTar);

        // Single-volume .7z with valid signature routes to NativeSevenZip; mismatched magic falls back.
        let seven_z = dir.path().join("data.7z");
        fs::write(&seven_z, b"7z\xbc\xaf\x27\x1c").unwrap();
        assert_eq!(probe_backend(&seven_z), BackendKind::NativeSevenZip);

        let fake_7z = dir.path().join("corrupt.7z");
        fs::write(&fake_7z, b"not-a-7z-archive").unwrap();
        assert_eq!(probe_backend(&fake_7z), BackendKind::SevenZip);

        let vol_7z = dir.path().join("split.7z.001");
        fs::write(&vol_7z, b"7z\xbc\xaf\x27\x1c").unwrap();
        assert_eq!(probe_backend(&vol_7z), BackendKind::SevenZip);

        let fake_zip = dir.path().join("actually_7z.zip");
        fs::write(&fake_zip, b"7z\xbc\xaf\x27\x1c").unwrap();
        assert_eq!(probe_backend(&fake_zip), BackendKind::SevenZip);
    }

    #[test]
    fn probe_backend_routes_disguised_zip_containers_by_magic_and_eocd() {
        use std::io::Write;
        use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

        let dir = temporary(None).unwrap();
        let mut zip_bytes = Vec::new();
        {
            let mut zw = ZipWriter::new(std::io::Cursor::new(&mut zip_bytes));
            let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
            zw.start_file("hello.txt", opts).unwrap();
            zw.write_all(b"disguised zip payload").unwrap();
            zw.finish().unwrap();
        }

        for name in [
            "app.apk",
            "lib.jar",
            "book.epub",
            "comic.cbz",
            "doc.docx",
            "sheet.xlsx",
            "deck.pptx",
            "writer.odt",
            "calc.ods",
            "impress.odp",
            "pkg.nupkg",
            "renamed.dat",
            "extensionless_zip",
        ] {
            let path = dir.path().join(name);
            fs::write(&path, &zip_bytes).unwrap();
            assert_eq!(
                probe_backend(&path),
                BackendKind::NativeZip,
                "expected NativeZip for {name}"
            );
        }

        // Non-ZIP payloads under disguised container extensions must NOT force NativeZip.
        let alpine_apk = dir.path().join("alpine.apk");
        fs::write(&alpine_apk, [0x1f, 0x8b, 0x08, 0x00, 0x00, 0x00]).unwrap();
        assert_ne!(probe_backend(&alpine_apk), BackendKind::NativeZip);

        let fake_epub = dir.path().join("corrupt.epub");
        fs::write(&fake_epub, b"not a zip archive at all").unwrap();
        assert_eq!(probe_backend(&fake_epub), BackendKind::SevenZip);

        let fake_cbz = dir.path().join("actually_7z.cbz");
        fs::write(&fake_cbz, b"7z\xbc\xaf\x27\x1c").unwrap();
        assert_eq!(probe_backend(&fake_cbz), BackendKind::SevenZip);
    }
}
