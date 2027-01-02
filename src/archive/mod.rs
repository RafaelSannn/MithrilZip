#[forbid(unsafe_code)]
mod backend;
mod exec;
mod listing;
#[forbid(unsafe_code)]
mod native_7z;
#[forbid(unsafe_code)]
mod native_cab;
#[forbid(unsafe_code)]
mod native_deb;
#[forbid(unsafe_code)]
mod native_iso;
#[forbid(unsafe_code)]
mod native_tar;
#[forbid(unsafe_code)]
mod native_zip;
mod preview;

pub use self::backend::{
    ArchiveBackend, ArchiveListing, BackendError, BackendKind, BackendResult, ExtractReport,
    ExtractRequest, IntegrityReport, PreviewPayload, probe_backend,
};
pub(crate) use self::exec::supports_extract_threads;
#[cfg(all(test, windows))]
use self::exec::write_zone_identifier;
pub use self::exec::{
    extract_7z_error_summary, move_new, propagate_zone_identifier, read_zone_identifier,
};
pub use self::listing::valid_name;
pub use self::native_7z::SevenZipExtractMode;
pub use self::preview::PreviewBytes;

use self::backend::SevenZipBackend;
use self::exec::{classify_7z_error, replace, validate_password, zip_password};
use self::listing::{arg, disk_key, flag, index, inputs, safe_path, verify, write_list};
use self::native_7z::NativeSevenZipBackend;
use self::native_cab::NativeCabBackend;
use self::native_deb::NativeDebBackend;
use self::native_iso::NativeIsoBackend;
use self::native_tar::NativeTarBackend;
use self::native_zip::NativeZipBackend;
use crate::performance::Controller;
use std::{
    collections::{HashMap, HashSet},
    env,
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU8, Ordering},
    },
    time::SystemTime,
};
use tempfile::{Builder, TempDir};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorKind {
    Generic,
    MissingPrimaryVolume { expected_name: String },
    HeadersError,
    UnexpectedEndOfArchive,
    CannotOpenAsArchive,
    MissingVolume,
    WrongPassword,
}

#[derive(Debug)]
pub struct Error {
    pub detail: String,
    pub needs_password: bool,
    pub canceled: bool,
    pub kind: ErrorKind,
}

impl Error {
    pub fn new(detail: impl Into<String>) -> Self {
        Self {
            detail: detail.into(),
            needs_password: false,
            canceled: false,
            kind: ErrorKind::Generic,
        }
    }

    pub(crate) fn from_7z_output(stdout: &str, stderr: &str) -> Self {
        let summary = extract_7z_error_summary(stdout, stderr);
        let kind = classify_7z_error(&summary);
        Self {
            detail: summary,
            needs_password: false,
            canceled: false,
            kind,
        }
    }

    pub(crate) fn missing_primary_volume(expected_name: String) -> Self {
        let detail = format!(
            "Missing volume 1 ({expected_name}). Keep all parts in the same folder and open volume 1."
        );
        Self {
            detail,
            needs_password: false,
            canceled: false,
            kind: ErrorKind::MissingPrimaryVolume { expected_name },
        }
    }

    fn password() -> Self {
        Self {
            detail: String::new(),
            needs_password: true,
            canceled: false,
            kind: ErrorKind::WrongPassword,
        }
    }
}
impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::new(error.to_string())
    }
}
impl std::fmt::Display for Error {
    fn fmt(&self, fmt: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        fmt.write_str(if self.canceled {
            "Operation canceled"
        } else if self.needs_password {
            "Password required"
        } else {
            &self.detail
        })
    }
}
impl std::error::Error for Error {}
pub type Result<T> = std::result::Result<T, Error>;

pub const PROGRESS_UNKNOWN: u8 = u8::MAX;

pub fn check(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        return Err(Error {
            detail: String::new(),
            needs_password: false,
            canceled: true,
            kind: ErrorKind::Generic,
        });
    }
    Ok(())
}

#[derive(Clone)]
pub struct Engine {
    executable: PathBuf,
    extract_threads: Option<usize>,
    extract_progress: Option<Arc<AtomicU8>>,
    performance: Option<Controller>,
    sevenz_extract_mode: SevenZipExtractMode,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadOnlyReason {
    MultiVolume,
    CompressedTar,
    UnsupportedFormat(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteCapabilities {
    pub editable: bool,
    pub reason: Option<ReadOnlyReason>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VolumeResolution {
    /// Already volume 1 or a single-volume archive.
    Primary(PathBuf),
    /// Secondary volume redirected to an existing volume 1 in the same folder.
    Redirected {
        requested: PathBuf,
        primary: PathBuf,
    },
    /// Secondary volume whose primary volume 1 does not exist in the same folder.
    MissingPrimary {
        requested: PathBuf,
        expected_name: String,
    },
}

/// Detects common secondary multi-volume archive names (`.partN.rar`, `.002`+, `.r00`+, `.z01`+)
/// and resolves them to volume 1 in the same directory when present.
pub fn resolve_primary_volume(path: &Path) -> VolumeResolution {
    let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
        return VolumeResolution::Primary(path.to_path_buf());
    };
    let lower = name.to_ascii_lowercase();
    let mut candidates: Vec<String> = Vec::new();

    // 1. `.partN.rar` (case-insensitive, with or without leading zeros).
    if lower.ends_with(".rar") && name.len() > 4 {
        let ext_orig = &name[name.len() - 4..];
        let stem = &name[..name.len() - 4];
        let stem_lower = &lower[..lower.len() - 4];
        if let Some((prefix_lower, num_str)) = stem_lower.rsplit_once(".part")
            && !num_str.is_empty()
            && num_str.bytes().all(|b| b.is_ascii_digit())
            && let Ok(num) = num_str.parse::<u64>()
        {
            if num <= 1 {
                return VolumeResolution::Primary(path.to_path_buf());
            }
            let prefix_with_part = &stem[..prefix_lower.len() + 5];
            let width = num_str.len();
            candidates.push(format!("{prefix_with_part}{:0width$}{ext_orig}", 1));
            if width > 1 {
                candidates.push(format!("{prefix_with_part}1{ext_orig}"));
            }
        }
    }

    // 2. `.002`, `.003`, ... -> `.001` (e.g. `.7z.002`, `.zip.002`).
    if candidates.is_empty()
        && let Some((stem, ext)) = name.rsplit_once('.')
        && ext.len() == 3
        && ext.bytes().all(|b| b.is_ascii_digit())
        && let Ok(num) = ext.parse::<u64>()
    {
        if num <= 1 {
            return VolumeResolution::Primary(path.to_path_buf());
        }
        candidates.push(format!("{stem}.001"));
    }

    // 3. `.r00`, `.r01`, ... -> `.rar` (legacy RAR volumes).
    if candidates.is_empty()
        && let Some((stem, ext)) = name.rsplit_once('.')
        && ext.len() == 3
        && ext.as_bytes()[0].eq_ignore_ascii_case(&b'r')
        && ext.as_bytes()[1..].iter().all(u8::is_ascii_digit)
    {
        if ext.as_bytes()[0].is_ascii_uppercase() {
            candidates.push(format!("{stem}.RAR"));
            candidates.push(format!("{stem}.rar"));
        } else {
            candidates.push(format!("{stem}.rar"));
            candidates.push(format!("{stem}.RAR"));
        }
    }

    // 4. `.z01`, `.z02`, ... -> `.zip` (split ZIP volumes).
    if candidates.is_empty()
        && let Some((stem, ext)) = name.rsplit_once('.')
        && ext.len() == 3
        && ext.as_bytes()[0].eq_ignore_ascii_case(&b'z')
        && ext.as_bytes()[1..].iter().all(u8::is_ascii_digit)
    {
        if ext.as_bytes()[0].is_ascii_uppercase() {
            candidates.push(format!("{stem}.ZIP"));
            candidates.push(format!("{stem}.zip"));
        } else {
            candidates.push(format!("{stem}.zip"));
            candidates.push(format!("{stem}.ZIP"));
        }
    }

    let Some(expected_name) = candidates.first().cloned() else {
        return VolumeResolution::Primary(path.to_path_buf());
    };

    let parent_opt = path.parent().filter(|p| !p.as_os_str().is_empty());
    let search_dir = parent_opt.unwrap_or_else(|| Path::new("."));

    // Exact match first (O(1)).
    for candidate in &candidates {
        let full = match parent_opt {
            Some(dir) => dir.join(candidate),
            None => PathBuf::from(candidate),
        };
        if full.is_file() {
            return VolumeResolution::Redirected {
                requested: path.to_path_buf(),
                primary: full,
            };
        }
    }

    // Case-insensitive directory fallback (helps on Linux when part2.RAR pairs with part1.rar).
    if let Ok(entries) = fs::read_dir(search_dir) {
        let mut dir_names: Vec<String> = entries
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .collect();
        dir_names.sort();
        for candidate in &candidates {
            if let Some(matched) = dir_names
                .iter()
                .find(|entry_name| entry_name.eq_ignore_ascii_case(candidate))
            {
                let full = match parent_opt {
                    Some(dir) => dir.join(matched),
                    None => PathBuf::from(matched),
                };
                if full.is_file() {
                    return VolumeResolution::Redirected {
                        requested: path.to_path_buf(),
                        primary: full,
                    };
                }
            }
        }
    }

    VolumeResolution::MissingPrimary {
        requested: path.to_path_buf(),
        expected_name,
    }
}

/// Classifies whether an archive path can be safely edited in-place by `7z`/`7zz`
/// (single-volume `.zip`, `.7z`, `.tar`, `.wim`) or must be treated as read-only
/// (e.g. `.rar`, `.iso`, `.cab`, `.rpm`, `.deb`, `.dmg`, compressed `.tar.*`, or split volumes).
pub fn archive_write_capabilities(path: &Path) -> WriteCapabilities {
    let name = path
        .file_name()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();

    // Detect split/multi-volume archives (`.part1.rar`, `.001`, `.z01`, `.r00`, etc.).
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
        return WriteCapabilities {
            editable: false,
            reason: Some(ReadOnlyReason::MultiVolume),
        };
    }

    // Compressed TAR wrappers require full recompression of the outer stream.
    if [
        ".tar.gz",
        ".tgz",
        ".tpz",
        ".tar.bz2",
        ".tbz",
        ".tbz2",
        ".tar.xz",
        ".txz",
        ".tar.zst",
        ".tzst",
        ".tar.lz4",
        ".tlz4",
        ".tar.br",
        ".tbr",
        ".tar.lzma",
        ".tar.z",
        ".taz",
    ]
    .iter()
    .any(|suffix| name.ends_with(suffix))
    {
        return WriteCapabilities {
            editable: false,
            reason: Some(ReadOnlyReason::CompressedTar),
        };
    }

    if matches!(ext, "zip" | "7z" | "tar" | "wim") {
        return WriteCapabilities {
            editable: true,
            reason: None,
        };
    }

    let label = if ext.is_empty() {
        String::new()
    } else {
        format!(".{ext}")
    };
    WriteCapabilities {
        editable: false,
        reason: Some(ReadOnlyReason::UnsupportedFormat(label)),
    }
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub path: String,
    pub directory: bool,
    pub size: Option<u64>,
    pub packed_size: Option<u64>,
    pub modified: String,
    pub crc: String,
    pub method: String,
    pub mode: String,
    pub encrypted: bool,
    pub(super) stored: Option<String>,
    pub(super) special: bool,
    pub(crate) native_index: Option<usize>,
}

impl Entry {
    pub fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }

    pub fn is_special(&self) -> bool {
        self.special
    }
}

#[derive(Debug)]
pub(super) enum NativeMeta {
    Zip(Arc<zip::read::ZipArchiveMetadata>),
    SevenZip(Arc<sevenz_rust2::Archive>),
    Iso(Arc<native_iso::IsoMeta>),
    Deb(Arc<native_deb::DebMeta>),
}

#[derive(Debug)]
pub struct Archive {
    pub path: PathBuf,
    pub redirected_from: Option<PathBuf>,
    pub backend: BackendKind,
    pub format: String,
    pub bytes: u64,
    pub file_count: usize,
    pub encrypted: bool,
    pub editable: bool,
    pub read_only_reason: Option<ReadOnlyReason>,
    pub comment: Option<String>,
    pub hidden: usize,
    pub entries: Vec<Entry>,
    folders: HashMap<String, Vec<usize>>,
    duplicates: HashSet<String>,
    payload: PathBuf,
    stamp: SystemTime,
    headers: bool,
    _temporary: Option<TempDir>,
    pub(super) native_meta: Option<Arc<NativeMeta>>,
}

impl Archive {
    pub(super) fn zip_meta(&self) -> Option<&Arc<zip::read::ZipArchiveMetadata>> {
        match self.native_meta.as_deref() {
            Some(NativeMeta::Zip(meta)) => Some(meta),
            _ => None,
        }
    }

