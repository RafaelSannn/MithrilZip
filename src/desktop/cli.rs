use crate::i18n::Lang;
use mithrilzip::archive::{Engine, Error, Result};
use mithrilzip::batch;
use mithrilzip::performance::{self, Controller, Profile};
use std::{
    collections::{BTreeSet, VecDeque},
    ffi::{OsStr, OsString},
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CliInfo {
    Version,
    Help,
}

pub(crate) fn parse_cli_info(first: Option<&OsStr>) -> Option<CliInfo> {
    match first.and_then(OsStr::to_str) {
        Some("--version" | "-V") => Some(CliInfo::Version),
        Some("--help" | "-h") => Some(CliInfo::Help),
        _ => None,
    }
}

fn version_line_for(product_name: Option<&str>, version: &str) -> String {
    let product = product_name
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or("MithrilZip");
    format!("{product} {version}")
}

pub(crate) fn version_line() -> String {
    version_line_for(
        crate::theme::overlay::PRODUCT_NAME,
        env!("CARGO_PKG_VERSION"),
    )
}

pub(crate) fn help_text() -> String {
    format!(
        "{}\n\n\
         Usage:\n  \
           mithrilzip [OPTIONS] [ARCHIVE]\n\n\
         Options:\n  \
           -- <archive>                     Open an archive (safe for names starting with '-')\n  \
           --extract <archive>              Extract archive to a chosen folder\n  \
           --extract-here <archive>         Extract archive next to the file (compact window)\n  \
           --extract-smart <archive>        Smart-extract archive (compact window)\n  \
           --extract-folder <archive>       Extract archive into a named subfolder (compact window)\n  \
           --extract-batch [OPTS] [--] ...  Open batch extraction for multiple archives\n  \
           --batch-cli --dest <dir> ...     Run unattended CLI batch extraction\n  \
           --add <paths...>                 Create an archive from files or folders\n  \
           --quick-zip [--] <paths...>      Quick-compress selection to .zip (compact window)\n  \
           --quick-7z [--] <paths...>       Quick-compress selection to .7z (compact window)\n  \
           --test <archive>                 Test archive integrity\n  \
           --hash <file>                    Compute or verify SHA-256 digest\n  \
           -V, --version                    Print version information and exit\n  \
           -h, --help                       Print this help message and exit\n\n\
         Batch options:\n  \
           --dest <dir>                     Destination folder (required for --batch-cli)\n  \
           --threads <n>                    Per-archive extraction thread limit\n  \
           --profile <auto|background|turbo>\n",
        version_line()
    )
}

#[cfg(windows)]
fn attach_parent_console_if_needed() {
    use windows_sys::Win32::{Foundation::INVALID_HANDLE_VALUE, System::Console::*};
    // Prefer inherited redirections. A GUI-subsystem executable may need its parent's console.
    unsafe {
        let stdout = GetStdHandle(STD_OUTPUT_HANDLE);
        let stderr = GetStdHandle(STD_ERROR_HANDLE);
        if (stdout.is_null() || stdout == INVALID_HANDLE_VALUE)
            && (stderr.is_null() || stderr == INVALID_HANDLE_VALUE)
        {
            AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

pub(crate) fn run_cli_info(info: CliInfo) -> i32 {
    #[cfg(windows)]
    attach_parent_console_if_needed();
    let mut stdout = std::io::stdout().lock();
    let result = match info {
        CliInfo::Version => writeln!(stdout, "{}", version_line()),
        CliInfo::Help => write!(stdout, "{}", help_text()),
    };
    let _ = stdout.flush();
    i32::from(result.is_err())
}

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
        use windows_sys::Win32::System::Console::*;
        unsafe extern "system" fn on_console_event(event: u32) -> i32 {
            if matches!(event, CTRL_C_EVENT | CTRL_BREAK_EVENT) {
                STOP.store(true, Ordering::Relaxed);
                1
            } else {
                0
            }
        }
        attach_parent_console_if_needed();
        unsafe {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_version_and_help_flags_without_intercepting_paths() {
        assert_eq!(
            parse_cli_info(Some(OsStr::new("--version"))),
            Some(CliInfo::Version)
        );
        assert_eq!(
            parse_cli_info(Some(OsStr::new("-V"))),
            Some(CliInfo::Version)
        );
        assert_eq!(
            parse_cli_info(Some(OsStr::new("--help"))),
            Some(CliInfo::Help)
        );
        assert_eq!(parse_cli_info(Some(OsStr::new("-h"))), Some(CliInfo::Help));
        assert_eq!(parse_cli_info(None), None);
        assert_eq!(parse_cli_info(Some(OsStr::new("--"))), None);
        assert_eq!(parse_cli_info(Some(OsStr::new("archive.zip"))), None);
        assert_eq!(parse_cli_info(Some(OsStr::new("-v"))), None);

        // `-- --version` must still open a file literally named `--version`.
        let launch = Launch::parse([OsString::from("--"), OsString::from("--version")].into_iter());
        assert!(matches!(launch, Launch::Open(path) if path.ends_with("--version")));
    }

    #[test]
    fn formats_version_line_with_default_and_overlay_product_name() {
        assert_eq!(version_line_for(None, "0.8.0"), "MithrilZip 0.8.0");
        assert_eq!(version_line_for(Some("  "), "0.8.0"), "MithrilZip 0.8.0");
        assert_eq!(
            version_line_for(Some("MithrilZip Gold"), "0.8.1"),
            "MithrilZip Gold 0.8.1"
        );
        assert_eq!(
            version_line(),
            version_line_for(
                crate::theme::overlay::PRODUCT_NAME,
                env!("CARGO_PKG_VERSION")
            )
        );
    }

    #[test]
    fn help_text_lists_core_cli_flags() {
        let help = help_text();
        assert!(help.starts_with(&version_line()));
        for flag in [
            "--extract",
            "--extract-here",
            "--extract-smart",
            "--extract-folder",
            "--extract-batch",
            "--batch-cli",
            "--add",
            "--quick-zip",
            "--quick-7z",
            "--test",
            "--hash",
            "-V, --version",
            "-h, --help",
        ] {
            assert!(help.contains(flag), "missing {flag} in help text");
        }
    }
}
