use crate::{
    associations::{self, AssociationStatus, FORMAT_SPECS, FormatGroup},
    chrome::{self, ButtonStyle, Icon, Surface, brand},
    fs_browser::{FsAction, FsBrowser, is_archive_path},
    i18n::Lang,
    platform,
    theme::{FontScale, Theme},
};
use eframe::egui::{self, Color32, Key, RichText, Vec2};
use mithrilzip::archive::{
    self, Archive, CreateOptions, CreateSettings, Engine, Error, FORMATS, Result,
};
use mithrilzip::batch::{self, extraction_name};
use mithrilzip::performance::{self, Controller, Profile};
use std::{
    collections::{BTreeSet, VecDeque},
    ffi::OsString,
    io::Write,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, Ordering},
        mpsc,
    },
    thread,
};
use tempfile::TempDir;

#[derive(Clone, Copy)]
pub(crate) enum Destination {
    Chosen,
    Here,
    Folder,
    Smart,
}

#[derive(Clone)]
pub(crate) enum Launch {
    Empty,
    Open(PathBuf),
    Extract(PathBuf, Destination),
    Test(PathBuf),
    Hash(PathBuf),
    Add(Vec<PathBuf>),
    QuickCreate(Vec<PathBuf>, usize),
    Batch(BatchRequest),
    Error(String),
}

#[derive(Clone)]
pub(crate) struct BatchRequest {
    paths: Vec<PathBuf>,
    destination: Option<PathBuf>,
    threads: Option<usize>,
    profile: Option<Profile>,
}

impl BatchRequest {
    fn new(paths: Vec<PathBuf>) -> Self {
        Self {
            paths,
            destination: None,
            threads: None,
            profile: None,
        }
    }

    fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Self> {
        let mut request = Self::new(Vec::new());
        while let Some(arg) = args.next() {
            match arg.to_str() {
                Some("--dest") if request.destination.is_none() => {
                    request.destination = Some(
                        args.next()
                            .filter(|path| !path.is_empty())
                            .ok_or_else(|| Error::new("--dest requires a folder path."))?
                            .into(),
                    );
                }
                Some("--threads") if request.threads.is_none() => {
                    request.threads = Some(
                        args.next()
                            .and_then(|arg| arg.to_str()?.parse().ok())
                            .filter(|count| *count > 0)
                            .ok_or_else(|| Error::new("--threads requires a positive integer."))?,
                    );
                }
                Some("--profile") if request.profile.is_none() => {
                    request.profile = Some(
                        args.next()
                            .and_then(|value| Profile::from_key(value.to_str()?))
                            .ok_or_else(|| {
                                Error::new("--profile requires auto, background, or turbo.")
                            })?,
                    );
                }
                Some("--") => {
                    request.paths.extend(args.map(PathBuf::from));
                    break;
                }
                Some(option) if option.starts_with('-') => {
                    return Err(Error::new(format!(
                        "Unknown or repeated batch option: {option}"
                    )));
                }
                _ => {
                    request.paths.push(arg.into());
                    request.paths.extend(args.map(PathBuf::from));
                    break;
                }
            }
        }
        if request.paths.is_empty() {
            return Err(Error::new(
                "Select at least one archive for batch extraction.",
            ));
        }
        Ok(request)
    }
}

fn performance_preference() -> Profile {
    crate::i18n::settings_dir()
        .and_then(|root| std::fs::read_to_string(root.join("performance")).ok())
        .and_then(|key| Profile::from_key(key.trim()))
        .unwrap_or_default()
}

fn profile_label(profile: Profile, lang: Lang) -> &'static str {
    match profile {
        Profile::Auto => lang.text("Automático", "Automatic", "Automático"),
        Profile::Background => lang.text(
            "Jogo / segundo plano",
            "Game / background",
            "Juego / segundo plano",
        ),
        Profile::Turbo => "Turbo",
    }
}

pub(crate) fn run_batch_cli(args: impl Iterator<Item = OsString>) -> i32 {
    static STOP: AtomicBool = AtomicBool::new(false);
    #[cfg(windows)]
    {
        use windows_sys::Win32::{Foundation::INVALID_HANDLE_VALUE, System::Console::*};
        unsafe extern "system" fn on_console_event(event: u32) -> i32 {
            if matches!(event, CTRL_C_EVENT | CTRL_BREAK_EVENT) {
                STOP.store(true, Ordering::Relaxed);
                1
            } else {
                0
            }
        }
        // Prefer inherited redirections. A GUI-subsystem executable may need its parent's console.
        unsafe {
            let stdout = GetStdHandle(STD_OUTPUT_HANDLE);
            let stderr = GetStdHandle(STD_ERROR_HANDLE);
            if (stdout.is_null() || stdout == INVALID_HANDLE_VALUE)
                && (stderr.is_null() || stderr == INVALID_HANDLE_VALUE)
            {
                AttachConsole(ATTACH_PARENT_PROCESS);
            }
            SetConsoleCtrlHandler(Some(on_console_event), 1);
        }
    }

    let result = (|| -> Result<i32> {
        let request = BatchRequest::parse(args)?;
        let destination = request
            .destination
            .ok_or_else(|| Error::new("--batch-cli requires --dest."))?
            .canonicalize()?;
        if !destination.is_dir() {
            return Err(Error::new("Choose an existing destination folder."));
        }
        let performance = Controller::new(request.profile.unwrap_or_else(performance_preference));
        let mut engine = Engine::discover()?.with_performance(performance.clone());
        if let Some(threads) = request.threads {
            engine = engine.with_extract_threads(batch::thread_budget(Some(threads)));
        }
        let fast_disk = request.threads.is_none() && performance::fast_destination(&destination);
        let mut seen = BTreeSet::new();
        let mut failed = false;
        let mut paths: VecDeque<_> = request
            .paths
            .into_iter()
            .filter(|path| seen.insert(path.clone()))
            .collect();
        let mut report = |path: &Path, result: Result<batch::Extraction>| match result {
            Ok(output) => {
                let _ = writeln!(
                    std::io::stdout().lock(),
                    "OK\t{}\t{}\t{}\t{:?}",
                    output.list_time.as_millis(),
                    output.extract_time.as_millis(),
                    output.publish_time.as_millis(),
                    output.destination
                );
            }
            Err(error) if error.canceled => (),
            Err(error) => {
                failed = true;
                let _ = writeln!(std::io::stderr().lock(), "ERROR\t{path:?}\t{error}");
            }
        };
        while !STOP.load(Ordering::Relaxed)
            && let Some(first) = paths.pop_front()
        {
            if fast_disk
                && performance.plan().parallel
                && let Some(second) = paths.pop_front()
            {
                let [a, b] = batch::extract_pair(
                    &engine,
                    [&first, &second],
                    &destination,
                    &performance,
                    &STOP,
                );
                report(&first, a);
                report(&second, b);
            } else {
                report(
                    &first,
                    batch::extract_archive(&engine, &first, &destination, None, &STOP),
                );
            }
        }
        Ok(if STOP.load(Ordering::Relaxed) {
            2
        } else {
            i32::from(failed)
        })
    })();
    result.unwrap_or_else(|error| {
        let _ = writeln!(std::io::stderr().lock(), "{error}");
        1
    })
}

impl Launch {
    fn absolutize(path: PathBuf) -> PathBuf {
        if path.is_absolute() {
            path
        } else {
            std::env::current_dir().map_or(path.clone(), |cwd| cwd.join(path))
        }
    }

    pub fn parse(mut args: impl Iterator<Item = OsString>) -> Self {
        let Some(first) = args.next() else {
            return Self::Empty;
        };
        if first == "--add" {
            return Self::Add(args.map(PathBuf::from).map(Self::absolutize).collect());
        }
        if first == "--quick-zip" || first == "--quick-7z" {
            let format = usize::from(first == "--quick-7z");
            let paths = args
                .skip_while(|arg| arg == "--")
                .map(PathBuf::from)
                .map(Self::absolutize)
                .collect();
            return Self::QuickCreate(paths, format);
        }
        if first == "--extract-batch" {
            return match BatchRequest::parse(args) {
                Ok(mut request) => {
                    request.paths = request.paths.into_iter().map(Self::absolutize).collect();
                    request.destination = request.destination.map(Self::absolutize);
                    Self::Batch(request)
                }
                Err(error) => Self::Error(error.to_string()),
            };
        }
        let path = args.next().map(PathBuf::from).map(Self::absolutize);
        match first.to_str() {
            Some("--extract") => path
                .map(|p| Self::Extract(p, Destination::Chosen))
                .unwrap_or(Self::Empty),
            Some("--extract-here") => path
                .map(|p| Self::Extract(p, Destination::Here))
                .unwrap_or(Self::Empty),
            Some("--extract-folder") => path
                .map(|p| Self::Extract(p, Destination::Folder))
                .unwrap_or(Self::Empty),
            Some("--extract-smart") => path
                .map(|p| Self::Extract(p, Destination::Smart))
                .unwrap_or(Self::Empty),
            Some("--test") => path.map(Self::Test).unwrap_or(Self::Empty),
            Some("--hash") => path.map(Self::Hash).unwrap_or(Self::Empty),
            Some("--") => path.map(Self::Open).unwrap_or(Self::Empty),
            _ => Self::Open(Self::absolutize(first.into())),
        }
    }
}

pub fn run(launch: Launch) -> eframe::Result {
    // Release any folder CWD inherited from File Explorer so Windows never reports "Folder in Use".
    #[cfg(windows)]
    let _ = std::env::set_current_dir(std::env::temp_dir());
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1060.0, 675.0])
        .with_min_inner_size([860.0, 505.0])
        .with_app_id("MithrilZip");
    #[cfg(windows)]
    {
        viewport = viewport.with_decorations(false).with_transparent(true);
    }
    if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../assets/mithrilzip.png"))
    {
        viewport = viewport.with_icon(icon);
    }
    let start_with = |multisampling| {
        let options = eframe::NativeOptions {
            viewport: viewport.clone(),
            renderer: eframe::Renderer::Glow,
            multisampling,
            ..Default::default()
        };
        let launch_arg = launch.clone();
        eframe::run_native(
            "MithrilZip",
            options,
            Box::new(move |cc| {
                let desktop = Desktop::new(launch_arg);
                chrome::configure_fonts(&cc.egui_ctx);
                desktop.theme.apply(&cc.egui_ctx);
                desktop.font_scale.apply(&cc.egui_ctx);
                #[cfg(windows)]
                let desktop = {
                    let mut desktop = desktop;
                    desktop.window_chrome = crate::window_chrome::WindowChrome::attach(cc);
                    desktop.sync_backdrop(cc, cc.egui_ctx.global_style().visuals.dark_mode);
                    desktop
                };
                platform::prune_cache();
                Ok(Box::new(desktop))
            }),
        )
    };
    match start_with(4) {
        Err(eframe::Error::NoGlutinConfigs(..)) => start_with(0),
        other => other,
    }
}

#[derive(Clone)]
enum Task {
    Open {
        path: PathBuf,
        after: Option<Destination>,
        test: bool,
    },
    Create {
        path: PathBuf,
        form: Sources,
    },
    Add {
        archive: Arc<Archive>,
        sources: Vec<PathBuf>,
    },
    Delete {
        archive: Arc<Archive>,
        ids: Vec<usize>,
    },
    Test(Arc<Archive>),
    Hash(PathBuf),
    #[cfg(windows)]
    Copy {
        archive: Arc<Archive>,
        ids: Vec<usize>,
        folder: String,
    },
    OpenItem {
        archive: Arc<Archive>,
        id: usize,
    },
    Extract {
        archive: Arc<Archive>,
        ids: Option<Vec<usize>>,
        to: PathBuf,
        folder: bool,
        post: PostExtractOptions,
    },
    BatchItem {
        source: PathBuf,
        destination: PathBuf,
        target_folder: Option<PathBuf>,
        overwrite: bool,
        threads: Option<usize>,
    },
    BatchPair {
        sources: [PathBuf; 2],
        destination: PathBuf,
    },
}

impl Task {
    fn path(&self) -> &Path {
        match self {
            Self::Open { path, .. }
            | Self::Create { path, .. }
            | Self::Hash(path)
            | Self::BatchItem { source: path, .. } => path,
            Self::BatchPair { sources, .. } => &sources[0],
            Self::Add { archive, .. }
            | Self::Delete { archive, .. }
            | Self::Test(archive)
            | Self::OpenItem { archive, .. }
            | Self::Extract { archive, .. } => &archive.path,
            #[cfg(windows)]
            Self::Copy { archive, .. } => &archive.path,
        }
    }