    pub(super) fn sevenz_meta(&self) -> Option<&Arc<sevenz_rust2::Archive>> {
        match self.native_meta.as_deref() {
            Some(NativeMeta::SevenZip(meta)) => Some(meta),
            _ => None,
        }
    }

    pub(super) fn iso_meta(&self) -> Option<&Arc<native_iso::IsoMeta>> {
        match self.native_meta.as_deref() {
            Some(NativeMeta::Iso(meta)) => Some(meta),
            _ => None,
        }
    }

    pub(super) fn deb_meta(&self) -> Option<&Arc<native_deb::DebMeta>> {
        match self.native_meta.as_deref() {
            Some(NativeMeta::Deb(meta)) => Some(meta),
            _ => None,
        }
    }
}

impl Archive {
    pub fn children(&self, folder: &str) -> &[usize] {
        self.folders
            .get(folder)
            .map(Vec::as_slice)
            .unwrap_or_default()
    }
    pub fn has_folder(&self, folder: &str) -> bool {
        self.folders.contains_key(folder)
    }

    /// Recursively computes `(subfolder_count, file_count, total_uncompressed, total_packed)`
    /// inside `folder` (pass `""` for the entire archive).
    pub fn folder_stats(&self, folder: &str) -> (usize, usize, u64, Option<u64>) {
        let mut subfolders = 0usize;
        let mut files = 0usize;
        let mut total_size = 0u64;
        let mut total_packed = 0u64;
        let mut has_packed = false;
        let mut stack: Vec<usize> = self.children(folder).to_vec();
        while let Some(id) = stack.pop() {
            let entry = &self.entries[id];
            if entry.directory {
                subfolders += 1;
                stack.extend_from_slice(self.children(&entry.path));
            } else {
                files += 1;
                total_size = total_size.saturating_add(entry.size.unwrap_or(0));
                if let Some(packed) = entry.packed_size {
                    has_packed = true;
                    total_packed = total_packed.saturating_add(packed);
                }
            }
        }
        (
            subfolders,
            files,
            total_size,
            has_packed.then_some(total_packed),
        )
    }

    /// Smart extraction decides dynamically whether to wrap the archive in a dedicated subfolder:
    /// - Ignores OS metadata noise at the root (`__MACOSX`, `.DS_Store`, `Thumbs.db`, `desktop.ini`).
    /// - `0` or `1` useful root item (file or folder) -> extract directly (`false`).
    /// - `2` loose files at root (no directories) -> extract directly (`false`).
    /// - `2` root items where at least `1` is a directory -> create wrapper folder (`true`).
    /// - `3+` useful root items -> create wrapper folder (`true`).
    pub fn smart_needs_subfolder(&self) -> bool {
        let mut useful_files = 0usize;
        let mut useful_dirs = 0usize;
        for &id in self.children("") {
            let Some(entry) = self.entries.get(id) else {
                continue;
            };
            if is_os_metadata_root(entry.name()) {
                continue;
            }
            if entry.directory {
                useful_dirs += 1;
            } else {
                useful_files += 1;
            }
        }
        smart_needs_subfolder_counts(useful_files, useful_dirs)
    }

    /// Returns direct children of `folder` when `query` is empty, or recursively searches
    /// every entry in the archive by relative path when `query` is non-empty.
    pub fn filter_entries(&self, folder: &str, query: &str) -> Vec<usize> {
        let needle = query.trim().to_lowercase();
        if needle.is_empty() {
            return self.children(folder).to_vec();
        }
        self.entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.path.to_lowercase().contains(&needle))
            .map(|(id, _)| id)
            .collect()
    }

