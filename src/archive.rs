use crate::performance::Controller;
use std::{
    collections::{HashMap, HashSet},
    env,
    ffi::OsString,
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU8, Ordering},
    },
    thread,
    time::{Duration, SystemTime},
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
    pub modified: String,
    pub encrypted: bool,
    stored: Option<String>,
    special: bool,
}

impl Entry {
    pub fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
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

    fn run(
        &self,
        command: &str,
        args: &[OsString],
        password: Option<&str>,
        cwd: Option<&Path>,
        cancel: &AtomicBool,
    ) -> Result<String> {
        check(cancel)?;
        validate_password(password)?;
        let progress = self
            .extract_progress
            .as_deref()
            .filter(|_| matches!(command, "x" | "a"));
        let mut process = Command::new(&self.executable);
        process
            .arg(command)
            .args(["-sccUTF-8", "-scsUTF-8", "-bb0"])
            .arg(if progress.is_some() { "-bsp1" } else { "-bsp0" })
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(cwd) = cwd {
            process.current_dir(cwd);
        }
        #[cfg(windows)]
        let mut background = self
            .performance
            .as_ref()
            .is_some_and(|perf| perf.plan().background);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            use windows_sys::Win32::System::Threading::{
                BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW,
            };
            process.creation_flags(
                CREATE_NO_WINDOW
                    | if background {
                        BELOW_NORMAL_PRIORITY_CLASS
                    } else {
                        0
                    },
            );
        }
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::process::CommandExt;

            unsafe extern "C" {
                fn getpid() -> i32;
                fn getppid() -> i32;
                fn prctl(option: i32, arg2: usize, arg3: usize, arg4: usize, arg5: usize) -> i32;
                fn _exit(status: i32) -> !;
            }
            const PR_SET_PDEATHSIG: i32 = 1;
            const SIGKILL: usize = 9;

            let parent_pid = unsafe { getpid() };
            // SAFETY: Only async-signal-safe syscalls run between fork and exec;
            // checking getppid() closes the race if the parent dies before prctl().
            unsafe {
                process.pre_exec(move || {
                    if prctl(PR_SET_PDEATHSIG, SIGKILL, 0, 0, 0) != 0 {
                        return Err(io::Error::last_os_error());
                    }
                    if getppid() != parent_pid {
                        _exit(128 + SIGKILL as i32);
                    }
                    Ok(())
                });
            }
        }
        let mut child = process.spawn()?;
        #[cfg(windows)]
        let _job = ChildJob::attach(&child);
        let mut out = child.stdout.take().expect("piped stdout");
        let mut err = child.stderr.take().expect("piped stderr");

        let (status, stdout, stderr) = thread::scope(|scope| -> io::Result<_> {
            let output = scope.spawn(move || {
                if let Some(percent) = progress {
                    return read_extract_progress(out, percent);
                }
                let mut data = Vec::new();
                out.read_to_end(&mut data).map(|_| data)
            });
            let errors = scope.spawn(move || {
                let mut data = Vec::new();
                err.read_to_end(&mut data).map(|_| data)
            });
            if let Some(mut stdin) = child.stdin.take()
                && let Some(password) = password
            {
                let _ = writeln!(stdin, "{password}");
            }
            #[cfg(windows)]
            let mut priority_checked = std::time::Instant::now();
            let status = loop {
                if cancel.load(Ordering::Relaxed) {
                    let _ = child.kill();
                    break child.wait()?;
                }
                if let Some(status) = child.try_wait()? {
                    break status;
                }
                #[cfg(windows)]
                if priority_checked.elapsed() >= Duration::from_millis(750)
                    && let Some(performance) = &self.performance
                {
                    use std::os::windows::io::AsRawHandle;
                    use windows_sys::Win32::System::Threading::{
                        BELOW_NORMAL_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, SetPriorityClass,
                    };
                    priority_checked = std::time::Instant::now();
                    let requested = performance.plan().background;
                    if requested != background
                        && unsafe {
                            SetPriorityClass(
                                child.as_raw_handle(),
                                if requested {
                                    BELOW_NORMAL_PRIORITY_CLASS
                                } else {
                                    NORMAL_PRIORITY_CLASS
                                },
                            )
                        } != 0
                    {
                        background = requested;
                    }
                }
                #[cfg(windows)]
                {
                    use std::os::windows::io::AsRawHandle;
                    use windows_sys::Win32::System::Threading::WaitForSingleObject;
                    // Wake on exit instead of sleeping through completion of short listings.
                    unsafe { WaitForSingleObject(child.as_raw_handle(), 12) };
                }
                #[cfg(not(windows))]
                thread::sleep(Duration::from_millis(12));
            };
            Ok((
                status,
                output.join().expect("output reader")?,
                errors.join().expect("error reader")?,
            ))
        })?;
        check(cancel)?;
        let stdout = String::from_utf8_lossy(&stdout);
        if status.success() {
            return Ok(stdout.into_owned());
        }
        let stderr = String::from_utf8_lossy(&stderr);
        if is_password_error(password.is_some(), &stdout, &stderr) {
            return Err(Error::password());
        }
        let log = if stderr.trim().is_empty() {
            stdout.trim()
        } else {
            stderr.trim()
        };
        Err(Error::new(log.chars().take(1100).collect::<String>()))
    }
}

