use crate::i18n::Lang;
use mithrilzip::archive::{Engine, Error, Result};
use mithrilzip::batch;
use mithrilzip::performance::{self, Controller, Profile};
use std::{
    collections::{BTreeSet, VecDeque},
    ffi::OsString,
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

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
    pub(super) paths: Vec<PathBuf>,
    pub(super) destination: Option<PathBuf>,
    pub(super) threads: Option<usize>,
    pub(super) profile: Option<Profile>,
}

impl BatchRequest {
    pub(super) fn new(paths: Vec<PathBuf>) -> Self {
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

pub(super) fn performance_preference() -> Profile {
    crate::i18n::settings_dir()
        .and_then(|root| std::fs::read_to_string(root.join("performance")).ok())
        .and_then(|key| Profile::from_key(key.trim()))
        .unwrap_or_default()
}

pub(super) fn profile_label(profile: Profile, lang: Lang) -> &'static str {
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
