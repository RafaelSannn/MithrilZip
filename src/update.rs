use crate::{
    chrome::{self, ButtonStyle, Icon, Surface},
    i18n::Lang,
    platform,
    theme::{FontScale, Theme},
};
use eframe::egui;
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering},
        mpsc::{self, Receiver, TryRecvError},
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
#[cfg(windows)]
use std::{
    fs::File,
    os::windows::{ffi::OsStrExt, process::CommandExt},
    process,
};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
#[cfg(windows)]
use windows_sys::{Win32::System::Threading::CreateMutexW, w};

#[cfg(windows)]
const SETUP: &str = "MithrilZip-Setup-win-x64.exe";
const MAX_ASSET_BYTES: u64 = 96 * 1024 * 1024;
const MAX_SHA256SUMS: u64 = 64 * 1024;
const DEFAULT_REPOSITORY: &str = "RafaelSannn/MithrilZip";
const AUTO_CHECK_TTL_SECS: u64 = 6 * 3600;
const RESTART_BANNER_DELAY: Duration = Duration::from_millis(850);

const PHASE_DOWNLOADING: u8 = 0;
const PHASE_VERIFYING: u8 = 1;
const PHASE_APPLYING: u8 = 2;
const PHASE_RESTARTING: u8 = 3;

#[cfg(windows)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AuthenticityPolicy {
    Disabled,
    Publisher(&'static str),
}

#[cfg(windows)]
impl AuthenticityPolicy {
    fn configured() -> Self {
        Self::from_env_values(
            option_env!("MITHRILZIP_REQUIRE_AUTHENTICODE"),
            option_env!("MITHRILZIP_AUTHENTICODE_PUBLISHER"),
        )
    }

    fn from_env_values(require: Option<&str>, publisher: Option<&'static str>) -> Self {
        let enabled = require.is_some_and(|v| {
            let trimmed = v.trim();
            trimmed == "1" || trimmed.eq_ignore_ascii_case("true")
        });
        match (enabled, publisher.map(str::trim).filter(|s| !s.is_empty())) {
            (true, Some(subject)) => Self::Publisher(subject),
            _ => Self::Disabled,
        }
    }
}

#[cfg(windows)]
fn matches_publisher(subject: &str, expected: &str) -> bool {
    let subject = subject.trim();
    let expected = expected.trim();
    !expected.is_empty() && subject.eq_ignore_ascii_case(expected)
}

#[cfg(windows)]
fn installation() -> Option<PathBuf> {
    let dir = env::current_exe().ok()?.parent()?.to_path_buf();
    dir.join("managed-install").is_file().then_some(dir)
}