fn is_password_error(password_provided: bool, stdout: &str, stderr: &str) -> bool {
    let details = format!("{stderr}\n{stdout}").to_ascii_lowercase();
    if !password_provided
        && details
            .lines()
            .any(|line| line.trim().starts_with("enter password"))
    {
        return true;
    }
    [
        "wrong password",
        "cannot open encrypted archive",
        "can not open encrypted archive",
        "password is incorrect",
    ]
    .iter()
    .any(|phrase| details.contains(phrase))
}

fn is_scan_progress_frame(frame: &[u8]) -> bool {
    let trimmed = frame
        .iter()
        .position(|&byte| byte != b' ')
        .map_or(&[][..], |idx| &frame[idx..]);
    let digits = trimmed
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    if digits == 0 {
        return false;
    }
    let Some(after_scan) = trimmed[digits..].strip_prefix(b"M Scan") else {
        return false;
    };
    after_scan.is_empty() || after_scan[0] == b' '
}

fn read_extract_progress(mut input: impl Read, percent: &AtomicU8) -> io::Result<Vec<u8>> {
    let mut buffer = [0; 8192];
    let mut frame = Vec::new();
    let mut diagnostics = Vec::new();
    let mut progress_frame = false;
    loop {
        let count = input.read(&mut buffer)?;
        if count == 0 {
            if !progress_frame {
                diagnostics.extend(frame);
            }
            return Ok(diagnostics);
        }
        for &byte in &buffer[..count] {
            match byte {
                b'\r' | b'\n' | 8 => {
                    let scanning = is_scan_progress_frame(&frame);
                    if !progress_frame && !scanning && frame.iter().any(|byte| *byte != b' ') {
                        diagnostics.append(&mut frame);
                        diagnostics.push(b'\n');
                    }
                    frame.clear();
                    progress_frame = false;
                }
                b'%' if !progress_frame && frame.len() <= 4 => {
                    // 7-Zip writes a right-aligned percentage before the optional filename.
                    if let Some(value) = std::str::from_utf8(&frame)
                        .ok()
                        .and_then(|prefix| prefix.trim_start_matches(' ').parse::<u8>().ok())
                        .filter(|value| *value <= 100)
                    {
                        let mut cur = percent.load(Ordering::Relaxed);
                        loop {
                            let next = if cur == PROGRESS_UNKNOWN {
                                value
                            } else {
                                cur.max(value)
                            };
                            match percent.compare_exchange_weak(
                                cur,
                                next,
                                Ordering::Relaxed,
                                Ordering::Relaxed,
                            ) {
                                Ok(_) => break,
                                Err(actual) => cur = actual,
                            }
                        }
                        progress_frame = true;
                    } else {
                        frame.push(byte);
                    }
                }
                _ if !progress_frame => frame.push(byte),
                _ => {}
            }
        }
    }
}

