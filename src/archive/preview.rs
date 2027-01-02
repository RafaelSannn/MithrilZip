#[cfg(windows)]
use super::exec::ChildJob;
use super::{
    Archive, Engine, Entry, Error, Result,
    backend::{ArchiveBackend, BackendError, BackendKind, SevenZipBackend},
    check,
    exec::{
        configure_child_process, extract_7z_error_summary, is_password_error, validate_password,
    },
    listing::stream,
    native_7z::NativeSevenZipBackend,
    native_cab::NativeCabBackend,
    native_deb::NativeDebBackend,
    native_iso::NativeIsoBackend,
    native_tar::NativeTarBackend,
    native_zip::NativeZipBackend,
};
#[cfg(not(windows))]
use std::time::Duration;
use std::{
    io::{self, Read, Write},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    thread,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewBytes {
    pub data: Vec<u8>,
    pub truncated: bool,
}

impl Engine {
    /// Streams up to `max_bytes` of a single archive entry straight from `7z`/`7zz x -so`
    /// into memory without creating temporary files on disk.
    ///
    /// If the stream produces more than `max_bytes` bytes (or `cancel` is signaled), the
    /// child process is terminated and reaped immediately.
    pub fn read_entry_bytes(
        &self,
        archive: &Archive,
        entry_id: usize,
        password: Option<&str>,
        max_bytes: usize,
        cancel: &AtomicBool,
    ) -> Result<PreviewBytes> {
        check(cancel)?;
        validate_password(password)?;
        archive.check()?;
        let entry = archive
            .entries
            .get(entry_id)
            .ok_or_else(|| Error::new("Selection is no longer available."))?;
        if entry.directory {
            return Err(Error::new("Folders cannot be streamed as file previews."));
        }
        if entry.special {
            return Err(Error::new(format!(
                "Links and special items cannot be previewed: {}",
                entry.path
            )));
        }
        if archive.duplicates.contains(&entry.path) {
            return Err(Error::new(format!(
                "Duplicate archive entry: {}",
                entry.path
            )));
        }
        if entry.encrypted && password.is_none() {
            return Err(Error::password());
        }

        let payload =
            match archive.backend {
                BackendKind::NativeZip => NativeZipBackend::new()
                    .preview_entry(archive, entry, password, max_bytes, cancel),
                BackendKind::NativeTar => NativeTarBackend::new()
                    .preview_entry(archive, entry, password, max_bytes, cancel),
                BackendKind::NativeSevenZip => NativeSevenZipBackend::new()
                    .preview_entry(archive, entry, password, max_bytes, cancel),
                BackendKind::NativeIso => NativeIsoBackend::new()
                    .preview_entry(archive, entry, password, max_bytes, cancel),
                BackendKind::NativeDeb => NativeDebBackend::new()
                    .preview_entry(archive, entry, password, max_bytes, cancel),
                BackendKind::NativeCab => NativeCabBackend::new()
                    .preview_entry(archive, entry, password, max_bytes, cancel),
                BackendKind::SevenZip => SevenZipBackend::new(self)
                    .preview_entry(archive, entry, password, max_bytes, cancel),
            };
        match payload {
            Ok(p) => Ok(PreviewBytes {
                data: p.data,
                truncated: p.truncated,
            }),
            Err(BackendError::Fallback) => {
                self.read_entry_bytes_7z(archive, entry, password, max_bytes, cancel)
            }
            Err(BackendError::Fatal(error)) => Err(error),
        }
    }

    pub(super) fn read_entry_bytes_7z(
        &self,
        archive: &Archive,
        entry: &Entry,
        password: Option<&str>,
        max_bytes: usize,
        cancel: &AtomicBool,
    ) -> Result<PreviewBytes> {
        let mut process = Command::new(&self.executable);
        process.args([
            "x",
            "-so",
            "-sccUTF-8",
            "-scsUTF-8",
            "-bb0",
            "-bsp0",
            "-y",
            "-spd",
            "-ssc",
            "-snl-",
            "-snh-",
        ]);
        if password.is_none() {
            // Passing an empty `-p` guarantees 7-Zip fails immediately instead of prompting stdin
            // if an entry turns out to be encrypted despite listing metadata.
            process.arg("-p");
        }
        process.arg("--").arg(&archive.payload);
        // Single-file compressed streams (e.g. `.txt.gz`) may have a synthesized display name
        // that does not match an internal member filter; omit the filter when there is only 1 item.
        if !(stream(&archive.format) && archive.entries.len() == 1) {
            let stored = entry
                .stored
                .as_deref()
                .ok_or_else(|| Error::new("Entry has no stored archive path."))?;
            process.arg(stored);
        }
        process
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        #[cfg(windows)]
        let background = self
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
        let out = child.stdout.take().expect("piped stdout");
        let err = child.stderr.take().expect("piped stderr");
        let hit_limit = AtomicBool::new(false);

        let (status, (data, truncated), stderr) = thread::scope(|scope| -> io::Result<_> {
            let limit_flag = &hit_limit;
            let output = scope.spawn(move || read_bounded_stream(out, max_bytes, limit_flag));
            let errors = scope.spawn(move || read_bounded_stderr(err, 64 * 1024));
            if let Some(mut stdin) = child.stdin.take()
                && let Some(secret) = password
            {
                let _ = writeln!(stdin, "{secret}");
            }
            let status = loop {
                if cancel.load(Ordering::Relaxed) || hit_limit.load(Ordering::Relaxed) {
                    let _ = child.kill();
                    break child.wait()?;
                }
                if let Some(status) = child.try_wait()? {
                    break status;
                }
                #[cfg(windows)]
                {
                    use std::os::windows::io::AsRawHandle;
                    use windows_sys::Win32::System::Threading::WaitForSingleObject;
                    unsafe { WaitForSingleObject(child.as_raw_handle(), 10) };
                }
                #[cfg(not(windows))]
                thread::sleep(Duration::from_millis(10));
            };
            Ok((
                status,
                output.join().expect("preview output reader")?,
                errors.join().expect("preview error reader")?,
            ))
        })?;

        check(cancel)?;
        if truncated {
            return Ok(PreviewBytes {
                data,
                truncated: true,
            });
        }
        let stderr_text = String::from_utf8_lossy(&stderr);
        if status.success() {
            if entry.size.is_some_and(|size| size > 0) && data.is_empty() {
                return Err(Error::new(
                    "This archive format does not support direct streaming preview.",
                ));
            }
            return Ok(PreviewBytes {
                data,
                truncated: false,
            });
        }
        if is_password_error(password.is_some(), "", &stderr_text) {
            return Err(Error::password());
        }
        if stderr_text.trim().is_empty() {
            Err(Error::new(
                "This archive format does not support direct streaming preview.",
            ))
        } else {
            Err(Error::new(extract_7z_error_summary("", &stderr_text)))
        }
    }
}

fn read_bounded_stream(
    mut input: impl Read,
    max_bytes: usize,
    hit_limit: &AtomicBool,
) -> io::Result<(Vec<u8>, bool)> {
    let mut data = Vec::with_capacity(max_bytes.min(64 * 1024));
    let mut buf = [0u8; 8192];
    loop {
        let remaining = max_bytes.saturating_add(1).saturating_sub(data.len());
        if remaining == 0 {
            data.truncate(max_bytes);
            hit_limit.store(true, Ordering::Relaxed);
            drop(input);
            return Ok((data, true));
        }
        let chunk_len = remaining.min(buf.len());
        let count = input.read(&mut buf[..chunk_len])?;
        if count == 0 {
            return Ok((data, false));
        }
        data.extend_from_slice(&buf[..count]);
        if data.len() > max_bytes {
            data.truncate(max_bytes);
            hit_limit.store(true, Ordering::Relaxed);
            drop(input);
            return Ok((data, true));
        }
    }
}

fn read_bounded_stderr(mut input: impl Read, max_bytes: usize) -> io::Result<Vec<u8>> {
    let mut data = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        let count = input.read(&mut buf)?;
        if count == 0 {
            return Ok(data);
        }
        if data.len() < max_bytes {
            let take = (max_bytes - data.len()).min(count);
            data.extend_from_slice(&buf[..take]);
        }
    }
}