#[cfg(windows)]
pub fn lock_installation() {
    if installation().is_some() {
        // The kernel releases this handle at process exit, after the executable is no longer in use.
        unsafe {
            CreateMutexW(std::ptr::null(), 0, w!("Local\\MithrilZip.Application"));
        }
    }
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    state: String,
    size: u64,
    digest: Option<String>,
    browser_download_url: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ReleaseNotice {
    pub(crate) version: Version,
    pub(crate) page_url: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum InstallMethod {
    #[cfg(not(windows))]
    AppImage {
        appimage_path: PathBuf,
    },
    #[cfg(not(windows))]
    LocalTarball {
        install_dir: PathBuf,
        relaunch_bin: PathBuf,
    },
    #[cfg(windows)]
    WindowsSetup {
        install_dir: PathBuf,
    },
    OpenPageOnly,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct AvailableUpdate {
    version: Version,
    page_url: String,
    method: InstallMethod,
    asset_name: Option<String>,
    download_url: Option<String>,
    sums_url: Option<String>,
    api_sha: Option<String>,
    expected_size: u64,
    readonly_fallback: bool,
}

impl AvailableUpdate {
    fn can_self_update(&self) -> bool {
        !matches!(self.method, InstallMethod::OpenPageOnly) && self.download_url.is_some()
    }

    fn notice(&self) -> ReleaseNotice {
        ReleaseNotice {
            version: self.version.clone(),
            page_url: self.page_url.clone(),
        }
    }
}

struct ProgressTracker {
    phase: AtomicU8,
    downloaded: AtomicU64,
    total: AtomicU64,
    cancel: AtomicBool,
}

impl ProgressTracker {
    fn new(total: u64) -> Self {
        Self {
            phase: AtomicU8::new(PHASE_DOWNLOADING),
            downloaded: AtomicU64::new(0),
            total: AtomicU64::new(total),
            cancel: AtomicBool::new(false),
        }
    }

    fn fraction(&self) -> Option<f32> {
        match self.phase.load(Ordering::Relaxed) {
            PHASE_DOWNLOADING => {
                let total = self.total.load(Ordering::Relaxed);
                if total == 0 {
                    None
                } else {
                    let dl = self.downloaded.load(Ordering::Relaxed).min(total);
                    Some((dl as f32 / total as f32) * 0.85)
                }
            }
            PHASE_VERIFYING => Some(0.90),
            PHASE_APPLYING => Some(0.96),
            PHASE_RESTARTING => Some(1.0),
            _ => None,
        }
    }
}

enum UpdateOutcome {
    Applied { relaunch_path: Option<PathBuf> },
    Canceled,
    Failed(String),
}

fn encode_hex_lower(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

fn valid_sha256_hex(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit())
}

fn valid_repo(repo: &str) -> bool {
    repo.split_once('/').is_some_and(|(owner, name)| {
        [owner, name].iter().all(|part| {
            !part.is_empty()
                && *part != "."
                && *part != ".."
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        })
    })
}

fn parse_newer_stable_version(current: &Version, release: &Release) -> Option<Version> {
    let next = release
        .tag_name
        .strip_prefix('v')
        .and_then(|tag| Version::parse(tag).ok())?;
    if release.draft
        || release.prerelease
        || !next.pre.is_empty()
        || !next.build.is_empty()
        || next <= *current
    {
        return None;
    }
    Some(next)
}

fn redirect_notice(
    redirect_url: Option<&str>,
    current: &Version,
    release: &Release,
) -> Option<ReleaseNotice> {
    let url = redirect_url.filter(|u| u.starts_with("https://"))?;
    let version = parse_newer_stable_version(current, release)?;
    Some(ReleaseNotice {
        version,
        page_url: url.to_owned(),
    })
}

fn release_notice(repo: &str, current: &Version, release: &Release) -> Option<ReleaseNotice> {
    if !valid_repo(repo) {
        return None;
    }
    let version = parse_newer_stable_version(current, release)?;
    Some(ReleaseNotice {
        version,
        page_url: format!(
            "https://github.com/{repo}/releases/tag/{}",
            release.tag_name
        ),
    })
}

fn parse_sha256sums(contents: &str, asset_name: &str) -> Option<String> {
    for line in contents.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let hash = parts.next()?;
        let name = parts.next()?.trim_start_matches('*');
        if name == asset_name && valid_sha256_hex(hash) {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

fn find_release_asset<'a>(
    repo: &str,
    release: &'a Release,
    asset_name: &str,
    max_size: u64,
) -> Result<Option<&'a Asset>, String> {
    let expected_url = format!(
        "https://github.com/{repo}/releases/download/{}/{asset_name}",
        release.tag_name
    );
    let Some(asset) = release
        .assets
        .iter()
        .find(|a| a.name == asset_name && a.state == "uploaded")
    else {
        return Ok(None);
    };
    if !asset
        .browser_download_url
        .eq_ignore_ascii_case(&expected_url)
        || !(1..=max_size).contains(&asset.size)
    {
        return Err(format!("Unexpected download URL or size for {asset_name}"));
    }
    Ok(Some(asset))
}

fn extract_api_sha(asset: &Asset) -> Option<String> {
    asset
        .digest
        .as_deref()
        .and_then(|d| d.strip_prefix("sha256:"))
        .filter(|h| valid_sha256_hex(h))
        .map(|h| h.to_ascii_lowercase())
}

fn resolve_expected_sha(
    sums_text: Option<&str>,
    asset_name: &str,
    api_sha: Option<&str>,
) -> Result<String, String> {
    if let Some(text) = sums_text {
        let from_sums = parse_sha256sums(text, asset_name)
            .ok_or_else(|| format!("SHA-256 for {asset_name} missing from SHA256SUMS.txt"))?;
        if let Some(api) = api_sha
            && !api.eq_ignore_ascii_case(&from_sums)
        {
            return Err("Release API digest does not match SHA256SUMS.txt".into());
        }
        return Ok(from_sums);
    }
    if let Some(api) = api_sha.filter(|h| valid_sha256_hex(h)) {
        return Ok(api.to_ascii_lowercase());
    }
    Err("SHA256SUMS.txt and release digest are both unavailable".into())
}

fn build_agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .https_only(true)
        .timeout_global(Some(timeout))
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .build()
        .into()
}

fn fetch_latest_release(agent: &ureq::Agent, repo: &str) -> Result<Option<Release>, String> {
    let mut response = match agent
        .get(format!(
            "https://api.github.com/repos/{repo}/releases/latest"
        ))
        .header(
            "User-Agent",
            concat!("MithrilZip/", env!("CARGO_PKG_VERSION")),
        )
        .header("Accept", "application/vnd.github+json")
        .call()
    {
        Ok(response) => response,
        Err(ureq::Error::StatusCode(404)) => return Ok(None),
        Err(err) => return Err(err.to_string()),
    };
    let release: Release = response
        .body_mut()
        .with_config()
        .limit(1024 * 1024)
        .read_json()
        .map_err(|e| e.to_string())?;
    Ok(Some(release))
}

#[cfg(not(windows))]
fn linux_appimage_asset_name(version: &Version) -> String {
    format!("MithrilZip-{version}-linux-x64.AppImage")
}

#[cfg(not(windows))]
fn linux_tarball_asset_name(version: &Version) -> String {
    format!("MithrilZip-{version}-linux-x64.tar.gz")
}

#[cfg(not(windows))]
fn can_write_dir(dir: &Path) -> bool {
    if !dir.is_dir() {
        return false;
    }
    tempfile::Builder::new()
        .prefix(".mithrilzip-probe-")
        .tempfile_in(dir)
        .is_ok()
}

#[cfg(not(windows))]
fn can_write_appimage_dir(target: &Path) -> bool {
    let Some(parent) = target.parent().filter(|p| !p.as_os_str().is_empty()) else {
        return false;
    };
    target.is_file() && can_write_dir(parent)
}

#[cfg(not(windows))]
fn detect_writable_appimage() -> Option<PathBuf> {
    let raw = env::var_os("APPIMAGE").filter(|v| !v.is_empty())?;
    let path = PathBuf::from(raw);
    can_write_appimage_dir(&path).then_some(path)
}

#[cfg(not(windows))]
fn detect_local_tarball_install(
    exe_path: &Path,
    home_dir: Option<&Path>,
) -> Option<(PathBuf, PathBuf)> {
    let install_dir = exe_path.parent()?.to_path_buf();
    // Require bundled `engine/7zz` next to the binary so dev builds (`target/...`) or system
    // packages (`/usr/bin/mithrilzip`) are never treated as user tarball installs.
    if !install_dir.join("engine").join("7zz").is_file() {
        return None;
    }
    if !can_write_dir(&install_dir) || !can_write_dir(&install_dir.join("engine")) {
        return None;
    }
    let relaunch_bin = home_dir
        .map(|h| h.join(".local").join("bin").join("mithrilzip"))
        .filter(|p| p.exists())
        .unwrap_or_else(|| install_dir.join("mithrilzip"));
    Some((install_dir, relaunch_bin))
}

#[cfg(not(windows))]
fn is_readonly_system_install(exe_path: &Path) -> bool {
    if let Some(raw) = env::var_os("APPIMAGE").filter(|v| !v.is_empty()) {
        return !can_write_appimage_dir(Path::new(&raw));
    }
    exe_path
        .parent()
        .is_some_and(|parent| !can_write_dir(parent))
}

fn plan_update_from_release(
    repo: &str,
    current: &Version,
    release: &Release,
    redirect_url: Option<&str>,
) -> Result<Option<AvailableUpdate>, String> {
    if let Some(notice) = redirect_notice(redirect_url, current, release) {
        return Ok(Some(AvailableUpdate {
            version: notice.version,
            page_url: notice.page_url,
            method: InstallMethod::OpenPageOnly,
            asset_name: None,
            download_url: None,
            sums_url: None,
            api_sha: None,
            expected_size: 0,
            readonly_fallback: false,
        }));
    }
    let Some(notice) = release_notice(repo, current, release) else {
        return Ok(None);
    };

    let sums_url = find_release_asset(repo, release, "SHA256SUMS.txt", MAX_SHA256SUMS)?
        .map(|a| a.browser_download_url.clone());

    #[cfg(windows)]
    {
        let Some(install_dir) = installation() else {
            return Ok(Some(AvailableUpdate {
                version: notice.version,
                page_url: notice.page_url,
                method: InstallMethod::OpenPageOnly,
                asset_name: None,
                download_url: None,
                sums_url: None,
                api_sha: None,
                expected_size: 0,
                readonly_fallback: true,
            }));
        };
        let Some(asset) = find_release_asset(repo, release, SETUP, MAX_ASSET_BYTES)? else {
            return Ok(Some(AvailableUpdate {
                version: notice.version,
                page_url: notice.page_url,
                method: InstallMethod::OpenPageOnly,
                asset_name: None,
                download_url: None,
                sums_url: None,
                api_sha: None,
                expected_size: 0,
                readonly_fallback: false,
            }));
        };
        Ok(Some(AvailableUpdate {
            version: notice.version,
            page_url: notice.page_url,
            method: InstallMethod::WindowsSetup { install_dir },
            asset_name: Some(SETUP.to_owned()),
            download_url: Some(asset.browser_download_url.clone()),
            sums_url,
            api_sha: extract_api_sha(asset),
            expected_size: asset.size,
            readonly_fallback: false,
        }))
    }

    #[cfg(not(windows))]
    {
        let exe_path = env::current_exe().unwrap_or_default();
        let home = env::var_os("HOME").map(PathBuf::from);
        let (method, asset_name) = if let Some(appimage_path) = detect_writable_appimage() {
            (
                InstallMethod::AppImage { appimage_path },
                Some(linux_appimage_asset_name(&notice.version)),
            )
        } else if let Some((install_dir, relaunch_bin)) =
            detect_local_tarball_install(&exe_path, home.as_deref())
        {
            (
                InstallMethod::LocalTarball {
                    install_dir,
                    relaunch_bin,
                },
                Some(linux_tarball_asset_name(&notice.version)),
            )
        } else {
            return Ok(Some(AvailableUpdate {
                version: notice.version,
                page_url: notice.page_url,
                method: InstallMethod::OpenPageOnly,
                asset_name: None,
                download_url: None,
                sums_url: None,
                api_sha: None,
                expected_size: 0,
                readonly_fallback: is_readonly_system_install(&exe_path),
            }));
        };

        let Some(name) = asset_name else {
            return Ok(None);
        };
        let Some(asset) = find_release_asset(repo, release, &name, MAX_ASSET_BYTES)? else {
            return Ok(Some(AvailableUpdate {
                version: notice.version,
                page_url: notice.page_url,
                method: InstallMethod::OpenPageOnly,
                asset_name: None,
                download_url: None,
                sums_url: None,
                api_sha: None,
                expected_size: 0,
                readonly_fallback: false,
            }));
        };

        Ok(Some(AvailableUpdate {
            version: notice.version,
            page_url: notice.page_url,
            method,
            asset_name: Some(name),
            download_url: Some(asset.browser_download_url.clone()),
            sums_url,
            api_sha: extract_api_sha(asset),
            expected_size: asset.size,
            readonly_fallback: false,
        }))
    }
}

fn check_release_metadata(repo: &str) -> Result<Option<AvailableUpdate>, String> {
    let agent = build_agent(Duration::from_secs(20));
    let Some(release) = fetch_latest_release(&agent, repo)? else {
        return Ok(None);
    };
    let current = Version::parse(env!("CARGO_PKG_VERSION")).expect("Cargo package version");
    plan_update_from_release(
        repo,
        &current,
        &release,
        crate::theme::overlay::UPDATE_REDIRECT_URL,
    )
}

fn stream_download_with_progress(
    mut source: impl Read,
    mut destination: impl Write,
    max_bytes: u64,
    tracker: &ProgressTracker,
) -> Result<(u64, String), UpdateStreamError> {
    let mut hasher = Sha256::new();
    let mut bytes = 0u64;
    let mut chunk = [0u8; 32 * 1024];
    loop {
        if tracker.cancel.load(Ordering::Relaxed) {
            return Err(UpdateStreamError::Canceled);
        }
        let n = source
            .read(&mut chunk)
            .map_err(|e| UpdateStreamError::Failed(e.to_string()))?;
        if n == 0 {
            break;
        }
        bytes = bytes.saturating_add(n as u64);
        if bytes > max_bytes {
            return Err(UpdateStreamError::Failed(
                "Downloaded update exceeded safety size limit".into(),
            ));
        }
        hasher.update(&chunk[..n]);
        destination
            .write_all(&chunk[..n])
            .map_err(|e| UpdateStreamError::Failed(e.to_string()))?;
        tracker.downloaded.store(bytes, Ordering::Relaxed);
    }
    Ok((bytes, encode_hex_lower(&hasher.finalize())))
}

#[derive(Debug, PartialEq, Eq)]
enum UpdateStreamError {
    Canceled,
    Failed(String),
}

fn verify_stream_sha(
    bytes: u64,
    actual_sha: &str,
    expected_size: u64,
    expected_sha: &str,
) -> Result<(), String> {
    if expected_size > 0 && bytes != expected_size {
        return Err(format!(
            "Downloaded size mismatch (expected {expected_size} bytes, got {bytes})"
        ));
    }
    if !actual_sha.eq_ignore_ascii_case(expected_sha) {
        return Err("SHA-256 checksum verification failed".into());
    }
    Ok(())
}

#[cfg(not(windows))]
fn atomic_replace_file_from_bytes(
    target: &Path,
    mut source: impl Read,
    executable: bool,
) -> io::Result<()> {
    let parent = target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| io::Error::other("Target path has no parent directory"))?;
    fs::create_dir_all(parent)?;
    let mut temp = tempfile::Builder::new()
        .prefix(".mithrilzip-update-")
        .tempfile_in(parent)?;
    io::copy(&mut source, temp.as_file_mut())?;
    temp.as_file().sync_all()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = if executable { 0o755 } else { 0o644 };
        fs::set_permissions(temp.path(), fs::Permissions::from_mode(mode))?;
    }
    #[cfg(not(unix))]
    let _ = executable;
    // Atomic rename replaces the directory entry without ETXTBSY even while the old binary runs.
    temp.persist(target).map_err(|e| e.error)?;
    Ok(())
}

