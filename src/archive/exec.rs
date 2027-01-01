use super::{Engine, Error, ErrorKind, PROGRESS_UNKNOWN, Result, check};
use std::{
    ffi::OsString,
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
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
            .filter(|_| matches!(command, "x" | "a" | "t" | "h" | "d" | "rn" | "l"));
        #[cfg(target_os = "linux")]
        let fd_progress_target = if command == "l" && progress.is_some() {
            find_listing_target(args)
        } else {
            None
        };
        let mut process = Command::new(&self.executable);
        process
            .arg(command)
            .args(["-sccUTF-8", "-scsUTF-8", "-bb0"])
            .arg(if progress.is_some() { "-bsp2" } else { "-bsp0" })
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
                let mut data = Vec::new();
                out.read_to_end(&mut data).map(|_| data)
            });
            let errors = scope.spawn(move || {
                if let Some(percent) = progress {
                    return read_extract_progress(err, percent);
                }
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
            #[cfg(target_os = "linux")]
            let mut fd_checked = std::time::Instant::now();
            let status = loop {
                if cancel.load(Ordering::Relaxed) {
                    let _ = child.kill();
                    break child.wait()?;
                }
                if let Some(status) = child.try_wait()? {
                    break status;
                }
                #[cfg(target_os = "linux")]
                if let Some((ref target_path, file_size)) = fd_progress_target
                    && let Some(percent) = progress
                    && fd_checked.elapsed() >= Duration::from_millis(80)
                {
                    fd_checked = std::time::Instant::now();
                    if let Some(pct) =
                        sample_linux_child_fd_percent(child.id(), target_path, file_size)
                    {
                        update_progress_monotonic(percent, pct);
                    }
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
            if let Some(percent) = progress {
                percent.store(100, Ordering::Relaxed);
            }
            return Ok(stdout.into_owned());
        }
        let stderr = String::from_utf8_lossy(&stderr);
        if is_password_error(password.is_some(), &stdout, &stderr) {
            return Err(Error::password());
        }
        Err(Error::from_7z_output(&stdout, &stderr))
    }
}

/// Extracts a concise, user-safe error summary from raw `7z`/`7zz` stdout and stderr.
///
/// Never leaks `-slt` per-entry metadata blocks (`Path =`, `Encrypted =`, `Split Before =`,
/// `Volume Index =`, etc.) and always truncates on complete line or word boundaries.
pub fn extract_7z_error_summary(stdout: &str, stderr: &str) -> String {
    const MAX_CHARS: usize = 600;
    fn push_unique(collected: &mut Vec<String>, line: &str) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return;
        }
        if !collected
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(trimmed))
        {
            collected.push(trimmed.to_owned());
        }
    }

    let mut collected: Vec<String> = Vec::new();

    // 1. Relevant lines from stderr (skipping banners and `-slt` metadata).
    for line in stderr.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || is_7z_banner_line(trimmed)
            || is_slt_metadata_line(trimmed)
            || trimmed.eq_ignore_ascii_case("ERRORS:")
            || trimmed.eq_ignore_ascii_case("WARNINGS:")
        {
            continue;
        }
        push_unique(&mut collected, trimmed);
    }

    // 2. Relevant lines from stdout strictly before the `-slt` entry separator (`----------`).
    let header_lines: Vec<&str> = stdout
        .lines()
        .take_while(|line| line.trim() != "----------")
        .collect();
    let mut in_errors_block = false;
    for &line in &header_lines {
        let trimmed = line.trim();
        if trimmed.eq_ignore_ascii_case("ERRORS:") {
            in_errors_block = true;
            continue;
        }
        if in_errors_block {
            if trimmed.is_empty()
                || trimmed == "--"
                || is_slt_metadata_line(trimmed)
                || trimmed.eq_ignore_ascii_case("WARNINGS:")
            {
                in_errors_block = false;
            } else {
                push_unique(&mut collected, trimmed);
                continue;
            }
        }
        if !trimmed.is_empty()
            && !is_7z_banner_line(trimmed)
            && !is_slt_metadata_line(trimmed)
            && is_explicit_7z_error_line(trimmed)
        {
            push_unique(&mut collected, trimmed);
        }
    }

    // 3. Fallback: non-banner, non-metadata lines from the stdout header if still empty.
    if collected.is_empty() {
        for &line in &header_lines {
            let trimmed = line.trim();
            if !trimmed.is_empty()
                && !is_7z_banner_line(trimmed)
                && !is_slt_metadata_line(trimmed)
                && !trimmed.eq_ignore_ascii_case("WARNINGS:")
            {
                push_unique(&mut collected, trimmed);
            }
        }
    }

    if collected.is_empty() {
        return "7-Zip exited with an error.".to_owned();
    }

    truncate_clean_lines(&collected, MAX_CHARS)
}

