#[cfg(not(windows))]
use crate::{i18n::Lang, platform, theme::Theme};
#[cfg(not(windows))]
use mithrilzip::archive::{Archive, Engine, Error, Result};
#[cfg(not(windows))]
use std::{
    env,
    io::{self, Write},
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8},
    },
    thread,
    time::{Duration, Instant},
};
#[cfg(not(windows))]
use tempfile::TempDir;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DisplayServer {
    Wayland,
    WaylandWithX11,
    X11,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ClipboardTarget {
    UriList,
    GnomeCopiedFiles,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ClipboardTool {
    WlCopy,
    Xclip,
    Xsel,
}

pub(crate) fn percent_encode_uri_bytes(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(bytes.len() + 16);
    for &b in bytes {
        let keep = b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'.' | b'_' | b'~');
        if keep {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0f) as usize] as char);
        }
    }
    out
}

fn push_file_uri(out: &mut String, path_bytes: &[u8]) {
    out.push_str("file://");
    if !path_bytes.starts_with(b"/") {
        out.push('/');
    }
    out.push_str(&percent_encode_uri_bytes(path_bytes));
}

pub(crate) fn format_uri_list_bytes(paths: &[&[u8]]) -> Vec<u8> {
    if paths.is_empty() {
        return Vec::new();
    }
    let mut out = String::new();
    for path in paths {
        push_file_uri(&mut out, path);
        out.push_str("\r\n");
    }
    out.into_bytes()
}

pub(crate) fn format_gnome_copied_files_bytes(paths: &[&[u8]]) -> Vec<u8> {
    if paths.is_empty() {
        return Vec::new();
    }
    let mut out = String::from("copy\n");
    for (idx, path) in paths.iter().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        push_file_uri(&mut out, path);
    }
    out.into_bytes()
}

pub(crate) fn detect_display_server(wayland: Option<&str>, x11: Option<&str>) -> DisplayServer {
    let has_wayland = wayland.is_some_and(|v| !v.trim().is_empty());
    let has_x11 = x11.is_some_and(|v| !v.trim().is_empty());
    match (has_wayland, has_x11) {
        (true, true) => DisplayServer::WaylandWithX11,
        (true, false) => DisplayServer::Wayland,
        (false, true) => DisplayServer::X11,
        (false, false) => DisplayServer::None,
    }
}

pub(crate) fn prefers_gnome_copied_files(desktop: Option<&str>) -> bool {
    desktop.is_some_and(|raw| {
        raw.split(':').any(|part| {
            matches!(
                part.trim().to_ascii_lowercase().as_str(),
                "gnome"
                    | "ubuntu"
                    | "xfce"
                    | "x-cinnamon"
                    | "cinnamon"
                    | "mate"
                    | "lxde"
                    | "budgie"
                    | "pantheon"
            )
        })
    })
}

pub(crate) fn planned_invocations(
    server: DisplayServer,
    desktop: Option<&str>,
) -> Vec<(ClipboardTool, ClipboardTarget)> {
    // GTK3/X11 file managers (Nemo, Thunar, Caja, classic Nautilus) require x-special/gnome-copied-files
    // to distinguish Copy vs Cut, whereas Wayland and Qt/KDE (Dolphin) standardize on text/uri-list.
    let x11_target = if prefers_gnome_copied_files(desktop) {
        ClipboardTarget::GnomeCopiedFiles
    } else {
        ClipboardTarget::UriList
    };
    match server {
        DisplayServer::Wayland => vec![(ClipboardTool::WlCopy, ClipboardTarget::UriList)],
        DisplayServer::WaylandWithX11 => vec![
            (ClipboardTool::WlCopy, ClipboardTarget::UriList),
            (ClipboardTool::Xclip, x11_target),
            (ClipboardTool::Xsel, ClipboardTarget::UriList),
        ],
        DisplayServer::X11 => vec![
            (ClipboardTool::Xclip, x11_target),
            (ClipboardTool::Xsel, ClipboardTarget::UriList),
        ],
        DisplayServer::None => Vec::new(),
    }
}

#[cfg(not(windows))]
pub(crate) struct Selection {
    archive_path: PathBuf,
    stage: TempDir,
    paths: Vec<PathBuf>,
}

#[cfg(not(windows))]
impl Selection {
    pub(crate) fn stage(
        engine: Engine,
        archive: Arc<Archive>,
        ids: Vec<usize>,
        folder: &str,
        password: Option<String>,
        cancel: &AtomicBool,
        progress: Arc<AtomicU8>,
    ) -> Result<Self> {
        let entries = archive.clipboard_entries(&ids, folder, password.as_deref())?;
        if entries.is_empty() {
            return Err(Error::new("Invalid clipboard selection size."));
        }
        let stage = platform::staging("clipboard")?;
        let paths = engine.with_extract_progress(progress).extract(
            &archive,
            stage.path(),
            Some(&ids),
            password.as_deref(),
            cancel,
        )?;
        if paths.is_empty() {
            return Err(Error::new("Invalid clipboard selection size."));
        }
        Ok(Self {
            archive_path: archive.path.clone(),
            stage,
            paths,
        })
    }
}