#[cfg(not(windows))]
fn atomic_replace_appimage(
    target: &Path,
    expected_size: u64,
    expected_sha: &str,
    reader: impl Read,
    tracker: &ProgressTracker,
) -> Result<(), UpdateStreamError> {
    let parent = target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| UpdateStreamError::Failed("AppImage path has no parent directory".into()))?;
    let mut temp = tempfile::Builder::new()
        .prefix(".mithrilzip-update-")
        .tempfile_in(parent)
        .map_err(|e| UpdateStreamError::Failed(e.to_string()))?;

    let (bytes, actual_sha) =
        stream_download_with_progress(reader, temp.as_file_mut(), MAX_ASSET_BYTES, tracker)?;

    tracker.phase.store(PHASE_VERIFYING, Ordering::Relaxed);
    verify_stream_sha(bytes, &actual_sha, expected_size, expected_sha)
        .map_err(UpdateStreamError::Failed)?;

    if tracker.cancel.load(Ordering::Relaxed) {
        return Err(UpdateStreamError::Canceled);
    }

    tracker.phase.store(PHASE_APPLYING, Ordering::Relaxed);
    temp.as_file()
        .sync_all()
        .map_err(|e| UpdateStreamError::Failed(e.to_string()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(temp.path(), fs::Permissions::from_mode(0o755))
            .map_err(|e| UpdateStreamError::Failed(e.to_string()))?;
    }
    temp.persist(target)
        .map_err(|e| UpdateStreamError::Failed(e.error.to_string()))?;
    Ok(())
}

#[cfg(not(windows))]
const MAX_TARBALL_UNPACKED_BYTES: u64 = MAX_ASSET_BYTES * 4;

#[cfg(not(windows))]
fn safe_tar_extract_regular_files(tar_gz_path: &Path, dest: &Path) -> Result<(), String> {
    safe_tar_extract_regular_files_bounded(tar_gz_path, dest, MAX_TARBALL_UNPACKED_BYTES)
}

#[cfg(not(windows))]
fn safe_tar_extract_regular_files_bounded(
    tar_gz_path: &Path,
    dest: &Path,
    max_unpacked_bytes: u64,
) -> Result<(), String> {
    let file = fs::File::open(tar_gz_path).map_err(|e| e.to_string())?;
    let decoder = flate2::read::MultiGzDecoder::new(io::BufReader::new(file));
    let mut archive = tar::Archive::new(decoder);
    let entries = archive.entries().map_err(|e| e.to_string())?;
    let mut total_written: u64 = 0;
    let mut buf = [0u8; 32 * 1024];

    for entry in entries {
        let mut entry = entry.map_err(|e| e.to_string())?;
        let etype = entry.header().entry_type();
        if etype.is_symlink() || etype.is_hard_link() {
            return Err("Blocked unexpected link inside update tarball".into());
        }
        if !(etype.is_file() || etype.is_dir()) {
            continue;
        }
        let raw_bytes = entry.path_bytes();
        let raw = String::from_utf8_lossy(&raw_bytes);
        if raw.starts_with(['/', '\\']) || raw.chars().any(char::is_control) {
            return Err(format!("Blocked unsafe path in update tarball: {raw}"));
        }
        let mut out = dest.to_path_buf();
        for part in raw.split(['/', '\\']) {
            if part == ".." {
                return Err(format!("Blocked path traversal in update tarball: {raw}"));
            }
            if !part.is_empty() && part != "." {
                out.push(part);
            }
        }
        if out == dest {
            continue;
        }
        if etype.is_dir() {
            fs::create_dir_all(&out).map_err(|e| e.to_string())?;
        } else {
            if let Some(parent) = out.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let mut f = fs::File::create(&out).map_err(|e| e.to_string())?;
            loop {
                let n = entry.read(&mut buf).map_err(|e| e.to_string())?;
                if n == 0 {
                    break;
                }
                total_written = total_written.saturating_add(n as u64);
                if total_written > max_unpacked_bytes {
                    drop(f);
                    let _ = fs::remove_file(&out);
                    return Err(format!(
                        "Update tarball exceeded safety unpacked limit ({max_unpacked_bytes} bytes)"
                    ));
                }
                f.write_all(&buf[..n]).map_err(|e| e.to_string())?;
            }
        }
    }
    Ok(())
}

#[cfg(not(windows))]
fn apply_local_tarball_update(tar_gz_path: &Path, install_dir: &Path) -> Result<(), String> {
    let stage = tempfile::Builder::new()
        .prefix("mithrilzip-tarball-")
        .tempdir()
        .map_err(|e| e.to_string())?;
    safe_tar_extract_regular_files(tar_gz_path, stage.path())?;

    // Locate the extracted root directory containing `mithrilzip` and `engine/7zz`.
    let mut payload_root: Option<PathBuf> = None;
    if stage.path().join("mithrilzip").is_file() {
        payload_root = Some(stage.path().to_path_buf());
    } else if let Ok(entries) = fs::read_dir(stage.path()) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() && p.join("mithrilzip").is_file() {
                payload_root = Some(p);
                break;
            }
        }
    }
    let root = payload_root
        .ok_or_else(|| "Update tarball does not contain the mithrilzip binary".to_owned())?;

    // Atomic replacement of binary and bundled 7zz in their destination directories (avoids ETXTBSY).
    let new_bin = fs::File::open(root.join("mithrilzip")).map_err(|e| e.to_string())?;
    atomic_replace_file_from_bytes(&install_dir.join("mithrilzip"), new_bin, true)
        .map_err(|e| e.to_string())?;

    let staged_7zz = root.join("engine").join("7zz");
    if staged_7zz.is_file() {
        let f = fs::File::open(&staged_7zz).map_err(|e| e.to_string())?;
        atomic_replace_file_from_bytes(&install_dir.join("engine").join("7zz"), f, true)
            .map_err(|e| e.to_string())?;
    }
    let staged_license = root.join("engine").join("License.txt");
    if staged_license.is_file() {
        let f = fs::File::open(&staged_license).map_err(|e| e.to_string())?;
        let _ = atomic_replace_file_from_bytes(
            &install_dir.join("engine").join("License.txt"),
            f,
            false,
        );
    }
    Ok(())
}

#[cfg(not(windows))]
fn spawn_detached_linux(executable: &Path) -> io::Result<()> {
    use std::process::Stdio;
    let mut cmd = Command::new(executable);
    // Clear ephemeral AppImage mount variables from the exiting instance so the new binary/AppImage
    // mounts cleanly while preserving WAYLAND_DISPLAY, DISPLAY, and XDG_RUNTIME_DIR.
    cmd.env_remove("APPDIR")
        .env_remove("ARGV0")
        .env_remove("OWD")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        unsafe extern "C" {
            fn setsid() -> i32;
        }
        // SAFETY: setsid() is async-signal-safe and detaches the relaunched instance from
        // the exiting process group/session.
        unsafe {
            cmd.pre_exec(|| {
                let _ = setsid();
                Ok(())
            });
        }
    }
    cmd.spawn()?;
    Ok(())
}