#[cfg(test)]
#[test]
fn extraction_progress_handles_split_frames_and_keeps_errors() {
    let first = b"  0M Scan\r  0M Scan  /tmp/my folder/sub/\x08\x08\x08\r         \r  0%\r    \r 7";
    let rest = b"2% - 99% report.txt\r 40% - earlier file\rERROR: Data error in 98%.txt\r\n";
    let percent = AtomicU8::new(PROGRESS_UNKNOWN);
    let diagnostics =
        read_extract_progress(first.as_slice().chain(rest.as_slice()), &percent).unwrap();

    assert_eq!(percent.load(Ordering::Relaxed), 72);
    assert_eq!(diagnostics, b"ERROR: Data error in 98%.txt\n");

    // Tiny archive finishing before emitting any percentage keeps PROGRESS_UNKNOWN and preserves errors.
    let tiny_err = b"  0M Scan  /tmp/tiny/\x08\x08\rERROR: Disk full\r\n";
    let tiny_percent = AtomicU8::new(PROGRESS_UNKNOWN);
    let tiny_diag = read_extract_progress(tiny_err.as_slice(), &tiny_percent).unwrap();
    assert_eq!(tiny_percent.load(Ordering::Relaxed), PROGRESS_UNKNOWN);
    assert_eq!(tiny_diag, b"ERROR: Disk full\n");
}

struct Listing {
    format: String,
    entries: Vec<Entry>,
    hidden: usize,
    encrypted: bool,
    headers: bool,
    volumes: bool,
}

impl Listing {
    fn parse(output: &str, source: &Path) -> Result<Self> {
        let (head, body) = output
            .split_once("----------")
            .ok_or_else(|| Error::new("Invalid 7-Zip listing."))?;
        let format = head
            .lines()
            .filter_map(|line| line.strip_prefix("Type = "))
            .next_back()
            .ok_or_else(|| Error::new("7-Zip did not identify the archive format."))?
            .to_ascii_lowercase();
        let mut listing = Self {
            format,
            entries: Vec::new(),
            hidden: 0,
            encrypted: false,
            headers: head.contains("Enter password"),
            volumes: head.lines().any(|line| line.starts_with("Volumes = ")),
        };
        let mut fields = HashMap::new();
        for line in body.lines().chain([""]) {
            if line.is_empty() {
                listing.finish(&fields, source);
                fields.clear();
            } else if let Some((key, value)) = line.split_once(" = ") {
                fields.entry(key).or_insert(value);
            }
        }
        Ok(listing)
    }

    fn finish(&mut self, fields: &HashMap<&str, &str>, source: &Path) {
        let get = |key| fields.get(key).copied().unwrap_or("");
        let mut stored = get("Path").to_owned();
        if stored.is_empty() && fields.contains_key("Size") && stream(&self.format) {
            stored = stream_name(source, &self.format);
        }
        if stored.is_empty() {
            return;
        }
        let attrs = get("Attributes");
        let dos = attrs.split(' ').next().unwrap_or("");
        let mode = get("Mode");
        let directory = get("Folder") == "+"
            || dos.contains('D')
            || mode.starts_with('d')
            || stored.ends_with(['/', '\\']);
        let Some(path) = normalize(&stored) else {
            self.hidden += 1;
            return;
        };
        if path.is_empty() {
            if !directory {
                self.hidden += 1;
            }
            return;
        }
        let encrypted = get("Encrypted") == "+";
        self.encrypted |= encrypted;
        let special = ["Symbolic Link", "Hard Link", "Reparse Point"]
            .iter()
            .any(|key| !get(key).is_empty())
            || mode.starts_with(['l', 'b', 'c', 'p', 's'])
            || attrs.contains(" lrw")
            || dos.contains('L');
        self.entries.push(Entry {
            path,
            directory,
            size: get("Size").parse().ok(),
            modified: get("Modified").to_owned(),
            encrypted,
            stored: Some(stored),
            special,
        });
    }
}