    #[cfg(feature = "desktop")]
    pub fn clipboard_entries<'a>(
        &'a self,
        roots: &[usize],
        folder: &str,
        password: Option<&str>,
    ) -> Result<Vec<(&'a Entry, &'a str)>> {
        self.check()?;
        let mut entries = self.expand(roots)?;
        if password.is_none() && entries.iter().any(|e| e.encrypted) {
            return Err(Error::password());
        }
        entries.sort_unstable_by_key(|entry| &entry.path);
        let mut seen = HashSet::new();
        entries
            .into_iter()
            .map(|entry| {
                let relative = if folder.is_empty() {
                    entry.path.as_str()
                } else {
                    entry
                        .path
                        .strip_prefix(folder)
                        .and_then(|path| path.strip_prefix('/'))
                        .ok_or_else(|| {
                            Error::new("Clipboard selection is outside the current folder.")
                        })?
                };
                safe_path(Path::new(""), relative)?;
                if entry.special || !seen.insert(disk_key(relative)) {
                    return Err(Error::new(format!(
                        "Incompatible clipboard entry: {relative}"
                    )));
                }
                Ok((entry, relative))
            })
            .collect()
    }

    fn check(&self) -> Result<()> {
        let meta = fs::metadata(&self.path)?;
        if meta.len() != self.bytes || meta.modified()? != self.stamp {
            return Err(Error::new(
                "Archive changed on disk. Reload it before continuing.",
            ));
        }
        Ok(())
    }

    fn expand(&self, roots: &[usize]) -> Result<Vec<&Entry>> {
        let mut pending: Vec<_> = roots.to_vec();
        let mut selected = Vec::new();
        let mut seen = HashSet::new();
        while let Some(id) = pending.pop() {
            let entry = self
                .entries
                .get(id)
                .ok_or_else(|| Error::new("Selection is no longer available."))?;
            if self.duplicates.contains(&entry.path) {
                return Err(Error::new(format!(
                    "Duplicate archive entry: {}",
                    entry.path
                )));
            }
            if !seen.insert(id) {
                continue;
            }
            selected.push(entry);
            if entry.directory {
                pending.extend(self.children(&entry.path));
            }
        }
        Ok(selected)
    }
}

#[derive(Clone, Copy)]
pub struct Format {
    pub label: &'static str,
    pub suffix: &'static str,
    pub kind: &'static str,
    wrapper: Option<&'static str>,
}

impl Format {
    pub fn password(self) -> bool {
        matches!(self.kind, "7z" | "zip")
    }
    pub fn compression(self) -> bool {
        self.password() || self.wrapper.is_some()
    }
}

pub const FORMATS: [Format; 7] = [
    Format {
        label: "ZIP",
        suffix: "zip",
        kind: "zip",
        wrapper: None,
    },
    Format {
        label: "7z",
        suffix: "7z",
        kind: "7z",
        wrapper: None,
    },
    Format {
        label: "TAR",
        suffix: "tar",
        kind: "tar",
        wrapper: None,
    },
    Format {
        label: "TAR.GZ",
        suffix: "tar.gz",
        kind: "tar",
        wrapper: Some("gzip"),
    },
    Format {
        label: "TAR.BZ2",
        suffix: "tar.bz2",
        kind: "tar",
        wrapper: Some("bzip2"),
    },
    Format {
        label: "TAR.XZ",
        suffix: "tar.xz",
        kind: "tar",
        wrapper: Some("xz"),
    },
    Format {
        label: "WIM",
        suffix: "wim",
        kind: "wim",
        wrapper: None,
    },
];

pub struct CreateOptions<'a> {
    pub format: Format,
    pub level: u8,
    pub password: Option<&'a str>,
    pub headers: bool,
}

#[derive(Clone, Copy, Default)]
pub struct CreateSettings {
    pub verify: bool,
    pub solid: Option<bool>,
    pub volume_bytes: Option<u64>,
}

pub fn parent(path: &str) -> &str {
    path.rsplit_once('/').map(|(dir, _)| dir).unwrap_or("")
}

fn is_os_metadata_root(name: &str) -> bool {
    name.eq_ignore_ascii_case("__MACOSX")
        || name.eq_ignore_ascii_case(".DS_Store")
        || name.eq_ignore_ascii_case("Thumbs.db")
        || name.eq_ignore_ascii_case("desktop.ini")
}

fn smart_needs_subfolder_counts(useful_files: usize, useful_dirs: usize) -> bool {
    match useful_files + useful_dirs {
        0 | 1 => false,
        2 => useful_dirs > 0,
        _ => true,
    }
}

/// Evaluates the Smart extraction subfolder heuristic directly from top-level extracted paths
/// in a staging directory, avoiding a separate pre-listing pass for streaming archives.
pub fn smart_needs_subfolder_for_roots(roots: &[PathBuf]) -> bool {
    let mut useful_files = 0usize;
    let mut useful_dirs = 0usize;
    for path in roots {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy())
            .unwrap_or_default();
        if is_os_metadata_root(&name) {
            continue;
        }
        if fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_dir()) {
            useful_dirs += 1;
        } else {
            useful_files += 1;
        }
    }
    smart_needs_subfolder_counts(useful_files, useful_dirs)
}

pub fn temporary(parent: Option<&Path>) -> Result<TempDir> {
    let mut builder = Builder::new();
    builder.prefix("mithrilzip-");
    Ok(if let Some(parent) = parent {
        builder.tempdir_in(parent)?
    } else {
        builder.tempdir()?
    })
}

/// Atomically moves `source` onto `target`, backing up any existing item at `target` in a sibling
/// temporary directory and rolling it back if moving `source` fails.
pub fn replace_path(source: &Path, target: &Path) -> Result<()> {
    let Some(existing_meta) = fs::symlink_metadata(target).ok() else {
        move_new(source, target)?;
        return Ok(());
    };
    let parent = target
        .parent()
        .ok_or_else(|| Error::new("Invalid destination path."))?;
    let backup_dir = temporary(Some(parent))?;
    let backup_path = backup_dir
        .path()
        .join(target.file_name().unwrap_or_default());
    move_new(target, &backup_path)?;
    if let Err(err) = move_new(source, target) {
        let _ = move_new(&backup_path, target);
        return Err(err.into());
    }
    if existing_meta.file_type().is_dir() {
        let _ = fs::remove_dir_all(&backup_path);
    } else {
        let _ = fs::remove_file(&backup_path);
    }
    Ok(())
}

impl Engine {
    pub fn new(executable: PathBuf) -> Self {
        Self {
            executable,
            extract_threads: None,
            extract_progress: None,
            performance: None,
            sevenz_extract_mode: SevenZipExtractMode::Auto,
        }
    }

    pub fn with_sevenz_extract_mode(mut self, mode: SevenZipExtractMode) -> Self {
        self.sevenz_extract_mode = mode;
        self
    }

    pub fn with_extract_threads(mut self, threads: usize) -> Self {
        self.extract_threads = Some(threads.max(1));
        self
    }

    pub(crate) fn extract_thread_budget(&self) -> Option<usize> {
        let plan = self.performance.as_ref().map(Controller::plan);
        match (self.extract_threads, plan) {
            (Some(requested), Some(plan)) if plan.background => Some(requested.min(plan.threads)),
            (Some(requested), _) => Some(requested),
            (None, Some(plan)) => Some(plan.threads),
            (None, None) => None,
        }
    }

    pub fn with_extract_progress(mut self, percent: Arc<AtomicU8>) -> Self {
        self.extract_progress = Some(percent);
        self
    }

    pub fn with_performance(mut self, performance: Controller) -> Self {
        self.performance = Some(performance);
        self
    }

    pub fn discover() -> Result<Self> {
        if let Some(path) = env::var_os("MITHRILZIP_7ZIP").map(PathBuf::from) {
            return if path.is_file() {
                Ok(Self::new(fs::canonicalize(path)?))
            } else {
                Err(Error::new(
                    "MITHRILZIP_7ZIP does not point to an executable.",
                ))
            };
        }
        let mut folders = Vec::new();
        if let Some(dir) = env::current_exe()?.parent() {
            folders.push(dir.join("engine"));
        }
        if cfg!(windows)
            && let Some(dir) = env::var_os("ProgramFiles")
        {
            folders.push(PathBuf::from(dir).join("7-Zip"));
        }
        if let Some(path) = env::var_os("PATH") {
            folders.extend(env::split_paths(&path).filter(|dir| dir.is_absolute()));
        }
        let names = if cfg!(windows) {
            ["7z.exe", "7zz.exe"]
        } else {
            ["7zz", "7z"]
        };
        folders.iter().flat_map(|folder| names.map(|name| folder.join(name)))
            .find(|path| path.is_file()).map(Self::new)
            .ok_or_else(|| Error::new("7-Zip engine missing. Use the complete MithrilZip package or set MITHRILZIP_7ZIP."))
    }