fn execute_interactive_update(
    update: &AvailableUpdate,
    tracker: &ProgressTracker,
) -> UpdateOutcome {
    let Some(download_url) = update.download_url.as_deref() else {
        return UpdateOutcome::Failed("No downloadable update asset available".into());
    };
    let Some(asset_name) = update.asset_name.as_deref() else {
        return UpdateOutcome::Failed("Missing update asset name".into());
    };

    let agent = build_agent(Duration::from_secs(180));

    // Fetch SHA256SUMS.txt before trusting any downloaded bytes.
    let sums_text = match update.sums_url.as_deref() {
        Some(url) => match agent.get(url).call() {
            Ok(mut resp) => match resp
                .body_mut()
                .with_config()
                .limit(MAX_SHA256SUMS)
                .read_to_string()
            {
                Ok(text) => Some(text),
                Err(e) => {
                    return UpdateOutcome::Failed(format!("Failed reading SHA256SUMS.txt: {e}"));
                }
            },
            Err(e) => {
                return UpdateOutcome::Failed(format!("Failed downloading SHA256SUMS.txt: {e}"));
            }
        },
        None => None,
    };
    let expected_sha =
        match resolve_expected_sha(sums_text.as_deref(), asset_name, update.api_sha.as_deref()) {
            Ok(sha) => sha,
            Err(e) => return UpdateOutcome::Failed(e),
        };

    if tracker.cancel.load(Ordering::Relaxed) {
        return UpdateOutcome::Canceled;
    }

    let mut response = match agent.get(download_url).call() {
        Ok(resp) => resp,
        Err(e) => return UpdateOutcome::Failed(e.to_string()),
    };

    // Prefer HTTP Content-Length when available; fall back to release metadata size (or 0 if unknown).
    let http_len = response
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<u64>().ok())
        .filter(|&len| len > 0 && len <= MAX_ASSET_BYTES);
    let total = http_len.unwrap_or(update.expected_size);
    tracker.total.store(total, Ordering::Relaxed);

    match &update.method {
        #[cfg(not(windows))]
        InstallMethod::AppImage { appimage_path } => {
            match atomic_replace_appimage(
                appimage_path,
                update.expected_size,
                &expected_sha,
                response.body_mut().as_reader(),
                tracker,
            ) {
                Ok(()) => {
                    tracker.phase.store(PHASE_RESTARTING, Ordering::Relaxed);
                    UpdateOutcome::Applied {
                        relaunch_path: Some(appimage_path.clone()),
                    }
                }
                Err(UpdateStreamError::Canceled) => UpdateOutcome::Canceled,
                Err(UpdateStreamError::Failed(e)) => UpdateOutcome::Failed(e),
            }
        }
        #[cfg(not(windows))]
        InstallMethod::LocalTarball {
            install_dir,
            relaunch_bin,
        } => {
            let mut temp = match tempfile::Builder::new().prefix("mithrilzip-dl-").tempfile() {
                Ok(t) => t,
                Err(e) => return UpdateOutcome::Failed(e.to_string()),
            };
            let (bytes, actual_sha) = match stream_download_with_progress(
                response.body_mut().as_reader(),
                temp.as_file_mut(),
                MAX_ASSET_BYTES,
                tracker,
            ) {
                Ok(res) => res,
                Err(UpdateStreamError::Canceled) => return UpdateOutcome::Canceled,
                Err(UpdateStreamError::Failed(e)) => return UpdateOutcome::Failed(e),
            };
            tracker.phase.store(PHASE_VERIFYING, Ordering::Relaxed);
            if let Err(e) =
                verify_stream_sha(bytes, &actual_sha, update.expected_size, &expected_sha)
            {
                return UpdateOutcome::Failed(e);
            }
            if tracker.cancel.load(Ordering::Relaxed) {
                return UpdateOutcome::Canceled;
            }
            tracker.phase.store(PHASE_APPLYING, Ordering::Relaxed);
            if let Err(e) = temp.as_file().sync_all() {
                return UpdateOutcome::Failed(e.to_string());
            }
            if let Err(e) = apply_local_tarball_update(temp.path(), install_dir) {
                return UpdateOutcome::Failed(e);
            }
            tracker.phase.store(PHASE_RESTARTING, Ordering::Relaxed);
            UpdateOutcome::Applied {
                relaunch_path: Some(relaunch_bin.clone()),
            }
        }
        #[cfg(windows)]
        InstallMethod::WindowsSetup { install_dir } => {
            let stage = match platform::staging("update") {
                Ok(s) => s,
                Err(e) => return UpdateOutcome::Failed(e.to_string()),
            };
            let staged_path = stage.path().join(SETUP);
            let mut output = match File::create_new(&staged_path) {
                Ok(f) => f,
                Err(e) => return UpdateOutcome::Failed(e.to_string()),
            };
            let (bytes, actual_sha) = match stream_download_with_progress(
                response.body_mut().as_reader(),
                &mut output,
                MAX_ASSET_BYTES,
                tracker,
            ) {
                Ok(res) => res,
                Err(UpdateStreamError::Canceled) => return UpdateOutcome::Canceled,
                Err(UpdateStreamError::Failed(e)) => return UpdateOutcome::Failed(e),
            };
            tracker.phase.store(PHASE_VERIFYING, Ordering::Relaxed);
            if let Err(e) =
                verify_stream_sha(bytes, &actual_sha, update.expected_size, &expected_sha)
            {
                return UpdateOutcome::Failed(e);
            }
            if let Err(e) = output.sync_all() {
                return UpdateOutcome::Failed(e.to_string());
            }
            drop(output);
            if let Err(e) = verify_authenticode(&staged_path, AuthenticityPolicy::configured()) {
                return UpdateOutcome::Failed(e.to_string());
            }
            if tracker.cancel.load(Ordering::Relaxed) {
                return UpdateOutcome::Canceled;
            }
            tracker.phase.store(PHASE_APPLYING, Ordering::Relaxed);
            let mut dir = std::ffi::OsString::from("/DIR=");
            dir.push(install_dir);
            let spawn = Command::new(&staged_path)
                .creation_flags(0x0800_0000)
                .args([
                    "/VERYSILENT",
                    "/SUPPRESSMSGBOXES",
                    "/NORESTART",
                    "/RELAUNCH",
                    "/LOG",
                ])
                .arg(dir)
                .arg(format!("/MITHRILZIPWAIT={}", process::id()))
                .spawn();
            match spawn {
                Ok(_) => {
                    let _keep_until_setup_finishes = stage.keep();
                    tracker.phase.store(PHASE_RESTARTING, Ordering::Relaxed);
                    UpdateOutcome::Applied {
                        relaunch_path: None,
                    }
                }
                Err(e) => UpdateOutcome::Failed(e.to_string()),
            }
        }
        InstallMethod::OpenPageOnly => {
            UpdateOutcome::Failed("Automatic installation is unavailable for this install".into())
        }
    }
}

#[cfg(windows)]
// Verifies trusted OS chain + signer publisher subject (never a pinned thumbprint, so renewals work).
fn verify_authenticode(path: &Path, policy: AuthenticityPolicy) -> io::Result<()> {
    let AuthenticityPolicy::Publisher(expected_publisher) = policy else {
        return Ok(());
    };
    use windows_sys::Win32::{
        Foundation::INVALID_HANDLE_VALUE,
        Security::{
            Cryptography::{
                CERT_FIND_SUBJECT_CERT, CERT_INFO, CERT_NAME_SIMPLE_DISPLAY_TYPE,
                CERT_QUERY_CONTENT_FLAG_PKCS7_SIGNED_EMBED, CERT_QUERY_FORMAT_FLAG_BINARY,
                CERT_QUERY_OBJECT_FILE, CMSG_SIGNER_INFO, CMSG_SIGNER_INFO_PARAM, CertCloseStore,
                CertFindCertificateInStore, CertFreeCertificateContext, CertGetNameStringW,
                CryptMsgClose, CryptMsgGetParam, CryptQueryObject, HCERTSTORE, PKCS_7_ASN_ENCODING,
                X509_ASN_ENCODING,
            },
            WinTrust::{
                WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0,
                WINTRUST_FILE_INFO, WTD_CHOICE_FILE, WTD_REVOKE_WHOLECHAIN, WTD_STATEACTION_CLOSE,
                WTD_STATEACTION_VERIFY, WTD_UI_NONE, WinVerifyTrust,
            },
        },
    };

    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut file_info = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: wide.as_ptr(),
        hFile: std::ptr::null_mut(),
        pgKnownSubject: std::ptr::null_mut(),
    };
    let mut trust_data = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        pPolicyCallbackData: std::ptr::null_mut(),
        pSIPClientData: std::ptr::null_mut(),
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_WHOLECHAIN,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 {
            pFile: &mut file_info,
        },
        dwStateAction: WTD_STATEACTION_VERIFY,
        hWVTStateData: std::ptr::null_mut(),
        pwszURLReference: std::ptr::null_mut(),
        dwProvFlags: 0,
        dwUIContext: 0,
        pSignatureSettings: std::ptr::null_mut(),
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    let status = unsafe {
        WinVerifyTrust(
            INVALID_HANDLE_VALUE,
            &mut action,
            std::ptr::from_mut(&mut trust_data).cast(),
        )
    };
    trust_data.dwStateAction = WTD_STATEACTION_CLOSE;
    unsafe {
        WinVerifyTrust(
            INVALID_HANDLE_VALUE,
            &mut action,
            std::ptr::from_mut(&mut trust_data).cast(),
        );
    }
    if status != 0 {
        return Err(io::Error::other(format!(
            "Authenticode signature verification failed (0x{:08x})",
            status as u32
        )));
    }

    let mut store: HCERTSTORE = std::ptr::null_mut();
    let mut msg: *mut core::ffi::c_void = std::ptr::null_mut();
    let mut encoding = 0u32;
    let ok = unsafe {
        CryptQueryObject(
            CERT_QUERY_OBJECT_FILE,
            wide.as_ptr().cast(),
            CERT_QUERY_CONTENT_FLAG_PKCS7_SIGNED_EMBED,
            CERT_QUERY_FORMAT_FLAG_BINARY,
            0,
            &mut encoding,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut store,
            &mut msg,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(io::Error::other(
            "Could not read embedded Authenticode signer",
        ));
    }

    let check = (|| -> io::Result<()> {
        let mut signer_len = 0u32;
        if unsafe {
            CryptMsgGetParam(
                msg,
                CMSG_SIGNER_INFO_PARAM,
                0,
                std::ptr::null_mut(),
                &mut signer_len,
            )
        } == 0
            || signer_len < size_of::<CMSG_SIGNER_INFO>() as u32
        {
            return Err(io::Error::other("Missing Authenticode signer info"));
        }
        let mut buf = vec![0u8; signer_len as usize];
        if unsafe {
            CryptMsgGetParam(
                msg,
                CMSG_SIGNER_INFO_PARAM,
                0,
                buf.as_mut_ptr().cast(),
                &mut signer_len,
            )
        } == 0
        {
            return Err(io::Error::other("Failed to read Authenticode signer info"));
        }
        let signer = unsafe { &*(buf.as_ptr().cast::<CMSG_SIGNER_INFO>()) };
        let cert_id = CERT_INFO {
            Issuer: signer.Issuer,
            SerialNumber: signer.SerialNumber,
            ..unsafe { core::mem::zeroed() }
        };
        let cert = unsafe {
            CertFindCertificateInStore(
                store,
                X509_ASN_ENCODING | PKCS_7_ASN_ENCODING,
                0,
                CERT_FIND_SUBJECT_CERT,
                std::ptr::from_ref(&cert_id).cast(),
                std::ptr::null(),
            )
        };
        if cert.is_null() {
            return Err(io::Error::other("Signer certificate missing from store"));
        }
        let mut name_buf = [0u16; 256];
        let chars = unsafe {
            CertGetNameStringW(
                cert,
                CERT_NAME_SIMPLE_DISPLAY_TYPE,
                0,
                std::ptr::null(),
                name_buf.as_mut_ptr(),
                name_buf.len() as u32,
            )
        };
        unsafe { CertFreeCertificateContext(cert) };
        if chars <= 1 {
            return Err(io::Error::other(
                "Signer certificate has no display subject",
            ));
        }
        let subject = String::from_utf16_lossy(&name_buf[..(chars as usize - 1)]);
        if !matches_publisher(&subject, expected_publisher) {
            return Err(io::Error::other(format!(
                "Unexpected Authenticode publisher: {subject}"
            )));
        }
        Ok(())
    })();

    if !msg.is_null() {
        unsafe { CryptMsgClose(msg) };
    }
    if !store.is_null() {
        unsafe { CertCloseStore(store, 0) };
    }
    check
}