type Index = (Vec<Entry>, HashMap<String, Vec<usize>>, HashSet<String>);
fn index(mut entries: Vec<Entry>) -> Index {
    let mut paths = HashSet::new();
    let mut duplicates = HashSet::new();
    for entry in &entries {
        if !paths.insert(entry.path.clone()) {
            duplicates.insert(entry.path.clone());
        }
    }
    let count = entries.len();
    for id in 0..count {
        let mut folder = parent(&entries[id].path).to_owned();
        while !folder.is_empty() && paths.insert(folder.clone()) {
            entries.push(Entry {
                path: folder.clone(),
                directory: true,
                size: None,
                modified: String::new(),
                encrypted: false,
                stored: None,
                special: false,
            });
            folder = parent(&folder).to_owned();
        }
    }
    let mut folders: HashMap<String, Vec<usize>> = HashMap::from([(String::new(), Vec::new())]);
    for (id, entry) in entries.iter().enumerate() {
        folders
            .entry(parent(&entry.path).to_owned())
            .or_default()
            .push(id);
        if entry.directory {
            folders.entry(entry.path.clone()).or_default();
        }
    }
    (entries, folders, duplicates)
}

fn stream(format: &str) -> bool {
    matches!(format, "gzip" | "bzip2" | "xz" | "lzma" | "z" | "zstd")
}
fn stream_name(source: &Path, format: &str) -> String {
    let name = source.file_name().unwrap_or_default().to_string_lossy();
    let ext = source
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    let stem = source.file_stem().unwrap_or_default().to_string_lossy();
    let suffix = match (format, ext.as_str()) {
        ("gzip", "tgz" | "tpz" | "apk")
        | ("bzip2", "tbz" | "tbz2")
        | ("xz", "txz")
        | ("zstd", "tzst")
        | ("z", "taz") => ".tar",
        (_, "") => "~",
        _ => "",
    };
    if suffix == "~" {
        format!("{name}~")
    } else {
        format!("{stem}{suffix}")
    }
}
fn is_tar_stream(entry: &Entry, source: &Path) -> bool {
    let source = source.to_string_lossy().to_ascii_lowercase();
    entry.name().to_ascii_lowercase().ends_with(".tar")
        || [
            ".tar.gz",
            ".tgz",
            ".tar.bz2",
            ".tbz",
            ".tbz2",
            ".tar.xz",
            ".txz",
            ".tar.zst",
            ".tzst",
            ".tar.lzma",
            ".tar.z",
            ".taz",
            ".tpz",
        ]
        .iter()
        .any(|suffix| source.ends_with(suffix))
}

fn normalize(path: &str) -> Option<String> {
    if path.starts_with(['/', '\\']) || path.chars().any(char::is_control) {
        return None;
    }
    let bytes = path.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return None;
    }
    let mut parts = Vec::new();
    for part in path.split(['/', '\\']) {
        if part == ".." {
            return None;
        }
        if !part.is_empty() && part != "." {
            parts.push(part);
        }
    }
    Some(parts.join("/"))
}

fn safe_path(root: &Path, relative: &str) -> Result<PathBuf> {
    let mut output = root.to_path_buf();
    for part in relative.split('/') {
        if !valid_name(part) {
            return Err(Error::new(format!("Incompatible file name: {relative}")));
        }
        output.push(part);
    }
    Ok(output)
}

pub fn valid_name(name: &str) -> bool {
    if name.is_empty() || matches!(name, "." | "..") || name.chars().any(char::is_control) {
        return false;
    }
    if !cfg!(windows) {
        return true;
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    !name.contains(['<', '>', ':', '"', '|', '?', '*', '\\'])
        && !name.ends_with([' ', '.'])
        && !matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        )
        && !stem
            .strip_prefix("COM")
            .or_else(|| stem.strip_prefix("LPT"))
            .is_some_and(|suffix| suffix.chars().count() == 1 && "0123456789¹²³".contains(suffix))
}

fn disk_key(name: &str) -> String {
    if cfg!(windows) {
        name.to_uppercase()
    } else {
        name.to_owned()
    }
}