    pub fn open(
        &self,
        path: &Path,
        password: Option<&str>,
        cancel: &AtomicBool,
    ) -> Result<Archive> {
        let requested = env::current_dir()?.join(path);
        let (path, redirected_from) = match resolve_primary_volume(&requested) {
            VolumeResolution::Primary(p) => (p, None),
            VolumeResolution::Redirected { requested, primary } => (primary, Some(requested)),
            VolumeResolution::MissingPrimary { expected_name, .. } => {
                return Err(Error::missing_primary_volume(expected_name));
            }
        };
        let meta = fs::metadata(&path)?;
        let stamp = meta.modified()?;
        let probed = probe_backend(&path);
        let listing = self.open_with_backend(&path, probed, password, cancel)?;

        let format = match &listing.wrapper {
            Some(kind) => format!("{} + {kind}", listing.format),
            None => listing.format.clone(),
        };
        let caps = archive_write_capabilities(&path);
        let read_only_reason = if listing.volumes {
            Some(ReadOnlyReason::MultiVolume)
        } else if listing.wrapper.is_some() {
            Some(ReadOnlyReason::CompressedTar)
        } else if !caps.editable {
            caps.reason
        } else if !matches!(listing.format.as_str(), "zip" | "7z" | "tar" | "wim")
            || !path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case(&listing.format))
        {
            Some(ReadOnlyReason::UnsupportedFormat(format!(
                ".{}",
                listing.format
            )))
        } else {
            None
        };
        let editable = read_only_reason.is_none();
        let comment = listing.comment;
        let file_count = listing
            .entries
            .iter()
            .filter(|item| !item.directory)
            .count();
        let (entries, folders, duplicates) = index(listing.entries);
        let archive = Archive {
            path,
            redirected_from,
            backend: listing.backend,
            format,
            bytes: meta.len(),
            file_count,
            encrypted: listing.headers || listing.encrypted,
            editable,
            read_only_reason,
            comment,
            hidden: listing.hidden,
            entries,
            folders,
            duplicates,
            payload: listing.payload,
            stamp,
            headers: listing.headers,
            _temporary: listing.temporary,
            native_meta: listing
                .zip_meta
                .map(NativeMeta::Zip)
                .or_else(|| listing.sevenz_meta.map(NativeMeta::SevenZip))
                .or_else(|| listing.iso_meta.map(NativeMeta::Iso))
                .or_else(|| listing.deb_meta.map(NativeMeta::Deb))
                .map(Arc::new),
        };
        archive.check()?;
        Ok(archive)
    }

    fn open_with_backend(
        &self,
        path: &Path,
        probed: BackendKind,
        password: Option<&str>,
        cancel: &AtomicBool,
    ) -> Result<ArchiveListing> {
        let progress = self.extract_progress.as_deref();
        let primary = match probed {
            BackendKind::NativeZip => {
                NativeZipBackend::new().list(path, password, progress, cancel)
            }
            BackendKind::NativeTar => {
                NativeTarBackend::new().list(path, password, progress, cancel)
            }
            BackendKind::NativeSevenZip => {
                NativeSevenZipBackend::new().list(path, password, progress, cancel)
            }
            BackendKind::NativeIso => {
                NativeIsoBackend::new().list(path, password, progress, cancel)
            }
            BackendKind::NativeDeb => {
                NativeDebBackend::new().list(path, password, progress, cancel)
            }
            BackendKind::NativeCab => {
                NativeCabBackend::new().list(path, password, progress, cancel)
            }
            BackendKind::SevenZip => {
                SevenZipBackend::new(self).list(path, password, progress, cancel)
            }
        };
        match primary {
            Ok(listing) => Ok(listing),
            Err(BackendError::Fallback) => {
                match SevenZipBackend::new(self).list(path, password, progress, cancel) {
                    Ok(listing) => Ok(listing),
                    Err(BackendError::Fatal(error)) => Err(error),
                    Err(BackendError::Fallback) => {
                        Err(Error::new("Failed to list archive with 7-Zip fallback."))
                    }
                }
            }
            Err(BackendError::Fatal(error)) => Err(error),
        }
    }

    pub fn extract(
        &self,
        archive: &Archive,
        destination: &Path,
        roots: Option<&[usize]>,
        password: Option<&str>,
        cancel: &AtomicBool,
    ) -> Result<Vec<PathBuf>> {
        archive.check()?;
        if fs::read_dir(destination)?.next().is_some() {
            return Err(Error::new("Extraction staging directory is not empty."));
        }
        if roots.is_none() && archive.hidden > 0 {
            return Err(Error::new(
                "Archive has incompatible paths. Choose the items to extract.",
            ));
        }
        let roots = roots.unwrap_or_else(|| archive.children(""));
        let selected = archive.expand(roots)?;
        let mut expected: HashMap<&str, Option<&Entry>> = HashMap::new();
        for entry in &selected {
            if entry.special {
                return Err(Error::new(format!(
                    "Links and special items cannot be extracted: {}",
                    entry.path
                )));
            }
            expected.insert(&entry.path, Some(entry));
        }
        for entry in &selected {
            let mut path = parent(&entry.path);
            while !path.is_empty() {
                if expected
                    .get(path)
                    .is_some_and(|item| item.is_some_and(|item| !item.directory))
                {
                    return Err(Error::new(format!(
                        "Path is both a file and a folder: {path}"
                    )));
                }
                if expected.contains_key(path) {
                    break;
                }
                expected.insert(path, None);
                path = parent(path);
            }
        }
        let mut canonical = HashSet::new();
        for path in expected.keys() {
            safe_path(destination, path)?;
            if !canonical.insert(disk_key(path)) {
                return Err(Error::new(format!("Conflicting output path: {path}")));
            }
        }

        let zone_identifier = read_zone_identifier(&archive.path);
        let motw_targets: Vec<PathBuf> = if zone_identifier.is_some() {
            expected
                .iter()
                .filter_map(|(rel, entry)| {
                    entry
                        .filter(|e| !e.directory)
                        .and_then(|_| safe_path(destination, rel).ok())
                })
                .collect()
        } else {
            Vec::new()
        };

        let req = ExtractRequest {
            archive,
            destination,
            selected: &selected,
            password,
            threads: self.extract_thread_budget(),
        };
        let progress = self.extract_progress.as_deref();
        let primary = match archive.backend {
            BackendKind::NativeZip => NativeZipBackend::new().extract(&req, progress, cancel),
            BackendKind::NativeTar => NativeTarBackend::new().extract(&req, progress, cancel),
            BackendKind::NativeSevenZip => {
                NativeSevenZipBackend::with_extract_mode(self.sevenz_extract_mode)
                    .extract(&req, progress, cancel)
            }
            BackendKind::NativeIso => NativeIsoBackend::new().extract(&req, progress, cancel),
            BackendKind::NativeDeb => NativeDebBackend::new().extract(&req, progress, cancel),
            BackendKind::NativeCab => NativeCabBackend::new().extract(&req, progress, cancel),
            BackendKind::SevenZip => SevenZipBackend::new(self).extract(&req, progress, cancel),
        };
        match primary {
            Ok(_) => {}
            Err(BackendError::Fallback) => {
                match SevenZipBackend::new(self).extract(&req, progress, cancel) {
                    Ok(_) => {}
                    Err(BackendError::Fatal(error)) => return Err(error),
                    Err(BackendError::Fallback) => {
                        return Err(Error::new("Failed to extract archive with 7-Zip fallback."));
                    }
                }
            }
            Err(BackendError::Fatal(error)) => return Err(error),
        }
        check(cancel)?;
        archive.check()?;
        verify(destination, expected)?;
        propagate_zone_identifier(zone_identifier.as_deref(), &motw_targets, cancel)?;
        roots
            .iter()
            .map(|id| safe_path(destination, &archive.entries[*id].path))
            .collect()
    }

    /// Extracts an entire archive directly to `destination` without a prior `open()` listing pass
    /// when backed by `NativeTarBackend` (single-pass streaming decompression). Falls back
    /// transparently to `open` + `extract` for other backends or recoverable `Fallback` errors.
    pub fn extract_direct(
        &self,
        path: &Path,
        destination: &Path,
        password: Option<&str>,
        cancel: &AtomicBool,
    ) -> Result<Vec<PathBuf>> {
        check(cancel)?;
        let requested = env::current_dir()?.join(path);
        let resolved = match resolve_primary_volume(&requested) {
            VolumeResolution::Primary(p) => p,
            VolumeResolution::Redirected { primary, .. } => primary,
            VolumeResolution::MissingPrimary { expected_name, .. } => {
                return Err(Error::missing_primary_volume(expected_name));
            }
        };
        if fs::read_dir(destination)?.next().is_some() {
            return Err(Error::new("Extraction staging directory is not empty."));
        }

        if probe_backend(&resolved) == BackendKind::NativeTar {
            let zone_identifier = read_zone_identifier(&resolved);
            let progress = self.extract_progress.as_deref();
            match NativeTarBackend::new().extract_all_direct(
                &resolved,
                destination,
                progress,
                cancel,
            ) {
                Ok(direct) => {
                    check(cancel)?;
                    propagate_zone_identifier(
                        zone_identifier.as_deref(),
                        &direct.extracted_files,
                        cancel,
                    )?;
                    return Ok(direct.roots);
                }
                Err(BackendError::Fallback) => {}
                Err(BackendError::Fatal(error)) => return Err(error),
            }
        }

        let archive = self.open(&resolved, password, cancel)?;
        self.extract(&archive, destination, None, password, cancel)
    }

    pub fn test(
        &self,
        archive: &Archive,
        password: Option<&str>,
        cancel: &AtomicBool,
    ) -> Result<()> {
        archive.check()?;
        let progress = self.extract_progress.as_deref();
        let primary = match archive.backend {
            BackendKind::NativeZip => {
                NativeZipBackend::new().test_integrity(archive, password, progress, cancel)
            }
            BackendKind::NativeTar => {
                NativeTarBackend::new().test_integrity(archive, password, progress, cancel)
            }
            BackendKind::NativeSevenZip => {
                NativeSevenZipBackend::with_extract_mode(self.sevenz_extract_mode)
                    .test_integrity(archive, password, progress, cancel)
            }
            BackendKind::NativeIso => {
                NativeIsoBackend::new().test_integrity(archive, password, progress, cancel)
            }
            BackendKind::NativeDeb => {
                NativeDebBackend::new().test_integrity(archive, password, progress, cancel)
            }
            BackendKind::NativeCab => {
                NativeCabBackend::new().test_integrity(archive, password, progress, cancel)
            }
            BackendKind::SevenZip => {
                SevenZipBackend::new(self).test_integrity(archive, password, progress, cancel)
            }
        };
        match primary {
            Ok(_) => {}
            Err(BackendError::Fallback) => {
                match SevenZipBackend::new(self).test_integrity(archive, password, progress, cancel)
                {
                    Ok(_) => {}
                    Err(BackendError::Fatal(error)) => return Err(error),
                    Err(BackendError::Fallback) => {
                        return Err(Error::new("Failed to test archive with 7-Zip fallback."));
                    }
                }
            }
            Err(BackendError::Fatal(error)) => return Err(error),
        }
        archive.check()
    }

    pub fn hash(&self, path: &Path, cancel: &AtomicBool) -> Result<String> {
        let path = env::current_dir()?.join(path);
        let result = self.run(
            "h",
            &[
                arg("-ba"),
                arg("-scrcSHA256"),
                arg("--"),
                path.into_os_string(),
            ],
            None,
            None,
            cancel,
        )?;
        result
            .lines()
            .filter_map(|line| line.split_whitespace().next())
            .find(|word| word.len() == 64 && word.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .map(str::to_owned)
            .ok_or_else(|| Error::new("The engine did not report a SHA-256 digest."))
    }

    pub fn create(
        &self,
        target: &Path,
        sources: &[PathBuf],
        options: CreateOptions<'_>,
        cancel: &AtomicBool,
    ) -> Result<()> {
        self.create_with_settings(target, sources, options, CreateSettings::default(), cancel)
            .map(|_| ())
    }

    pub fn create_with_settings(
        &self,
        target: &Path,
        sources: &[PathBuf],
        options: CreateOptions<'_>,
        settings: CreateSettings,
        cancel: &AtomicBool,
    ) -> Result<PathBuf> {
        validate_password(options.password)?;
        if options.password.is_some() && !options.format.password() {
            return Err(Error::new(
                "This format does not support password protection.",
            ));
        }
        if options.format.kind == "zip" {
            zip_password(options.password)?;
        }
        if target.exists() {
            return Err(Error::new("There is already an item at this destination."));
        }
        let sources = inputs(sources, target)?;
        let stage = temporary(target.parent())?;
        let list_dir = temporary(None)?;
        let include = write_list(list_dir.path(), sources.iter().map(String::as_str))?;
        let name = target
            .file_name()
            .ok_or_else(|| Error::new("Missing destination file name."))?;
        let output = stage.path().join(name);
        let volume_destination = if let Some(bytes) = settings.volume_bytes {
            if bytes == 0 || !matches!(options.format.kind, "zip" | "7z") {
                return Err(Error::new(
                    "Split volumes require ZIP or 7z and a positive volume size.",
                ));
            }
            let mut name = name.to_os_string();
            name.push(".volumes");
            let folder = target.with_file_name(name);
            if fs::symlink_metadata(&folder).is_ok() {
                return Err(Error::new("The volume output folder already exists."));
            }
            Some((folder, bytes))
        } else {
            None
        };
        let inner = if options.format.wrapper.is_some() {
            stage.path().join("contents.tar")
        } else {
            output.clone()
        };
        let mut flags = vec![
            arg(format!("-t{}", options.format.kind)),
            arg("-y"),
            arg("-spd"),
            arg("-sse"),
            flag("-i@", &include),
        ];
        if options.format.password() {
            flags.push(arg(format!("-mx={}", options.level)));
            self.compression_budget(&mut flags, options.format.kind, cancel);
        }
        if options.format.kind == "7z"
            && let Some(solid) = settings.solid
        {
            flags.push(arg(if solid { "-ms=on" } else { "-ms=off" }));
        }
        if let Some((_, bytes)) = &volume_destination {
            flags.push(arg(format!("-v{bytes}b")));
        }
        if options.password.is_some() {
            flags.push(arg("-p"));
            flags.push(arg(if options.format.kind == "zip" {
                "-mem=AES256"
            } else if options.headers {
                "-mhe=on"
            } else {
                "-mhe=off"
            }));
        }
        flags.extend([arg("--"), inner.into_os_string()]);
        self.run("a", &flags, options.password, None, cancel)?;
        if let Some(wrapper) = options.format.wrapper {
            let mut flags = vec![
                arg(format!("-t{wrapper}")),
                arg(format!("-mx={}", options.level.max(1))),
                arg("-y"),
            ];
            self.compression_budget(&mut flags, wrapper, cancel);
            flags.extend([
                arg("--"),
                output.clone().into_os_string(),
                arg("contents.tar"),
            ]);
            self.run("a", &flags, None, Some(stage.path()), cancel)?;
        }
        let staged_archive = if volume_destination.is_some() {
            let mut first = output.as_os_str().to_os_string();
            first.push(".001");
            PathBuf::from(first)
        } else {
            output
        };
        if settings.verify {
            self.run(
                "t",
                &[
                    arg("-y"),
                    arg("--"),
                    staged_archive.clone().into_os_string(),
                ],
                options.password,
                None,
                cancel,
            )?;
        }
        check(cancel)?;
        if let Some((folder, _)) = volume_destination {
            if !staged_archive.is_file() {
                return Err(Error::new("The first split volume is missing."));
            }
            let first = folder.join(
                staged_archive
                    .file_name()
                    .ok_or_else(|| Error::new("Invalid volume name."))?,
            );
            move_new(stage.path(), &folder)?;
            Ok(first)
        } else {
            move_new(&staged_archive, target)?;
            Ok(target.to_path_buf())
        }
    }

    pub fn add(
        &self,
        archive: &Archive,
        sources: &[PathBuf],
        password: Option<&str>,
        cancel: &AtomicBool,
    ) -> Result<()> {
        self.add_in_folder(archive, sources, "", password, cancel)
    }

    pub fn add_in_folder(
        &self,
        archive: &Archive,
        sources: &[PathBuf],
        target_folder: &str,
        password: Option<&str>,
        cancel: &AtomicBool,
    ) -> Result<()> {
        if !archive.editable {
            return Err(Error::new("This archive is read-only."));
        }
        let items = inputs(sources, &archive.path)?;
        if NativeZipBackend::can_native_edit(archive, password) {
            match NativeZipBackend::new().add_entries(archive, sources, target_folder, cancel) {
                Ok(()) => return Ok(()),
                Err(BackendError::Fallback) => {}
                Err(BackendError::Fatal(error)) => return Err(error),
            }
        }
        let mut extra = vec![arg("-sse")];
        self.compression_budget(&mut extra, &archive.format, cancel);
        if archive.encrypted {
            if password.is_none() {
                return Err(Error::password());
            }
            if archive.format == "zip" {
                zip_password(password)?;
                extra.push(arg("-mem=AES256"));
            }
            self.test(archive, password, cancel)?;
            if !archive.headers {
                extra.push(arg("-p"));
            }
        }
        let folder = target_folder.trim_matches('/');
        if folder.is_empty() {
            return self.edit_in_cwd(
                archive,
                "a",
                items.iter().map(String::as_str),
                extra,
                None,
                password,
                cancel,
            );
        }
        let stage_tree = temporary(None)?;
        let dest_dir = safe_path(stage_tree.path(), folder)?;
        fs::create_dir_all(&dest_dir)?;
        let mut relative_items = Vec::with_capacity(sources.len());
        for source in sources {
            check(cancel)?;
            let name = source
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or_else(|| Error::new("Invalid source file name."))?;
            let staged_dest = dest_dir.join(name);
            stage_source_no_links(source, &staged_dest, cancel)?;
            relative_items.push(format!("{folder}/{name}"));
        }
        self.edit_in_cwd(
            archive,
            "a",
            relative_items.iter().map(String::as_str),
            extra,
            Some(stage_tree.path()),
            password,
            cancel,
        )
    }

    pub fn rename(
        &self,
        archive: &Archive,
        entry_id: usize,
        new_name: &str,
        password: Option<&str>,
        cancel: &AtomicBool,
    ) -> Result<()> {
        if !archive.editable {
            return Err(Error::new("This archive is read-only."));
        }
        let trimmed = new_name.trim();
        if trimmed.is_empty()
            || trimmed != new_name
            || new_name.contains(['/', '\\', '\0'])
            || !valid_name(new_name)
        {
            return Err(Error::new(format!(
                "Invalid file or folder name: {new_name}"
            )));
        }
        let entry = archive
            .entries
            .get(entry_id)
            .ok_or_else(|| Error::new("Selection is no longer available."))?;
        let dir = parent(&entry.path);
        let new_path = if dir.is_empty() {
            new_name.to_owned()
        } else {
            format!("{dir}/{new_name}")
        };
        if new_path == entry.path {
            return Ok(());
        }
        let new_key = disk_key(&new_path);
        if archive
            .entries
            .iter()
            .enumerate()
            .any(|(idx, other)| idx != entry_id && disk_key(&other.path) == new_key)
        {
            return Err(Error::new(format!(
                "An item named \"{new_name}\" already exists in this folder."
            )));
        }
        let pairs = collect_rename_pairs(archive, entry_id, &new_path)?;
        self.run_rename_pairs(archive, &pairs, password, cancel)
    }

    pub fn move_entries(
        &self,
        archive: &Archive,
        ids: &[usize],
        dest_folder: &str,
        password: Option<&str>,
        cancel: &AtomicBool,
    ) -> Result<()> {
        if !archive.editable {
            return Err(Error::new("This archive is read-only."));
        }
        let dest = dest_folder.trim_matches('/');
        if !dest.is_empty() {
            safe_path(Path::new(""), dest)?;
        }
        let roots = top_level_roots(archive, ids)?;
        if roots.is_empty() {
            return Ok(());
        }
        let mut existing: HashSet<String> =
            archive.entries.iter().map(|e| disk_key(&e.path)).collect();
        let mut pairs = Vec::new();
        for id in roots {
            let entry = &archive.entries[id];
            if parent(&entry.path) == dest {
                continue;
            }
            if entry.directory
                && (dest == entry.path
                    || dest
                        .strip_prefix(&entry.path)
                        .is_some_and(|rest| rest.starts_with('/')))
            {
                return Err(Error::new(
                    "Cannot move a folder into itself or one of its subfolders.",
                ));
            }
            let new_path = if dest.is_empty() {
                entry.name().to_owned()
            } else {
                format!("{dest}/{}", entry.name())
            };
            let new_key = disk_key(&new_path);
            if existing.contains(&new_key) {
                return Err(Error::new(format!(
                    "Destination already contains \"{}\".",
                    entry.name()
                )));
            }
            existing.insert(new_key);
            pairs.extend(collect_rename_pairs(archive, id, &new_path)?);
        }
        if pairs.is_empty() {
            return Ok(());
        }
        self.run_rename_pairs(archive, &pairs, password, cancel)
    }

    pub fn copy_entries(
        &self,
        archive: &Archive,
        ids: &[usize],
        dest_folder: &str,
        password: Option<&str>,
        cancel: &AtomicBool,
    ) -> Result<()> {
        if !archive.editable {
            return Err(Error::new("This archive is read-only."));
        }
        let dest = dest_folder.trim_matches('/');
        if !dest.is_empty() {
            safe_path(Path::new(""), dest)?;
        }
        let roots = top_level_roots(archive, ids)?;
        if roots.is_empty() {
            return Ok(());
        }
        let extract_stage = temporary(None)?;
        let extracted = self.extract(
            archive,
            extract_stage.path(),
            Some(&roots),
            password,
            cancel,
        )?;
        let pack_stage = temporary(None)?;
        let target_dir = if dest.is_empty() {
            pack_stage.path().to_path_buf()
        } else {
            let path = safe_path(pack_stage.path(), dest)?;
            fs::create_dir_all(&path)?;
            path
        };

        let mut existing: HashSet<String> =
            archive.entries.iter().map(|e| disk_key(&e.path)).collect();
        let mut relative_items = Vec::with_capacity(roots.len());
        for (&id, extracted_path) in roots.iter().zip(extracted.iter()) {
            check(cancel)?;
            let entry = &archive.entries[id];
            let name = unique_archive_name(&existing, dest, entry.name(), entry.directory);
            let full_rel = if dest.is_empty() {
                name.clone()
            } else {
                format!("{dest}/{name}")
            };
            existing.insert(disk_key(&full_rel));
            let staged_dest = target_dir.join(&name);
            move_new(extracted_path, &staged_dest)?;
            relative_items.push(full_rel);
        }

        let mut extra = vec![arg("-sse")];
        self.compression_budget(&mut extra, &archive.format, cancel);
        if archive.encrypted {
            if password.is_none() {
                return Err(Error::password());
            }
            if archive.format == "zip" {
                zip_password(password)?;
                extra.push(arg("-mem=AES256"));
            }
            if !archive.headers {
                extra.push(arg("-p"));
            }
        }
        self.edit_in_cwd(
            archive,
            "a",
            relative_items.iter().map(String::as_str),
            extra,
            Some(pack_stage.path()),
            password,
            cancel,
        )
    }

    pub fn delete(
        &self,
        archive: &Archive,
        ids: &[usize],
        password: Option<&str>,
        cancel: &AtomicBool,
    ) -> Result<()> {
        if !archive.editable {
            return Err(Error::new("This archive is read-only."));
        }
        let entries = archive.expand(ids)?;
        if NativeZipBackend::can_native_edit(archive, password) {
            match NativeZipBackend::new().delete_entries(archive, &entries, cancel) {
                Ok(()) => return Ok(()),
                Err(BackendError::Fallback) => {}
                Err(BackendError::Fatal(error)) => return Err(error),
            }
        }
        self.edit_in_cwd(
            archive,
            "d",
            entries.iter().filter_map(|entry| entry.stored.as_deref()),
            Vec::new(),
            None,
            password,
            cancel,
        )
    }

    fn run_rename_pairs(
        &self,
        archive: &Archive,
        pairs: &[(String, String)],
        password: Option<&str>,
        cancel: &AtomicBool,
    ) -> Result<()> {
        if archive.encrypted && password.is_none() {
            return Err(Error::password());
        }
        if NativeZipBackend::can_native_edit(archive, password) {
            match NativeZipBackend::new().rename_entries(archive, pairs, cancel) {
                Ok(()) => return Ok(()),
                Err(BackendError::Fallback) => {}
                Err(BackendError::Fatal(error)) => return Err(error),
            }
        }
        archive.check()?;
        let stage = temporary(archive.path.parent())?;
        let target = stage.path().join(
            archive
                .path
                .file_name()
                .ok_or_else(|| Error::new("Missing archive name."))?,
        );
        fs::copy(&archive.path, &target)?;
        let mut args = vec![
            arg(format!("-t{}", archive.format)),
            arg("-y"),
            arg("-ssc"),
            arg("-spd"),
            arg("--"),
            target.clone().into_os_string(),
        ];
        for (old, new) in pairs {
            args.push(arg(old.as_str()));
            args.push(arg(new.as_str()));
        }
        self.run("rn", &args, password, None, cancel)?;
        check(cancel)?;
        archive.check()?;
        replace(&target, &archive.path)?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn edit_in_cwd<'a>(
        &self,
        archive: &Archive,
        command: &str,
        items: impl Iterator<Item = &'a str>,
        mut extra: Vec<OsString>,
        cwd: Option<&Path>,
        password: Option<&str>,
        cancel: &AtomicBool,
    ) -> Result<()> {
        if !archive.editable {
            return Err(Error::new("This archive is read-only."));
        }
        archive.check()?;
        let stage = temporary(archive.path.parent())?;
        let target = stage.path().join(
            archive
                .path
                .file_name()
                .ok_or_else(|| Error::new("Missing archive name."))?,
        );
        fs::copy(&archive.path, &target)?;
        let list = write_list(stage.path(), items)?;
        extra.extend([
            arg(format!("-t{}", archive.format)),
            arg("-y"),
            arg("-ssc"),
            arg("-spd"),
            flag("-i@", &list),
            arg("--"),
            target.clone().into_os_string(),
        ]);
        self.run(command, &extra, password, cwd, cancel)?;
        check(cancel)?;
        archive.check()?;
        replace(&target, &archive.path)?;
        Ok(())
    }

    fn compression_budget(&self, flags: &mut Vec<OsString>, format: &str, cancel: &AtomicBool) {
        let Some(performance) = &self.performance else {
            return;
        };
        if !matches!(format, "zip" | "7z" | "xz" | "bzip2") {
            return;
        }
        let plan = performance.plan();
        if matches!(format, "zip" | "7z")
            && let Some(memory) = plan.compression_memory_mib
            && self.supports_compression_memory_hint(cancel)
        {
            // 7-Zip's "d" suffix lets the encoder reduce the requested threads for its memory budget.
            flags.push(arg(format!("-mmt={}d", plan.threads)));
            flags.push(arg(format!("-mmemuse={memory}m")));
        } else {
            flags.push(arg(format!("-mmt={}", plan.threads)));
        }
    }

    fn supports_compression_memory_hint(&self, cancel: &AtomicBool) -> bool {
        static CAPABILITY: Mutex<Option<(PathBuf, bool)>> = Mutex::new(None);
        if let Ok(cache) = CAPABILITY.lock()
            && let Some((path, supported)) = &*cache
            && path == &self.executable
        {
            return *supported;
        }
        let Ok(info) = self.run("i", &[], None, None, cancel) else {
            return false;
        };
        let supported = info
            .lines()
            .filter_map(|line| line.trim().strip_prefix("7-Zip "))
            .filter_map(|version| version.split('.').next()?.parse::<u16>().ok())
            .any(|major| major >= 26);
        if let Ok(mut cache) = CAPABILITY.lock() {
            *cache = Some((self.executable.clone(), supported));
        }
        supported
    }

    fn extract_files(
        &self,
        path: &Path,
        destination: &Path,
        list: Option<&Path>,
        format: &str,
        password: Option<&str>,
        cancel: &AtomicBool,
    ) -> Result<()> {
        let mut flags = vec![
            arg("-y"),
            arg("-aos"),
            arg("-snl-"),
            arg("-snh-"),
            arg("-ssc"),
            arg("-spd"),
            flag("-o", destination),
        ];
        if cfg!(windows) {
            flags.push(arg("-snz"));
        }
        if let Some(list) = list {
            flags.push(flag("-i@", list));
        }
        if let Some(threads) = self.extract_thread_budget()
            && supports_extract_threads(format)
        {
            flags.push(arg(format!("-mmt={threads}")));
        }
        flags.extend([arg("--"), path.as_os_str().to_owned()]);
        self.run("x", &flags, password, None, cancel)?;
        Ok(())
    }
}