pub(super) fn classify_7z_error(summary: &str) -> ErrorKind {
    let lower = summary.to_ascii_lowercase();
    if lower.contains("wrong password") || lower.contains("password is incorrect") {
        ErrorKind::WrongPassword
    } else if lower.contains("missing volume") {
        ErrorKind::MissingVolume
    } else if lower.contains("headers error") {
        ErrorKind::HeadersError
    } else if lower.contains("unexpected end of archive")
        || lower.contains("unexpected end of data")
    {
        ErrorKind::UnexpectedEndOfArchive
    } else if lower.contains("can not open the file as archive")
        || lower.contains("cannot open the file as archive")
        || lower.contains("can not open file as archive")
        || lower.contains("is not archive")
    {
        ErrorKind::CannotOpenAsArchive
    } else {
        ErrorKind::Generic
    }
}

fn is_slt_metadata_line(trimmed: &str) -> bool {
    let key = if let Some((k, _)) = trimmed.split_once(" = ") {
        k
    } else if let Some(k) = trimmed.strip_suffix(" =") {
        k
    } else {
        return false;
    };
    !key.is_empty()
        && !key.contains(':')
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b' ' || b == b'/' || b == b'-')
}

fn is_7z_banner_line(trimmed: &str) -> bool {
    if trimmed == "--" || trimmed == "----------" || trimmed.is_empty() {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("7-zip ")
        || lower.starts_with("7-zip(")
        || lower.contains("igor pavlov")
        || lower.starts_with("64-bit ")
        || lower.starts_with("32-bit ")
        || lower.starts_with("scanning the drive")
        || lower.starts_with("listing archive:")
        || lower.starts_with("extracting archive:")
        || lower.starts_with("testing archive:")
        || lower.starts_with("creating archive:")
        || lower.starts_with("updating archive:")
        || lower.starts_with("open archive:")
        || lower.starts_with("everything is ok")
    {
        return true;
    }
    // Skip summary size lines like "1 file, 1048576 bytes (1024 KiB)" or "2 folders, 5 files".
    let digits = trimmed.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits > 0 {
        let rest = trimmed[digits..].to_ascii_lowercase();
        if rest.starts_with(" file,")
            || rest.starts_with(" files,")
            || rest.starts_with(" folder,")
            || rest.starts_with(" folders,")
        {
            return true;
        }
    }
    false
}

fn is_explicit_7z_error_line(trimmed: &str) -> bool {
    let lower = trimmed.to_ascii_lowercase();
    [
        "error:",
        "errors:",
        "can not ",
        "cannot ",
        "headers error",
        "unexpected end",
        "missing volume",
        "wrong password",
        "data error",
        "crc failed",
        "sub items errors:",
        "archives with errors:",
        "open errors:",
    ]
    .iter()
    .any(|needle| lower.starts_with(needle) || lower.contains(needle))
}

fn truncate_clean_lines(lines: &[String], max_chars: usize) -> String {
    let mut out = String::new();
    let mut used = 0usize;
    for line in lines {
        let line_chars = line.chars().count();
        let sep = usize::from(!out.is_empty());
        if used + sep + line_chars <= max_chars {
            if sep == 1 {
                out.push('\n');
            }
            out.push_str(line);
            used += sep + line_chars;
        } else if out.is_empty() {
            // Single oversized line: truncate cleanly on a word boundary (never mid-word).
            let budget = max_chars.saturating_sub(1);
            let mut end_byte = 0usize;
            let mut last_space = None;
            for (count, (idx, ch)) in line.char_indices().enumerate() {
                if count >= budget {
                    break;
                }
                end_byte = idx + ch.len_utf8();
                if ch.is_whitespace() {
                    last_space = Some(idx);
                }
            }
            let cut = last_space.filter(|&pos| pos > 0).unwrap_or(end_byte);
            out.push_str(line[..cut].trim_end());
            out.push('…');
            break;
        } else {
            break;
        }
    }
    out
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

fn update_progress_monotonic(percent: &AtomicU8, value: u8) {
    let clamped = value.min(100);
    let mut cur = percent.load(Ordering::Relaxed);
    loop {
        let next = if cur == PROGRESS_UNKNOWN {
            clamped
        } else {
            cur.max(clamped)
        };
        match percent.compare_exchange_weak(cur, next, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => break,
            Err(actual) => cur = actual,
        }
    }
}

#[cfg(target_os = "linux")]
fn find_listing_target(args: &[OsString]) -> Option<(std::path::PathBuf, u64)> {
    let pos = args.iter().position(|a| a == "--")?;
    let raw = args.get(pos + 1)?;
    let path = fs::canonicalize(Path::new(raw)).ok()?;
    let size = fs::metadata(&path).ok()?.len();
    (size > 0).then_some((path, size))
}

#[cfg(target_os = "linux")]
fn sample_linux_child_fd_percent(pid: u32, target: &Path, file_size: u64) -> Option<u8> {
    if file_size == 0 {
        return None;
    }
    let fd_dir = format!("/proc/{pid}/fd");
    let entries = fs::read_dir(&fd_dir).ok()?;
    for entry in entries.flatten() {
        let Ok(link) = fs::read_link(entry.path()) else {
            continue;
        };
        if link != target {
            continue;
        }
        let name = entry.file_name();
        let info_path = format!("/proc/{pid}/fdinfo/{}", name.to_string_lossy());
        let Ok(info) = fs::read_to_string(info_path) else {
            continue;
        };
        if let Some(pos) = parse_fdinfo_pos(&info) {
            return Some(((pos.saturating_mul(100)) / file_size).min(99) as u8);
        }
    }
    None
}

#[cfg(any(target_os = "linux", test))]
fn parse_fdinfo_pos(content: &str) -> Option<u64> {
    content
        .lines()
        .find_map(|line| line.strip_prefix("pos:"))
        .and_then(|rest| rest.trim().parse::<u64>().ok())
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
                        update_progress_monotonic(percent, value);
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
    assert_eq!(
        parse_fdinfo_pos("pos:\t2408700000\nflags:\t0100000\nmnt_id:\t42\n"),
        Some(2_408_700_000)
    );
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

#[cfg(any(windows, test))]
pub(crate) fn zone_identifier_stream_path(path: &Path) -> PathBuf {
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

/// Propagates a previously-read `Zone.Identifier` ADS payload onto every extracted file target.
pub fn propagate_zone_identifier(
    zone_data: Option<&[u8]>,
    targets: &[PathBuf],
    cancel: &AtomicBool,
) -> Result<()> {
    if let Some(data) = zone_data {
        for target in targets {
            check(cancel)?;
            write_zone_identifier(target, data);
        }
    }
    Ok(())
}

#[cfg(test)]
mod motw_tests {
    use super::*;

    #[test]
    fn zone_identifier_stream_path_appends_ads_suffix() {
        let p = Path::new("/tmp/archive.zip");
        assert_eq!(
            zone_identifier_stream_path(p),
            PathBuf::from("/tmp/archive.zip:Zone.Identifier")
        );
    }
}