fn is_reparse(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}
fn is_regular(meta: &fs::Metadata) -> bool {
    meta.is_file() && !is_reparse(meta)
}

fn verify(destination: &Path, mut expected: HashMap<&str, Option<&Entry>>) -> Result<()> {
    let mut pending = vec![destination.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for item in fs::read_dir(directory)? {
            let path = item?.path();
            let relative = path
                .strip_prefix(destination)
                .expect("inside staging")
                .to_string_lossy()
                .replace(std::path::MAIN_SEPARATOR, "/");
            let meta = fs::symlink_metadata(&path)?;
            let planned = expected
                .remove(relative.as_str())
                .ok_or_else(|| Error::new(format!("Unexpected extracted item: {relative}")))?;
            if is_reparse(&meta) {
                return Err(Error::new(format!("Unexpected file link: {relative}")));
            }
            if meta.is_dir() && planned.is_none_or(|item| item.directory) {
                pending.push(path);
            } else if !meta.is_file()
                || !planned.is_some_and(|item| {
                    !item.directory && item.size.is_none_or(|size| meta.len() == size)
                })
            {
                return Err(Error::new(format!(
                    "Incorrect extracted contents: {relative}"
                )));
            }
        }
    }
    for (path, item) in expected {
        if item.is_some_and(|item| !item.directory) {
            return Err(Error::new(format!("Missing extracted item: {path}")));
        }
        fs::create_dir_all(safe_path(destination, path)?)?;
    }
    Ok(())
}

fn arg(value: impl Into<OsString>) -> OsString {
    value.into()
}
fn flag(prefix: &str, path: &Path) -> OsString {
    let mut flag = arg(prefix);
    flag.push(path);
    flag
}
fn write_list<'a>(stage: &Path, paths: impl Iterator<Item = &'a str>) -> Result<PathBuf> {
    let path = stage.join("selection.lst");
    let mut file = io::BufWriter::new(fs::File::create(&path)?);
    for name in paths {
        writeln!(file, "{name}")?;
    }
    file.flush()?;
    Ok(path)
}

fn inputs(paths: &[PathBuf], target: &Path) -> Result<Vec<String>> {
    if paths.is_empty() {
        return Err(Error::new("Select at least one source."));
    }
    let target = disk_key(&env::current_dir()?.join(target).to_string_lossy());
    let mut names = HashSet::new();
    let mut inputs = Vec::new();
    for item in paths {
        let path = env::current_dir()?.join(item);
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| Error::new("Invalid source file name."))?;
        if !valid_name(name) || !names.insert(disk_key(name)) {
            return Err(Error::new(format!(
                "Duplicate or incompatible source name: {name}"
            )));
        }
        let value = path
            .to_str()
            .ok_or_else(|| Error::new("A source path is not Unicode."))?;
        if value.chars().any(char::is_control) {
            return Err(Error::new("Incompatible source path."));
        }
        let key = disk_key(value);
        if target == key
            || target
                .strip_prefix(&key)
                .is_some_and(|rest| rest.starts_with(std::path::MAIN_SEPARATOR))
        {
            return Err(Error::new(
                "Choose a destination outside the selected source folders.",
            ));
        }
        fs::metadata(&path)?;
        inputs.push(value.to_owned());
    }
    Ok(inputs)
}

pub(crate) fn supports_extract_threads(format: &str) -> bool {
    matches!(format, "zip" | "7z" | "rar" | "rar5" | "xz" | "bzip2")
}

fn validate_password(password: Option<&str>) -> Result<()> {
    if password.is_some_and(|p| p.is_empty() || p.contains(['\0', '\r', '\n'])) {
        return Err(Error::new("Password must be a single non-empty line."));
    }
    Ok(())
}
fn zip_password(password: Option<&str>) -> Result<()> {
    if password.is_some_and(|secret| !secret.bytes().all(|byte| (b' '..=b'~').contains(&byte))) {
        return Err(Error::new(
            "ZIP passwords for creation use printable ASCII. 7z supports Unicode passwords.",
        ));
    }
    Ok(())
}