fn top_level_roots(archive: &Archive, ids: &[usize]) -> Result<Vec<usize>> {
    let mut unique: Vec<usize> = Vec::new();
    let mut seen = HashSet::new();
    for &id in ids {
        if id >= archive.entries.len() {
            return Err(Error::new("Selection is no longer available."));
        }
        if seen.insert(id) {
            unique.push(id);
        }
    }
    let dir_paths: Vec<&str> = unique
        .iter()
        .filter_map(|&id| {
            let e = &archive.entries[id];
            e.directory.then_some(e.path.as_str())
        })
        .collect();
    unique.retain(|&id| {
        let p = archive.entries[id].path.as_str();
        !dir_paths.iter().any(|&dir| {
            p != dir
                && p.strip_prefix(dir)
                    .is_some_and(|rest| rest.starts_with('/'))
        })
    });
    Ok(unique)
}

fn collect_rename_pairs(
    archive: &Archive,
    entry_id: usize,
    new_path: &str,
) -> Result<Vec<(String, String)>> {
    let entry = &archive.entries[entry_id];
    if archive.duplicates.contains(&entry.path) {
        return Err(Error::new(format!(
            "Duplicate archive entry: {}",
            entry.path
        )));
    }
    if let Some(stored) = &entry.stored {
        return Ok(vec![(stored.clone(), new_path.to_owned())]);
    }
    // Synthesized directory (no explicit directory record): rename each stored descendant.
    let prefix = format!("{}/", entry.path);
    let expanded = archive.expand(&[entry_id])?;
    let mut pairs = Vec::new();
    for item in expanded {
        if let Some(stored) = &item.stored
            && let Some(suffix) = item.path.strip_prefix(&prefix)
        {
            pairs.push((stored.clone(), format!("{new_path}/{suffix}")));
        }
    }
    if pairs.is_empty() {
        return Err(Error::new("This folder cannot be renamed."));
    }
    Ok(pairs)
}