    fn execute(
        &self,
        password: Option<&str>,
        cancel: &AtomicBool,
        performance: Controller,
        progress: Arc<AtomicU8>,
    ) -> Result<Answer> {
        let engine = Engine::discover()?.with_performance(performance.clone());
        match self {
            Self::Open { path, .. } => Ok(Answer::Opened(engine.open(path, password, cancel)?)),
            Self::Create { path, form } => {
                let output = engine.create_with_settings(
                    path,
                    &form.paths,
                    CreateOptions {
                        format: FORMATS[form.format],
                        level: form.level,
                        password,
                        headers: form.headers,
                    },
                    CreateSettings {
                        verify: form.verify,
                        solid: form.solid,
                        volume_bytes: (form.volume_mib > 0)
                            .then_some(u64::from(form.volume_mib) * 1024 * 1024),
                    },
                    cancel,
                )?;
                Ok(Answer::Opened(engine.open(
                    &output,
                    password,
                    &AtomicBool::new(false),
                )?))
            }
            Self::Add { archive, sources } => {
                engine.add(archive, sources, password, cancel)?;
                Ok(Answer::Opened(engine.open(
                    &archive.path,
                    password,
                    &AtomicBool::new(false),
                )?))
            }
            Self::Delete { archive, ids } => {
                engine.delete(archive, ids, password, cancel)?;
                Ok(Answer::Opened(engine.open(
                    &archive.path,
                    password,
                    &AtomicBool::new(false),
                )?))
            }
            Self::Test(archive) => {
                engine.test(archive, password, cancel)?;
                Ok(Answer::Tested)
            }
            Self::Hash(path) => Ok(Answer::Hash(engine.hash(path, cancel)?)),
            Self::BatchItem {
                source,
                destination,
                target_folder,
                overwrite,
                threads,
            } => {
                let engine = engine.with_extract_progress(progress);
                let engine = if let Some(threads) = threads {
                    engine.with_extract_threads(*threads)
                } else {
                    engine
                };
                let extraction = if let Some(target_folder) = target_folder {
                    batch::extract_archive_to(
                        &engine,
                        source,
                        target_folder,
                        *overwrite,
                        password,
                        cancel,
                    )?
                } else {
                    batch::extract_archive(&engine, source, destination, password, cancel)?
                };
                Ok(Answer::BatchItem(extraction))
            }
            Self::BatchPair {
                sources,
                destination,
            } => {
                let engine = engine.with_extract_progress(progress);
                Ok(Answer::BatchPair(batch::extract_pair(
                    &engine,
                    [&sources[0], &sources[1]],
                    destination,
                    &performance,
                    cancel,
                )))
            }
            #[cfg(windows)]
            Self::Copy {
                archive,
                ids,
                folder,
            } => Ok(Answer::Clipboard(crate::clipboard::Selection::new(
                engine,
                archive.clone(),
                ids.clone(),
                folder,
                password.map(str::to_owned),
            )?)),
            Self::OpenItem { archive, id } => {
                let engine = engine.with_extract_progress(progress);
                let storage = platform::staging("open")?;
                let paths = engine.extract(
                    archive,
                    storage.path(),
                    Some(std::slice::from_ref(id)),
                    password,
                    cancel,
                )?;
                Ok(Answer::Transfer { storage, paths })
            }
            Self::Extract {
                archive,
                ids,
                to,
                folder,
                post,
            } => {
                let engine = engine.with_extract_progress(progress);
                let stage = archive::temporary(if *folder {
                    to.parent()
                } else {
                    Some(to.as_path())
                })?;
                let files =
                    engine.extract(archive, stage.path(), ids.as_deref(), password, cancel)?;
                archive::check(cancel)?;
                let mut items = VecDeque::new();
                if *folder {
                    let parent = to
                        .parent()
                        .ok_or_else(|| Error::new("Invalid destination folder."))?
                        .to_path_buf();
                    let name = file_name(to);
                    items.push_back(PendingItem {
                        source: stage.path().to_path_buf(),
                        destination_dir: parent,
                        original_name: name,
                        is_dir: true,
                    });
                } else {
                    for source in files {
                        let name = file_name(&source);
                        let is_dir = std::fs::symlink_metadata(&source)
                            .is_ok_and(|meta| meta.file_type().is_dir());
                        items.push_back(PendingItem {
                            source,
                            destination_dir: to.clone(),
                            original_name: name,
                            is_dir,
                        });
                    }
                }
                let has_collision = items.iter().any(|item| {
                    std::fs::symlink_metadata(item.destination_dir.join(&item.original_name))
                        .is_ok()
                });
                if has_collision {
                    return Ok(Answer::StagedPublish(PendingPublish {
                        _stage: stage,
                        items,
                        output_folder: to.clone(),
                        archive_path: archive.path.clone(),
                        post: *post,
                        policy: None,
                        moved_any: false,
                    }));
                }
                if *folder {
                    archive::move_new(stage.path(), to)?;
                } else {
                    let sources: Vec<PathBuf> = items.into_iter().map(|item| item.source).collect();
                    platform::publish(&sources, to)?;
                }
                Ok(Answer::Extracted {
                    folder: to.clone(),
                    archive_path: archive.path.clone(),
                    post: *post,
                })
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ConflictPolicy {
    AutoRename,
    Overwrite,
    Skip,
}

struct PendingItem {
    source: PathBuf,
    destination_dir: PathBuf,
    original_name: String,
    is_dir: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct PostExtractOptions {
    open_destination: bool,
    trash_archive: bool,
}

struct ExtractDialog {
    archive: Arc<Archive>,
    ids: Option<Vec<usize>>,
    destination: PathBuf,
    smart_subfolder: bool,
    post: PostExtractOptions,
}

struct PendingPublish {
    _stage: TempDir,
    items: VecDeque<PendingItem>,
    output_folder: PathBuf,
    archive_path: PathBuf,
    post: PostExtractOptions,
    policy: Option<ConflictPolicy>,
    moved_any: bool,
}

enum ConflictKind {
    Extract(PendingPublish),
    Batch {
        source: PathBuf,
        destination_dir: PathBuf,
        original_name: String,
    },
}

struct ConflictDialog {
    kind: ConflictKind,
    rename_input: String,
    apply_to_all: bool,
    error: Option<String>,
}

impl ConflictDialog {
    fn new_extract(pending: PendingPublish) -> Self {
        let (dir, name, is_dir) = pending
            .items
            .front()
            .map(|item| {
                (
                    item.destination_dir.as_path(),
                    item.original_name.as_str(),
                    item.is_dir,
                )
            })
            .unwrap_or((Path::new("."), "", false));
        let rename_input = platform::suggest_unique_name(dir, name, is_dir);
        Self {
            kind: ConflictKind::Extract(pending),
            rename_input,
            apply_to_all: false,
            error: None,
        }
    }

    fn new_batch(source: PathBuf, destination_dir: PathBuf, original_name: String) -> Self {
        let rename_input = platform::suggest_unique_name(&destination_dir, &original_name, true);
        Self {
            kind: ConflictKind::Batch {
                source,
                destination_dir,
                original_name,
            },
            rename_input,
            apply_to_all: false,
            error: None,
        }
    }

    fn current_info(&self) -> (&Path, &str, bool, bool) {
        match &self.kind {
            ConflictKind::Extract(pending) => {
                let item = pending.items.front().expect("colliding item");
                (
                    &item.destination_dir,
                    &item.original_name,
                    item.is_dir,
                    pending.items.len() > 1,
                )
            }
            ConflictKind::Batch {
                destination_dir,
                original_name,
                ..
            } => (destination_dir, original_name, true, true),
        }
    }
}

enum Answer {
    Opened(Archive),
    Tested,
    Hash(String),
    Extracted {
        folder: PathBuf,
        archive_path: PathBuf,
        post: PostExtractOptions,
    },
    StagedPublish(PendingPublish),
    BatchItem(batch::Extraction),
    BatchPair([Result<batch::Extraction>; 2]),
    #[cfg(windows)]
    Clipboard(crate::clipboard::Selection),
    Transfer {
        storage: TempDir,
        paths: Vec<PathBuf>,
    },
}

struct BatchQueue {
    remaining: VecDeque<PathBuf>,
    results: Vec<(PathBuf, Result<batch::Extraction>)>,
    destination: PathBuf,
    threads: Option<usize>,
    fast_disk: bool,
    passwords: VecDeque<PathBuf>,
    total: usize,
    canceled: bool,
    conflict_policy: Option<ConflictPolicy>,
}

struct Running {
    task: Task,
    password: Option<String>,
    stop: Arc<AtomicBool>,
    progress: Arc<AtomicU8>,
    eta: chrome::EtaEstimator,
    result: mpsc::Receiver<Result<Answer>>,
}

#[derive(Clone)]
struct Sources {
    paths: Vec<PathBuf>,
    format: usize,
    level: u8,
    password: String,
    again: String,
    headers: bool,
    verify: bool,
    solid: Option<bool>,
    volume_mib: u32,
    profile_status: Option<bool>,
    adding: bool,
}

impl Sources {
    fn new(paths: Vec<PathBuf>, adding: bool) -> Self {
        Self {
            paths,
            format: 0,
            level: 5,
            password: String::new(),
            again: String::new(),
            headers: false,
            verify: false,
            solid: None,
            volume_mib: 0,
            profile_status: None,
            adding,
        }
    }

    fn save_profile(&self) -> Option<()> {
        let dir = crate::i18n::settings_dir()?;
        std::fs::create_dir_all(&dir).ok()?;
        let mut file = tempfile::NamedTempFile::new_in(&dir).ok()?;
        writeln!(
            file,
            "{} {} {} {} {}",
            FORMATS[self.format].suffix,
            self.level,
            self.verify,
            self.solid
                .map_or("auto", |value| if value { "on" } else { "off" }),
            self.volume_mib
        )
        .ok()?;
        file.persist(dir.join("compression-profile")).ok()?;
        Some(())
    }

    fn load_profile(&mut self) -> Option<()> {
        let file = crate::i18n::settings_dir()?.join("compression-profile");
        let raw = std::fs::read_to_string(file).ok()?;
        let settings = raw.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
        let [suffix, level, verify, solid, volume] = settings
            .split_whitespace()
            .collect::<Vec<_>>()
            .try_into()
            .ok()?;
        let format = FORMATS.iter().position(|format| format.suffix == suffix)?;
        let level = level.parse::<u8>().ok().filter(|level| *level <= 9)?;
        let volume = volume
            .parse::<u32>()
            .ok()
            .filter(|volume| *volume <= 1_048_576)?;
        let solid = match solid {
            "auto" => None,
            "on" => Some(true),
            "off" => Some(false),
            _ => return None,
        };
        self.verify = verify.parse().ok()?;
        self.format = format;
        self.level = level;
        self.solid = solid;
        self.volume_mib = volume;
        Some(())
    }
}

struct AssociationsDialog {
    selected: BTreeSet<String>,
    statuses: Vec<(&'static str, AssociationStatus)>,
    pending_confirm: Vec<&'static str>,
    feedback: Option<String>,
    error: Option<String>,
    was_focused: bool,
}

impl AssociationsDialog {
    fn open(focused: bool) -> Self {
        let (statuses, error) = match associations::query_statuses() {
            Ok(list) => (list, None),
            Err(err) => (Vec::new(), Some(err.to_string())),
        };
        let selected = statuses
            .iter()
            .filter(|(_, status)| {
                matches!(
                    status,
                    AssociationStatus::Default | AssociationStatus::Registered
                )
            })
            .map(|(ext, _)| (*ext).to_owned())
            .collect();
        let pending_confirm = statuses
            .iter()
            .filter_map(|(ext, status)| (*status == AssociationStatus::Registered).then_some(*ext))
            .collect();
        Self {
            selected,
            statuses,
            pending_confirm,
            feedback: None,
            error,
            was_focused: focused,
        }
    }

    fn status_of(&self, extension: &str) -> AssociationStatus {
        self.statuses
            .iter()
            .find(|(ext, _)| *ext == extension)
            .map_or(
                if associations::is_supported_platform() {
                    AssociationStatus::Unassociated
                } else {
                    AssociationStatus::UnsupportedPlatform
                },
                |(_, status)| *status,
            )
    }

    fn refresh(&mut self) {
        match associations::query_statuses() {
            Ok(list) => {
                self.pending_confirm = list
                    .iter()
                    .filter_map(|(ext, status)| {
                        (self.selected.contains(*ext) && *status == AssociationStatus::Registered)
                            .then_some(*ext)
                    })
                    .collect();
                self.statuses = list;
                self.error = None;
            }
            Err(err) => self.error = Some(err.to_string()),
        }
    }
}

enum Sheet {
    About,
    Associations(AssociationsDialog),
    Sources(Sources),
    ExtractOptions(ExtractDialog),
    Batch(BatchRequest),
    BatchReport(BatchQueue),
    Password {
        task: Task,
        value: String,
        retry: bool,
        focus: bool,
    },
    Delete(Vec<usize>),
    DeleteLocal(Vec<PathBuf>),
    Conflict(ConflictDialog),
    OpenProgram(usize),
    Hash {
        digest: String,
        expected: String,
        file: String,
        import_failed: bool,
    },
    Error(String),
}

#[derive(Clone, Copy)]
enum RowAction {
    Open(usize),
    Copy,
    Extract,
    Delete,
}

struct Desktop {
    lang: Lang,
    theme: Theme,
    font_scale: FontScale,
    performance: Controller,
    language_preference: Option<Lang>,
    archive: Option<Arc<Archive>>,
    password: Option<String>,
    folder: String,
    filter: String,
    rows: Vec<usize>,
    selected: BTreeSet<usize>,
    anchor: Option<usize>,
    fs_browser: FsBrowser,
    launch: Option<Launch>,
    running: Option<Running>,
    batch: Option<BatchQueue>,
    sheet: Option<Sheet>,
    status: String,
    output: Option<PathBuf>,
    archive_drag: Option<(usize, egui::Pos2)>,
    was_focused: bool,
    #[cfg(windows)]
    clipboard: Option<crate::clipboard::Clipboard>,
    #[cfg(windows)]
    updater: Option<crate::update::Updater>,
    #[cfg(windows)]
    window_chrome: Option<std::rc::Rc<crate::window_chrome::WindowChrome>>,
    #[cfg(windows)]
    backdrop_state: Option<(bool, bool)>,
    acrylic: bool,
}

impl Desktop {
    fn new(launch: Launch) -> Self {
        let language_preference = Lang::preference();
        let lang = language_preference.unwrap_or_else(Lang::system);
        Self {
            lang,
            theme: Theme::load(),
            font_scale: FontScale::load(),
            performance: Controller::new(performance_preference()),
            language_preference,
            archive: None,
            password: None,
            folder: String::new(),
            filter: String::new(),
            rows: Vec::new(),
            selected: BTreeSet::new(),
            anchor: None,
            fs_browser: FsBrowser::new(),
            launch: Some(launch),
            running: None,
            batch: None,
            sheet: None,
            status: lang.text("Pronto", "Ready", "Listo").into(),
            output: None,
            archive_drag: None,
            was_focused: true,
            #[cfg(windows)]
            clipboard: None,
            #[cfg(windows)]
            updater: crate::update::Updater::configured(),
            #[cfg(windows)]
            window_chrome: None,
            #[cfg(windows)]
            backdrop_state: None,
            acrylic: false,
        }
    }

    #[cfg(windows)]
    fn sync_backdrop(&mut self, window: &impl raw_window_handle::HasWindowHandle, dark: bool) {
        let state = (self.theme.is_glass(), dark);
        if self.backdrop_state != Some(state) {
            self.acrylic = platform::desktop_acrylic(window, state.0, state.1);
            self.backdrop_state = Some(state);
        }
    }

    fn text(&self, pt: &'static str, en: &'static str, es: &'static str) -> &'static str {
        self.lang.text(pt, en, es)
    }

    fn clear_clipboard_for_paths(&mut self, paths: &[PathBuf]) {
        #[cfg(windows)]
        if let Some(clipboard) = &mut self.clipboard {
            clipboard.clear_if_matches(paths);
        }
        #[cfg(not(windows))]
        let _ = paths;
    }

    fn check_open_archive_exists(&mut self, ctx: &egui::Context, show_notice: bool) -> bool {
        let Some(archive) = &self.archive else {
            return true;
        };
        if archive.path.is_file() {
            return true;
        }
        let missing = archive.path.clone();
        self.close_missing_archive(ctx, &missing, show_notice);
        false
    }

    fn close_missing_archive(&mut self, ctx: &egui::Context, missing: &Path, show_notice: bool) {
        self.clear_clipboard_for_paths(&[missing.to_path_buf()]);
        self.archive = None;
        self.password = None;
        self.folder.clear();
        self.filter.clear();
        self.rows.clear();
        self.selected.clear();
        self.anchor = None;
        self.archive_drag = None;
        self.sheet = None;
        ctx.send_viewport_cmd(egui::ViewportCommand::Title("MithrilZip".into()));
        self.fs_browser.return_to_existing_parent(missing);
        let notice = match self.lang {
            Lang::Pt => format!(
                "O arquivo compactado \"{}\" não existe mais no disco. Voltando à pasta pai.",
                file_name(missing)
            ),
            Lang::En => format!(
                "Archive \"{}\" no longer exists on disk. Returned to the parent folder.",
                file_name(missing)
            ),
            Lang::Es => format!(
                "El archivo comprimido \"{}\" ya no existe en el disco. Volviendo a la carpeta principal.",
                file_name(missing)
            ),
        };
        self.status = notice.clone();
        if show_notice {
            self.sheet = Some(Sheet::Error(notice));
        }
    }

    fn start(&mut self, ctx: &egui::Context, task: Task, password: Option<String>) {
        if self.running.is_some() {
            return;
        }
        let (send, result) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(AtomicU8::new(archive::PROGRESS_UNKNOWN));
        let worker_task = task.clone();
        let cancel = stop.clone();
        let worker_progress = progress.clone();
        let secret = password.clone();
        let performance = self.performance.clone();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let result =
                worker_task.execute(secret.as_deref(), &cancel, performance, worker_progress);
            let _ = send.send(result);
            ctx.request_repaint();
        });
        self.status = self.text("Processando…", "Working…", "Procesando…").into();
        self.running = Some(Running {
            task,
            password,
            stop,
            progress,
            eta: chrome::EtaEstimator::start(),
            result,
        });
    }

    fn open_archive(
        &mut self,
        ctx: &egui::Context,
        path: PathBuf,
        after: Option<Destination>,
        test: bool,
    ) {
        let secret = self
            .archive
            .as_ref()
            .filter(|archive| archive.path == path)
            .and(self.password.clone());
        self.start(ctx, Task::Open { path, after, test }, secret);
    }

    fn launch(&mut self, ctx: &egui::Context) {
        match self.launch.take() {
            Some(Launch::Open(path)) => self.open_archive(ctx, path, None, false),
            Some(Launch::Extract(path, mode)) => self.open_archive(ctx, path, Some(mode), false),
            Some(Launch::Test(path)) => self.open_archive(ctx, path, None, true),
            Some(Launch::Hash(path)) => self.start(ctx, Task::Hash(path), None),
            Some(Launch::Add(paths)) => {
                self.sheet = Some(Sheet::Sources(Sources::new(paths, false)))
            }
            Some(Launch::QuickCreate(paths, format)) => self.quick_create(ctx, paths, format),
            Some(Launch::Batch(request)) if request.destination.is_some() => {
                self.start_batch(ctx, request)
            }
            Some(Launch::Batch(request)) => self.sheet = Some(Sheet::Batch(request)),
            Some(Launch::Error(detail)) => self.error(Error::new(detail)),
            _ => {}
        }
    }

    fn quick_create(&mut self, ctx: &egui::Context, paths: Vec<PathBuf>, format: usize) {
        let Some(first) = paths.first() else {
            self.error(Error::new("Select at least one item to compress."));
            return;
        };
        let first = match std::path::absolute(first) {
            Ok(path) => path,
            Err(error) => {
                self.error(error.into());
                return;
            }
        };
        let Some(parent) = first.parent() else {
            self.error(Error::new("Choose files or folders inside a drive."));
            return;
        };
        let stem = if paths.len() == 1 {
            if first.is_dir() {
                file_name(&first)
            } else {
                extraction_name(&first)
            }
        } else {
            parent.file_name().map_or_else(
                || "archive".into(),
                |name| name.to_string_lossy().into_owned(),
            )
        };
        let suffix = FORMATS[format].suffix;
        let path = parent.join(format!("{stem}.{suffix}"));
        let mut form = Sources::new(paths, false);
        form.format = format;
        self.start(ctx, Task::Create { path, form }, None);
    }

    fn start_batch(&mut self, ctx: &egui::Context, request: BatchRequest) {
        let Some(destination) = request.destination else {
            return;
        };
        let destination = match destination.canonicalize() {
            Ok(path) if path.is_dir() => path,
            _ => {
                self.error(Error::new("Choose an existing destination folder."));
                return;
            }
        };
        let mut seen = BTreeSet::new();
        let remaining: VecDeque<_> = request
            .paths
            .into_iter()
            .filter(|path| seen.insert(path.clone()))
            .collect();
        if remaining.is_empty() {
            return;
        }
        if let Some(profile) = request.profile {
            self.performance.set_profile(profile);
        }
        let fast_disk = request.threads.is_none() && performance::fast_destination(&destination);
        self.batch = Some(BatchQueue {
            total: remaining.len(),
            remaining,
            results: Vec::new(),
            destination,
            threads: request
                .threads
                .map(|threads| batch::thread_budget(Some(threads))),
            fast_disk,
            passwords: VecDeque::new(),
            canceled: false,
            conflict_policy: None,
        });
        self.next_batch_item(ctx);
    }

    fn next_batch_item(&mut self, ctx: &egui::Context) {
        let lang = self.lang;
        let Some(queue) = self.batch.as_mut() else {
            return;
        };
        if !queue.canceled
            && let Some(source) = queue.passwords.pop_front()
        {
            self.sheet = Some(Sheet::Password {
                task: Task::BatchItem {
                    source,
                    destination: queue.destination.clone(),
                    target_folder: None,
                    overwrite: false,
                    threads: queue.threads,
                },
                value: String::new(),
                retry: false,
                focus: true,
            });
            return;
        }
        while !queue.canceled
            && let Some(source) = queue.remaining.pop_front()
        {
            let status = format!(
                "{}/{} · {}",
                queue.results.len() + 1,
                queue.total,
                file_name(&source)
            );
            let default_name = extraction_name(&source);
            let default_target = queue.destination.join(&default_name);
            if std::fs::symlink_metadata(&default_target).is_ok() {
                match queue.conflict_policy {
                    Some(ConflictPolicy::AutoRename) => {
                        let unique =
                            platform::suggest_unique_name(&queue.destination, &default_name, true);
                        let task = Task::BatchItem {
                            source,
                            destination: queue.destination.clone(),
                            target_folder: Some(queue.destination.join(unique)),
                            overwrite: false,
                            threads: queue.threads,
                        };
                        self.start(ctx, task, None);
                        self.status = status;
                        return;
                    }
                    Some(ConflictPolicy::Overwrite) => {
                        let task = Task::BatchItem {
                            source,
                            destination: queue.destination.clone(),
                            target_folder: Some(default_target),
                            overwrite: true,
                            threads: queue.threads,
                        };
                        self.start(ctx, task, None);
                        self.status = status;
                        return;
                    }
                    Some(ConflictPolicy::Skip) => {
                        let skipped = Error::new(lang.text(
                            "Pulado pelo usuário.",
                            "Skipped by user.",
                            "Omitido por el usuario.",
                        ));
                        queue.results.push((source, Err(skipped)));
                        continue;
                    }
                    None => {
                        let dest = queue.destination.clone();
                        self.sheet = Some(Sheet::Conflict(ConflictDialog::new_batch(
                            source,
                            dest,
                            default_name,
                        )));
                        return;
                    }
                }
            }
            let plan = self.performance.plan();
            let second_collides = queue.remaining.front().is_some_and(|next| {
                std::fs::symlink_metadata(queue.destination.join(extraction_name(next))).is_ok()
            });
            let task = if queue.fast_disk
                && plan.parallel
                && !second_collides
                && let Some(other) = queue.remaining.pop_front()
            {
                Task::BatchPair {
                    sources: [source, other],
                    destination: queue.destination.clone(),
                }
            } else {
                Task::BatchItem {
                    source,
                    destination: queue.destination.clone(),
                    target_folder: Some(default_target),
                    overwrite: false,
                    threads: queue.threads,
                }
            };
            self.start(ctx, task, None);
            self.status = status;
            return;
        }
        let queue = self.batch.take().expect("active batch");
        self.output = Some(queue.destination.clone());
        self.status = if queue.canceled {
            self.text("Lote cancelado", "Batch canceled", "Lote cancelado")
        } else {
            self.text("Lote concluído", "Batch complete", "Lote completado")
        }
        .into();
        self.sheet = Some(Sheet::BatchReport(queue));
    }

    fn record_batch_item(
        &mut self,
        ctx: &egui::Context,
        source: PathBuf,
        result: Result<batch::Extraction>,
        canceled: bool,
    ) {
        if let Some(queue) = self.batch.as_mut() {
            queue.results.push((source, result));
            queue.canceled |= canceled;
        }
        self.next_batch_item(ctx);
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let Some(running) = &self.running else {
            return;
        };
        let result = match running.result.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {
                Err(Error::new("The archive worker ended unexpectedly."))
            }
        };
        let Running {
            task,
            password,
            stop,
            ..
        } = self.running.take().expect("active operation");
        if let Task::BatchPair { sources, .. } = task {
            if let Some(queue) = self.batch.as_mut() {
                queue.canceled |= stop.load(Ordering::Relaxed);
                let results = match result {
                    Ok(Answer::BatchPair(results)) => results,
                    Err(error) => [Err(Error::new(error.to_string())), Err(error)],
                    _ => std::array::from_fn(|_| Err(Error::new("Invalid batch result."))),
                };
                for (source, result) in sources.into_iter().zip(results) {
                    if !queue.canceled && result.as_ref().is_err_and(|error| error.needs_password) {
                        queue.passwords.push_back(source);
                    } else {
                        queue.results.push((source, result));
                    }
                }
            }
            self.next_batch_item(ctx);
            return;
        }
        if let Task::BatchItem { source, .. } = &task {
            let canceled = stop.load(Ordering::Relaxed);
            match result {
                Ok(Answer::BatchItem(output)) => {
                    self.record_batch_item(ctx, source.clone(), Ok(output), canceled)
                }
                Err(error) if error.needs_password && !canceled => {
                    self.sheet = Some(Sheet::Password {
                        task,
                        value: String::new(),
                        retry: password.is_some(),
                        focus: true,
                    });
                }
                Err(error) => {
                    let canceled = canceled || error.canceled;
                    self.record_batch_item(ctx, source.clone(), Err(error), canceled);
                }
                Ok(_) => self.record_batch_item(
                    ctx,
                    source.clone(),
                    Err(Error::new("Invalid batch result.")),
                    canceled,
                ),
            }
            return;
        }
        let answer = match result {
            Ok(answer) => answer,
            Err(error) if error.canceled => {
                self.status = self
                    .text(
                        "Operação cancelada",
                        "Operation canceled",
                        "Operación cancelada",
                    )
                    .into();
                return;
            }
            Err(error) if error.needs_password => {
                self.sheet = Some(Sheet::Password {
                    task,
                    value: String::new(),
                    retry: password.is_some(),
                    focus: true,
                });
                return;
            }
            Err(error) => {
                if let Some(archive) = &self.archive
                    && !archive.path.is_file()
                {
                    let missing = archive.path.clone();
                    self.close_missing_archive(ctx, &missing, true);
                    return;
                }
                self.error(error);
                return;
            }
        };

        if !matches!(
            task,
            Task::Open { .. } | Task::Create { .. } | Task::Hash(_)
        ) {
            self.password = password.clone();
        }
        match answer {
            Answer::BatchItem(_) | Answer::BatchPair(_) => unreachable!("batch handled above"),
            Answer::Opened(archive) => {
                let same = self
                    .archive
                    .as_ref()
                    .is_some_and(|old| old.path == archive.path);
                let folder = if same && archive.has_folder(&self.folder) {
                    self.folder.clone()
                } else {
                    String::new()
                };
                ctx.send_viewport_cmd(egui::ViewportCommand::Title(format!(
                    "{} — MithrilZip",
                    file_name(&archive.path)
                )));
                self.archive = Some(Arc::new(archive));
                self.password = password;
                self.navigate(folder);
                self.status = match task {
                    Task::Create { .. } => {
                        self.text("Arquivo criado", "Archive created", "Archivo creado")
                    }
                    Task::Add { .. } | Task::Delete { .. } => self.text(
                        "Arquivo atualizado",
                        "Archive updated",
                        "Archivo actualizado",
                    ),
                    _ => self.text("Arquivo aberto", "Archive opened", "Archivo abierto"),
                }
                .into();
                if let Task::Open { after, test, .. } = task {
                    if let Some(mode) = after {
                        self.extract(ctx, false, mode);
                    }
                    if test && let Some(archive) = self.archive.clone() {
                        self.start(ctx, Task::Test(archive), self.password.clone());
                    }
                }
            }
            Answer::Tested => {
                self.status = self
                    .text(
                        "Teste de integridade concluído",
                        "Integrity test passed",
                        "Prueba de integridad superada",
                    )
                    .into()
            }
            Answer::Hash(digest) => {
                self.status = self
                    .text(
                        "SHA-256 calculado",
                        "SHA-256 calculated",
                        "SHA-256 calculado",
                    )
                    .into();
                self.sheet = Some(Sheet::Hash {
                    digest,
                    expected: String::new(),
                    file: file_name(task.path()),
                    import_failed: false,
                });
            }
            Answer::Extracted {
                folder,
                archive_path,
                post,
            } => {
                self.output = Some(folder.clone());
                let _ = self.fs_browser.reload();
                self.status = self
                    .text(
                        "Extração concluída",
                        "Extraction complete",
                        "Extracción completada",
                    )
                    .into();
                self.apply_post_extract(ctx, &folder, &archive_path, post);
            }
            Answer::StagedPublish(pending) => {
                self.advance_pending_publish(ctx, pending);
            }
            #[cfg(windows)]
            Answer::Clipboard(selection) => {
                let result = (|| -> Result<()> {
                    if self.clipboard.is_none() {
                        self.clipboard = Some(crate::clipboard::Clipboard::new()?);
                    }
                    if let Some(clipboard) = &mut self.clipboard {
                        clipboard.copy(selection, self.lang)?;
                    }
                    Ok(())
                })();
                match result {
                    Ok(()) => {
                        self.status = self
                            .text(
                                "Seleção pronta. Cole no Explorador com o MithrilZip aberto.",
                                "Selection ready. Paste in File Explorer while MithrilZip is open.",
                                "Selección lista. Pega en el Explorador con MithrilZip abierto.",
                            )
                            .into();
                    }
                    Err(error) => self.error(error),
                }
            }
            Answer::Transfer { storage, paths } => match platform::open(&paths[0]) {
                Ok(()) => {
                    let _retained_path = storage.keep();
                    self.status = self
                        .text("Item aberto", "Item opened", "Elemento abierto")
                        .into();
                }
                Err(error) => self.error(error),
            },
        }
    }

    fn apply_post_extract(
        &mut self,
        ctx: &egui::Context,
        destination: &Path,
        archive_path: &Path,
        post: PostExtractOptions,
    ) {
        if post.open_destination {
            let _ = platform::open(destination);
        }
        if post.trash_archive {
            self.clear_clipboard_for_paths(&[archive_path.to_path_buf()]);
            let was_open = self
                .archive
                .as_ref()
                .is_some_and(|open| open.path == archive_path);
            if was_open {
                self.archive = None;
                self.password = None;
                self.folder.clear();
                self.filter.clear();
                self.rows.clear();
                self.selected.clear();
                self.anchor = None;
                self.archive_drag = None;
                ctx.send_viewport_cmd(egui::ViewportCommand::Title("MithrilZip".into()));
                self.fs_browser.return_to_existing_parent(archive_path);
            }
            match platform::move_to_recycle_bin(archive_path) {
                Ok(()) => {
                    let _ = self.fs_browser.reload();
                }
                Err(err) => self.error(err),
            }
        }
    }

    fn advance_pending_publish(&mut self, ctx: &egui::Context, mut pending: PendingPublish) {
        while let Some(item) = pending.items.pop_front() {
            let target = item.destination_dir.join(&item.original_name);
            let exists = std::fs::symlink_metadata(&target).is_ok();
            if !exists {
                if let Err(err) = archive::move_new(&item.source, &target) {
                    self.error(err.into());
                    return;
                }
                pending.moved_any = true;
                continue;
            }
            match pending.policy {
                Some(ConflictPolicy::AutoRename) => {
                    let unique = platform::suggest_unique_name(
                        &item.destination_dir,
                        &item.original_name,
                        item.is_dir,
                    );
                    let renamed = item.destination_dir.join(unique);
                    if let Err(err) = archive::move_new(&item.source, &renamed) {
                        self.error(err.into());
                        return;
                    }
                    if pending.items.is_empty() && pending.output_folder == target {
                        pending.output_folder = renamed;
                    }
                    pending.moved_any = true;
                }
                Some(ConflictPolicy::Overwrite) => {
                    if let Err(err) = platform::replace_path(&item.source, &target) {
                        self.error(err);
                        return;
                    }
                    pending.moved_any = true;
                }
                Some(ConflictPolicy::Skip) => {}
                None => {
                    pending.items.push_front(item);
                    self.sheet = Some(Sheet::Conflict(ConflictDialog::new_extract(pending)));
                    return;
                }
            }
        }
        let _ = self.fs_browser.reload();
        if pending.moved_any {
            let output_folder = pending.output_folder.clone();
            let archive_path = pending.archive_path.clone();
            let post = pending.post;
            self.output = Some(output_folder.clone());
            self.status = self
                .text(
                    "Extração concluída",
                    "Extraction complete",
                    "Extracción completada",
                )
                .into();
            self.apply_post_extract(ctx, &output_folder, &archive_path, post);
        } else {
            self.status = self
                .text(
                    "Nenhum item extraído",
                    "No items extracted",
                    "No se extrajo ningún elemento",
                )
                .into();
        }
    }

    fn error(&mut self, error: Error) {
        self.status = self
            .text(
                "Não foi possível concluir a operação",
                "The operation could not be completed",
                "No se pudo completar la operación",
            )
            .into();
        self.sheet = Some(Sheet::Error(error.to_string()));
    }

    fn navigate(&mut self, folder: String) {
        self.folder = folder;
        self.filter.clear();
        self.refresh();
    }

    fn refresh(&mut self) {
        self.selected.clear();
        self.anchor = None;
        let Some(archive) = &self.archive else {
            return;
        };
        let filtering = !self.filter.trim().is_empty();
        self.rows = archive.filter_entries(&self.folder, &self.filter);
        self.rows.sort_by_cached_key(|id| {
            let entry = &archive.entries[*id];
            if filtering {
                (!entry.directory, entry.path.to_lowercase())
            } else {
                (!entry.directory, entry.name().to_lowercase())
            }
        });
        if self.anchor.is_some_and(|anchor| anchor >= self.rows.len()) {
            self.anchor = None;
        }
    }

    fn choose_archive(&mut self, ctx: &egui::Context) {
        let mut picker = rfd::FileDialog::new().set_title(self.text(
            "Abrir arquivo compactado",
            "Open archive",
            "Abrir archivo comprimido",
        ));
        let folder = if self.archive.is_some() {
            self.archive
                .as_ref()
                .and_then(|archive| archive.path.parent())
                .map(Path::to_path_buf)
        } else {
            Some(self.fs_browser.current_dir().to_path_buf())
        };
        if let Some(folder) = folder {
            picker = picker.set_directory(folder);
        }
        if let Some(path) = picker.pick_file() {
            self.open_archive(ctx, path, None, false);
        }
    }

    fn extract(&mut self, ctx: &egui::Context, selection: bool, mode: Destination) {
        if !self.check_open_archive_exists(ctx, true) {
            return;
        }
        let Some(archive) = self.archive.clone() else {
            return;
        };
        if selection && self.selected.is_empty() {
            return;
        }
        let parent = archive.path.parent().unwrap_or(Path::new("."));
        let ids = selection.then(|| self.selected.iter().copied().collect());
        if matches!(mode, Destination::Chosen) {
            let initial_dest = self
                .output
                .clone()
                .filter(|dir| dir.is_dir())
                .unwrap_or_else(|| parent.to_path_buf());
            self.sheet = Some(Sheet::ExtractOptions(ExtractDialog {
                archive,
                ids,
                destination: initial_dest,
                smart_subfolder: !selection,
                post: PostExtractOptions::default(),
            }));
            return;
        }
        let auto_folder = matches!(mode, Destination::Folder)
            || (matches!(mode, Destination::Smart) && archive.smart_needs_subfolder());
        let to = if auto_folder {
            parent.join(extraction_name(&archive.path))
        } else {
            parent.to_path_buf()
        };
        self.start(
            ctx,
            Task::Extract {
                archive,
                ids,
                to,
                folder: auto_folder,
                post: PostExtractOptions::default(),
            },
            self.password.clone(),
        );
    }

    fn row_action(&mut self, ctx: &egui::Context, action: RowAction) {
        if !self.check_open_archive_exists(ctx, true) {
            return;
        }
        let Some(archive) = self.archive.clone() else {
            return;
        };
        match action {
            RowAction::Open(id) => {
                let entry = &archive.entries[id];
                if entry.directory {
                    self.navigate(entry.path.clone());
                } else if executable(entry.name()) {
                    self.sheet = Some(Sheet::OpenProgram(id));
                } else {
                    self.start(ctx, Task::OpenItem { archive, id }, self.password.clone());
                }
            }
            #[cfg(windows)]
            RowAction::Copy if !self.selected.is_empty() => {
                let copy_folder = if self.filter.trim().is_empty() {
                    self.folder.clone()
                } else {
                    String::new()
                };
                self.start(
                    ctx,
                    Task::Copy {
                        archive,
                        ids: self.selected.iter().copied().collect(),
                        folder: copy_folder,
                    },
                    self.password.clone(),
                );
            }
            RowAction::Extract => self.extract(ctx, true, Destination::Chosen),
            RowAction::Delete if archive.editable && !self.selected.is_empty() => {
                self.sheet = Some(Sheet::Delete(self.selected.iter().copied().collect()))
            }
            _ => {}
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        use egui::Modifiers;
        let consume = |mods, key| ctx.input_mut(|input| input.consume_key(mods, key));
        if let Some(running) = &self.running {
            if consume(Modifiers::NONE, Key::Escape) {
                running.stop.store(true, Ordering::Relaxed);
            }
            return;
        }
        if self.sheet.is_some() {
            return;
        }
        let editing = ctx.memory(|memory| {
            memory.has_focus(egui::Id::new("archive-filter"))
                || memory.has_focus(egui::Id::new("fs-filter"))
                || memory.has_focus(egui::Id::new("fs-path-edit"))
        });
        if consume(Modifiers::COMMAND, Key::O) {
            self.choose_archive(ctx);
        } else if consume(Modifiers::COMMAND, Key::N) {
            let paths = if self.archive.is_none() {
                self.fs_browser.selected_paths()
            } else {
                Vec::new()
            };
            self.sheet = Some(Sheet::Sources(Sources::new(paths, false)));
        } else if consume(Modifiers::COMMAND, Key::E) {
            self.row_action(ctx, RowAction::Extract);
        } else if !editing
            && (consume(Modifiers::COMMAND, Key::C)
                || ctx.input(|input| input.events.contains(&egui::Event::Copy)))
        {
            self.row_action(ctx, RowAction::Copy);
        } else if !editing && consume(Modifiers::COMMAND, Key::A) {
            if self.archive.is_some() {
                self.selected = self.rows.iter().copied().collect();
            } else {
                self.fs_browser.select_all();
            }
        } else if !editing && consume(Modifiers::NONE, Key::Delete) {
            if self.archive.is_some() {
                self.row_action(ctx, RowAction::Delete);
            } else {
                let paths = self.fs_browser.selected_paths();
                if !paths.is_empty() {
                    self.sheet = Some(Sheet::DeleteLocal(paths));
                }
            }
        } else if consume(Modifiers::ALT, Key::ArrowUp) {
            if self.archive.is_some() {
                self.go_up_from_archive();
            } else {
                self.fs_browser.go_up();
            }
        } else if consume(Modifiers::NONE, Key::F5) {
            if let Some(path) = self.archive.as_ref().map(|a| a.path.clone()) {
                if self.check_open_archive_exists(ctx, true) {
                    self.open_archive(ctx, path, None, false);
                }
            } else {
                let _ = self.fs_browser.reload();
            }
        } else if !editing && consume(Modifiers::NONE, Key::Enter) {
            if self.archive.is_some()
                && self.selected.len() == 1
                && let Some(&id) = self.selected.first()
            {
                self.row_action(ctx, RowAction::Open(id));
            } else if self.archive.is_none()
                && let Some(action) = self.fs_browser.trigger_selected()
            {
                self.handle_fs_action(ctx, action);
            }
        }
    }

    fn select(&mut self, row: usize, modifiers: egui::Modifiers) {
        let Some(&id) = self.rows.get(row) else {
            return;
        };
        if modifiers.shift {
            let start = self
                .anchor
                .filter(|&anchor| anchor < self.rows.len())
                .unwrap_or(row);
            if !modifiers.command {
                self.selected.clear();
            }
            if let Some(slice) = self.rows.get(start.min(row)..=start.max(row)) {
                self.selected.extend(slice.iter().copied());
            }
        } else {
            if !modifiers.command {
                self.selected.clear();
            }
            if !self.selected.insert(id) {
                self.selected.remove(&id);
            }
            self.anchor = Some(row);
        }
    }

    fn go_up_from_archive(&mut self) {
        if self.folder.is_empty() {
            if let Some(archive) = self.archive.take() {
                self.password = None;
                self.rows.clear();
                self.selected.clear();
                self.anchor = None;
                self.filter.clear();
                self.fs_browser.return_from_archive(&archive.path);
                self.status = self.text("Pronto", "Ready", "Listo").into();
            }
        } else {
            self.navigate(archive::parent(&self.folder).to_owned());
        }
    }

    fn handle_fs_action(&mut self, ctx: &egui::Context, action: FsAction) {
        match action {
            FsAction::OpenArchive(path) => self.open_archive(ctx, path, None, false),
            FsAction::OpenFile(path) => {
                if let Err(error) = platform::open(&path) {
                    self.error(error);
                }
            }
            FsAction::ExtractSmart(path) => {
                self.open_archive(ctx, path, Some(Destination::Smart), false)
            }
            FsAction::ExtractHere(path) => {
                self.open_archive(ctx, path, Some(Destination::Here), false)
            }
            FsAction::ExtractTo(path) => {
                self.open_archive(ctx, path, Some(Destination::Chosen), false)
            }
            FsAction::TestArchive(path) => self.open_archive(ctx, path, None, true),
            FsAction::HashArchive(path) => self.start(ctx, Task::Hash(path), None),
            FsAction::BatchExtract(paths) => {
                self.sheet = Some(Sheet::Batch(BatchRequest::new(paths)));
            }
            FsAction::CreateArchive(paths) => {
                self.sheet = Some(Sheet::Sources(Sources::new(paths, false)));
            }
            FsAction::Delete(paths) => {
                if !paths.is_empty() {
                    self.sheet = Some(Sheet::DeleteLocal(paths));
                }
            }
            FsAction::RevealInOs(path) => {
                if let Err(error) = platform::open(&path) {
                    self.error(error);
                }
            }
            FsAction::Drag(paths) => {
                #[cfg(windows)]
                if !paths.is_empty() {
                    let first = &paths[0];
                    let label = file_name(first);
                    match crate::clipboard::drag_local(
                        &paths,
                        &label,
                        first.is_dir(),
                        is_archive_path(first),
                        self.theme,
                    ) {
                        Ok(true) => {
                            let _ = self.fs_browser.reload();
                        }
                        Ok(false) => {}
                        Err(error) => self.error(error),
                    }
                }
                #[cfg(not(windows))]
                let _ = paths;
            }
        }
    }

    fn header(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
    ) -> (Option<egui::Rect>, Vec<egui::Rect>) {
        let idle = self.running.is_none();
        #[cfg(windows)]
        let has_updater = idle && self.updater.is_some();
        #[cfg(not(windows))]
        let has_updater = false;
        let header_rect = ui.available_rect_before_wrap();
        let (bar_rect, _) =
            ui.allocate_exact_size(Vec2::new(header_rect.width(), 48.0), egui::Sense::hover());
        let width = bar_rect.width();
        let compact = width < if has_updater { 1220.0 } else { 1120.0 };
        let utility = if compact {
            ButtonStyle::Compact
        } else {
            ButtonStyle::Plain
        };
        let create_style = if width < 960.0 {
            ButtonStyle::Compact
        } else {
            ButtonStyle::Plain
        };
        let mut interactive = Vec::with_capacity(10);
        #[cfg(windows)]
        let mut maximize_rect = None;
        #[cfg(not(windows))]
        let maximize_rect: Option<egui::Rect> = None;
        let context_title = self
            .archive
            .as_ref()
            .map(|archive| file_name(&archive.path))
            .unwrap_or_else(|| file_name(self.fs_browser.current_dir()));

        #[cfg(windows)]
        let controls_left = {
            let controls_w = crate::window_chrome::CAPTION_BUTTON_SIZE.x * 3.0;
            let controls_rect = egui::Rect::from_min_max(
                egui::pos2(bar_rect.right() - controls_w, bar_rect.top()),
                egui::pos2(
                    bar_rect.right(),
                    bar_rect.top() + crate::window_chrome::CAPTION_BUTTON_SIZE.y,
                ),
            );
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(controls_rect)
                    .layout(egui::Layout::left_to_right(egui::Align::Min)),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let (controls, maximize) = chrome::window_controls(
                        ui,
                        self.lang,
                        self.window_chrome
                            .as_ref()
                            .map(|window| window.maximize_state()),
                    );
                    interactive.extend(controls);
                    maximize_rect = maximize;
                },
            );
            controls_rect.left()
        };
        #[cfg(not(windows))]
        let controls_left = bar_rect.right() - 16.0;

        let content_rect = egui::Rect::from_min_max(
            egui::pos2(bar_rect.left() + 16.0, bar_rect.top()),
            egui::pos2(
                (controls_left - 12.0).max(bar_rect.left() + 16.0),
                bar_rect.bottom(),
            ),
        );
        let actions_reserve = if compact {
            if has_updater { 515.0 } else { 475.0 }
        } else if has_updater {
            760.0
        } else {
            630.0
        };
        let mut last_right = content_rect.left();
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(content_rect)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
            |ui| {
                ui.set_clip_rect(content_rect.intersect(ui.clip_rect()));
                brand(ui, 32.0);
                ui.label(
                    RichText::new("MithrilZip")
                        .size(19.0)
                        .strong()
                        .color(ui.visuals().hyperlink_color),
                );
                let context_max =
                    (content_rect.right() - ui.cursor().left() - actions_reserve).clamp(0.0, 175.0);
                if !context_title.is_empty() && context_max >= 56.0 {
                    ui.label(RichText::new("·").color(ui.visuals().weak_text_color()));
                    let title_width = (context_max - 16.0).max(24.0);
                    ui.allocate_ui_with_layout(
                        Vec2::new(title_width, 32.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.set_max_width(title_width);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(context_title)
                                        .size(13.0)
                                        .color(ui.visuals().weak_text_color()),
                                )
                                .truncate()
                                .selectable(false),
                            );
                        },
                    );
                }
                ui.add_space(6.0);

                let settings = chrome::action(
                    ui,
                    Icon::Settings,
                    self.text("Configurações", "Settings", "Configuración"),
                    true,
                    utility,
                );
                interactive.push(settings.rect);
                chrome::popup(ui, &settings, |ui| {
                    self.performance_menu(ui, ctx);
                    chrome::submenu(ui, self.text("Tema", "Theme", "Tema"), |ui| {
                        for theme in Theme::ALL {
                            if chrome::menu_option(ui, self.theme == theme, theme.label(self.lang))
                                .clicked()
                            {
                                self.theme = theme;
                                theme.apply(ctx);
                                theme.save();
                                ui.close();
                            }
                        }
                    });
                    chrome::submenu(ui, self.lang.font_size_menu(), |ui| {
                        for scale in FontScale::ALL {
                            if chrome::menu_option(
                                ui,
                                self.font_scale == scale,
                                scale.label(self.lang),
                            )
                            .clicked()
                            {
                                self.font_scale = scale;
                                scale.apply(ctx);
                                scale.save();
                                ui.close();
                            }
                        }
                    });
                    if ui
                        .add_enabled(idle, egui::Button::new(self.lang.assoc_menu_entry()))
                        .clicked()
                    {
                        ui.close();
                        let focused = ctx.input(|input| input.focused);
                        self.sheet = Some(Sheet::Associations(AssociationsDialog::open(focused)));
                    }
                    if ui
                        .add_enabled(
                            idle,
                            egui::Button::new(self.text("Sobre", "About", "Acerca de")),
                        )
                        .clicked()
                    {
                        ui.close();
                        self.sheet = Some(Sheet::About);
                    }
                });

                #[cfg(windows)]
                if idle && let Some(updater) = &mut self.updater {
                    let update_btn = updater.ui(ui, ctx, self.lang, utility);
                    interactive.push(update_btn.rect);
                }

                let previous = self.language_preference;
                let automatic = self.text("Do sistema", "System language", "Del sistema");
                let language = chrome::action(
                    ui,
                    Icon::Globe,
                    self.lang.code(),
                    idle,
                    ButtonStyle::Dropdown,
                )
                .on_hover_text(self.text("Idioma", "Language", "Idioma"));
                interactive.push(language.rect);
                chrome::popup(ui, &language, |ui| {
                    ui.set_min_width(148.0);
                    if chrome::menu_option(ui, self.language_preference.is_none(), automatic)
                        .clicked()
                    {
                        self.language_preference = None;
                        ui.close();
                    }
                    for lang in Lang::ALL {
                        if chrome::menu_option(
                            ui,
                            self.language_preference == Some(lang),
                            lang.name(),
                        )
                        .clicked()
                        {
                            self.language_preference = Some(lang);
                            ui.close();
                        }
                    }
                });
                if self.language_preference != previous {
                    self.lang = self.language_preference.unwrap_or_else(Lang::system);
                    Lang::save_preference(self.language_preference);
                    self.status = self.text("Pronto", "Ready", "Listo").into();
                }

                let batch_label = self.text("Extrair em lote", "Batch extract", "Extraer en lote");
                let batch_btn = chrome::action(ui, Icon::Stack, batch_label, idle, utility);
                interactive.push(batch_btn.rect);
                if batch_btn.clicked() {
                    let selected_archives = if self.archive.is_none() {
                        self.fs_browser.selected_archives()
                    } else {
                        Vec::new()
                    };
                    if selected_archives.len() >= 2 {
                        self.sheet = Some(Sheet::Batch(BatchRequest::new(selected_archives)));
                    } else if let Some(paths) =
                        rfd::FileDialog::new().set_title(batch_label).pick_files()
                    {
                        self.sheet = Some(Sheet::Batch(BatchRequest::new(paths)));
                    }
                }

                let create_btn = chrome::action(
                    ui,
                    Icon::New,
                    self.text("Criar arquivo", "Create archive", "Crear archivo"),
                    idle,
                    create_style,
                )
                .on_hover_text("Ctrl+N");
                interactive.push(create_btn.rect);
                if create_btn.clicked() {
                    let paths = if self.archive.is_none() {
                        self.fs_browser.selected_paths()
                    } else {
                        Vec::new()
                    };
                    self.sheet = Some(Sheet::Sources(Sources::new(paths, false)));
                }

                let open_btn = chrome::action(
                    ui,
                    Icon::Open,
                    self.text("Abrir arquivo", "Open archive", "Abrir archivo"),
                    idle,
                    ButtonStyle::Primary,
                )
                .on_hover_text("Ctrl+O");
                interactive.push(open_btn.rect);
                if open_btn.clicked() {
                    self.choose_archive(ctx);
                }
                last_right = open_btn.rect.right();
            },
        );

        let drag_rect = egui::Rect::from_min_max(
            egui::pos2(last_right.max(content_rect.left()), bar_rect.top()),
            egui::pos2(controls_left, bar_rect.bottom()),
        );
        #[cfg(windows)]
        if self.window_chrome.is_none() && drag_rect.width() > 8.0 {
            let drag = ui.interact(
                drag_rect,
                ui.id().with("header-drag-fallback"),
                egui::Sense::click_and_drag(),
            );
            if drag.double_clicked() {
                let maximized = ui.input(|input| input.viewport().maximized.unwrap_or(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
            } else if drag.drag_started() {
                ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
        }
        #[cfg(not(windows))]
        let _ = drag_rect;

        (maximize_rect, interactive)
    }

    fn performance_menu(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        chrome::submenu(
            ui,
            self.text("Desempenho", "Performance", "Rendimiento"),
            |ui| {
                for profile in Profile::ALL {
                    if chrome::menu_option(
                        ui,
                        self.performance.profile() == profile,
                        profile_label(profile, self.lang),
                    )
                    .clicked()
                    {
                        self.performance.set_profile(profile);
                        if let Some(root) = crate::i18n::settings_dir()
                            && std::fs::create_dir_all(&root).is_ok()
                        {
                            let _ = std::fs::write(root.join("performance"), profile.key());
                        }
                        ui.close();
                    }
                }
                ui.separator();
                let load = self.performance.load();
                let cpu = load
                    .cpu_percent
                    .map_or_else(|| "–".into(), |value| format!("{value}%"));
                let ram = load.available_ram.map_or_else(|| "–".into(), size_text);
                ui.label(format!(
                    "CPU {cpu} · {} {}",
                    self.performance.logical_cpus(),
                    self.text(
                        "processadores lógicos",
                        "logical processors",
                        "procesadores lógicos"
                    )
                ));
                ui.label(format!(
                    "{} {ram}",
                    self.text("RAM disponível", "Available RAM", "RAM disponible")
                ));
                ctx.request_repaint_after(std::time::Duration::from_millis(500));
            },
        );
    }

    fn toolbar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let archive = self.archive.clone();
        let selected = !self.selected.is_empty();
        let editable = archive.as_ref().is_some_and(|archive| archive.editable);
        ui.horizontal_wrapped(|ui| {
            if chrome::action(
                ui,
                Icon::Extract,
                self.lang.smart_extract(),
                archive.is_some(),
                ButtonStyle::Plain,
            )
            .clicked()
            {
                self.extract(ctx, false, Destination::Smart);
            }
            if chrome::action(
                ui,
                Icon::Extract,
                self.text("Extrair tudo", "Extract all", "Extraer todo"),
                archive.is_some(),
                ButtonStyle::Plain,
            )
            .clicked()
            {
                self.extract(ctx, false, Destination::Chosen);
            }
            if chrome::action(
                ui,
                Icon::Selection,
                self.text("Extrair seleção", "Extract selection", "Extraer selección"),
                selected,
                ButtonStyle::Plain,
            )
            .on_hover_text("Ctrl+E")
            .clicked()
            {
                self.extract(ctx, true, Destination::Chosen);
            }
            if cfg!(windows)
                && chrome::action(
                    ui,
                    Icon::Copy,
                    self.text("Copiar", "Copy", "Copiar"),
                    selected,
                    ButtonStyle::Plain,
                )
                .on_hover_text("Ctrl+C")
                .clicked()
            {
                self.row_action(ctx, RowAction::Copy);
            }
            ui.separator();
            if chrome::action(
                ui,
                Icon::Plus,
                self.text("Adicionar à raiz", "Add to root", "Añadir a la raíz"),
                editable,
                ButtonStyle::Plain,
            )
            .clicked()
            {
                self.sheet = Some(Sheet::Sources(Sources::new(Vec::new(), true)));
            }
            if chrome::action(
                ui,
                Icon::Trash,
                self.text("Excluir", "Delete", "Eliminar"),
                editable && selected,
                ButtonStyle::Destructive,
            )
            .clicked()
            {
                self.row_action(ctx, RowAction::Delete);
            }
            if chrome::action(
                ui,
                Icon::Shield,
                self.text("Testar integridade", "Test integrity", "Probar integridad"),
                archive.is_some(),
                ButtonStyle::Plain,
            )
            .clicked()
                && let Some(archive) = archive
            {
                self.start(ctx, Task::Test(archive), self.password.clone());
            }
        });
    }

    fn info(&self, ui: &mut egui::Ui, archive: &Archive) {
        ui.horizontal(|ui| {
            brand(ui, 30.0);
            ui.label(
                RichText::new(self.text("Arquivo", "Archive", "Archivo"))
                    .color(ui.visuals().weak_text_color())
                    .strong(),
            );
        });
        ui.add_space(6.0);
        ui.add(
            egui::Label::new(
                RichText::new(file_name(&archive.path))
                    .size(FontScale::current(ui).size(17.0))
                    .strong(),
            )
            .truncate(),
        )
        .on_hover_text(archive.path.display().to_string());
        ui.add_space(8.0);
        ui.separator();
        ui.add_space(8.0);
        for (caption, value) in [
            (
                self.text("Formato", "Format", "Formato"),
                archive.format.to_uppercase(),
            ),
            (
                self.text("Tamanho em disco", "Size on disk", "Tamaño en disco"),
                size_text(archive.bytes),
            ),
            (
                self.text(
                    "Arquivos no pacote",
                    "Files in archive",
                    "Archivos en el paquete",
                ),
                archive.file_count.to_string(),
            ),
        ] {
            ui.label(
                RichText::new(caption)
                    .color(ui.visuals().weak_text_color())
                    .small(),
            );
            ui.label(value);
            ui.add_space(10.0);
        }
        if archive.encrypted {
            ui.label(
                RichText::new(self.text(
                    "Protegido por senha",
                    "Password protected",
                    "Protegido con contraseña",
                ))
                .color(ui.visuals().hyperlink_color),
            );
        }
        if !archive.editable {
            ui.label(self.text("Somente leitura", "Read-only", "Solo lectura"));
        }
        if archive.hidden > 0 {
            ui.label(self.text(
                "O arquivo contém caminhos incompatíveis",
                "Archive has incompatible paths",
                "El archivo tiene rutas incompatibles",
            ));
        }
        if cfg!(windows) {
            ui.add_space(8.0);
            ui.separator();
            ui.add_space(6.0);
            ui.label(
                RichText::new(self.text(
                    "Colar no Explorer",
                    "Paste in Explorer",
                    "Pegar en el Explorador",
                ))
                .strong(),
            );
            ui.label(
                RichText::new(self.text(
                    "Selecione e copie com Ctrl+C. Cole no Explorer com Ctrl+V.",
                    "Select and copy with Ctrl+C. Paste in Explorer with Ctrl+V.",
                    "Selecciona y copia con Ctrl+C. Pega con Ctrl+V en el Explorador.",
                ))
                .color(ui.visuals().weak_text_color()),
            );
        }
    }

    fn contents(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, archive: &Archive) {
        let hint = self.lang.filter_archive_hint();
        let filtering = !self.filter.trim().is_empty();
        ui.horizontal(|ui| {
            if chrome::action(
                ui,
                Icon::Up,
                self.text("Pasta superior", "Parent folder", "Carpeta superior"),
                true,
                ButtonStyle::Compact,
            )
            .on_hover_text("Alt+↑")
            .clicked()
            {
                self.go_up_from_archive();
            }
            let search_width = (ui.available_width() * 0.34).clamp(152.0, 216.0);
            let path_width =
                (ui.available_width() - search_width - ui.spacing().item_spacing.x).max(0.0);
            ui.allocate_ui_with_layout(
                Vec2::new(path_width, 34.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_min_width(path_width);
                    let root = self.text("Raiz do arquivo", "Archive root", "Raíz del archivo");
                    if self.folder.is_empty() {
                        ui.label(RichText::new(root).strong());
                    } else {
                        if ui
                            .add(egui::Button::new(root).frame_when_inactive(false))
                            .clicked()
                        {
                            self.navigate(String::new());
                        }
                        if !self.folder.is_empty() {
                            let path = self.folder.replace('/', "  ›  ");
                            ui.label("›");
                            ui.add(egui::Label::new(path.as_str()).truncate())
                                .on_hover_text(self.folder.as_str());
                        }
                    }
                },
            );
            let filter_id = egui::Id::new("archive-filter");
            if chrome::search_field(ui, filter_id, &mut self.filter, hint, search_width) {
                self.refresh();
            }
        });
        ui.add_space(8.0);
        let mut action = None;
        let labels = [
            self.text("Nome", "Name", "Nombre"),
            self.text("Tamanho", "Size", "Tamaño"),
            self.text("Modificado", "Modified", "Modificado"),
        ];
        let row_scale = FontScale::current(ui).factor();
        let row_width = ui.available_width();
        let (head, _) = ui.allocate_exact_size(
            Vec2::new(row_width, (33.0 * row_scale).round()),
            egui::Sense::hover(),
        );
        chrome::paint_table_header(ui, head);
        columns(ui, head, labels, ui.visuals().weak_text_color(), false);

        if self.rows.is_empty() {
            ui.add_space(40.0);
            ui.centered_and_justified(|ui| {
                ui.label(
                    RichText::new(self.text(
                        "Nenhum item nesta visualização",
                        "No items in this view",
                        "No hay elementos en esta vista",
                    ))
                    .color(ui.visuals().weak_text_color()),
                )
            });
            return;
        }
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show_rows(
                ui,
                (34.0 * row_scale).round(),
                self.rows.len(),
                |ui, range| {
                    for row in range {
                        let id = self.rows[row];
                        let entry = &archive.entries[id];
                        let (rect, response) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), (30.0 * row_scale).round()),
                            egui::Sense::click_and_drag(),
                        );
                        let selected = self.selected.contains(&id);
                        if selected {
                            if self.theme.is_glass() {
                                ui.painter().add(chrome::glass_surface(
                                    ui.painter(),
                                    rect,
                                    8,
                                    self.theme,
                                    Surface::List,
                                    32,
                                ));
                            } else {
                                ui.painter()
                                    .rect_filled(rect, 6.0, ui.visuals().selection.bg_fill);
                            }
                            ui.painter().rect_filled(
                                egui::Rect::from_min_size(
                                    rect.left_top() + egui::vec2(0.0, 6.0),
                                    egui::vec2(2.0, rect.height() - 12.0),
                                ),
                                1.0,
                                ui.visuals().hyperlink_color,
                            );
                        } else if response.hovered() {
                            if self.theme.is_glass() {
                                ui.painter().add(chrome::glass_surface(
                                    ui.painter(),
                                    rect,
                                    8,
                                    self.theme,
                                    Surface::List,
                                    10,
                                ));
                            } else {
                                ui.painter()
                                    .rect_filled(rect, 4.0, ui.visuals().faint_bg_color);
                            }
                        }
                        let color = if entry.directory {
                            ui.visuals().hyperlink_color
                        } else {
                            ui.visuals().weak_text_color()
                        };
                        let center = rect.left_center() + Vec2::new(15.0, 0.0);
                        let icon = if entry.directory {
                            Icon::Folder
                        } else {
                            Icon::File
                        };
                        icon.paint(
                            ui.painter(),
                            egui::Rect::from_center_size(center, Vec2::splat(17.0)),
                            color,
                        );
                        let size = if entry.directory {
                            "—".into()
                        } else {
                            entry.size.map(size_text).unwrap_or_else(|| "—".into())
                        };
                        let modified = entry.modified.get(..16).unwrap_or("—");
                        let text_color = ui.visuals().text_color();
                        let display_name = if filtering {
                            entry.path.as_str()
                        } else {
                            entry.name()
                        };
                        columns(
                            ui,
                            rect,
                            [display_name, &size, modified],
                            text_color,
                            entry.encrypted,
                        );
                        let response = response.on_hover_text(display_name);
                        if response.is_pointer_button_down_on()
                            && ctx.input(|input| input.pointer.primary_down())
                            && self.archive_drag.is_none()
                        {
                            self.archive_drag = ctx
                                .input(|input| input.pointer.press_origin())
                                .map(|p| (row, p));
                        }
                        if response.clicked() {
                            self.select(row, ctx.input(|input| input.modifiers));
                        }
                        if response.double_clicked() {
                            action = Some(RowAction::Open(id));
                        }
                        if response.secondary_clicked() && !self.selected.contains(&id) {
                            self.select(row, egui::Modifiers::NONE);
                        }
                        response.context_menu(|ui| {
                            if ui
                                .button(self.text("Abrir item", "Open item", "Abrir elemento"))
                                .clicked()
                            {
                                action = Some(RowAction::Open(id));
                                ui.close();
                            }
                            if cfg!(windows)
                                && ui
                                    .button(self.text(
                                        "Copiar para o Explorer",
                                        "Copy to Explorer",
                                        "Copiar al Explorador",
                                    ))
                                    .clicked()
                            {
                                action = Some(RowAction::Copy);
                                ui.close();
                            }
                            if ui
                                .button(self.text(
                                    "Extrair seleção",
                                    "Extract selection",
                                    "Extraer selección",
                                ))
                                .clicked()
                            {
                                action = Some(RowAction::Extract);
                                ui.close();
                            }
                            if archive.editable
                                && ui
                                    .button(self.text(
                                        "Excluir do arquivo",
                                        "Delete from archive",
                                        "Eliminar del archivo",
                                    ))
                                    .clicked()
                            {
                                action = Some(RowAction::Delete);
                                ui.close();
                            }
                        });
                    }
                },
            );
        if let Some((drag_row, origin)) = self.archive_drag {
            if !ctx.input(|input| input.pointer.primary_down()) {
                self.archive_drag = None;
            } else if let Some(pos) = ctx.input(|input| input.pointer.interact_pos()) {
                if chrome::should_start_drag(origin, pos) {
                    self.archive_drag = None;
                    if let Some(&id) = self.rows.get(drag_row) {
                        if !self.selected.contains(&id) {
                            self.select(drag_row, egui::Modifiers::NONE);
                        }
                        #[cfg(windows)]
                        if !self.selected.is_empty()
                            && self.check_open_archive_exists(ctx, true)
                            && let Some(archive_arc) = self.archive.clone()
                        {
                            let ids: Vec<usize> = self.selected.iter().copied().collect();
                            let entry = &archive.entries[ids[0]];
                            let label = entry.name().to_owned();
                            let is_dir = entry.directory;
                            let count = ids.len();
                            let result = Engine::discover().and_then(|engine| {
                                let selection = crate::clipboard::Selection::new(
                                    engine,
                                    archive_arc,
                                    ids,
                                    &self.folder,
                                    self.password.clone(),
                                )?;
                                crate::clipboard::drag_archive(
                                    selection,
                                    &label,
                                    count,
                                    is_dir,
                                    is_archive_path(Path::new(&label)),
                                    self.theme,
                                    self.lang,
                                )
                            });
                            if let Err(error) = result {
                                self.error(error);
                            }
                        }
                    }
                } else if origin.distance(pos) >= 3.0
                    && let Some(&id) = self.rows.get(drag_row)
                {
                    let entry = &archive.entries[id];
                    let icon = if entry.directory {
                        Icon::Folder
                    } else {
                        Icon::File
                    };
                    let count = if self.selected.contains(&id) {
                        self.selected.len().max(1)
                    } else {
                        1
                    };
                    chrome::drag_ghost(ctx, pos, icon, entry.name(), count, self.theme);
                }
            }
        }
        if let Some(action) = action {
            self.row_action(ctx, action);
        }
    }

    fn footer(&mut self, ui: &mut egui::Ui) {
        let selected_count = if self.archive.is_some() {
            self.selected.len()
        } else {
            self.fs_browser.selected_count()
        };
        ui.horizontal(|ui| {
            ui.label(RichText::new(&self.status).color(ui.visuals().weak_text_color()));
            if selected_count > 0 {
                let border = match Theme::current(ui) {
                    Theme::SolarizedDark => egui::Stroke::new(1.0_f32, crate::theme::rgb(0x586e75)),
                    Theme::PaulTolMuted => egui::Stroke::new(1.0_f32, crate::theme::rgb(0xaa4499)),
                    _ => egui::Stroke::NONE,
                };
                egui::Frame::new()
                    .fill(ui.visuals().selection.bg_fill)
                    .stroke(border)
                    .corner_radius(10)
                    .inner_margin(egui::Margin::symmetric(8, 3))
                    .show(ui, |ui| {
                        ui.label(format!(
                            "{selected_count} {}",
                            self.text("na seleção", "selected", "en la selección")
                        ));
                    });
            }
            let lang = self.lang;
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(running) = &mut self.running {
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(80));
                    if ui
                        .button(lang.text("Cancelar", "Cancel", "Cancelar"))
                        .clicked()
                    {
                        running.stop.store(true, Ordering::Relaxed);
                    }
                    let raw = running.progress.load(Ordering::Relaxed);
                    let sub_fraction = (raw <= 100).then(|| f32::from(raw) / 100.0);
                    let fraction = if let Some(queue) = self.batch.as_ref().filter(|q| q.total > 0)
                    {
                        let base = queue.results.len() as f32;
                        let part = sub_fraction.unwrap_or(0.0);
                        Some(((base + part) / queue.total as f32).clamp(0.0, 1.0))
                    } else {
                        sub_fraction
                    };
                    let scale = FontScale::current(ui);
                    let metric_text = if let Some(frac) = fraction {
                        let pct = (frac * 100.0).round() as u8;
                        match running.eta.update(frac, std::time::Instant::now()) {
                            chrome::EtaDisplay::Calculating => {
                                format!("{pct:>3}% · {}", self.lang.eta_calculating())
                            }
                            chrome::EtaDisplay::Remaining(0) => format!("{pct:>3}%"),
                            chrome::EtaDisplay::Remaining(secs) => {
                                format!("{pct:>3}% · {}", chrome::format_eta(secs))
                            }
                        }
                    } else {
                        self.lang.eta_calculating().to_owned()
                    };
                    // Fixed reserved width keeps the Cancel button completely steady as numbers update.
                    let metric_width = (144.0 * scale.factor()).round();
                    ui.allocate_ui_with_layout(
                        Vec2::new(metric_width, (22.0 * scale.factor()).round()),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            ui.label(
                                RichText::new(metric_text)
                                    .monospace()
                                    .small()
                                    .color(ui.visuals().weak_text_color()),
                            );
                        },
                    );
                    chrome::progress(ui, fraction);
                } else if let Some(output) = &self.output
                    && ui
                        .button(self.text("Abrir pasta", "Open folder", "Abrir carpeta"))
                        .clicked()
                    && let Err(error) = platform::open(output)
                {
                    self.error(error);
                }
            });
        });
    }

    fn dialog(&mut self, ctx: &egui::Context, modal_frame: egui::Frame) {
        let Some(mut sheet) = self.sheet.take() else {
            return;
        };
        let lang = self.lang;
        let mut close = false;
        let mut execute = None;
        let mut begin_batch = None;
        let mut delete_local: Option<Vec<PathBuf>> = None;
        enum ConflictChoice {
            Rename(String),
            AutoRename,
            Overwrite,
            Skip,
            Cancel,
        }
        let mut conflict_choice: Option<(ConflictChoice, bool)> = None;
        let render = |ui: &mut egui::Ui| {
            ui.set_width(455.0);
            match &mut sheet {
                Sheet::About => {
                    ui.set_width(515.0);
                    ui.horizontal(|ui| {
                        brand(ui, 34.0);
                        ui.vertical(|ui| {
                            ui.heading(concat!("MithrilZip ", env!("CARGO_PKG_VERSION")));
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(lang.text(
                                        "Gerenciador de arquivos compactados em Rust ·",
                                        "Archive manager written in Rust ·",
                                        "Gestor de archivos comprimidos en Rust ·",
                                    ))
                                    .color(ui.visuals().weak_text_color()),
                                );
                                ui.hyperlink_to("RafaelSannn", "https://github.com/RafaelSannn");
                            });
                        });
                    });
                    ui.add_space(6.0);
                    let card_section =
                        |ui: &mut egui::Ui, title: &str, body: &mut dyn FnMut(&mut egui::Ui)| {
                            egui::Frame::new()
                                .fill(ui.visuals().faint_bg_color)
                                .stroke(egui::Stroke::new(
                                    1.0_f32,
                                    ui.visuals().widgets.inactive.bg_stroke.color,
                                ))
                                .corner_radius(10)
                                .inner_margin(egui::Margin::symmetric(12, 8))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.label(
                                        RichText::new(title)
                                            .strong()
                                            .color(ui.visuals().hyperlink_color),
                                    );
                                    ui.add_space(3.0);
                                    body(ui);
                                });
                        };
                    let row_link = |ui: &mut egui::Ui, title: &str, url: &str, note: &str| {
                        ui.horizontal_wrapped(|ui| {
                            ui.hyperlink_to(RichText::new(title).strong(), url);
                            ui.label(RichText::new(note).color(ui.visuals().weak_text_color()));
                        });
                    };
                    egui::ScrollArea::vertical()
                        .id_salt("about-credits-scroll")
                        .max_height(360.0)
                        .show(ui, |ui| {
                            card_section(ui, lang.credits_engine_section(), &mut |ui| {
                                row_link(
                                    ui,
                                    "7-Zip (Igor Pavlov)",
                                    "https://www.7-zip.org/license.txt",
                                    lang.text(
                                        "— motor externo GNU LGPL / BSD / unRAR (código e licenças em engine).",
                                        "— external compression engine, GNU LGPL / BSD / unRAR (sources & notices in engine).",
                                        "— motor externo GNU LGPL / BSD / unRAR (código y licencias en engine).",
                                    ),
                                );
                                row_link(
                                    ui,
                                    "NanaZip (M2-Team)",
                                    "https://github.com/M2Team/NanaZip",
                                    lang.text(
                                        "— MIT; referência para fluxos do Explorador.",
                                        "— MIT; reference for Explorer workflows.",
                                        "— MIT; referencia para flujos del Explorador.",
                                    ),
                                );
                                row_link(
                                    ui,
                                    "egui & eframe (Emil Ernerfeldt)",
                                    "https://github.com/emilk/egui",
                                    "— MIT / Apache-2.0.",
                                );
                            });
                            ui.add_space(6.0);
                            card_section(ui, lang.credits_icons_section(), &mut |ui| {
                                ui.label(lang.phosphor_credit());
                                ui.horizontal(|ui| {
                                    ui.hyperlink_to(
                                        "Phosphor Icons",
                                        "https://github.com/phosphor-icons/core",
                                    );
                                    ui.label(
                                        RichText::new("·").color(ui.visuals().weak_text_color()),
                                    );
                                    ui.hyperlink_to(
                                        "egui-phosphor",
                                        "https://github.com/amPerl/egui-phosphor",
                                    );
                                });
                            });
                            ui.add_space(6.0);
                            card_section(ui, lang.credits_themes_section(), &mut |ui| {
                                row_link(
                                    ui,
                                    "Dracula",
                                    "https://draculatheme.com",
                                    "— Zeno Rocha & Dracula Theme contributors (MIT)",
                                );
                                row_link(
                                    ui,
                                    "Nord (Nord Frost)",
                                    "https://www.nordtheme.com",
                                    "— Sven Greb / Arctic Ice Studio (MIT)",
                                );
                                row_link(
                                    ui,
                                    "Catppuccin (Catppuccin Mocha)",
                                    "https://catppuccin.com",
                                    "— Catppuccin community (MIT)",
                                );
                                row_link(
                                    ui,
                                    "Solarized (Solarized Dark)",
                                    "https://ethanschoonover.com/solarized/",
                                    "— Ethan Schoonover (MIT)",
                                );
                                row_link(
                                    ui,
                                    "Paul Tol – Muted",
                                    "https://sronpersonalpages.nl/~pault/",
                                    lang.text(
                                        "— Paul Tol (SRON, paletas acessíveis para daltonismo)",
                                        "— Paul Tol (SRON, colorblind-safe qualitative palettes)",
                                        "— Paul Tol (SRON, paletas accesibles para daltonismo)",
                                    ),
                                );
                                ui.add_space(2.0);
                                ui.label(
                                    RichText::new(lang.text(
                                        "Originais / adaptados do projeto: Liquid Glass, Liquid Glass Dark, Cyberpunk (Conforto Protanopia) e Arcane (Conforto Protanopia) — paletas próprias com foco em legibilidade e daltonismo.",
                                        "Project originals / adapted: Liquid Glass, Liquid Glass Dark, Cyberpunk (Protanopia Comfort), and Arcane (Protanopia Comfort) — custom & colorblind-inspired palettes.",
                                        "Originales / adaptados del proyecto: Liquid Glass, Liquid Glass Dark, Cyberpunk (Confort Protanopia) y Arcane (Confort Protanopia) — paletas propias inspiradas en accesibilidad.",
                                    ))
                                    .color(ui.visuals().weak_text_color()),
                                );
                            });
                        });
                    ui.add_space(8.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        close = chrome::primary_text(ui, lang.text("Fechar", "Close", "Cerrar"))
                            .clicked();
                    });
                }
                Sheet::Associations(state) => {
                    let focused = ctx.input(|input| input.focused);
                    if !state.was_focused && focused {
                        state.refresh();
                    }
                    state.was_focused = focused;

                    ui.set_width(660.0);
                    ui.heading(lang.assoc_title());
                    ui.label(
                        RichText::new(lang.assoc_subtitle()).color(ui.visuals().weak_text_color()),
                    );
                    ui.add_space(6.0);
                    let supported = associations::is_supported_platform();
                    ui.horizontal_wrapped(|ui| {
                        if ui.button(lang.assoc_most_used()).clicked() {
                            state.selected = associations::most_used_extensions();
                        }
                        if ui.button(lang.assoc_select_all()).clicked() {
                            state.selected = associations::all_extensions();
                        }
                        if ui.button(lang.assoc_deselect_all()).clicked() {
                            state.selected.clear();
                        }
                        if ui.button(lang.assoc_refresh()).clicked() {
                            state.refresh();
                        }
                    });
                    ui.add_space(4.0);
                    if !supported {
                        egui::Frame::new()
                            .fill(ui.visuals().faint_bg_color)
                            .stroke(egui::Stroke::new(
                                1.0_f32,
                                ui.visuals().widgets.inactive.bg_stroke.color,
                            ))
                            .corner_radius(10)
                            .inner_margin(egui::Margin::symmetric(12, 8))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(lang.assoc_unsupported_platform());
                            });
                        ui.add_space(4.0);
                    }

                    let modal_budget = (ctx.content_rect().height() - 104.0).max(260.0);
                    let mut reserved = 172.0;
                    if !supported {
                        reserved += 52.0;
                    }
                    if !state.pending_confirm.is_empty() {
                        reserved += 116.0;
                    }
                    if state.error.is_some() || state.feedback.is_some() {
                        reserved += 28.0;
                    }
                    let scroll_height = (modal_budget - reserved).clamp(135.0, 310.0);
                    egui::ScrollArea::vertical()
                        .id_salt("associations-grid-scroll")
                        .max_height(scroll_height)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            for group in FormatGroup::ALL {
                                egui::Frame::new()
                                    .fill(ui.visuals().faint_bg_color)
                                    .stroke(egui::Stroke::new(
                                        1.0_f32,
                                        ui.visuals().widgets.inactive.bg_stroke.color,
                                    ))
                                    .corner_radius(10)
                                    .inner_margin(egui::Margin::symmetric(12, 8))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.label(
                                            RichText::new(group.label(lang))
                                                .strong()
                                                .color(ui.visuals().hyperlink_color),
                                        );
                                        ui.add_space(4.0);
                                        egui::Grid::new(format!("assoc-group-{group:?}"))
                                            .num_columns(3)
                                            .spacing([14.0, 6.0])
                                            .show(ui, |ui| {
                                                let items: Vec<_> = FORMAT_SPECS
                                                    .iter()
                                                    .filter(|spec| spec.group == group)
                                                    .collect();
                                                for (idx, spec) in items.iter().enumerate() {
                                                    ui.horizontal(|ui| {
                                                        let mut checked =
                                                            state.selected.contains(spec.extension);
                                                        if ui
                                                            .checkbox(&mut checked, spec.extension)
                                                            .changed()
                                                        {
                                                            if checked {
                                                                state
                                                                    .selected
                                                                    .insert(spec.extension.into());
                                                            } else {
                                                                state
                                                                    .selected
                                                                    .remove(spec.extension);
                                                            }
                                                        }
                                                        match state.status_of(spec.extension) {
                                                            AssociationStatus::Default => {
                                                                let fg = self
                                                                    .theme
                                                                    .success_color(ui.visuals());
                                                                egui::Frame::new()
                                                                    .fill(fg.linear_multiply(0.18))
                                                                    .corner_radius(7)
                                                                    .inner_margin(
                                                                        egui::Margin::symmetric(
                                                                            6, 1,
                                                                        ),
                                                                    )
                                                                    .show(ui, |ui| {
                                                                        ui.label(
                                                                            RichText::new(
                                                                                lang.assoc_status_default(),
                                                                            )
                                                                            .small()
                                                                            .strong()
                                                                            .color(fg),
                                                                        );
                                                                    });
                                                            }
                                                            AssociationStatus::Registered => {
                                                                let fg = ui.visuals().warn_fg_color;
                                                                egui::Frame::new()
                                                                    .fill(fg.linear_multiply(0.18))
                                                                    .corner_radius(7)
                                                                    .inner_margin(
                                                                        egui::Margin::symmetric(
                                                                            6, 1,
                                                                        ),
                                                                    )
                                                                    .show(ui, |ui| {
                                                                        ui.label(
                                                                            RichText::new(
                                                                                lang.assoc_badge_registered(),
                                                                            )
                                                                            .small()
                                                                            .strong()
                                                                            .color(fg),
                                                                        );
                                                                    })
                                                                    .response
                                                                    .on_hover_text(
                                                                        lang.assoc_status_registered(),
                                                                    );
                                                            }
                                                            AssociationStatus::Unassociated
                                                            | AssociationStatus::UnsupportedPlatform => {
                                                                ui.label(
                                                                    RichText::new("–")
                                                                        .small()
                                                                        .color(
                                                                            ui.visuals()
                                                                                .weak_text_color(),
                                                                        ),
                                                                )
                                                                .on_hover_text(
                                                                    lang.assoc_status_unassociated(),
                                                                );
                                                            }
                                                        }
                                                    });
                                                    if (idx + 1) % 3 == 0 {
                                                        ui.end_row();
                                                    }
                                                }
                                            });
                                    });
                                ui.add_space(6.0);
                            }
                        });

                    #[cfg(windows)]
                    if !state.pending_confirm.is_empty() {
                        ui.add_space(4.0);
                        egui::Frame::new()
                            .fill(ui.visuals().selection.bg_fill)
                            .stroke(egui::Stroke::new(1.0_f32, ui.visuals().hyperlink_color))
                            .corner_radius(10)
                            .inner_margin(egui::Margin::symmetric(12, 8))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(lang.assoc_confirm_banner());
                                ui.label(
                                    RichText::new(state.pending_confirm.join(", "))
                                        .small()
                                        .strong(),
                                );
                                ui.add_space(4.0);
                                if chrome::primary_text(ui, lang.assoc_confirm_button()).clicked()
                                    && let Err(err) = platform::open_file_associations()
                                {
                                    state.error = Some(err.to_string());
                                }
                            });
                    }

                    if let Some(error) = &state.error {
                        ui.add_space(4.0);
                        ui.colored_label(ui.visuals().error_fg_color, error);
                    } else if let Some(feedback) = &state.feedback {
                        ui.add_space(4.0);
                        ui.colored_label(self.theme.success_color(ui.visuals()), feedback);
                    }

                    ui.add_space(6.0);
                    ui.separator();
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        close = ui.button(lang.text("Fechar", "Close", "Cerrar")).clicked();
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add_enabled_ui(supported, |ui| {
                                    chrome::primary_text(ui, lang.assoc_apply())
                                })
                                .inner
                                .clicked()
                            {
                                match associations::apply_selections(&state.selected, lang) {
                                    Ok(report) => {
                                        state.statuses = report.statuses;
                                        state.pending_confirm = report.needs_windows_confirm;
                                        state.error = None;
                                        state.feedback = Some(lang.assoc_applied_ok().into());
                                        self.status = lang.assoc_applied_ok().into();
                                    }
                                    Err(err) => {
                                        state.feedback = None;
                                        state.error = Some(err.to_string());
                                    }
                                }
                            }
                        });
                    });
                }
                Sheet::Batch(request) => {
                    ui.heading(lang.text("Extrair em lote", "Batch extract", "Extraer en lote"));
                    ui.label(lang.text(
                        "Cada arquivo será extraído para sua própria pasta.",
                        "Each archive will be extracted to its own folder.",
                        "Cada archivo se extraerá en su propia carpeta.",
                    ));
                    egui::ScrollArea::vertical()
                        .max_height(160.0)
                        .show(ui, |ui| {
                            for path in &request.paths {
                                ui.add(egui::Label::new(file_name(path)).truncate())
                                    .on_hover_text(path.display().to_string());
                            }
                        });
                    ui.horizontal(|ui| {
                        close = ui
                            .button(lang.text("Cancelar", "Cancel", "Cancelar"))
                            .clicked();
                        let title = lang.text(
                            "Escolher pasta e extrair",
                            "Choose folder and extract",
                            "Elegir carpeta y extraer",
                        );
                        if chrome::primary_text(ui, title).clicked() {
                            let mut picker = rfd::FileDialog::new().set_title(title);
                            if let Some(parent) = self
                                .output
                                .as_deref()
                                .or_else(|| request.paths.first()?.parent())
                            {
                                picker = picker.set_directory(parent);
                            }
                            if let Some(destination) = picker.pick_folder() {
                                request.destination = Some(destination);
                                begin_batch =
                                    Some(std::mem::replace(request, BatchRequest::new(Vec::new())));
                            }
                        }
                    });
                }
                Sheet::BatchReport(queue) => {
                    ui.heading(&self.status);
                    let completed = queue
                        .results
                        .iter()
                        .filter(|(_, result)| result.is_ok())
                        .count();
                    let failed = queue
                        .results
                        .iter()
                        .filter(|(_, result)| result.as_ref().is_err_and(|error| !error.canceled))
                        .count();
                    ui.label(format!(
                        "{} {}/{} · {} {}",
                        lang.text("Extraídos", "Extracted", "Extraídos"),
                        completed,
                        queue.total,
                        lang.text("Com erro", "Failed", "Con error"),
                        failed
                    ));
                    egui::ScrollArea::vertical()
                        .max_height(235.0)
                        .show(ui, |ui| {
                            for (path, result) in &queue.results {
                                ui.add(
                                    egui::Label::new(RichText::new(file_name(path)).strong())
                                        .truncate(),
                                );
                                match result {
                                    Ok(result) => {
                                        let total = result.list_time
                                            + result.extract_time
                                            + result.publish_time;
                                        ui.colored_label(
                                            self.theme.success_color(ui.visuals()),
                                            format!(
                                                "{} · {:.2} s",
                                                file_name(&result.destination),
                                                total.as_secs_f64()
                                            ),
                                        );
                                    }
                                    Err(error) => {
                                        let color = if error.canceled {
                                            ui.visuals().weak_text_color()
                                        } else {
                                            ui.visuals().error_fg_color
                                        };
                                        ui.colored_label(color, error.to_string());
                                    }
                                }
                                ui.add_space(5.0);
                            }
                        });
                    ui.horizontal(|ui| {
                        close = ui.button(lang.text("Fechar", "Close", "Cerrar")).clicked();
                        if ui
                            .button(lang.text("Abrir pasta", "Open folder", "Abrir carpeta"))
                            .clicked()
                            && let Err(error) = platform::open(&queue.destination)
                        {
                            self.status = error.to_string();
                        }
                    });
                }
                Sheet::Sources(form) => {
                    let title = if form.adding {
                        lang.text(
                            "Adicionar à raiz",
                            "Add to archive root",
                            "Añadir a la raíz",
                        )
                    } else {
                        lang.text(
                            "Criar arquivo compactado",
                            "Create archive",
                            "Crear archivo comprimido",
                        )
                    };
                    ui.heading(title);
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui
                            .button(lang.text("Arquivos…", "Files…", "Archivos…"))
                            .clicked()
                            && let Some(paths) =
                                rfd::FileDialog::new().set_title(title).pick_files()
                        {
                            add_paths(&mut form.paths, paths);
                        }
                        if ui
                            .button(lang.text("Pastas…", "Folders…", "Carpetas…"))
                            .clicked()
                            && let Some(paths) =
                                rfd::FileDialog::new().set_title(title).pick_folders()
                        {
                            add_paths(&mut form.paths, paths);
                        }
                    });
                    ui.add_space(6.0);
                    egui::ScrollArea::vertical()
                        .max_height(115.0)
                        .min_scrolled_height(72.0)
                        .show(ui, |ui| {
                            let mut remove = None;
                            for (id, path) in form.paths.iter().enumerate() {
                                ui.horizontal(|ui| {
                                    if ui
                                        .small_button("×")
                                        .on_hover_text(lang.text(
                                            "Remover item",
                                            "Remove item",
                                            "Quitar elemento",
                                        ))
                                        .clicked()
                                    {
                                        remove = Some(id);
                                    }
                                    ui.add(egui::Label::new(file_name(path)).truncate())
                                        .on_hover_text(path.display().to_string());
                                });
                            }
                            if let Some(id) = remove {
                                form.paths.remove(id);
                            }
                            if form.paths.is_empty() {
                                ui.label(
                                    RichText::new(lang.text(
                                        "Selecione arquivos ou pastas",
                                        "Choose files or folders",
                                        "Elige archivos o carpetas",
                                    ))
                                    .color(ui.visuals().weak_text_color()),
                                );
                            }
                        });
                    if !form.adding {
                        ui.separator();
                        ui.horizontal(|ui| {
                            ui.label(lang.text("Formato", "Format", "Formato"));
                            egui::ComboBox::from_id_salt("archive-format")
                                .selected_text(FORMATS[form.format].label)
                                .show_ui(ui, |ui| {
                                    for (index, format) in FORMATS.iter().enumerate() {
                                        ui.selectable_value(&mut form.format, index, format.label);
                                    }
                                });
                            if FORMATS[form.format].compression() {
                                let levels = [
                                    (1, lang.text("Rápida", "Fast", "Rápida")),
                                    (5, "Normal"),
                                    (9, lang.text("Máxima", "Maximum", "Máxima")),
                                ];
                                let current = levels
                                    .iter()
                                    .find(|(level, _)| *level == form.level)
                                    .map(|(_, name)| *name)
                                    .unwrap_or("Normal");
                                egui::ComboBox::from_id_salt("compression-level")
                                    .selected_text(current)
                                    .show_ui(ui, |ui| {
                                        for (level, text) in levels {
                                            ui.selectable_value(&mut form.level, level, text);
                                        }
                                    });
                            }
                        });
                        if FORMATS[form.format].password() {
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut form.password)
                                        .password(true)
                                        .desired_width(210.0)
                                        .hint_text(lang.text(
                                            "Senha opcional",
                                            "Optional password",
                                            "Contraseña opcional",
                                        )),
                                );
                                ui.add(
                                    egui::TextEdit::singleline(&mut form.again)
                                        .password(true)
                                        .desired_width(210.0)
                                        .hint_text(lang.text(
                                            "Confirmar senha",
                                            "Confirm password",
                                            "Confirmar contraseña",
                                        )),
                                );
                            });
                            if FORMATS[form.format].kind == "7z" && !form.password.is_empty() {
                                ui.checkbox(
                                    &mut form.headers,
                                    lang.text(
                                        "Criptografar os nomes",
                                        "Encrypt file names",
                                        "Cifrar nombres de archivo",
                                    ),
                                );
                            }
                        }
                    }
                    if !form.adding {
                        ui.collapsing(
                            lang.text("Opções avançadas", "Advanced options", "Opciones avanzadas"),
                            |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    if ui
                                        .button(lang.text("ZIP rápido", "Fast ZIP", "ZIP rápido"))
                                        .clicked()
                                    {
                                        form.format = 0;
                                        form.level = 1;
                                        form.solid = None;
                                        form.volume_mib = 0;
                                    }
                                    if ui
                                        .button(lang.text(
                                            "7z compacto",
                                            "Compact 7z",
                                            "7z compacto",
                                        ))
                                        .clicked()
                                    {
                                        form.format = 1;
                                        form.level = 9;
                                        form.solid = Some(true);
                                        form.volume_mib = 0;
                                    }
                                    if ui
                                        .button(lang.text(
                                            "Salvar perfil",
                                            "Save profile",
                                            "Guardar perfil",
                                        ))
                                        .clicked()
                                    {
                                        form.profile_status = Some(form.save_profile().is_some());
                                    }
                                    if ui
                                        .button(lang.text(
                                            "Carregar perfil",
                                            "Load profile",
                                            "Cargar perfil",
                                        ))
                                        .clicked()
                                    {
                                        form.profile_status = Some(form.load_profile().is_some());
                                    }
                                });
                                if let Some(ok) = form.profile_status {
                                    ui.label(if ok {
                                        lang.text(
                                            "Perfil aplicado ao comando.",
                                            "Profile action completed.",
                                            "Acción del perfil completada.",
                                        )
                                    } else {
                                        lang.text(
                                            "Não foi possível acessar o perfil.",
                                            "Could not access the profile.",
                                            "No se pudo acceder al perfil.",
                                        )
                                    });
                                }
                                ui.checkbox(
                                    &mut form.verify,
                                    lang.text(
                                        "Testar após criar",
                                        "Test after creating",
                                        "Probar después de crear",
                                    ),
                                );
                                if FORMATS[form.format].kind == "7z" {
                                    let auto = lang.text("Automático", "Automatic", "Automático");
                                    let on = lang.text("Ligado", "On", "Activado");
                                    let off = lang.text("Desligado", "Off", "Desactivado");
                                    egui::ComboBox::from_id_salt("solid-mode")
                                        .selected_text(if let Some(solid) = form.solid {
                                            if solid { on } else { off }
                                        } else {
                                            auto
                                        })
                                        .show_ui(ui, |ui| {
                                            ui.selectable_value(&mut form.solid, None, auto);
                                            ui.selectable_value(&mut form.solid, Some(true), on);
                                            ui.selectable_value(&mut form.solid, Some(false), off);
                                        });
                                    ui.label(lang.text(
                                        "Modo sólido (7z)",
                                        "Solid mode (7z)",
                                        "Modo sólido (7z)",
                                    ));
                                }
                                if matches!(FORMATS[form.format].kind, "zip" | "7z") {
                                    ui.horizontal(|ui| {
                                        ui.label(lang.text(
                                            "Tamanho do volume",
                                            "Volume size",
                                            "Tamaño del volumen",
                                        ));
                                        ui.add(
                                            egui::DragValue::new(&mut form.volume_mib)
                                                .range(0..=1_048_576)
                                                .suffix(" MiB"),
                                        );
                                        ui.label(lang.text(
                                            "0 para arquivo único",
                                            "0 for a single file",
                                            "0 para un solo archivo",
                                        ));
                                    });
                                } else {
                                    form.volume_mib = 0;
                                }
                            },
                        );
                    }
                    let mismatch = !form.adding
                        && FORMATS[form.format].password()
                        && form.password != form.again;
                    if mismatch {
                        ui.label(lang.text(
                            "As senhas precisam ser iguais",
                            "Passwords must match",
                            "Las contraseñas deben coincidir",
                        ));
                    }
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        close = ui
                            .button(lang.text("Cancelar", "Cancel", "Cancelar"))
                            .clicked();
                        let button = if form.adding {
                            lang.text("Adicionar", "Add", "Añadir")
                        } else {
                            lang.text(
                                "Escolher destino…",
                                "Choose destination…",
                                "Elegir destino…",
                            )
                        };
                        if ui
                            .add_enabled_ui(!form.paths.is_empty() && !mismatch, |ui| {
                                chrome::primary_text(ui, button)
                            })
                            .inner
                            .clicked()
                        {
                            if form.adding {
                                if let Some(archive) = self.archive.clone() {
                                    execute = Some((
                                        Task::Add {
                                            archive,
                                            sources: form.paths.clone(),
                                        },
                                        self.password.clone(),
                                    ));
                                }
                            } else {
                                let format = FORMATS[form.format];
                                let title = lang.text(
                                    "Salvar arquivo compactado",
                                    "Save archive",
                                    "Guardar archivo comprimido",
                                );
                                let stem = if let [source] = form.paths.as_slice() {
                                    source
                                        .file_stem()
                                        .unwrap_or_default()
                                        .to_string_lossy()
                                        .into_owned()
                                } else {
                                    "archive".to_owned()
                                };
                                let proposed = format!("{stem}.{}", format.suffix);
                                let mut picker = rfd::FileDialog::new()
                                    .set_title(title)
                                    .set_file_name(&proposed)
                                    .add_filter(format.label, &[format.suffix]);
                                if let Some(parent) =
                                    form.paths.first().and_then(|path| path.parent())
                                {
                                    picker = picker.set_directory(parent);
                                }
                                if let Some(mut path) = picker.save_file() {
                                    if !file_name(&path)
                                        .to_ascii_lowercase()
                                        .ends_with(&format!(".{}", format.suffix))
                                    {
                                        let name =
                                            format!("{}.{}", file_name(&path), format.suffix);
                                        path.set_file_name(name);
                                    }
                                    let secret = (format.password() && !form.password.is_empty())
                                        .then(|| std::mem::take(&mut form.password));
                                    form.again.clear();
                                    execute = Some((
                                        Task::Create {
                                            path,
                                            form: form.clone(),
                                        },
                                        secret,
                                    ));
                                }
                            }
                        }
                    });
                }
                Sheet::Password {
                    task,
                    value,
                    retry,
                    focus,
                } => {
                    ui.heading(lang.text(
                        "Senha do arquivo",
                        "Archive password",
                        "Contraseña del archivo",
                    ));
                    ui.label(file_name(task.path()));
                    if *retry {
                        ui.label(lang.text(
                            "Senha incorreta. Tente novamente.",
                            "Incorrect password. Try again.",
                            "Contraseña incorrecta. Inténtalo de nuevo.",
                        ));
                    }
                    let input = ui.add(
                        egui::TextEdit::singleline(value)
                            .password(true)
                            .desired_width(f32::INFINITY),
                    );
                    if *focus {
                        input.request_focus();
                        *focus = false;
                    }
                    ui.horizontal(|ui| {
                        let skip = if matches!(task, Task::BatchItem { .. }) {
                            lang.text("Pular arquivo", "Skip archive", "Omitir archivo")
                        } else {
                            lang.text("Cancelar", "Cancel", "Cancelar")
                        };
                        close = ui.button(skip).clicked();
                        let submit = ui
                            .add_enabled_ui(!value.is_empty(), |ui| {
                                chrome::primary_text(
                                    ui,
                                    lang.text("Continuar", "Continue", "Continuar"),
                                )
                            })
                            .inner
                            .clicked()
                            || (input.lost_focus()
                                && ctx.input(|input| input.key_pressed(Key::Enter)));
                        if submit && !value.is_empty() {
                            execute = Some((task.clone(), Some(std::mem::take(value))));
                        }
                    });
                }
                Sheet::Delete(ids) => {
                    ui.heading(lang.text(
                        "Excluir itens do arquivo?",
                        "Delete items from archive?",
                        "¿Eliminar elementos del archivo?",
                    ));
                    ui.label(format!(
                        "{} {}",
                        ids.len(),
                        lang.text(
                            "itens selecionados",
                            "selected items",
                            "elementos seleccionados"
                        )
                    ));
                    ui.horizontal(|ui| {
                        close = ui
                            .button(lang.text("Cancelar", "Cancel", "Cancelar"))
                            .clicked();
                        if ui
                            .button(lang.text("Excluir", "Delete", "Eliminar"))
                            .clicked()
                            && let Some(archive) = self.archive.clone()
                        {
                            execute = Some((
                                Task::Delete {
                                    archive,
                                    ids: ids.clone(),
                                },
                                self.password.clone(),
                            ));
                        }
                    });
                }
                Sheet::DeleteLocal(paths) => {
                    ui.heading(lang.text(
                        "Excluir arquivos selecionados?",
                        "Delete selected files?",
                        "¿Eliminar los archivos seleccionados?",
                    ));
                    ui.label(format!(
                        "{} {}",
                        paths.len(),
                        lang.text(
                            "itens selecionados",
                            "selected items",
                            "elementos seleccionados"
                        )
                    ));
                    ui.horizontal(|ui| {
                        close = ui
                            .button(lang.text("Cancelar", "Cancel", "Cancelar"))
                            .clicked();
                        if ui
                            .button(lang.text("Excluir", "Delete", "Eliminar"))
                            .clicked()
                        {
                            delete_local = Some(paths.clone());
                        }
                    });
                }
                Sheet::Conflict(dialog) => {
                    ui.set_width(510.0);
                    let (dest_dir, orig_name, _is_dir, has_more) = dialog.current_info();
                    let dest_dir = dest_dir.to_path_buf();
                    let conflicting_path = dest_dir.join(orig_name);
                    ui.heading(lang.conflict_title());
                    ui.label(
                        RichText::new(lang.conflict_subtitle())
                            .color(ui.visuals().weak_text_color()),
                    );
                    ui.add_space(6.0);
                    egui::Frame::new()
                        .fill(ui.visuals().faint_bg_color)
                        .corner_radius(8)
                        .inner_margin(egui::Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.add(
                                egui::Label::new(
                                    RichText::new(conflicting_path.display().to_string()).strong(),
                                )
                                .truncate(),
                            );
                        });
                    ui.add_space(8.0);
                    ui.label(lang.conflict_rename_label());
                    let edit = ui.add(
                        egui::TextEdit::singleline(&mut dialog.rename_input)
                            .desired_width(f32::INFINITY),
                    );
                    let candidate = dialog.rename_input.clone();
                    let validation = if platform::validate_entry_name(&candidate).is_err() {
                        Err(lang.conflict_invalid_name())
                    } else if std::fs::symlink_metadata(dest_dir.join(&candidate)).is_ok() {
                        Err(lang.conflict_exists_error())
                    } else {
                        Ok(())
                    };
                    if let Err(msg) = validation {
                        ui.colored_label(ui.visuals().error_fg_color, msg);
                    } else if let Some(err) = &dialog.error {
                        ui.colored_label(ui.visuals().error_fg_color, err);
                    }
                    if has_more {
                        ui.add_space(4.0);
                        ui.checkbox(&mut dialog.apply_to_all, lang.conflict_apply_all());
                    }
                    ui.add_space(8.0);
                    ui.separator();
                    ui.add_space(4.0);
                    let apply_all = dialog.apply_to_all;
                    let enter_rename = edit.lost_focus()
                        && ctx.input(|input| input.key_pressed(Key::Enter))
                        && validation.is_ok();
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .button(lang.text("Cancelar", "Cancel", "Cancelar"))
                            .clicked()
                        {
                            conflict_choice = Some((ConflictChoice::Cancel, false));
                        }
                        if has_more && ui.button(lang.conflict_skip()).clicked() {
                            conflict_choice = Some((ConflictChoice::Skip, apply_all));
                        }
                        if ui.button(lang.conflict_overwrite()).clicked() {
                            conflict_choice = Some((ConflictChoice::Overwrite, apply_all));
                        }
                        if ui.button(lang.conflict_auto_rename()).clicked() {
                            conflict_choice = Some((ConflictChoice::AutoRename, apply_all));
                        }
                        if ui
                            .add_enabled_ui(validation.is_ok(), |ui| {
                                chrome::primary_text(ui, lang.conflict_rename())
                            })
                            .inner
                            .clicked()
                            || enter_rename
                        {
                            conflict_choice = Some((ConflictChoice::Rename(candidate), apply_all));
                        }
                    });
                }
                Sheet::OpenProgram(id) => {
                    ui.heading(lang.text(
                        "Abrir item executável?",
                        "Open executable item?",
                        "¿Abrir elemento ejecutable?",
                    ));
                    ui.horizontal(|ui| {
                        close = ui
                            .button(lang.text("Cancelar", "Cancel", "Cancelar"))
                            .clicked();
                        if ui.button(lang.text("Abrir", "Open", "Abrir")).clicked()
                            && let Some(archive) = self.archive.clone()
                        {
                            execute =
                                Some((Task::OpenItem { archive, id: *id }, self.password.clone()));
                        }
                    });
                }
                Sheet::Hash {
                    digest,
                    expected,
                    file,
                    import_failed,
                } => {
                    ui.heading("SHA-256");
                    ui.code(digest.as_str());
                    ui.add(
                        egui::TextEdit::singleline(expected)
                            .hint_text(lang.text(
                                "Cole o SHA-256 esperado",
                                "Paste the expected SHA-256",
                                "Pega el SHA-256 esperado",
                            ))
                            .desired_width(f32::INFINITY),
                    );
                    if !expected.trim().is_empty() {
                        let input = expected.trim();
                        let (message, color) = if !is_sha256(input) {
                            (
                                lang.text(
                                    "Use 64 dígitos hexadecimais.",
                                    "Enter 64 hexadecimal digits.",
                                    "Introduce 64 dígitos hexadecimales.",
                                ),
                                ui.visuals().error_fg_color,
                            )
                        } else if input.eq_ignore_ascii_case(digest) {
                            (
                                lang.text("SHA-256 confere", "SHA-256 matches", "SHA-256 coincide"),
                                self.theme.success_color(ui.visuals()),
                            )
                        } else {
                            (
                                lang.text(
                                    "SHA-256 diferente",
                                    "SHA-256 mismatch",
                                    "SHA-256 distinto",
                                ),
                                ui.visuals().error_fg_color,
                            )
                        };
                        ui.colored_label(color, message);
                    }
                    if *import_failed {
                        ui.label(lang.text(
                            "O arquivo não contém um SHA-256 para este pacote.",
                            "The file has no SHA-256 for this archive.",
                            "El archivo no contiene un SHA-256 para este paquete.",
                        ));
                    }
                    ui.horizontal(|ui| {
                        close = ui.button(lang.text("Fechar", "Close", "Cerrar")).clicked();
                        if ui
                            .button(lang.text("Copiar SHA-256", "Copy SHA-256", "Copiar SHA-256"))
                            .clicked()
                        {
                            ctx.copy_text(digest.clone());
                        }
                        if ui
                            .button(lang.text(
                                "Abrir checksums…",
                                "Open checksums…",
                                "Abrir checksums…",
                            ))
                            .clicked()
                            && let Some(path) = rfd::FileDialog::new().pick_file()
                        {
                            if let Some(hash) = load_sha256(&path, file) {
                                *expected = hash;
                                *import_failed = false;
                            } else {
                                *import_failed = true;
                            }
                        }
                    });
                }
                Sheet::ExtractOptions(dialog) => {
                    ui.set_min_width(430.0);
                    ui.heading(lang.extract_options_title());
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(file_name(&dialog.archive.path))
                            .color(ui.visuals().weak_text_color()),
                    );
                    ui.add_space(8.0);
                    ui.label(lang.extract_destination_label());
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::Label::new(dialog.destination.display().to_string()).truncate(),
                        )
                        .on_hover_text(dialog.destination.display().to_string());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button(lang.extract_choose_folder()).clicked()
                                && let Some(chosen) = rfd::FileDialog::new()
                                    .set_title(lang.extract_destination_label())
                                    .set_directory(&dialog.destination)
                                    .pick_folder()
                            {
                                dialog.destination = chosen;
                            }
                        });
                    });
                    ui.add_space(8.0);
                    if dialog.ids.is_none() {
                        ui.checkbox(&mut dialog.smart_subfolder, lang.extract_smart_mode());
                    }
                    ui.checkbox(
                        &mut dialog.post.open_destination,
                        lang.extract_open_destination(),
                    );
                    ui.add_enabled(
                        dialog.ids.is_none(),
                        egui::Checkbox::new(
                            &mut dialog.post.trash_archive,
                            lang.extract_trash_archive(),
                        ),
                    );
                    ui.add_space(12.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let can_extract = dialog.destination.is_dir();
                        if ui
                            .add_enabled(can_extract, |ui: &mut egui::Ui| {
                                chrome::primary_text(ui, lang.extract_action())
                            })
                            .clicked()
                        {
                            let auto_folder = dialog.ids.is_none()
                                && dialog.smart_subfolder
                                && dialog.archive.smart_needs_subfolder();
                            let to = if auto_folder {
                                dialog
                                    .destination
                                    .join(extraction_name(&dialog.archive.path))
                            } else {
                                dialog.destination.clone()
                            };
                            let mut post = dialog.post;
                            if dialog.ids.is_some() {
                                post.trash_archive = false;
                            }
                            execute = Some((
                                Task::Extract {
                                    archive: dialog.archive.clone(),
                                    ids: dialog.ids.clone(),
                                    to,
                                    folder: auto_folder,
                                    post,
                                },
                                self.password.clone(),
                            ));
                            close = true;
                        }
                        if ui
                            .button(lang.text("Cancelar", "Cancel", "Cancelar"))
                            .clicked()
                        {
                            close = true;
                        }
                    });
                }
                Sheet::Error(detail) => {
                    ui.heading(RichText::new(&self.status).color(ui.visuals().error_fg_color));
                    ui.add_space(8.0);
                    egui::ScrollArea::vertical()
                        .max_height(220.0)
                        .show(ui, |ui| {
                            ui.label(detail.as_str());
                        });
                    close = chrome::primary_text(ui, "OK").clicked();
                }
            }
        };
        let frame = chrome::overlay_frame(self.theme, modal_frame);
        let backdrop = match self.theme {
            Theme::LiquidGlassDark => Color32::from_rgba_unmultiplied(4, 14, 11, 165),
            Theme::LiquidGlass => Color32::from_rgba_unmultiplied(235, 248, 242, 150),
            _ if ctx.global_style().visuals.dark_mode => Color32::from_black_alpha(140),
            _ => Color32::from_black_alpha(95),
        };
        let modal = egui::Modal::new(egui::Id::new("mithril-dialog"))
            .frame(frame)
            .backdrop_color(backdrop)
            .show(ctx, |ui| chrome::overlay_contents(ui, frame, render));
        if let Some((choice, apply_all)) = conflict_choice {
            if let Sheet::Conflict(dialog) = sheet {
                match dialog.kind {
                    ConflictKind::Extract(mut pending) => match choice {
                        ConflictChoice::Cancel => {
                            let _ = self.fs_browser.reload();
                            self.status = self
                                .text(
                                    "Operação cancelada",
                                    "Operation canceled",
                                    "Operación cancelada",
                                )
                                .into();
                        }
                        ConflictChoice::Rename(new_name) => {
                            if let Some(item) = pending.items.pop_front() {
                                let target = item.destination_dir.join(&new_name);
                                if let Err(err) = archive::move_new(&item.source, &target) {
                                    self.error(err.into());
                                    return;
                                }
                                if pending.items.is_empty()
                                    && pending.output_folder
                                        == item.destination_dir.join(&item.original_name)
                                {
                                    pending.output_folder = target;
                                }
                                pending.moved_any = true;
                            }
                            if apply_all {
                                pending.policy = Some(ConflictPolicy::AutoRename);
                            }
                            self.advance_pending_publish(ctx, pending);
                        }
                        ConflictChoice::AutoRename => {
                            if let Some(item) = pending.items.pop_front() {
                                let unique = platform::suggest_unique_name(
                                    &item.destination_dir,
                                    &item.original_name,
                                    item.is_dir,
                                );
                                let target = item.destination_dir.join(&unique);
                                if let Err(err) = archive::move_new(&item.source, &target) {
                                    self.error(err.into());
                                    return;
                                }
                                if pending.items.is_empty()
                                    && pending.output_folder
                                        == item.destination_dir.join(&item.original_name)
                                {
                                    pending.output_folder = target;
                                }
                                pending.moved_any = true;
                            }
                            if apply_all {
                                pending.policy = Some(ConflictPolicy::AutoRename);
                            }
                            self.advance_pending_publish(ctx, pending);
                        }
                        ConflictChoice::Overwrite => {
                            if let Some(item) = pending.items.pop_front() {
                                let target = item.destination_dir.join(&item.original_name);
                                if let Err(err) = platform::replace_path(&item.source, &target) {
                                    self.error(err);
                                    return;
                                }
                                pending.moved_any = true;
                            }
                            if apply_all {
                                pending.policy = Some(ConflictPolicy::Overwrite);
                            }
                            self.advance_pending_publish(ctx, pending);
                        }
                        ConflictChoice::Skip => {
                            let _ = pending.items.pop_front();
                            if apply_all {
                                pending.policy = Some(ConflictPolicy::Skip);
                            }
                            self.advance_pending_publish(ctx, pending);
                        }
                    },
                    ConflictKind::Batch {
                        source,
                        destination_dir,
                        original_name,
                    } => {
                        let threads = self.batch.as_ref().and_then(|q| q.threads);
                        match choice {
                            ConflictChoice::Cancel => {
                                if let Some(queue) = self.batch.as_mut() {
                                    queue.canceled = true;
                                }
                                self.next_batch_item(ctx);
                            }
                            ConflictChoice::Rename(new_name) => {
                                if apply_all && let Some(queue) = self.batch.as_mut() {
                                    queue.conflict_policy = Some(ConflictPolicy::AutoRename);
                                }
                                let target = destination_dir.join(new_name);
                                self.start(
                                    ctx,
                                    Task::BatchItem {
                                        source,
                                        destination: destination_dir,
                                        target_folder: Some(target),
                                        overwrite: false,
                                        threads,
                                    },
                                    None,
                                );
                            }
                            ConflictChoice::AutoRename => {
                                if apply_all && let Some(queue) = self.batch.as_mut() {
                                    queue.conflict_policy = Some(ConflictPolicy::AutoRename);
                                }
                                let unique = platform::suggest_unique_name(
                                    &destination_dir,
                                    &original_name,
                                    true,
                                );
                                self.start(
                                    ctx,
                                    Task::BatchItem {
                                        source,
                                        destination: destination_dir.clone(),
                                        target_folder: Some(destination_dir.join(unique)),
                                        overwrite: false,
                                        threads,
                                    },
                                    None,
                                );
                            }
                            ConflictChoice::Overwrite => {
                                if apply_all && let Some(queue) = self.batch.as_mut() {
                                    queue.conflict_policy = Some(ConflictPolicy::Overwrite);
                                }
                                let target = destination_dir.join(original_name);
                                self.start(
                                    ctx,
                                    Task::BatchItem {
                                        source,
                                        destination: destination_dir,
                                        target_folder: Some(target),
                                        overwrite: true,
                                        threads,
                                    },
                                    None,
                                );
                            }
                            ConflictChoice::Skip => {
                                if let Some(queue) = self.batch.as_mut() {
                                    if apply_all {
                                        queue.conflict_policy = Some(ConflictPolicy::Skip);
                                    }
                                    let skipped = Error::new(lang.text(
                                        "Pulado pelo usuário.",
                                        "Skipped by user.",
                                        "Omitido por el usuario.",
                                    ));
                                    queue.results.push((source, Err(skipped)));
                                }
                                self.next_batch_item(ctx);
                            }
                        }
                    }
                }
            }
        } else if let Some(targets) = delete_local {
            self.clear_clipboard_for_paths(&targets);
            if self.archive.as_ref().is_some_and(|open| {
                targets
                    .iter()
                    .any(|target| open.path == *target || open.path.starts_with(target))
            }) {
                self.archive = None;
                self.password = None;
                self.folder.clear();
                self.filter.clear();
                self.rows.clear();
                self.selected.clear();
                self.anchor = None;
                self.archive_drag = None;
                ctx.send_viewport_cmd(egui::ViewportCommand::Title("MithrilZip".into()));
            }
            match platform::trash_or_delete(&targets) {
                Ok(()) => {
                    let _ = self.fs_browser.reload();
                    self.status = lang
                        .text("Itens excluídos", "Items deleted", "Elementos eliminados")
                        .into();
                }
                Err(err) => self.error(err),
            }
        } else if let Some(request) = begin_batch {
            self.start_batch(ctx, request);
        } else if let Some((task, password)) = execute {
            self.start(ctx, task, password);
        } else if !close && !modal.should_close() {
            self.sheet = Some(sheet);
        } else if let Sheet::Password {
            task: Task::BatchItem { source, .. },
            ..
        } = &sheet
        {
            self.record_batch_item(
                ctx,
                source.clone(),
                Err(Error::new(lang.text(
                    "Arquivo pulado. A senha é necessária.",
                    "Archive skipped. A password is required.",
                    "Archivo omitido. Se requiere una contraseña.",
                ))),
                false,
            );
        } else if matches!(sheet, Sheet::Password { .. }) {
            self.status = self
                .text(
                    "Operação cancelada",
                    "Operation canceled",
                    "Operación cancelada",
                )
                .into();
        }
    }
}