#[cfg(not(windows))]
enum ToolFailure {
    NotFound,
    Failed(String),
}

#[cfg(not(windows))]
fn spawn_clipboard_tool(
    tool: ClipboardTool,
    target: ClipboardTarget,
    uri_list: &[u8],
    gnome_payload: &[u8],
) -> std::result::Result<Option<Child>, ToolFailure> {
    let (program, args, payload): (&str, &[&str], &[u8]) = match (tool, target) {
        (ClipboardTool::WlCopy, ClipboardTarget::UriList) => {
            ("wl-copy", &["--type", "text/uri-list"], uri_list)
        }
        (ClipboardTool::WlCopy, ClipboardTarget::GnomeCopiedFiles) => (
            "wl-copy",
            &["--type", "x-special/gnome-copied-files"],
            gnome_payload,
        ),
        (ClipboardTool::Xclip, ClipboardTarget::UriList) => (
            "xclip",
            &["-selection", "clipboard", "-in", "-target", "text/uri-list"],
            uri_list,
        ),
        (ClipboardTool::Xclip, ClipboardTarget::GnomeCopiedFiles) => (
            "xclip",
            &[
                "-selection",
                "clipboard",
                "-in",
                "-target",
                "x-special/gnome-copied-files",
            ],
            gnome_payload,
        ),
        (ClipboardTool::Xsel, _) => ("xsel", &["--clipboard", "--input"], uri_list),
    };

    // wl-copy/xclip fork into the background inheriting stdio; nulling stdout/stderr prevents UI hangs.
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| {
            if err.kind() == io::ErrorKind::NotFound {
                ToolFailure::NotFound
            } else {
                ToolFailure::Failed(format!("{program}: {err}"))
            }
        })?;

    if let Some(mut stdin) = child.stdin.take() {
        let write_res = stdin.write_all(payload).and_then(|()| stdin.flush());
        drop(stdin);
        if let Err(err) = write_res {
            let _ = child.kill();
            let _ = child.wait();
            return Err(ToolFailure::Failed(format!("{program}: {err}")));
        }
    }

    let deadline = Instant::now() + Duration::from_millis(1500);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if status.success() {
                    return Ok(None);
                }
                return Err(ToolFailure::Failed(format!(
                    "{program} exited with status {status}"
                )));
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    // Tool stayed in foreground serving the selection; keep handle without blocking UI.
                    return Ok(Some(child));
                }
                thread::sleep(Duration::from_millis(10));
            }
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(ToolFailure::Failed(format!("{program}: {err}")));
            }
        }
    }
}

#[cfg(not(windows))]
fn publish_paths_to_clipboard(paths: &[PathBuf], lang: Lang) -> Result<Option<Child>> {
    if paths.is_empty() {
        return Err(Error::new("Invalid clipboard selection size."));
    }
    let abs_paths: Vec<PathBuf> = paths
        .iter()
        .map(std::path::absolute)
        .collect::<io::Result<Vec<_>>>()?;
    let slices: Vec<&[u8]> = abs_paths.iter().map(|p| p.as_os_str().as_bytes()).collect();
    let uri_list = format_uri_list_bytes(&slices);
    let gnome_payload = format_gnome_copied_files_bytes(&slices);

    let wayland = env::var("WAYLAND_DISPLAY").ok();
    let x11 = env::var("DISPLAY").ok();
    let server = detect_display_server(wayland.as_deref(), x11.as_deref());
    if server == DisplayServer::None {
        return Err(Error::new(lang.clipboard_linux_no_display()));
    }
    let desktop = env::var("XDG_CURRENT_DESKTOP")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .or_else(|| env::var("DESKTOP_SESSION").ok());
    let plan = planned_invocations(server, desktop.as_deref());

    let mut last_error: Option<String> = None;
    let mut found_any = false;
    for (tool, target) in plan {
        match spawn_clipboard_tool(tool, target, &uri_list, &gnome_payload) {
            Ok(helper) => return Ok(helper),
            Err(ToolFailure::NotFound) => continue,
            Err(ToolFailure::Failed(detail)) => {
                found_any = true;
                last_error = Some(detail);
            }
        }
    }
    if found_any && let Some(detail) = last_error {
        return Err(Error::new(detail));
    }
    Err(Error::new(lang.clipboard_linux_missing_tool()))
}

#[cfg(not(windows))]
pub(crate) struct Clipboard {
    _staged: Option<TempDir>,
    archive_source: Option<PathBuf>,
    helper: Option<Child>,
}

#[cfg(not(windows))]
impl Clipboard {
    pub(crate) fn new() -> Result<Self> {
        Ok(Self {
            _staged: None,
            archive_source: None,
            helper: None,
        })
    }