fn unique_archive_name(
    existing: &HashSet<String>,
    dest_folder: &str,
    name: &str,
    is_dir: bool,
) -> String {
    let candidate_exists = |candidate: &str| {
        let rel = if dest_folder.is_empty() {
            candidate.to_owned()
        } else {
            format!("{dest_folder}/{candidate}")
        };
        existing.contains(&disk_key(&rel))
    };
    if !candidate_exists(name) {
        return name.to_owned();
    }
    let (stem, ext) = if is_dir {
        (name, "")
    } else if let Some(dot) = name.rfind('.').filter(|&idx| idx > 0) {
        (&name[..dot], &name[dot..])
    } else {
        (name, "")
    };
    for index in 2..=10_000 {
        let candidate = format!("{stem} ({index}){ext}");
        if !candidate_exists(&candidate) {
            return candidate;
        }
    }
    format!("{stem} (copy){ext}")
}

fn stage_source_no_links(source: &Path, dest: &Path, cancel: &AtomicBool) -> Result<()> {
    check(cancel)?;
    let meta = fs::symlink_metadata(source)?;
    if listing::is_reparse(&meta) {
        return Err(Error::new(format!(
            "Links and special items cannot be added: {}",
            source.display()
        )));
    }
    if meta.is_dir() {
        fs::create_dir_all(dest)?;
        for child in fs::read_dir(source)? {
            let child = child?;
            let child_path = child.path();
            let child_name = child.file_name();
            stage_source_no_links(&child_path, &dest.join(child_name), cancel)?;
        }
        return Ok(());
    }
    if !meta.is_file() {
        return Err(Error::new(format!(
            "Unsupported source item: {}",
            source.display()
        )));
    }
    if fs::hard_link(source, dest).is_err() {
        fs::copy(source, dest)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_leaves_no_file_handle_so_archive_can_be_deleted_immediately() {
        let Ok(engine) = Engine::discover() else {
            return;
        };
        let work = temporary(None).unwrap();
        let source = work.path().join("payload.txt");
        fs::write(&source, b"mithrilzip zero handle test").unwrap();
        let stop = AtomicBool::new(false);

        for format in [FORMATS[0], FORMATS[1]] {
            let archive_path = work.path().join(format!("sample.{}", format.kind));
            engine
                .create(
                    &archive_path,
                    std::slice::from_ref(&source),
                    CreateOptions {
                        format,
                        level: 1,
                        password: None,
                        headers: false,
                    },
                    &stop,
                )
                .unwrap();

            let opened = engine.open(&archive_path, None, &stop).unwrap();
            assert_eq!(opened.file_count, 1);
            // Keep `opened` alive while deleting the underlying archive from disk.
            fs::remove_file(&archive_path).unwrap();
            assert!(!archive_path.exists());
            assert!(opened.check().is_err());
        }
    }

    #[test]
    fn extracted_folder_can_be_deleted_immediately_after_extract_and_publish() {
        let Ok(engine) = Engine::discover() else {
            return;
        };
        let work = temporary(None).unwrap();
        let src_dir = work.path().join("R.E.P.O");
        let nested = src_dir.join("Data");
        fs::create_dir_all(&nested).unwrap();
        fs::write(src_dir.join("readme.txt"), b"hello").unwrap();
        fs::write(nested.join("asset.bin"), vec![42u8; 4096]).unwrap();

        let zip = work.path().join("repo.zip");
        let stop = AtomicBool::new(false);
        engine
            .create(
                &zip,
                std::slice::from_ref(&src_dir),
                CreateOptions {
                    format: FORMATS[0],
                    level: 1,
                    password: None,
                    headers: false,
                },
                &stop,
            )
            .unwrap();

        let opened = engine.open(&zip, None, &stop).unwrap();
        let dest = work.path().join("out");
        fs::create_dir_all(&dest).unwrap();
        let stage = temporary(Some(&dest)).unwrap();
        let files = engine
            .extract(&opened, stage.path(), None, None, &stop)
            .unwrap();
        let target = dest.join("R.E.P.O");
        move_new(&files[0], &target).unwrap();
        drop(stage);

        // Immediately delete the extracted directory tree to confirm zero lingering handles.
        fs::remove_dir_all(&target).unwrap();
        assert!(!target.exists());
    }

    #[test]
    fn recursive_filter_and_smart_extract_decision() {
        let Ok(engine) = Engine::discover() else {
            return;
        };
        let work = temporary(None).unwrap();
        let stop = AtomicBool::new(false);

        // Archive 1: single root directory with nested files (smart extract -> NO extra subfolder).
        let single_root = work.path().join("SkyrimMod");
        let plugins = single_root.join("Data").join("SKSE").join("Plugins");
        fs::create_dir_all(&plugins).unwrap();
        fs::write(plugins.join("mod.ini"), b"[General]\nEnabled=1\n").unwrap();
        fs::write(single_root.join("readme.txt"), b"docs").unwrap();
        let single_zip = work.path().join("single.zip");
        engine
            .create(
                &single_zip,
                std::slice::from_ref(&single_root),
                CreateOptions {
                    format: FORMATS[0],
                    level: 1,
                    password: None,
                    headers: false,
                },
                &stop,
            )
            .unwrap();
        let opened_single = engine.open(&single_zip, None, &stop).unwrap();
        assert!(!opened_single.smart_needs_subfolder());

        // Recursive filter finds nested mod.ini from archive root or any subfolder.
        let found = opened_single.filter_entries("", "mod.ini");
        assert_eq!(found.len(), 1);
        assert_eq!(
            opened_single.entries[found[0]].path,
            "SkyrimMod/Data/SKSE/Plugins/mod.ini"
        );
        // Clearing the filter restores direct children of the current folder.
        let restored = opened_single.filter_entries("SkyrimMod", "");
        let names: Vec<&str> = restored
            .iter()
            .map(|&id| opened_single.entries[id].name())
            .collect();
        assert!(names.contains(&"Data"));
        assert!(names.contains(&"readme.txt"));
        assert!(!names.contains(&"mod.ini"));

        // Archive 2: two loose files at root -> smart extract keeps them organic (NO extra folder).
        let loose_a = work.path().join("a.txt");
        let loose_b = work.path().join("b.txt");
        let loose_c = work.path().join("c.txt");
        fs::write(&loose_a, b"a").unwrap();
        fs::write(&loose_b, b"b").unwrap();
        fs::write(&loose_c, b"c").unwrap();
        let pair_zip = work.path().join("pair.zip");
        engine
            .create(
                &pair_zip,
                &[loose_a.clone(), loose_b.clone()],
                CreateOptions {
                    format: FORMATS[0],
                    level: 1,
                    password: None,
                    headers: false,
                },
                &stop,
            )
            .unwrap();
        let opened_pair = engine.open(&pair_zip, None, &stop).unwrap();
        assert!(!opened_pair.smart_needs_subfolder());

        // Archive 3: three loose files at root -> smart extract creates a wrapper subfolder.
        let multi_zip = work.path().join("multi.zip");
        engine
            .create(
                &multi_zip,
                &[loose_a, loose_b, loose_c],
                CreateOptions {
                    format: FORMATS[0],
                    level: 1,
                    password: None,
                    headers: false,
                },
                &stop,
            )
            .unwrap();
        let opened_multi = engine.open(&multi_zip, None, &stop).unwrap();
        assert!(opened_multi.smart_needs_subfolder());
    }

    #[test]
    fn smart_needs_subfolder_covers_all_root_shapes_and_os_metadata_noise() {
        let make_archive = |items: &[(&str, bool)]| -> Archive {
            let raw: Vec<Entry> = items
                .iter()
                .map(|&(path, directory)| Entry {
                    path: path.to_owned(),
                    directory,
                    size: Some(if directory { 0 } else { 12 }),
                    packed_size: Some(if directory { 0 } else { 12 }),
                    modified: String::new(),
                    crc: String::new(),
                    method: String::new(),
                    mode: String::new(),
                    encrypted: false,
                    stored: Some(path.to_owned()),
                    special: false,
                    native_index: None,
                })
                .collect();
            let file_count = raw.iter().filter(|e| !e.directory).count();
            let (entries, folders, duplicates) = index(raw);
            Archive {
                path: PathBuf::from("sample.zip"),
                redirected_from: None,
                backend: BackendKind::NativeZip,
                format: "zip".to_owned(),
                bytes: 0,
                file_count,
                encrypted: false,
                editable: true,
                read_only_reason: None,
                comment: None,
                hidden: 0,
                entries,
                folders,
                duplicates,
                payload: PathBuf::from("sample.zip"),
                stamp: SystemTime::UNIX_EPOCH,
                headers: false,
                _temporary: None,
                native_meta: None,
            }
        };

        // Empty archive -> false (no panic)
        assert!(!make_archive(&[]).smart_needs_subfolder());

        // Only OS metadata noise -> false (no panic)
        assert!(
            !make_archive(&[
                ("__MACOSX", true),
                ("__MACOSX/._foo", false),
                (".DS_Store", false),
                ("thumbs.db", false),
                ("DESKTOP.INI", false),
            ])
            .smart_needs_subfolder()
        );

        // 1 file -> false
        assert!(!make_archive(&[("single.iso", false)]).smart_needs_subfolder());

        // 1 folder -> false
        assert!(!make_archive(&[("MyGame/data.bin", false)]).smart_needs_subfolder());

        // 1 folder + macOS/Windows metadata noise (mixed case) -> false
        assert!(
            !make_archive(&[
                ("MyGame/data.bin", false),
                ("__macosx/._MyGame", false),
                (".ds_store", false),
                ("Thumbs.DB", false),
                ("desktop.ini", false),
            ])
            .smart_needs_subfolder()
        );

        // 2 loose files -> false
        assert!(
            !make_archive(&[("movie.mkv", false), ("movie.srt", false)]).smart_needs_subfolder()
        );

        // 2 loose files + OS metadata -> still false
        assert!(
            !make_archive(&[
                ("movie.mkv", false),
                ("movie.srt", false),
                (".DS_Store", false),
                ("__MACOSX/._movie.mkv", false),
            ])
            .smart_needs_subfolder()
        );

        // 2 items where 1 is a folder -> true
        assert!(
            make_archive(&[("assets/logo.png", false), ("readme.txt", false)])
                .smart_needs_subfolder()
        );

        // 2 folders -> true
        assert!(
            make_archive(&[("bin/app", false), ("docs/guide.md", false)]).smart_needs_subfolder()
        );

        // 3 loose files -> true
        assert!(
            make_archive(&[("a.txt", false), ("b.txt", false), ("c.txt", false)])
                .smart_needs_subfolder()
        );
    }

    #[cfg(windows)]
    #[test]
    fn zone_identifier_propagates_to_extracted_files_without_leaking_handles() {
        let Ok(engine) = Engine::discover() else {
            return;
        };
        let work = temporary(None).unwrap();
        let stop = AtomicBool::new(false);
        let root_dir = work.path().join("Payload");
        fs::create_dir_all(&root_dir).unwrap();
        fs::write(root_dir.join("setup.txt"), b"downloaded content").unwrap();

        let zip = work.path().join("downloaded.zip");
        engine
            .create(
                &zip,
                std::slice::from_ref(&root_dir),
                CreateOptions {
                    format: FORMATS[0],
                    level: 1,
                    password: None,
                    headers: false,
                },
                &stop,
            )
            .unwrap();

        // 1. Archive WITHOUT Zone.Identifier extracts cleanly with no error.
        let clean_archive = engine.open(&zip, None, &stop).unwrap();
        let clean_out = temporary(Some(work.path())).unwrap();
        engine
            .extract(&clean_archive, clean_out.path(), None, None, &stop)
            .unwrap();
        assert!(
            read_zone_identifier(&clean_out.path().join("Payload").join("setup.txt")).is_none()
        );

        // 2. Attach Mark-of-the-Web (ZoneId=3) to the archive and re-extract.
        let motw = b"[ZoneTransfer]\r\nZoneId=3\r\n";
        write_zone_identifier(&zip, motw);
        if read_zone_identifier(&zip).is_none() {
            // Skip assertion only if temp volume doesn't support NTFS ADS (e.g. FAT32/exFAT).
            return;
        }
        let marked_archive = engine.open(&zip, None, &stop).unwrap();
        let marked_out = work.path().join("marked-out");
        fs::create_dir_all(&marked_out).unwrap();
        engine
            .extract(&marked_archive, &marked_out, None, None, &stop)
            .unwrap();

        let extracted_file = marked_out.join("Payload").join("setup.txt");
        let extracted_dir = marked_out.join("Payload");
        assert_eq!(
            read_zone_identifier(&extracted_file).as_deref(),
            Some(motw.as_slice())
        );
        assert!(read_zone_identifier(&extracted_dir).is_none());

        // Immediate deletion succeeds with zero open handles left behind.
        fs::remove_dir_all(&marked_out).unwrap();
        assert!(!marked_out.exists());
    }

    #[test]
    fn detects_linux_and_windows_7zip_password_errors() {
        assert!(exec::is_password_error(
            false,
            "Enter password (will not be echoed):\n",
            "ERROR: E_ABORT\n"
        ));
        assert!(exec::is_password_error(
            false,
            "",
            "ERROR: Can not open encrypted archive. Wrong password?"
        ));
        assert!(exec::is_password_error(
            true,
            "",
            "ERROR: Data Error in encrypted file. Wrong password?"
        ));
        assert!(!exec::is_password_error(
            false,
            "Path = folder/enter password.txt\n",
            "ERROR: Cannot open the file as archive"
        ));
    }
}