pub fn move_new(source: &Path, target: &Path) -> io::Result<()> {
    #[cfg(windows)]
    {
        windows_move(source, target, false)
    }
    #[cfg(target_os = "linux")]
    {
        use rustix::fs::{CWD, RenameFlags, renameat_with};
        renameat_with(CWD, source, CWD, target, RenameFlags::NOREPLACE).map_err(Into::into)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        if target.exists() {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        fs::rename(source, target)
    }
}

#[cfg(windows)]
struct ChildJob(windows_sys::Win32::Foundation::HANDLE);

#[cfg(windows)]
impl ChildJob {
    fn attach(child: &std::process::Child) -> Option<Self> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::JobObjects::*;

        // An unnamed, non-inheritable job owns only this operation's worker.
        let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if handle.is_null() {
            return None;
        }
        let job = Self(handle);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let attached = unsafe {
            SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                std::ptr::from_ref(&limits).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            ) != 0
                && AssignProcessToJobObject(job.0, child.as_raw_handle()) != 0
        };
        attached.then_some(job)
    }
}

#[cfg(windows)]
impl Drop for ChildJob {
    fn drop(&mut self) {
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0) };
    }
}
fn replace(source: &Path, target: &Path) -> io::Result<()> {
    #[cfg(windows)]
    {
        windows_move(source, target, true)
    }
    #[cfg(not(windows))]
    {
        fs::rename(source, target)
    }
}

#[cfg(windows)]
fn windows_move(source: &Path, target: &Path, replace: bool) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{MoveFileW, ReplaceFileW};
    let wide = |path: &Path| {
        path.as_os_str()
            .encode_wide()
            .chain([0])
            .collect::<Vec<_>>()
    };
    let from = wide(source);
    let to = wide(target);
    // Both argument buffers remain alive through the Win32 call.
    let done = unsafe {
        if replace {
            ReplaceFileW(
                to.as_ptr(),
                from.as_ptr(),
                std::ptr::null(),
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        } else {
            MoveFileW(from.as_ptr(), to.as_ptr())
        }
    };
    if done != 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(windows)]
fn zone_identifier_stream_path(path: &Path) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(":Zone.Identifier");
    PathBuf::from(os)
}

#[cfg(windows)]
pub fn read_zone_identifier(path: &Path) -> Option<Vec<u8>> {
    use std::io::Read as _;
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    };

    const MAX_ZONE_BYTES: u64 = 64 * 1024;
    let stream_path = zone_identifier_stream_path(path);
    let file = fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .open(stream_path)
        .ok()?;
    let mut buf = Vec::new();
    file.take(MAX_ZONE_BYTES).read_to_end(&mut buf).ok()?;
    (!buf.is_empty()).then_some(buf)
}

#[cfg(not(windows))]
pub fn read_zone_identifier(_path: &Path) -> Option<Vec<u8>> {
    None
}

#[cfg(windows)]
pub fn write_zone_identifier(path: &Path, data: &[u8]) {
    use std::io::Write as _;
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    };

    if data.is_empty() {
        return;
    }
    let stream_path = zone_identifier_stream_path(path);
    // Best-effort: volumes without ADS support (FAT32/exFAT) or read-only files fail silently.
    if let Ok(mut file) = fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .open(stream_path)
    {
        let _ = file.write_all(data);
    }
}

#[cfg(not(windows))]
pub fn write_zone_identifier(_path: &Path, _data: &[u8]) {}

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
        assert!(is_password_error(
            false,
            "Enter password (will not be echoed):\n",
            "ERROR: E_ABORT\n"
        ));
        assert!(is_password_error(
            false,
            "",
            "ERROR: Can not open encrypted archive. Wrong password?"
        ));
        assert!(is_password_error(
            true,
            "",
            "ERROR: Data Error in encrypted file. Wrong password?"
        ));
        assert!(!is_password_error(
            false,
            "Path = folder/enter password.txt\n",
            "ERROR: Cannot open the file as archive"
        ));
    }
}