impl eframe::App for Desktop {
    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        if self.acrylic && self.theme.is_glass() {
            [0.0; 4]
        } else {
            visuals.panel_fill.to_normalized_gamma_f32()
        }
    }
    #[cfg(windows)]
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.clipboard = None;
        if let Some(running) = &self.running {
            running.stop.store(true, Ordering::Relaxed);
        } else if let Some(updater) = &mut self.updater {
            updater.start_install();
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let focused = ctx.input(|input| input.focused);
        let regained_focus = focused && !self.was_focused;
        self.was_focused = focused;
        #[cfg(windows)]
        let appearance_dirty = self
            .window_chrome
            .as_ref()
            .is_some_and(|chrome| chrome.take_appearance_dirty());
        #[cfg(not(windows))]
        let appearance_dirty = false;
        if (regained_focus || appearance_dirty)
            && self.theme == Theme::System
            && crate::theme::SystemAppearance::refresh().1
        {
            self.theme.apply(&ctx);
        }
        #[cfg(windows)]
        self.sync_backdrop(frame, ui.visuals().dark_mode);
        #[cfg(not(windows))]
        let _ = frame;
        self.poll(&ctx);
        if regained_focus && self.running.is_none() {
            let _ = self.check_open_archive_exists(&ctx, true);
            self.fs_browser.refresh_os_settings();
        }
        #[cfg(windows)]
        let clipboard_active = self
            .clipboard
            .as_mut()
            .is_some_and(crate::clipboard::Clipboard::check_owner);
        #[cfg(windows)]
        if clipboard_active {
            ctx.request_repaint_after(std::time::Duration::from_secs(1));
        }
        self.launch(&ctx);
        self.shortcuts(&ctx);
        if self.running.is_none() && self.sheet.is_none() {
            let drops = ctx.input(|input| {
                input
                    .raw
                    .dropped_files
                    .iter()
                    .filter_map(|file| file.path.clone())
                    .collect::<Vec<_>>()
            });
            match drops.as_slice() {
                [path] if path.is_file() => self.open_archive(&ctx, path.clone(), None, false),
                [] => {}
                _ if drops
                    .iter()
                    .all(|path| path.is_file() && is_archive_path(path)) =>
                {
                    self.sheet = Some(Sheet::Batch(BatchRequest::new(drops)));
                }
                _ => self.sheet = Some(Sheet::Sources(Sources::new(drops, false))),
            }
        }
        chrome::backdrop(ui, self.acrylic);
        let theme = Theme::current(ui);
        #[cfg(windows)]
        if self.window_chrome.is_none() {
            chrome::resize_fallback(ui, ui.max_rect());
        }
        let header_slot = ui.painter().add(egui::Shape::Noop);
        let header = egui::Panel::top("header")
            .show_separator_line(false)
            .frame(egui::Frame::new().inner_margin(egui::Margin::ZERO))
            .show_inside(ui, |ui| self.header(ui, &ctx));
        ui.painter().set(
            header_slot,
            chrome::surface_shape(
                ui.painter(),
                header.response.rect,
                0,
                theme,
                Surface::Header,
            ),
        );
        #[cfg(windows)]
        if let Some(window_chrome) = &self.window_chrome {
            let (maximize_rect, interactive_rects) = header.inner;
            let blocked = egui::Popup::is_any_open(&ctx) || self.sheet.is_some();
            window_chrome.update_header(
                header.response.rect.bottom(),
                maximize_rect,
                interactive_rects,
                blocked,
            );
        }
        if self.archive.is_some() {
            egui::Panel::top("toolbar")
                .show_separator_line(false)
                .frame(bar(6))
                .show_inside(ui, |ui| {
                    ui.add_enabled_ui(self.running.is_none(), |ui| self.toolbar(ui, &ctx));
                });
        }
        egui::Panel::bottom("status")
            .show_separator_line(false)
            .frame(bar(8))
            .show_inside(ui, |ui| self.footer(ui));
        egui::CentralPanel::default()
            .frame(egui::Frame::new().inner_margin(18))
            .show_inside(ui, |ui| {
                ui.add_enabled_ui(self.running.is_none(), |ui| {
                    if let Some(archive) = self.archive.clone() {
                        let card = ui.painter().add(egui::Shape::Noop);
                        let info = egui::Panel::right("archive-info")
                            .show_separator_line(false)
                            .resizable(false)
                            .exact_size(222.0)
                            .frame(egui::Frame::new().inner_margin(15))
                            .show_inside(ui, |ui| self.info(ui, &archive));
                        ui.painter().set(
                            card,
                            chrome::surface_shape(
                                ui.painter(),
                                info.response.rect,
                                17,
                                theme,
                                Surface::Card,
                            ),
                        );
                        let files =
                            egui::Frame::new()
                                .inner_margin(12)
                                .outer_margin(egui::Margin {
                                    right: 13,
                                    ..egui::Margin::ZERO
                                });
                        let list = ui.painter().add(egui::Shape::Noop);
                        let contents = egui::CentralPanel::default()
                            .frame(files)
                            .show_inside(ui, |ui| self.contents(ui, &ctx, &archive));
                        let rect = contents.response.rect;
                        let rect =
                            egui::Rect::from_min_max(rect.min, rect.max - egui::vec2(13.0, 0.0));
                        ui.painter().set(
                            list,
                            chrome::surface_shape(ui.painter(), rect, 17, theme, Surface::List),
                        );
                    } else if let Some(action) = self.fs_browser.ui(ui, &ctx, self.lang, theme) {
                        self.handle_fs_action(&ctx, action);
                    }
                });
            });
        self.dialog(
            &ctx,
            chrome::surface_frame(ui).inner_margin(18).corner_radius(17),
        );
        #[cfg(windows)]
        if let Some(updater) = &mut self.updater {
            let idle = self.running.is_none()
                && self.batch.is_none()
                && self.sheet.is_none()
                && !clipboard_active;
            updater.close_to_update(&ctx, idle);
        }
    }
}

