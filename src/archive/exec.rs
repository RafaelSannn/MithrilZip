use super::{Engine, Error, PROGRESS_UNKNOWN, Result, check};
#[cfg(windows)]
use std::path::PathBuf;
use std::{
    ffi::OsString,
    fs,
    io::{self, Read, Write},
    path::Path,
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, AtomicU8, Ordering},
    thread,
    time::Duration,
};

impl Engine {
    pub(super) fn run(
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
        configure_child_process(
            &mut process,
            #[cfg(windows)]
            background,
        );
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

pub(super) fn configure_child_process(process: &mut Command, #[cfg(windows)] background: bool) {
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
    #[cfg(not(any(windows, target_os = "linux")))]
    let _ = process;
}

pub(super) fn is_password_error(password_provided: bool, stdout: &str, stderr: &str) -> bool {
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

pub(crate) fn supports_extract_threads(format: &str) -> bool {
    matches!(format, "zip" | "7z" | "rar" | "rar5" | "xz" | "bzip2")
}

pub(super) fn validate_password(password: Option<&str>) -> Result<()> {
    if password.is_some_and(|p| p.is_empty() || p.contains(['\0', '\r', '\n'])) {
        return Err(Error::new("Password must be a single non-empty line."));
    }
    Ok(())
}
pub(super) fn zip_password(password: Option<&str>) -> Result<()> {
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
pub(super) struct ChildJob(windows_sys::Win32::Foundation::HANDLE);

#[cfg(windows)]
impl ChildJob {
    pub(super) fn attach(child: &std::process::Child) -> Option<Self> {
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
pub(super) fn replace(source: &Path, target: &Path) -> io::Result<()> {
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
