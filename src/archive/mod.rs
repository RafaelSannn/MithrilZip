mod exec;
mod listing;
mod preview;

pub(crate) use self::exec::supports_extract_threads;
pub use self::exec::{move_new, read_zone_identifier, write_zone_identifier};
pub use self::listing::valid_name;
pub use self::preview::PreviewBytes;

use self::exec::{replace, validate_password, zip_password};
use self::listing::{
    Listing, arg, disk_key, flag, index, inputs, is_regular, is_tar_stream, safe_path, stream,
    verify, write_list,
};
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

#[derive(Debug)]
pub struct Error {
    pub detail: String,
    pub needs_password: bool,
    pub canceled: bool,
}

impl Error {
    pub fn new(detail: impl Into<String>) -> Self {
        Self {
            detail: detail.into(),
            needs_password: false,
            canceled: false,
        }
    }
    fn password() -> Self {
        Self {
            detail: String::new(),
            needs_password: true,
            canceled: false,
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
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub path: String,
    pub directory: bool,
    pub size: Option<u64>,
    pub packed_size: Option<u64>,
    pub modified: String,
    pub encrypted: bool,
    stored: Option<String>,
    special: bool,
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
pub struct Archive {
    pub path: PathBuf,
    pub format: String,
    pub bytes: u64,
    pub file_count: usize,
    pub encrypted: bool,
    pub editable: bool,
    pub hidden: usize,
    pub entries: Vec<Entry>,
    folders: HashMap<String, Vec<usize>>,
    duplicates: HashSet<String>,
    payload: PathBuf,
    stamp: SystemTime,
    headers: bool,
    _temporary: Option<TempDir>,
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

    /// Smart extraction avoids creating a duplicate wrapper folder (`Game/Game`) when the archive
    /// already has a single root entry, and wraps multi-item roots in a dedicated subfolder.
    pub fn smart_needs_subfolder(&self) -> bool {
        self.children("").len() > 1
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

pub fn temporary(parent: Option<&Path>) -> Result<TempDir> {
    let mut builder = Builder::new();
    builder.prefix("mithrilzip-");
    Ok(if let Some(parent) = parent {
        builder.tempdir_in(parent)?
    } else {
        builder.tempdir()?
    })
}

impl Engine {
    pub fn new(executable: PathBuf) -> Self {
        Self {
            executable,
            extract_threads: None,
            extract_progress: None,
            performance: None,
        }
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
        let path = env::current_dir()?.join(path);
        let meta = fs::metadata(&path)?;
        let stamp = meta.modified()?;
        let args = [arg("-slt"), arg("--"), path.clone().into_os_string()];
        let outer = Listing::parse(&self.run("l", &args, password, None, cancel)?, &path)?;
        let mut payload = path.clone();
        let mut wrapper = None;
        let mut cache = None;
        let mut listing = outer;

        if stream(&listing.format)
            && let [entry] = listing.entries.as_slice()
            && !entry.special
            && !entry.directory
            && is_tar_stream(entry, &path)
        {
            let staging = temporary(None)?;
            let inner = safe_path(staging.path(), &entry.path)?;
            self.extract_files(
                &path,
                staging.path(),
                None,
                &listing.format,
                password,
                cancel,
            )?;
            if !is_regular(&fs::symlink_metadata(&inner)?) {
                return Err(Error::new("Unexpected inner TAR item."));
            }
            let tar_args = [
                arg("-slt"),
                arg("-ttar"),
                arg("--"),
                inner.clone().into_os_string(),
            ];
            match self.run("l", &tar_args, None, None, cancel) {
                Ok(data) => {
                    let tar = Listing::parse(&data, &inner)?;
                    wrapper = Some(listing.format);
                    listing = tar;
                    cache = Some(staging);
                    payload = inner;
                }
                Err(error) if error.canceled => return Err(error),
                Err(_) => {} // A stream can contain an ordinary file with a TAR-like extension.
            }
        }

        let format = match &wrapper {
            Some(kind) => format!("{} + {kind}", listing.format),
            None => listing.format.clone(),
        };
        let editable = wrapper.is_none()
            && !listing.volumes
            && matches!(listing.format.as_str(), "zip" | "7z" | "tar")
            && path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case(&listing.format));
        let file_count = listing
            .entries
            .iter()
            .filter(|item| !item.directory)
            .count();
        let (entries, folders, duplicates) = index(listing.entries);
        let archive = Archive {
            path,
            format,
            bytes: meta.len(),
            file_count,
            encrypted: listing.headers || listing.encrypted,
            editable,
            hidden: listing.hidden,
            entries,
            folders,
            duplicates,
            payload,
            stamp,
            headers: listing.headers,
            _temporary: cache,
        };
        archive.check()?;
        Ok(archive)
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
        let mut names = Vec::new();
        for entry in &selected {
            if entry.special {
                return Err(Error::new(format!(
                    "Links and special items cannot be extracted: {}",
                    entry.path
                )));
            }
            expected.insert(&entry.path, Some(entry));
            if !entry.directory {
                names.extend(entry.stored.as_deref());
            }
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

        if !names.is_empty() {
            let stage = temporary(None)?;
            let list = write_list(stage.path(), names.into_iter())?;
            self.extract_files(
                &archive.payload,
                destination,
                Some(&list),
                &archive.format,
                password,
                cancel,
            )?;
        }
        check(cancel)?;
        archive.check()?;
        verify(destination, expected)?;
        if let Some(zone_data) = zone_identifier.as_deref() {
            for target in &motw_targets {
                check(cancel)?;
                write_zone_identifier(target, zone_data);
            }
        }
        roots
            .iter()
            .map(|id| safe_path(destination, &archive.entries[*id].path))
            .collect()
    }

    pub fn test(
        &self,
        archive: &Archive,
        password: Option<&str>,
        cancel: &AtomicBool,
    ) -> Result<()> {
        archive.check()?;
        for path in
            [&archive.path, &archive.payload]
                .into_iter()
                .take(if archive.path == archive.payload {
                    1
                } else {
                    2
                })
        {
            self.run(
                "t",
                &[arg("-y"), arg("--"), path.clone().into_os_string()],
                password,
                None,
                cancel,
            )?;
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
        let items = inputs(sources, &archive.path)?;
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
        self.edit(
            archive,
            "a",
            items.iter().map(String::as_str),
            extra,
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
        let entries = archive.expand(ids)?;
        self.edit(
            archive,
            "d",
            entries.iter().filter_map(|entry| entry.stored.as_deref()),
            Vec::new(),
            password,
            cancel,
        )
    }

    fn edit<'a>(
        &self,
        archive: &Archive,
        command: &str,
        items: impl Iterator<Item = &'a str>,
        mut extra: Vec<OsString>,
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
        self.run(command, &extra, password, None, cancel)?;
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

        // Archive 2: multiple loose items at root (smart extract -> creates subfolder).
        let loose_a = work.path().join("a.txt");
        let loose_b = work.path().join("b.txt");
        fs::write(&loose_a, b"a").unwrap();
        fs::write(&loose_b, b"b").unwrap();
        let multi_zip = work.path().join("multi.zip");
        engine
            .create(
                &multi_zip,
                &[loose_a, loose_b],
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