fn bar(padding: i8) -> egui::Frame {
    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(18, padding))
        .corner_radius(0)
        .shadow(egui::Shadow::NONE)
}

fn columns(ui: &egui::Ui, rect: egui::Rect, labels: [&str; 3], color: Color32, locked: bool) {
    let scale = FontScale::current(ui);
    let factor = scale.factor();
    let mut left = rect.left() + 31.0;
    if locked {
        let area =
            egui::Rect::from_min_size(egui::pos2(left, rect.center().y - 7.0), Vec2::splat(14.0));
        Icon::Lock.paint(ui.painter(), area, ui.visuals().hyperlink_color);
        left += 19.0;
    }
    let size = (rect.right() - 252.0 * factor).max(left + 100.0 * factor);
    let date = (rect.right() - 148.0 * factor).max(size + 58.0 * factor);
    for (index, (x, right, text)) in [
        (left, size - 8.0, labels[0]),
        (size, date - 8.0, labels[1]),
        (date, rect.right(), labels[2]),
    ]
    .into_iter()
    .enumerate()
    {
        if x >= right {
            continue;
        }
        let clip =
            egui::Rect::from_min_max(egui::pos2(x, rect.top()), egui::pos2(right, rect.bottom()));
        ui.painter()
            .with_clip_rect(ui.clip_rect().intersect(clip))
            .text(
                egui::pos2(x, rect.center().y),
                egui::Align2::LEFT_CENTER,
                text,
                egui::FontId::proportional(scale.size(14.0)),
                if index == 0 {
                    color
                } else {
                    ui.visuals().weak_text_color()
                },
            );
    }
}