fn should_auto_check_now(stamp_path: Option<&Path>, now_secs: u64) -> bool {
    let Some(path) = stamp_path else {
        return true;
    };
    let Ok(text) = fs::read_to_string(path) else {
        return true;
    };
    let Ok(last) = text.trim().parse::<u64>() else {
        return true;
    };
    now_secs.saturating_sub(last) >= AUTO_CHECK_TTL_SECS
}

fn record_check_timestamp(stamp_path: Option<&Path>, now_secs: u64) {
    let Some(path) = stamp_path else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(path, now_secs.to_string());
}

fn unix_now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn format_mib(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
}

#[derive(Default)]
enum State {
    #[default]
    Idle,
    Checking(Receiver<Result<Option<AvailableUpdate>, String>>),
    Current,
    Available {
        update: AvailableUpdate,
        dismissed: bool,
        busy_warning: bool,
    },
    Updating {
        update: AvailableUpdate,
        tracker: Arc<ProgressTracker>,
        receiver: Receiver<UpdateOutcome>,
    },
    Restarting {
        version: Version,
        relaunch_path: Option<PathBuf>,
        ready_at: Instant,
        triggered: bool,
    },
    Failed {
        message: String,
        retry_update: Option<AvailableUpdate>,
    },
}

pub struct Updater {
    repo: &'static str,
    disabled: Option<PathBuf>,
    last_check_stamp: Option<PathBuf>,
    auto_check_attempted: bool,
    state: State,
}

impl Updater {
    pub fn configured() -> Option<Self> {
        if cfg!(test) {
            return None;
        }
        let repo = option_env!("MITHRILZIP_RELEASE_REPOSITORY")
            .filter(|repo| valid_repo(repo))
            .unwrap_or(DEFAULT_REPOSITORY);
        let settings = crate::i18n::settings_dir();
        #[cfg(windows)]
        let disabled = installation()
            .map(|dir| dir.join("updates-disabled"))
            .or_else(|| settings.as_ref().map(|d| d.join("updates-disabled")));
        #[cfg(not(windows))]
        let disabled = settings.as_ref().map(|d| d.join("updates-disabled"));
        let last_check_stamp = settings.map(|d| d.join("last-update-check"));
        Some(Self {
            repo,
            disabled,
            last_check_stamp,
            auto_check_attempted: false,
            state: State::Idle,
        })
    }

    fn auto_enabled(&self) -> bool {
        self.disabled.as_ref().is_none_or(|path| !path.exists())
    }

    pub(crate) fn is_modal_open(&self) -> bool {
        matches!(
            self.state,
            State::Updating { .. }
                | State::Restarting { .. }
                | State::Failed {
                    retry_update: Some(_),
                    ..
                }
        )
    }

    pub(crate) fn available_notice(&self) -> Option<ReleaseNotice> {
        match &self.state {
            State::Available { update, .. } => Some(update.notice()),
            _ => None,
        }
    }

    fn check(&mut self, ctx: &egui::Context) {
        let repo = self.repo;
        let ctx = ctx.clone();
        record_check_timestamp(self.last_check_stamp.as_deref(), unix_now_secs());
        let (tx, rx) = mpsc::channel();
        self.state = State::Checking(rx);
        thread::spawn(move || {
            let _ = tx.send(check_release_metadata(repo));
            ctx.request_repaint();
        });
    }

    fn begin_update(&mut self, ctx: &egui::Context, update: AvailableUpdate, busy: bool) -> bool {
        if busy {
            if let State::Available { busy_warning, .. } = &mut self.state {
                *busy_warning = true;
            }
            return false;
        }
        if !update.can_self_update() {
            let _ = platform::open(Path::new(&update.page_url));
            return false;
        }
        let tracker = Arc::new(ProgressTracker::new(update.expected_size));
        let worker_tracker = Arc::clone(&tracker);
        let worker_update = update.clone();
        let worker_ctx = ctx.clone();
        let (tx, rx) = mpsc::channel();
        self.state = State::Updating {
            update,
            tracker,
            receiver: rx,
        };
        thread::spawn(move || {
            let outcome = execute_interactive_update(&worker_update, &worker_tracker);
            let _ = tx.send(outcome);
            worker_ctx.request_repaint();
        });
        true
    }