    fn stop_helper(&mut self) {
        if let Some(mut child) = self.helper.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    pub(crate) fn copy(&mut self, selection: Selection, lang: Lang) -> Result<()> {
        let helper = publish_paths_to_clipboard(&selection.paths, lang)?;
        self.stop_helper();
        // Dropping any prior TempDir deletes old staged archive items immediately.
        self._staged = Some(selection.stage);
        self.archive_source = Some(selection.archive_path);
        self.helper = helper;
        Ok(())
    }

    pub(crate) fn copy_local(&mut self, paths: &[PathBuf], lang: Lang) -> Result<()> {
        if paths.is_empty() {
            return Ok(());
        }
        let helper = publish_paths_to_clipboard(paths, lang)?;
        self.stop_helper();
        self._staged = None;
        self.archive_source = None;
        self.helper = helper;
        Ok(())
    }

    pub(crate) fn check_owner(&mut self) -> bool {
        if let Some(child) = &mut self.helper
            && matches!(child.try_wait(), Ok(Some(_)) | Err(_))
        {
            self.helper = None;
        }
        false
    }

    pub(crate) fn clear_if_matches(&mut self, targets: &[PathBuf]) {
        let Some(archive_source) = &self.archive_source else {
            return;
        };
        if targets
            .iter()
            .any(|target| archive_source == target || archive_source.starts_with(target))
        {
            self.stop_helper();
            self._staged = None;
            self.archive_source = None;
        }
    }
}

#[cfg(not(windows))]
impl Drop for Clipboard {
    fn drop(&mut self) {
        self.stop_helper();
        self._staged = None;
        self.archive_source = None;
    }
}

#[cfg(not(windows))]
#[allow(dead_code)]
pub(crate) fn drag_threshold() -> f32 {
    8.0
}

#[cfg(not(windows))]
#[allow(dead_code)]
pub(crate) fn drag_archive(
    _selection: Selection,
    _lang: Lang,
    _label: &str,
    _count: usize,
    _is_dir: bool,
    _theme: Theme,
) -> Result<()> {
    Err(Error::new(
        "Drag-and-drop export is not yet supported on this platform.",
    ))
}

#[cfg(not(windows))]
#[allow(dead_code)]
pub(crate) fn drag_local(
    _paths: &[PathBuf],
    _label: &str,
    _is_dir: bool,
    _is_archive: bool,
    _theme: Theme,
) -> Result<bool> {
    let _ = Path::new("");
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_uri_list_and_gnome_copied_files_with_utf8_and_symbols() {
        let paths: [&[u8]; 2] = [
            "/home/alice/Meus Arquivos/100% café #1?.zip".as_bytes(),
            "/tmp/MithrilZip-Rust/clipboard/mod [v2]+(test).7z".as_bytes(),
        ];

        let uri_list = String::from_utf8(format_uri_list_bytes(&paths)).unwrap();
        assert_eq!(
            uri_list,
            concat!(
                "file:///home/alice/Meus%20Arquivos/100%25%20caf%C3%A9%20%231%3F.zip\r\n",
                "file:///tmp/MithrilZip-Rust/clipboard/mod%20%5Bv2%5D%2B%28test%29.7z\r\n",
            )
        );

        let gnome = String::from_utf8(format_gnome_copied_files_bytes(&paths)).unwrap();
        assert_eq!(
            gnome,
            concat!(
                "copy\n",
                "file:///home/alice/Meus%20Arquivos/100%25%20caf%C3%A9%20%231%3F.zip\n",
                "file:///tmp/MithrilZip-Rust/clipboard/mod%20%5Bv2%5D%2B%28test%29.7z",
            )
        );

        assert!(format_uri_list_bytes(&[]).is_empty());
        assert!(format_gnome_copied_files_bytes(&[]).is_empty());
    }

    #[test]
    fn selects_wayland_and_x11_clipboard_invocations_appropriately() {
        assert_eq!(
            detect_display_server(Some("wayland-0"), Some(":0")),
            DisplayServer::WaylandWithX11
        );
        assert_eq!(
            detect_display_server(Some("wayland-1"), None),
            DisplayServer::Wayland
        );
        assert_eq!(detect_display_server(None, Some(":0")), DisplayServer::X11);
        assert_eq!(detect_display_server(Some("  "), None), DisplayServer::None);

        let wayland_kde = planned_invocations(DisplayServer::WaylandWithX11, Some("KDE"));
        assert_eq!(
            wayland_kde,
            vec![
                (ClipboardTool::WlCopy, ClipboardTarget::UriList),
                (ClipboardTool::Xclip, ClipboardTarget::UriList),
                (ClipboardTool::Xsel, ClipboardTarget::UriList),
            ]
        );

        let x11_gnome = planned_invocations(DisplayServer::X11, Some("ubuntu:GNOME"));
        assert_eq!(
            x11_gnome,
            vec![
                (ClipboardTool::Xclip, ClipboardTarget::GnomeCopiedFiles),
                (ClipboardTool::Xsel, ClipboardTarget::UriList),
            ]
        );

        assert!(planned_invocations(DisplayServer::None, Some("KDE")).is_empty());
    }
}