fn add_paths(paths: &mut Vec<PathBuf>, values: Vec<PathBuf>) {
    for path in values {
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
}
fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

fn is_sha256(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn load_sha256(path: &Path, file: &str) -> Option<String> {
    use std::io::Read;
    let mut contents = String::new();
    platform::open_shared_read(path)
        .ok()?
        .take(65_537)
        .read_to_string(&mut contents)
        .ok()?;
    if contents.len() > 65_536 {
        return None;
    }
    let contents = contents.trim_start_matches('\u{feff}').trim();
    if is_sha256(contents) {
        return Some(contents.to_owned());
    }
    contents.lines().find_map(|line| {
        let (hash, name) = line.trim_start().split_once(char::is_whitespace)?;
        let name = name
            .trim_start()
            .trim_start_matches('*')
            .strip_prefix("./")
            .unwrap_or_else(|| name.trim_start().trim_start_matches('*'));
        let same = if cfg!(windows) {
            name.eq_ignore_ascii_case(file)
        } else {
            name == file
        };
        (is_sha256(hash) && same).then(|| hash.to_owned())
    })
}
fn executable(name: &str) -> bool {
    let extension = Path::new(name)
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    matches!(
        extension.as_str(),
        "appref-ms"
            | "bat"
            | "cmd"
            | "com"
            | "cpl"
            | "exe"
            | "hta"
            | "inf"
            | "js"
            | "jse"
            | "lnk"
            | "msc"
            | "msi"
            | "msp"
            | "ps1"
            | "reg"
            | "scr"
            | "url"
            | "vb"
            | "vbe"
            | "vbs"
            | "wsf"
            | "wsh"
    )
}

pub(crate) fn size_text(bytes: u64) -> String {
    let units = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut size = bytes as f64;
    let mut unit = 0;
    while size >= 1024.0 && unit + 1 < units.len() {
        size /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{size:.1} {}", units[unit])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn displays_text(shape: &egui::Shape, text: &str) -> bool {
        match shape {
            egui::Shape::Text(shape) => shape.galley.text().contains(text),
            egui::Shape::Vec(shapes) => shapes.iter().any(|shape| displays_text(shape, text)),
            _ => false,
        }
    }

    #[test]
    fn about_dialog_displays_credits_in_all_languages() {
        for lang in Lang::ALL {
            let ctx = egui::Context::default();
            let mut desktop = Desktop::new(Launch::Empty);
            desktop.lang = lang;
            desktop.sheet = Some(Sheet::About);
            let screen = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(860.0, 505.0),
                )),
                ..Default::default()
            };
            let _ = ctx.run_ui(screen.clone(), |ui| {
                desktop.dialog(ui.ctx(), chrome::surface_frame(ui))
            });
            let output = ctx.run_ui(screen, |ui| {
                desktop.dialog(ui.ctx(), chrome::surface_frame(ui))
            });
            for text in [
                "RafaelSannn",
                "Igor Pavlov",
                "M2-Team",
                "Emil Ernerfeldt",
                "Zeno Rocha",
                "Sven Greb",
                "Catppuccin",
                "Ethan Schoonover",
                "Paul Tol",
                "Liquid Glass",
                lang.phosphor_credit(),
                lang.credits_engine_section(),
                lang.credits_icons_section(),
                lang.credits_themes_section(),
                lang.text("Fechar", "Close", "Cerrar"),
            ] {
                assert!(
                    output
                        .shapes
                        .iter()
                        .any(|shape| displays_text(&shape.shape, text)),
                    "Missing {text} in the {} credits dialog",
                    lang.code()
                );
            }
        }
    }

    #[test]
    fn header_context_title_never_overlaps_action_buttons() {
        for width in [860.0, 980.0, 1060.0, 1280.0] {
            let ctx = egui::Context::default();
            let mut desktop = Desktop::new(Launch::Empty);
            desktop.lang = Lang::Pt;
            let folder = tempfile::tempdir().unwrap();
            let long_dir = folder.path().join("Desktop-muito-longo-para-testar-limite");
            std::fs::create_dir_all(&long_dir).unwrap();
            desktop.fs_browser = FsBrowser::with_dir(long_dir);

            let screen = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, 505.0),
                )),
                ..Default::default()
            };
            let mut header_result = None;
            let output = ctx.run_ui(screen, |ui| {
                egui::Panel::top("header")
                    .show_separator_line(false)
                    .frame(egui::Frame::new().inner_margin(egui::Margin::ZERO))
                    .show_inside(ui, |ui| {
                        header_result = Some(desktop.header(ui, &ctx));
                    });
            });
            let (maximize, interactive) = header_result.unwrap();
            let first_action_left = interactive
                .iter()
                .map(|r| r.left())
                .fold(f32::INFINITY, f32::min);
            // Every text glyph painted in the header left section must stay strictly left of all buttons.
            for placed in &output.shapes {
                if let egui::Shape::Text(shape) = &placed.shape {
                    let text = shape.galley.text();
                    if text == "MithrilZip"
                        || text == "·"
                        || text.starts_with("Desktop-muito-longo")
                    {
                        assert!(
                            placed
                                .clip_rect
                                .right()
                                .min(shape.visual_bounding_rect().right())
                                <= first_action_left + 1.0,
                            "Header text '{text}' overlapped button at width {width}: right={} vs button={first_action_left}",
                            shape.visual_bounding_rect().right()
                        );
                    }
                }
            }
            if width >= 1060.0 {
                // Verify generous drag zone between left-clustered actions and right window controls.
                let actions_right = interactive
                    .iter()
                    .filter(|r| maximize.is_none_or(|m| r.right() < m.left() - 60.0))
                    .map(|r| r.right())
                    .fold(0.0_f32, f32::max);
                if let Some(max_rect) = maximize {
                    assert!(
                        max_rect.left() - actions_right >= 60.0,
                        "Expected drag room at width {width}: actions_right={actions_right}, controls_left={}",
                        max_rect.left()
                    );
                }
            }
        }
    }

    #[test]
    fn fs_browser_stays_within_minimum_window_width() {
        let ctx = egui::Context::default();
        let mut desktop = Desktop::new(Launch::Empty);
        desktop.lang = Lang::Pt;
        let folder = tempfile::tempdir().unwrap();
        let long_dir = folder
            .path()
            .join("PastaComNomeExtremamenteLongoParaTestarOverflowHorizontal");
        std::fs::create_dir_all(&long_dir).unwrap();
        desktop.fs_browser = FsBrowser::with_dir(long_dir);

        let screen = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(860.0, 505.0),
            )),
            ..Default::default()
        };
        let mut panel_rect = egui::Rect::NOTHING;
        let _ = ctx.run_ui(screen, |ui| {
            let panel = egui::CentralPanel::default()
                .frame(egui::Frame::new().inner_margin(18))
                .show_inside(ui, |ui| {
                    desktop.fs_browser.ui(ui, &ctx, Lang::Pt, desktop.theme);
                });
            panel_rect = panel.response.rect;
        });
        assert!(
            panel_rect.right() <= 860.5,
            "FsBrowser overflowed minimum 860px window: right={}",
            panel_rect.right()
        );
    }

    #[test]
    fn desktop_selection_and_associations_sheet_survive_edge_cases() {
        let mut desktop = Desktop::new(Launch::Empty);
        desktop.rows = vec![0, 1, 2, 3, 4];
        desktop.select(4, egui::Modifiers::NONE);
        desktop.rows = vec![0, 1];
        // Prior anchor=4 must not panic after filtering narrows rows.
        desktop.select(1, egui::Modifiers::SHIFT);
        desktop.select(42, egui::Modifiers::SHIFT);
        assert!(desktop.selected.contains(&1));

        let ctx = egui::Context::default();
        for theme in [Theme::Light, Theme::LiquidGlass, Theme::LiquidGlassDark] {
            desktop.theme = theme;
            theme.apply(&ctx);
            desktop.sheet = Some(Sheet::Associations(AssociationsDialog::open(true)));
            let screen = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1060.0, 675.0),
                )),
                ..Default::default()
            };
            let _ = ctx.run_ui(screen, |ui| {
                let frame = egui::Frame::window(ui.style());
                desktop.dialog(&ctx, frame);
            });
            assert!(matches!(desktop.sheet, Some(Sheet::Associations(_))));
        }
    }

    #[test]
    fn fs_browser_with_populated_dir_and_theme_switching_never_produces_nan_or_panic() {
        let dir = tempfile::tempdir().unwrap();
        for index in 0..12 {
            std::fs::write(dir.path().join(format!("item-{index:02}.zip")), b"pk").unwrap();
        }
        let ctx = egui::Context::default();
        let mut desktop = Desktop::new(Launch::Empty);
        desktop.lang = Lang::Pt;
        desktop.fs_browser = FsBrowser::with_dir(dir.path().to_path_buf());
        let _ = desktop.fs_browser.reload();

        for scale in FontScale::ALL {
            desktop.font_scale = scale;
            scale.apply(&ctx);
            for theme in Theme::ALL {
                desktop.theme = theme;
                theme.apply(&ctx);
                let screen = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1060.0, 675.0),
                    )),
                    ..Default::default()
                };
                let _ = ctx.run_ui(screen, |ui| {
                    let _ = desktop.header(ui, &ctx);
                    desktop.fs_browser.ui(ui, &ctx, desktop.lang, desktop.theme);
                });
            }
        }
    }

    #[test]
    fn externally_deleted_open_archive_returns_gracefully_to_parent_folder() {
        let Ok(engine) = Engine::discover() else {
            return;
        };
        let work = tempfile::tempdir().unwrap();
        let folder = work.path().join("folder");
        std::fs::create_dir_all(&folder).unwrap();
        let sample = folder.join("note.txt");
        std::fs::write(&sample, b"hello").unwrap();
        let zip_path = folder.join("demo.zip");
        let stop = AtomicBool::new(false);
        engine
            .create(
                &zip_path,
                std::slice::from_ref(&sample),
                archive::CreateOptions {
                    format: archive::FORMATS[0],
                    level: 1,
                    password: None,
                    headers: false,
                },
                &stop,
            )
            .unwrap();
        let opened = Arc::new(engine.open(&zip_path, None, &stop).unwrap());

        let ctx = egui::Context::default();
        let mut desktop = Desktop::new(Launch::Empty);
        desktop.lang = Lang::En;
        desktop.archive = Some(opened);
        desktop.rows = vec![0];

        std::fs::remove_file(&zip_path).unwrap();
        assert!(!desktop.check_open_archive_exists(&ctx, true));
        assert!(desktop.archive.is_none());
        assert!(desktop.rows.is_empty());
        assert_eq!(desktop.fs_browser.current_dir(), folder.as_path());
        assert!(matches!(desktop.sheet, Some(Sheet::Error(_))));
    }

    #[test]
    fn pending_publish_opens_conflict_modal_and_auto_renames_without_overwriting() {
        let dest = tempfile::tempdir().unwrap();
        let existing = dest.path().join("notes.txt");
        std::fs::write(&existing, b"original-content").unwrap();

        let stage = tempfile::tempdir_in(dest.path()).unwrap();
        let staged_file = stage.path().join("notes.txt");
        std::fs::write(&staged_file, b"new-content").unwrap();

        let mut items = VecDeque::new();
        items.push_back(PendingItem {
            source: staged_file,
            destination_dir: dest.path().to_path_buf(),
            original_name: "notes.txt".into(),
            is_dir: false,
        });
        let pending = PendingPublish {
            _stage: stage,
            items,
            output_folder: dest.path().to_path_buf(),
            archive_path: dest.path().join("sample.zip"),
            post: PostExtractOptions::default(),
            policy: None,
            moved_any: false,
        };

        let ctx = egui::Context::default();
        let mut desktop = Desktop::new(Launch::Empty);
        desktop.advance_pending_publish(&ctx, pending);
        let Some(Sheet::Conflict(mut dialog)) = desktop.sheet.take() else {
            panic!("collision must open Conflict modal");
        };
        assert_eq!(dialog.rename_input, "notes (2).txt");

        // Applying AutoRename must keep original file untouched and write "notes (2).txt".
        let ConflictKind::Extract(mut pending) = dialog.kind else {
            panic!("expected extract conflict");
        };
        pending.policy = Some(ConflictPolicy::AutoRename);
        desktop.advance_pending_publish(&ctx, pending);
        assert!(desktop.sheet.is_none());
        assert_eq!(std::fs::read(&existing).unwrap(), b"original-content");
        assert_eq!(
            std::fs::read(dest.path().join("notes (2).txt")).unwrap(),
            b"new-content"
        );
        dialog.error = None;
    }

    #[test]
    fn desktop_archive_filter_searches_recursively_and_restores_current_folder() {
        let Ok(engine) = Engine::discover() else {
            return;
        };
        let work = archive::temporary(None).unwrap();
        let data = work.path().join("Data");
        let plugins = data.join("SKSE").join("Plugins");
        std::fs::create_dir_all(&plugins).unwrap();
        std::fs::write(plugins.join("mod.ini"), b"enabled=1").unwrap();
        std::fs::write(data.join("index.txt"), b"top").unwrap();
        let zip = work.path().join("mod.zip");
        let stop = AtomicBool::new(false);
        engine
            .create(
                &zip,
                std::slice::from_ref(&data),
                CreateOptions {
                    format: FORMATS[0],
                    level: 1,
                    password: None,
                    headers: false,
                },
                &stop,
            )
            .unwrap();
        let opened = Arc::new(engine.open(&zip, None, &stop).unwrap());

        let mut desktop = Desktop::new(Launch::Empty);
        desktop.archive = Some(opened.clone());
        desktop.navigate("Data".into());
        assert_eq!(desktop.rows.len(), 2);

        // Typing a filter finds nested Data/SKSE/Plugins/mod.ini recursively.
        desktop.filter = "mod.ini".into();
        desktop.refresh();
        assert_eq!(desktop.rows.len(), 1);
        assert_eq!(
            opened.entries[desktop.rows[0]].path,
            "Data/SKSE/Plugins/mod.ini"
        );

        // Clearing the filter restores the exact folder ("Data") without losing location.
        desktop.filter.clear();
        desktop.refresh();
        assert_eq!(desktop.folder, "Data");
        assert_eq!(desktop.rows.len(), 2);
    }
}