    pub(crate) fn tick(&mut self, ctx: &egui::Context) {
        if self.auto_enabled() && !self.auto_check_attempted && matches!(self.state, State::Idle) {
            self.auto_check_attempted = true;
            if should_auto_check_now(self.last_check_stamp.as_deref(), unix_now_secs()) {
                self.check(ctx);
            }
        }

        if let State::Checking(rx) = &self.state {
            match rx.try_recv() {
                Ok(Ok(Some(update))) => {
                    self.state = State::Available {
                        update,
                        dismissed: false,
                        busy_warning: false,
                    };
                }
                Ok(Ok(None)) => self.state = State::Current,
                Ok(Err(err)) => {
                    self.state = State::Failed {
                        message: err,
                        retry_update: None,
                    };
                }
                Err(TryRecvError::Disconnected) => {
                    self.state = State::Failed {
                        message: "Update worker disconnected".into(),
                        retry_update: None,
                    };
                }
                Err(TryRecvError::Empty) => {}
            }
        }

        let mut next_state: Option<State> = None;
        if let State::Updating {
            update, receiver, ..
        } = &self.state
        {
            ctx.request_repaint_after(Duration::from_millis(80));
            match receiver.try_recv() {
                Ok(UpdateOutcome::Applied { relaunch_path }) => {
                    next_state = Some(State::Restarting {
                        version: update.version.clone(),
                        relaunch_path,
                        ready_at: Instant::now() + RESTART_BANNER_DELAY,
                        triggered: false,
                    });
                }
                Ok(UpdateOutcome::Canceled) => {
                    next_state = Some(State::Available {
                        update: update.clone(),
                        dismissed: false,
                        busy_warning: false,
                    });
                }
                Ok(UpdateOutcome::Failed(message)) => {
                    next_state = Some(State::Failed {
                        message,
                        retry_update: Some(update.clone()),
                    });
                }
                Err(TryRecvError::Disconnected) => {
                    next_state = Some(State::Failed {
                        message: "Update download worker ended unexpectedly".into(),
                        retry_update: Some(update.clone()),
                    });
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        if let Some(state) = next_state {
            self.state = state;
        }

        if let State::Restarting {
            relaunch_path,
            ready_at,
            triggered,
            ..
        } = &mut self.state
            && !*triggered
        {
            let now = Instant::now();
            if now >= *ready_at {
                *triggered = true;
                Self::trigger_relaunch_and_close(ctx, relaunch_path.as_deref());
            } else {
                ctx.request_repaint_after(ready_at.saturating_duration_since(now));
            }
        }
    }

    fn trigger_relaunch_and_close(ctx: &egui::Context, relaunch_path: Option<&Path>) {
        #[cfg(not(windows))]
        if let Some(path) = relaunch_path {
            let _ = spawn_detached_linux(path);
        }
        #[cfg(windows)]
        let _ = relaunch_path;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    pub(crate) fn banner_ui(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        lang: Lang,
        busy: bool,
        theme: Theme,
    ) {
        let State::Available {
            update,
            dismissed,
            busy_warning,
        } = &self.state
        else {
            return;
        };
        if *dismissed {
            return;
        }
        let update = update.clone();
        let show_busy_warning = *busy_warning && busy;
        let mut clicked_update = false;
        let mut clicked_dismiss = false;
        let scale = FontScale::current(ui);

        let slot = ui.painter().add(egui::Shape::Noop);
        let panel = egui::Panel::top("update-banner")
            .show_separator_line(false)
            .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(18, 7)))
            .show_inside(ui, |ui| {
                ui.horizontal(|ui| {
                    let (icon_rect, _) =
                        ui.allocate_exact_size(egui::Vec2::splat(16.0), egui::Sense::hover());
                    Icon::Update.paint(ui.painter(), icon_rect, ui.visuals().hyperlink_color);
                    ui.label(
                        egui::RichText::new(format!(
                            "{} MithrilZip v{}",
                            lang.update_available_label(),
                            update.version
                        ))
                        .size(scale.size(13.0))
                        .strong(),
                    );
                    if show_busy_warning {
                        ui.label(
                            egui::RichText::new(format!("— {}", lang.update_busy_wait()))
                                .size(scale.size(12.0))
                                .color(ui.visuals().warn_fg_color),
                        );
                    } else if update.readonly_fallback {
                        ui.label(
                            egui::RichText::new(format!("— {}", lang.update_readonly_hint()))
                                .size(scale.size(12.0))
                                .color(ui.visuals().weak_text_color()),
                        );
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let close_btn = ui.add(
                            egui::Button::new(egui::RichText::new("×").size(scale.size(15.0)))
                                .frame_when_inactive(false),
                        );
                        if close_btn.clicked() {
                            clicked_dismiss = true;
                        }
                        let action_label = if update.can_self_update() {
                            lang.update_now()
                        } else {
                            lang.update_open_release_page()
                        };
                        let btn = chrome::primary_text(ui, action_label);
                        if busy && update.can_self_update() {
                            btn.clone().on_hover_text(lang.update_busy_wait());
                        }
                        if btn.clicked() {
                            clicked_update = true;
                        }
                    });
                });
            });
        ui.painter().set(
            slot,
            chrome::surface_shape(ui.painter(), panel.response.rect, 0, theme, Surface::Card),
        );

        if clicked_dismiss {
            if let State::Available { dismissed, .. } = &mut self.state {
                *dismissed = true;
            }
        } else if clicked_update {
            self.begin_update(ctx, update, busy);
        } else if !busy && let State::Available { busy_warning, .. } = &mut self.state {
            *busy_warning = false;
        }
    }

    pub(crate) fn modal_ui(
        &mut self,
        ctx: &egui::Context,
        lang: Lang,
        theme: Theme,
        frame: egui::Frame,
    ) {
        if !self.is_modal_open() {
            return;
        }
        let mut cancel_clicked = false;
        let mut restart_now_clicked = false;
        let mut close_error = false;
        let mut retry_target: Option<AvailableUpdate> = None;
        let mut open_page_url: Option<String> = None;

        egui::Window::new("update-progress-modal")
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .fixed_size(egui::vec2(420.0, 0.0))
            .frame(chrome::overlay_frame(theme, frame))
            .show(ctx, |ui| {
                let scale = FontScale::current(ui);
                match &self.state {
                    State::Updating {
                        update, tracker, ..
                    } => {
                        let phase = tracker.phase.load(Ordering::Relaxed);
                        let downloaded = tracker.downloaded.load(Ordering::Relaxed);
                        let total = tracker.total.load(Ordering::Relaxed);
                        let canceled = tracker.cancel.load(Ordering::Relaxed);
                        let frac = tracker.fraction();

                        ui.horizontal(|ui| {
                            chrome::brand(ui, (26.0 * scale.factor()).round());
                            ui.add_space(4.0);
                            let heading = if canceled {
                                lang.text("Cancelando…", "Canceling…", "Cancelando…")
                            } else {
                                match phase {
                                    PHASE_VERIFYING => lang.update_verifying(),
                                    PHASE_APPLYING => lang.update_applying(),
                                    PHASE_RESTARTING => lang.update_restarting(),
                                    _ => lang.update_downloading(),
                                }
                            };
                            ui.label(egui::RichText::new(heading).size(scale.size(15.0)).strong());
                        });
                        ui.add_space(4.0);
                        let detail = if phase == PHASE_DOWNLOADING {
                            if total > 0 {
                                let pct = frac.map(|f| (f * 100.0).round() as u8).unwrap_or(0);
                                format!(
                                    "MithrilZip v{} · {} / {} ({pct}%)",
                                    update.version,
                                    format_mib(downloaded),
                                    format_mib(total)
                                )
                            } else {
                                format!(
                                    "MithrilZip v{} · {}",
                                    update.version,
                                    format_mib(downloaded)
                                )
                            }
                        } else {
                            let pct = frac.map(|f| (f * 100.0).round() as u8).unwrap_or(95);
                            format!("MithrilZip v{} · {pct}%", update.version)
                        };
                        ui.label(
                            egui::RichText::new(detail)
                                .size(scale.size(12.5))
                                .color(ui.visuals().weak_text_color()),
                        );
                        ui.add_space(10.0);
                        chrome::progress_width(ui, frac, ui.available_width());
                        ui.add_space(12.0);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let can_cancel = phase == PHASE_DOWNLOADING && !canceled;
                            if ui
                                .add_enabled(
                                    can_cancel,
                                    egui::Button::new(lang.text("Cancelar", "Cancel", "Cancelar")),
                                )
                                .clicked()
                            {
                                cancel_clicked = true;
                            }
                        });
                    }
                    State::Restarting { version, .. } => {
                        ui.horizontal(|ui| {
                            chrome::brand(ui, (26.0 * scale.factor()).round());
                            ui.add_space(4.0);
                            ui.label(
                                egui::RichText::new(lang.update_restarting())
                                    .size(scale.size(15.0))
                                    .strong(),
                            );
                        });
                        ui.add_space(4.0);
                        ui.label(
                            egui::RichText::new(format!(
                                "{} v{version}",
                                lang.update_ready_restart()
                            ))
                            .size(scale.size(12.5))
                            .color(ui.visuals().weak_text_color()),
                        );
                        ui.add_space(10.0);
                        chrome::progress_width(ui, Some(1.0), ui.available_width());
                        ui.add_space(12.0);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if chrome::primary_text(ui, lang.update_restart_now()).clicked() {
                                restart_now_clicked = true;
                            }
                        });
                    }
                    State::Failed {
                        message,
                        retry_update,
                    } => {
                        ui.label(
                            egui::RichText::new(lang.text(
                                "Falha na atualização",
                                "Update failed",
                                "Error de actualización",
                            ))
                            .size(scale.size(15.0))
                            .strong()
                            .color(ui.visuals().error_fg_color),
                        );
                        ui.add_space(6.0);
                        ui.label(egui::RichText::new(message).size(scale.size(12.5)));
                        ui.add_space(12.0);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button(lang.text("Fechar", "Close", "Cerrar")).clicked() {
                                close_error = true;
                            }
                            if let Some(upd) = retry_update {
                                if ui.button(lang.update_open_release_page()).clicked() {
                                    open_page_url = Some(upd.page_url.clone());
                                }
                                if upd.can_self_update()
                                    && chrome::primary_text(
                                        ui,
                                        lang.text("Tentar novamente", "Try again", "Reintentar"),
                                    )
                                    .clicked()
                                {
                                    retry_target = Some(upd.clone());
                                }
                            }
                        });
                    }
                    _ => {}
                }
            });

        if cancel_clicked && let State::Updating { tracker, .. } = &self.state {
            tracker.cancel.store(true, Ordering::Relaxed);
        }
        if restart_now_clicked
            && let State::Restarting {
                relaunch_path,
                triggered,
                ..
            } = &mut self.state
            && !*triggered
        {
            *triggered = true;
            Self::trigger_relaunch_and_close(ctx, relaunch_path.as_deref());
        }
        if let Some(url) = open_page_url {
            let _ = platform::open(Path::new(&url));
        }
        if let Some(upd) = retry_target {
            self.begin_update(ctx, upd, false);
        } else if close_error {
            if let State::Failed {
                retry_update: Some(upd),
                ..
            } = std::mem::take(&mut self.state)
            {
                self.state = State::Available {
                    update: upd,
                    dismissed: false,
                    busy_warning: false,
                };
            } else {
                self.state = State::Idle;
            }
        }
    }

    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        lang: Lang,
        style: ButtonStyle,
        busy: bool,
    ) -> egui::Response {
        let t = |pt, en, es| lang.text(pt, en, es);
        let active = self.auto_enabled();
        let has_notice = matches!(self.state, State::Available { .. });
        let label = if has_notice {
            lang.update_available_short()
        } else {
            t("Atualizações", "Updates", "Actualizaciones")
        };
        let button = chrome::action(ui, Icon::Update, label, true, style);
        if matches!(style, ButtonStyle::Compact) && has_notice {
            ui.painter().circle_filled(
                button.rect.right_top() + egui::vec2(-5.0, 5.0),
                2.5,
                ui.visuals().hyperlink_color,
            );
        }

        let mut start_now: Option<AvailableUpdate> = None;
        chrome::popup(ui, &button, |ui| {
            ui.label(format!("MithrilZip {}", env!("CARGO_PKG_VERSION")));
            if let Some(disabled_path) = self.disabled.clone() {
                let mut enable = active;
                if ui.checkbox(&mut enable, lang.update_check_auto()).changed() {
                    let result = if enable {
                        match fs::remove_file(&disabled_path) {
                            Ok(()) => Ok(()),
                            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
                            Err(err) => Err(err),
                        }
                    } else {
                        if let Some(parent) = disabled_path.parent() {
                            let _ = fs::create_dir_all(parent);
                        }
                        fs::write(&disabled_path, b"")
                    };
                    self.state = result.err().map_or(State::Idle, |e| State::Failed {
                        message: e.to_string(),
                        retry_update: None,
                    });
                }
            }
            let can_check = !matches!(
                self.state,
                State::Checking(_) | State::Updating { .. } | State::Restarting { .. }
            );
            if ui
                .add_enabled(
                    can_check,
                    egui::Button::new(t("Verificar agora", "Check now", "Buscar ahora")),
                )
                .clicked()
            {
                self.check(ctx);
            }
            match &self.state {
                State::Checking(_) => {
                    ui.label(t(
                        "Verificando no GitHub…",
                        "Checking GitHub…",
                        "Buscando en GitHub…",
                    ));
                }
                State::Current => {
                    ui.label(t(
                        "Sem atualização disponível",
                        "No update available",
                        "No hay actualizaciones",
                    ));
                }
                State::Available { update, .. } => {
                    ui.label(format!(
                        "{} v{}",
                        lang.update_available_label(),
                        update.version
                    ));
                    if update.can_self_update() {
                        if busy {
                            ui.label(
                                egui::RichText::new(lang.update_busy_wait())
                                    .small()
                                    .color(ui.visuals().warn_fg_color),
                            );
                        }
                        if ui
                            .add_enabled(!busy, egui::Button::new(lang.update_now()))
                            .clicked()
                        {
                            start_now = Some(update.clone());
                            ui.close();
                        }
                    } else {
                        if update.readonly_fallback {
                            ui.label(
                                egui::RichText::new(lang.update_readonly_hint())
                                    .small()
                                    .color(ui.visuals().weak_text_color()),
                            );
                        }
                        if chrome::primary_text(ui, lang.update_open_release_page()).clicked() {
                            let _ = platform::open(Path::new(&update.page_url));
                            ui.close();
                        }
                    }
                }
                State::Updating { .. } => {
                    ui.label(lang.update_downloading());
                }
                State::Restarting { .. } => {
                    ui.label(lang.update_restarting());
                }
                State::Failed { message, .. } => {
                    ui.label(t(
                        "Falha na atualização",
                        "Update failed",
                        "Error de actualización",
                    ))
                    .on_hover_text(message);
                }
                State::Idle => {}
            }
        });
        if let Some(upd) = start_now {
            self.begin_update(ctx, upd, busy);
        }
        button
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_repo_and_detects_only_newer_stable_releases() {
        assert!(valid_repo("RafaelSannn/MithrilZip"));
        assert!(!valid_repo("../evil"));
        assert!(!valid_repo("owner/"));
        assert!(!valid_repo("owner/name/extra"));

        let mk = |tag: &str, draft: bool, prerelease: bool| Release {
            tag_name: tag.into(),
            draft,
            prerelease,
            assets: Vec::new(),
        };
        let current = Version::new(0, 7, 0);

        let newer = release_notice(
            "RafaelSannn/MithrilZip",
            &current,
            &mk("v0.7.1", false, false),
        )
        .expect("newer stable release should be reported");
        assert_eq!(newer.version, Version::new(0, 7, 1));
        assert_eq!(
            newer.page_url,
            "https://github.com/RafaelSannn/MithrilZip/releases/tag/v0.7.1"
        );

        assert!(
            release_notice(
                "RafaelSannn/MithrilZip",
                &current,
                &mk("v0.7.0", false, false)
            )
            .is_none()
        );
        assert!(
            release_notice(
                "RafaelSannn/MithrilZip",
                &current,
                &mk("v0.6.5", false, false)
            )
            .is_none()
        );
        assert!(
            release_notice(
                "RafaelSannn/MithrilZip",
                &current,
                &mk("v0.8.0-rc.1", false, false)
            )
            .is_none()
        );
        assert!(
            release_notice(
                "RafaelSannn/MithrilZip",
                &current,
                &mk("v0.8.0", true, false)
            )
            .is_none()
        );
        assert!(
            release_notice(
                "RafaelSannn/MithrilZip",
                &current,
                &mk("v0.8.0", false, true)
            )
            .is_none()
        );
        assert!(
            release_notice(
                "RafaelSannn/MithrilZip",
                &current,
                &mk("0.8.0", false, false)
            )
            .is_none()
        );
    }

    #[test]
    fn resolves_and_validates_sha256sums_strictly() {
        let good_sha = encode_hex_lower(&Sha256::digest(b"mithrilzip-payload"));
        let sums = format!(
            "{}  MithrilZip-Setup-win-x64.exe\n{good_sha}  MithrilZip-0.9.1-linux-x64.AppImage\n",
            "11".repeat(32)
        );
        assert_eq!(
            resolve_expected_sha(
                Some(&sums),
                "MithrilZip-0.9.1-linux-x64.AppImage",
                Some(&good_sha)
            )
            .unwrap(),
            good_sha
        );
        // Mismatch between API digest and SHA256SUMS.txt must fail.
        assert!(
            resolve_expected_sha(
                Some(&sums),
                "MithrilZip-0.9.1-linux-x64.AppImage",
                Some(&"ff".repeat(32))
            )
            .is_err()
        );
        // Missing asset in SHA256SUMS.txt must fail.
        assert!(resolve_expected_sha(Some(&sums), "missing.tar.gz", None).is_err());
        // Missing both SHA256SUMS.txt and API digest must fail.
        assert!(resolve_expected_sha(None, "missing.tar.gz", None).is_err());
    }

    #[test]
    fn stream_download_reports_progress_and_supports_cancellation() {
        let payload = vec![0xABu8; 256 * 1024];
        let expected_sha = encode_hex_lower(&Sha256::digest(&payload));

        // 1. Complete download updates downloaded bytes and computes exact SHA-256.
        let tracker = ProgressTracker::new(payload.len() as u64);
        let mut sink = Vec::new();
        let (n, sha) =
            stream_download_with_progress(payload.as_slice(), &mut sink, MAX_ASSET_BYTES, &tracker)
                .unwrap();
        assert_eq!(n, payload.len() as u64);
        assert_eq!(tracker.downloaded.load(Ordering::Relaxed), n);
        assert_eq!(sha, expected_sha);
        assert!(verify_stream_sha(n, &sha, payload.len() as u64, &expected_sha).is_ok());
        assert!(verify_stream_sha(n, &sha, payload.len() as u64, &"00".repeat(32)).is_err());

        // 2. Unknown Content-Length (total == 0) returns None fraction (indeterminate) while tracking bytes.
        let unknown_len_tracker = ProgressTracker::new(0);
        assert_eq!(unknown_len_tracker.fraction(), None);

        // 3. Cancellation mid-download aborts cleanly without error.
        let cancel_tracker = ProgressTracker::new(payload.len() as u64);
        cancel_tracker.cancel.store(true, Ordering::Relaxed);
        let mut partial = Vec::new();
        let res = stream_download_with_progress(
            payload.as_slice(),
            &mut partial,
            MAX_ASSET_BYTES,
            &cancel_tracker,
        );
        assert_eq!(res, Err(UpdateStreamError::Canceled));
        assert!(partial.is_empty());
    }

    #[test]
    fn auto_check_ttl_skips_recent_checks_and_allows_expired_ones() {
        let dir = tempfile::tempdir().unwrap();
        let stamp = dir.path().join("last-update-check");
        assert!(should_auto_check_now(Some(&stamp), 100_000));
        record_check_timestamp(Some(&stamp), 100_000);
        assert!(!should_auto_check_now(Some(&stamp), 100_000 + 60));
        assert!(should_auto_check_now(
            Some(&stamp),
            100_000 + AUTO_CHECK_TTL_SECS
        ));
    }

    #[test]
    fn busy_operation_blocks_starting_update_and_sets_warning() {
        let ctx = egui::Context::default();
        let mut updater = Updater {
            repo: DEFAULT_REPOSITORY,
            disabled: None,
            last_check_stamp: None,
            auto_check_attempted: true,
            state: State::Available {
                update: AvailableUpdate {
                    version: Version::new(9, 9, 9),
                    page_url: "https://github.com/RafaelSannn/MithrilZip/releases/tag/v9.9.9"
                        .into(),
                    method: InstallMethod::OpenPageOnly,
                    asset_name: Some("dummy".into()),
                    download_url: Some(
                        "https://github.com/RafaelSannn/MithrilZip/releases/download/v9.9.9/dummy"
                            .into(),
                    ),
                    sums_url: None,
                    api_sha: None,
                    expected_size: 100,
                    readonly_fallback: false,
                },
                dismissed: false,
                busy_warning: false,
            },
        };
        let upd = match &updater.state {
            State::Available { update, .. } => update.clone(),
            _ => unreachable!(),
        };
        assert!(!updater.begin_update(&ctx, upd, true));
        assert!(matches!(
            updater.state,
            State::Available {
                busy_warning: true,
                ..
            }
        ));
    }

    #[test]
    fn overlay_update_redirect_never_enables_auto_download() {
        let current = Version::new(0, 9, 0);
        let newer = Release {
            tag_name: "v0.9.1".into(),
            draft: false,
            prerelease: false,
            assets: vec![Asset {
                name: "MithrilZip-0.9.1-linux-x64.AppImage".into(),
                state: "uploaded".into(),
                size: 4096,
                digest: Some(format!("sha256:{}", "ab".repeat(32))),
                browser_download_url:
                    "https://github.com/RafaelSannn/MithrilZip/releases/download/v0.9.1/MithrilZip-0.9.1-linux-x64.AppImage"
                        .into(),
            }],
        };
        let plan = plan_update_from_release(
            DEFAULT_REPOSITORY,
            &current,
            &newer,
            Some("https://ko-fi.com/rafaelsannn"),
        )
        .unwrap()
        .expect("overlay should still notify of newer version");
        assert_eq!(plan.version, Version::new(0, 9, 1));
        assert_eq!(plan.page_url, "https://ko-fi.com/rafaelsannn");
        assert!(!plan.can_self_update());
        assert!(plan.download_url.is_none());
    }

    #[cfg(not(windows))]
    #[test]
    fn atomic_appimage_replace_verifies_hash_and_preserves_target_on_mismatch() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("MithrilZip-0.9.0-linux-x64.AppImage");
        let original = b"ORIGINAL-APPIMAGE-BYTES";
        fs::write(&target, original).unwrap();

        let new_bytes = b"NEW-0.9.1-APPIMAGE-PAYLOAD";
        let good_sha = encode_hex_lower(&Sha256::digest(new_bytes));

        // Bad SHA-256 must fail, leave original target untouched, and clean up temp files.
        let bad_tracker = ProgressTracker::new(new_bytes.len() as u64);
        assert!(
            atomic_replace_appimage(
                &target,
                new_bytes.len() as u64,
                &"00".repeat(32),
                &new_bytes[..],
                &bad_tracker,
            )
            .is_err()
        );
        assert_eq!(fs::read(&target).unwrap(), original);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);

        // Matching SHA-256 atomically replaces target in same dir and sets 0o755.
        let good_tracker = ProgressTracker::new(new_bytes.len() as u64);
        atomic_replace_appimage(
            &target,
            new_bytes.len() as u64,
            &good_sha,
            &new_bytes[..],
            &good_tracker,
        )
        .unwrap();
        assert_eq!(fs::read(&target).unwrap(), new_bytes);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&target).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o755);
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn atomic_local_tarball_update_replaces_binary_and_7zz_and_blocks_traversal() {
        let dir = tempfile::tempdir().unwrap();
        let install_dir = dir.path().join("install");
        fs::create_dir_all(install_dir.join("engine")).unwrap();
        fs::write(install_dir.join("mithrilzip"), b"OLD-BIN").unwrap();
        fs::write(install_dir.join("engine").join("7zz"), b"OLD-7ZZ").unwrap();

        // Build a valid .tar.gz update payload.
        let tgz_path = dir.path().join("MithrilZip-0.9.1-linux-x64.tar.gz");
        {
            let enc = flate2::write::GzEncoder::new(
                fs::File::create(&tgz_path).unwrap(),
                flate2::Compression::fast(),
            );
            let mut tb = tar::Builder::new(enc);
            for (rel, data) in [
                (
                    "MithrilZip-0.9.1-linux-x64/mithrilzip",
                    &b"NEW-0.9.1-BIN"[..],
                ),
                ("MithrilZip-0.9.1-linux-x64/engine/7zz", &b"NEW-7ZZ"[..]),
            ] {
                let mut hdr = tar::Header::new_gnu();
                hdr.set_size(data.len() as u64);
                hdr.set_mode(0o755);
                hdr.set_cksum();
                tb.append_data(&mut hdr, rel, data).unwrap();
            }
            let enc = tb.into_inner().unwrap();
            enc.finish().unwrap();
        }

        apply_local_tarball_update(&tgz_path, &install_dir).unwrap();
        assert_eq!(
            fs::read(install_dir.join("mithrilzip")).unwrap(),
            b"NEW-0.9.1-BIN"
        );
        assert_eq!(
            fs::read(install_dir.join("engine").join("7zz")).unwrap(),
            b"NEW-7ZZ"
        );

        // Local install detection resolves ~/.local/bin/mithrilzip when present.
        let fake_home = dir.path().join("home");
        fs::create_dir_all(fake_home.join(".local/bin")).unwrap();
        let stable_link = fake_home.join(".local/bin/mithrilzip");
        fs::write(&stable_link, b"link").unwrap();
        let detected =
            detect_local_tarball_install(&install_dir.join("mithrilzip"), Some(&fake_home))
                .expect("should detect writable local install");
        assert_eq!(detected, (install_dir.clone(), stable_link));

        // Traversal path inside update tarball must be rejected without touching install_dir.
        let evil_tgz = dir.path().join("evil.tar.gz");
        {
            let mut raw_tar = Vec::new();
            let mut hdr = [0u8; 512];
            let name = b"../escape.bin";
            hdr[..name.len()].copy_from_slice(name);
            hdr[100..108].copy_from_slice(b"0000644\0");
            hdr[108..116].copy_from_slice(b"0000000\0");
            hdr[116..124].copy_from_slice(b"0000000\0");
            hdr[124..136].copy_from_slice(b"00000000004\0");
            hdr[136..148].copy_from_slice(b"14524702000\0");
            hdr[148..156].copy_from_slice(b"        ");
            hdr[156] = b'0';
            hdr[257..263].copy_from_slice(b"ustar\0");
            hdr[263..265].copy_from_slice(b"00");
            let sum: u32 = hdr.iter().map(|&b| u32::from(b)).sum();
            hdr[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
            raw_tar.extend_from_slice(&hdr);
            raw_tar.extend_from_slice(b"evil");
            raw_tar.resize(raw_tar.len() + 508 + 1024, 0);
            let mut enc = flate2::write::GzEncoder::new(
                fs::File::create(&evil_tgz).unwrap(),
                flate2::Compression::fast(),
            );
            enc.write_all(&raw_tar).unwrap();
            enc.finish().unwrap();
        }
        assert!(apply_local_tarball_update(&evil_tgz, &install_dir).is_err());
        assert!(!dir.path().join("escape.bin").exists());
    }

    #[cfg(unix)]
    #[test]
    fn readonly_directory_is_detected_before_download() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let ro_dir = dir.path().join("readonly");
        fs::create_dir_all(&ro_dir).unwrap();
        let target = ro_dir.join("MithrilZip.AppImage");
        fs::write(&target, b"appimage").unwrap();
        assert!(can_write_appimage_dir(&target));

        fs::set_permissions(&ro_dir, fs::Permissions::from_mode(0o555)).unwrap();
        let writable = can_write_appimage_dir(&target);
        fs::set_permissions(&ro_dir, fs::Permissions::from_mode(0o755)).unwrap();

        let is_root = fs::read_to_string("/proc/self/status")
            .ok()
            .and_then(|s| {
                s.lines()
                    .find_map(|l| l.strip_prefix("Uid:"))
                    .and_then(|rest| rest.split_whitespace().nth(1))
                    .map(|euid| euid == "0")
            })
            .unwrap_or(false);
        if !is_root {
            assert!(!writable);
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn safe_tar_extract_rejects_oversized_unpacked_payload() {
        use flate2::{Compression, write::GzEncoder};

        let dir = tempfile::tempdir().unwrap();
        let tgz_path = dir.path().join("update.tar.gz");
        let dest = dir.path().join("out");
        fs::create_dir_all(&dest).unwrap();

        let mut tar_buf = Vec::new();
        {
            let mut builder = tar::Builder::new(&mut tar_buf);
            let payload = vec![0u8; 64 * 1024];
            let mut header = tar::Header::new_gnu();
            header.set_size(payload.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            builder
                .append_data(&mut header, "mithrilzip", &payload[..])
                .unwrap();
            builder.finish().unwrap();
        }
        let mut gz = GzEncoder::new(Vec::new(), Compression::best());
        gz.write_all(&tar_buf).unwrap();
        fs::write(&tgz_path, gz.finish().unwrap()).unwrap();

        let err = safe_tar_extract_regular_files_bounded(&tgz_path, &dest, 8 * 1024).unwrap_err();
        assert!(err.contains("safety unpacked limit"), "unexpected: {err}");
        assert!(
            !dest.join("mithrilzip").exists(),
            "partial oversized file must be deleted"
        );
    }

    #[cfg(windows)]
    #[test]
    fn authenticity_policy_requires_opt_in_and_validates_publisher_subject() {
        assert_eq!(
            AuthenticityPolicy::from_env_values(None, Some("SignPath Foundation")),
            AuthenticityPolicy::Disabled
        );
        assert_eq!(
            AuthenticityPolicy::from_env_values(Some("0"), Some("SignPath Foundation")),
            AuthenticityPolicy::Disabled
        );
        assert_eq!(
            AuthenticityPolicy::from_env_values(Some("1"), None),
            AuthenticityPolicy::Disabled
        );
        assert_eq!(
            AuthenticityPolicy::from_env_values(Some("1"), Some("SignPath Foundation")),
            AuthenticityPolicy::Publisher("SignPath Foundation")
        );
        assert!(matches_publisher(
            "SignPath Foundation",
            "signpath foundation"
        ));
        assert!(!matches_publisher("Other Publisher", "SignPath Foundation"));
        assert!(
            verify_authenticode(Path::new("unsigned.exe"), AuthenticityPolicy::Disabled).is_ok()
        );
    }
}
