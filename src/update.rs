use crate::{
    chrome::{self, ButtonStyle, Icon},
    i18n::Lang,
    platform,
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
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::Duration,
};
#[cfg(windows)]
use std::{
    fs::File,
    os::windows::{ffi::OsStrExt, process::CommandExt},
    process,
    time::Instant,
};
#[cfg(windows)]
use tempfile::TempDir;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
#[cfg(windows)]
use windows_sys::{Win32::System::Threading::CreateMutexW, w};

#[cfg(windows)]
const SETUP: &str = "MithrilZip-Setup-win-x64.exe";
const MAX_SETUP: u64 = 64 * 1024 * 1024;
#[cfg(windows)]
const AUTO_CLOSE_DELAY: Duration = Duration::from_secs(15);
#[cfg(not(windows))]
const DEFAULT_REPOSITORY: &str = "RafaelSannn/MithrilZip";
#[cfg(not(windows))]
const MAX_SHA256SUMS: u64 = 64 * 1024;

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

    // Strict Authenticode enforcement activates in 0.8.0 once SignPath signing is enabled.
    // Leaving it off unless opted in avoids blocking upgrades from unsigned 0.6.x releases.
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

#[derive(Debug, PartialEq, Eq)]
struct Candidate {
    version: Version,
    url: String,
    sha: String,
    size: u64,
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

#[cfg(any(not(windows), test))]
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

#[cfg(windows)]
fn candidate(repo: &str, current: &Version, release: Release) -> Result<Option<Candidate>, String> {
    let Some(next) = parse_newer_stable_version(current, &release) else {
        return Ok(None);
    };
    let tag = &release.tag_name;
    let expected_url = format!("https://github.com/{repo}/releases/download/{tag}/{SETUP}");
    let asset = release
        .assets
        .into_iter()
        .find(|asset| asset.name == SETUP && asset.state == "uploaded")
        .ok_or("Installer missing from the release")?;
    let hash = asset
        .digest
        .as_deref()
        .and_then(|digest| digest.strip_prefix("sha256:"))
        .filter(|hash| valid_sha256_hex(hash))
        .ok_or("Missing SHA-256 digest")?;
    if !asset
        .browser_download_url
        .eq_ignore_ascii_case(&expected_url)
        || !(1..=MAX_SETUP).contains(&asset.size)
    {
        return Err("Unexpected installer URL or size".into());
    }
    Ok(Some(Candidate {
        version: next,
        url: expected_url,
        sha: hash.to_ascii_lowercase(),
        size: asset.size,
    }))
}

#[cfg(windows)]
struct Pending {
    candidate: Candidate,
    files: TempDir,
}

#[cfg(not(windows))]
enum LinuxUpdate {
    Notice(ReleaseNotice),
    ReadyToRestart { version: Version, appimage: PathBuf },
}

#[cfg(windows)]
enum WindowsUpdate {
    Pending(Pending),
    Redirect(ReleaseNotice),
}

#[cfg(windows)]
type Check = Result<Option<WindowsUpdate>, String>;
#[cfg(not(windows))]
type Check = Result<Option<LinuxUpdate>, String>;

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

#[cfg(windows)]
fn fetch(repo: &str) -> Check {
    let agent = build_agent(Duration::from_secs(75));
    let Some(release) = fetch_latest_release(&agent, repo)? else {
        return Ok(None);
    };
    let current = Version::parse(env!("CARGO_PKG_VERSION")).expect("Cargo package version");
    if let Some(redirect) = crate::theme::overlay::UPDATE_REDIRECT_URL {
        return Ok(redirect_notice(Some(redirect), &current, &release).map(WindowsUpdate::Redirect));
    }
    let Some(next) = candidate(repo, &current, release)? else {
        return Ok(None);
    };
    let stage = platform::staging("update").map_err(|e| e.to_string())?;
    let staged_path = stage.path().join(SETUP);
    let mut download = agent.get(&next.url).call().map_err(|e| e.to_string())?;
    let mut output = File::create_new(&staged_path).map_err(|e| e.to_string())?;
    verify_stream(download.body_mut().as_reader(), &mut output, &next)
        .map_err(|e| e.to_string())?;
    output.sync_all().map_err(|e| e.to_string())?;
    verify_authenticode(&staged_path, AuthenticityPolicy::configured())
        .map_err(|e| e.to_string())?;
    Ok(Some(WindowsUpdate::Pending(Pending {
        candidate: next,
        files: stage,
    })))
}

#[cfg(not(windows))]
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

#[cfg(not(windows))]
fn linux_appimage_asset_name(version: &Version) -> String {
    format!("MithrilZip-{version}-linux-x64.AppImage")
}

#[cfg(not(windows))]
fn linux_appimage_candidate<F>(
    repo: &str,
    current: &Version,
    release: &Release,
    fetch_sums: F,
) -> Result<Option<Candidate>, String>
where
    F: FnOnce(&str) -> Result<String, String>,
{
    if !valid_repo(repo) {
        return Ok(None);
    }
    let Some(next) = parse_newer_stable_version(current, release) else {
        return Ok(None);
    };
    let tag = &release.tag_name;
    let asset_name = linux_appimage_asset_name(&next);
    let expected_url = format!("https://github.com/{repo}/releases/download/{tag}/{asset_name}");
    let Some(asset) = release
        .assets
        .iter()
        .find(|asset| asset.name == asset_name && asset.state == "uploaded")
    else {
        return Ok(None);
    };
    if !asset
        .browser_download_url
        .eq_ignore_ascii_case(&expected_url)
        || !(1..=MAX_SETUP).contains(&asset.size)
    {
        return Err("Unexpected AppImage URL or size".into());
    }
    let sha = if let Some(hash) = asset
        .digest
        .as_deref()
        .and_then(|digest| digest.strip_prefix("sha256:"))
        .filter(|hash| valid_sha256_hex(hash))
    {
        hash.to_ascii_lowercase()
    } else {
        let sums_url = format!("https://github.com/{repo}/releases/download/{tag}/SHA256SUMS.txt");
        let Some(sums_asset) = release.assets.iter().find(|item| {
            item.name == "SHA256SUMS.txt"
                && item.state == "uploaded"
                && (1..=MAX_SHA256SUMS).contains(&item.size)
                && item.browser_download_url.eq_ignore_ascii_case(&sums_url)
        }) else {
            return Ok(None);
        };
        let sums_text = fetch_sums(&sums_asset.browser_download_url)?;
        let Some(hash) = parse_sha256sums(&sums_text, &asset_name) else {
            return Err("AppImage SHA-256 missing from SHA256SUMS.txt".into());
        };
        hash
    };
    Ok(Some(Candidate {
        version: next,
        url: expected_url,
        sha,
        size: asset.size,
    }))
}

#[cfg(not(windows))]
fn can_write_appimage_dir(target: &Path) -> bool {
    let Some(parent) = target.parent().filter(|p| !p.as_os_str().is_empty()) else {
        return false;
    };
    if !target.is_file() || !parent.is_dir() {
        return false;
    }
    tempfile::Builder::new()
        .prefix(".mithrilzip-probe-")
        .tempfile_in(parent)
        .is_ok()
}

#[cfg(not(windows))]
fn detect_writable_appimage() -> Option<PathBuf> {
    let raw = env::var_os("APPIMAGE").filter(|v| !v.is_empty())?;
    let path = PathBuf::from(raw);
    can_write_appimage_dir(&path).then_some(path)
}

#[cfg(not(windows))]
fn atomic_replace_appimage(
    target: &Path,
    candidate: &Candidate,
    reader: impl Read,
) -> io::Result<()> {
    let parent = target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| io::Error::other("AppImage path has no parent directory"))?;
    let mut temp = tempfile::Builder::new()
        .prefix(".mithrilzip-update-")
        .tempfile_in(parent)?;
    verify_stream(reader, temp.as_file_mut(), candidate)?;
    temp.as_file().sync_all()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(temp.path(), fs::Permissions::from_mode(0o755))?;
    }
    temp.persist(target).map_err(|err| err.error)?;
    Ok(())
}

#[cfg(not(windows))]
fn is_permission_or_readonly(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem
    ) || matches!(err.raw_os_error(), Some(13 | 30)) // EACCES / EROFS
}

#[cfg(not(windows))]
fn spawn_detached_appimage(appimage: &Path) -> io::Result<()> {
    use std::process::Stdio;
    let mut cmd = Command::new(appimage);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        unsafe extern "C" {
            fn setsid() -> i32;
        }
        // SAFETY: setsid() is async-signal-safe and detaches the relaunched AppImage from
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

#[cfg(not(windows))]
fn fetch(repo: &str) -> Check {
    let agent = build_agent(Duration::from_secs(75));
    let Some(release) = fetch_latest_release(&agent, repo)? else {
        return Ok(None);
    };
    let current = Version::parse(env!("CARGO_PKG_VERSION")).expect("Cargo package version");
    if let Some(redirect) = crate::theme::overlay::UPDATE_REDIRECT_URL {
        return Ok(redirect_notice(Some(redirect), &current, &release).map(LinuxUpdate::Notice));
    }
    let Some(notice) = release_notice(repo, &current, &release) else {
        return Ok(None);
    };
    let Some(appimage_path) = detect_writable_appimage() else {
        return Ok(Some(LinuxUpdate::Notice(notice)));
    };
    let candidate = linux_appimage_candidate(repo, &current, &release, |sums_url| {
        let mut resp = agent.get(sums_url).call().map_err(|e| e.to_string())?;
        resp.body_mut()
            .with_config()
            .limit(MAX_SHA256SUMS)
            .read_to_string()
            .map_err(|e| e.to_string())
    })?;
    let Some(candidate) = candidate else {
        return Ok(Some(LinuxUpdate::Notice(notice)));
    };
    let mut download = agent
        .get(&candidate.url)
        .call()
        .map_err(|e| e.to_string())?;
    match atomic_replace_appimage(&appimage_path, &candidate, download.body_mut().as_reader()) {
        Ok(()) => Ok(Some(LinuxUpdate::ReadyToRestart {
            version: candidate.version,
            appimage: appimage_path,
        })),
        Err(err) if is_permission_or_readonly(&err) => Ok(Some(LinuxUpdate::Notice(notice))),
        Err(err) => Err(err.to_string()),
    }
}

fn verify_stream(
    mut source: impl Read,
    mut destination: impl Write,
    candidate: &Candidate,
) -> io::Result<()> {
    let mut hasher = Sha256::new();
    let mut bytes = 0;
    let mut chunk = [0; 32 * 1024];
    loop {
        let n = source.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        bytes += n as u64;
        if bytes > candidate.size {
            return Err(io::Error::other("Unexpected installer length"));
        }
        hasher.update(&chunk[..n]);
        destination.write_all(&chunk[..n])?;
    }
    if bytes != candidate.size || format!("{:x}", hasher.finalize()) != candidate.sha {
        return Err(io::Error::other(
            "SHA-256 or installer size did not match the release",
        ));
    }
    Ok(())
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

#[derive(Default)]
enum State {
    #[default]
    Idle,
    Checking(Receiver<Check>),
    Current,
    #[cfg(windows)]
    Pending(Pending),
    #[cfg(windows)]
    Installing,
    Available(ReleaseNotice),
    #[cfg(not(windows))]
    ReadyToRestart {
        version: Version,
        appimage: PathBuf,
    },
    Failed(String),
}

pub struct Updater {
    repo: &'static str,
    #[cfg(windows)]
    dir: PathBuf,
    disabled: Option<PathBuf>,
    state: State,
    #[cfg(windows)]
    idle_since: Option<Instant>,
}

impl Updater {
    pub fn configured() -> Option<Self> {
        #[cfg(windows)]
        {
            let repo =
                option_env!("MITHRILZIP_RELEASE_REPOSITORY").filter(|repo| valid_repo(repo))?;
            let dir = installation()?;
            let disabled = Some(dir.join("updates-disabled"));
            Some(Self {
                repo,
                dir,
                disabled,
                state: State::Idle,
                idle_since: None,
            })
        }
        #[cfg(not(windows))]
        {
            if cfg!(test) {
                return None;
            }
            let repo = option_env!("MITHRILZIP_RELEASE_REPOSITORY")
                .filter(|repo| valid_repo(repo))
                .unwrap_or(DEFAULT_REPOSITORY);
            let disabled = crate::i18n::settings_dir().map(|dir| dir.join("updates-disabled"));
            Some(Self {
                repo,
                disabled,
                state: State::Idle,
            })
        }
    }

    fn auto_enabled(&self) -> bool {
        self.disabled.as_ref().is_none_or(|path| !path.exists())
    }

    #[cfg(not(windows))]
    pub(crate) fn available_notice(&self) -> Option<&ReleaseNotice> {
        match &self.state {
            State::Available(notice) => Some(notice),
            _ => None,
        }
    }

    fn check(&mut self, ctx: &egui::Context) {
        let repo = self.repo;
        let ctx = ctx.clone();
        let (tx, rx) = mpsc::channel();
        #[cfg(windows)]
        {
            self.idle_since = None;
        }
        self.state = State::Checking(rx);
        thread::spawn(move || {
            let _ = tx.send(fetch(repo));
            ctx.request_repaint();
        });
    }

    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        lang: Lang,
        style: ButtonStyle,
    ) -> egui::Response {
        let t = |pt, en, es| lang.text(pt, en, es);
        let active = self.auto_enabled();
        if active && matches!(self.state, State::Idle) {
            self.check(ctx);
        }
        if let State::Checking(rx) = &self.state {
            match rx.try_recv() {
                #[cfg(windows)]
                Ok(Ok(Some(WindowsUpdate::Pending(update)))) => self.state = State::Pending(update),
                #[cfg(windows)]
                Ok(Ok(Some(WindowsUpdate::Redirect(notice)))) => {
                    self.state = State::Available(notice);
                }
                #[cfg(not(windows))]
                Ok(Ok(Some(LinuxUpdate::Notice(notice)))) => self.state = State::Available(notice),
                #[cfg(not(windows))]
                Ok(Ok(Some(LinuxUpdate::ReadyToRestart { version, appimage }))) => {
                    self.state = State::ReadyToRestart { version, appimage };
                }
                Ok(Ok(None)) => self.state = State::Current,
                Ok(Err(err)) => self.state = State::Failed(err),
                Err(TryRecvError::Disconnected) => {
                    self.state = State::Failed("Update worker disconnected".into())
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        #[cfg(windows)]
        let has_notice = active && matches!(self.state, State::Pending(_) | State::Available(_));
        #[cfg(not(windows))]
        let has_notice = matches!(
            self.state,
            State::Available(_) | State::ReadyToRestart { .. }
        );
        let label = if has_notice {
            #[cfg(windows)]
            {
                if matches!(self.state, State::Available(_)) {
                    lang.update_available_short()
                } else {
                    t("Atualização pronta", "Update ready", "Actualización lista")
                }
            }
            #[cfg(not(windows))]
            {
                if matches!(self.state, State::ReadyToRestart { .. }) {
                    t("Atualização pronta", "Update ready", "Actualización lista")
                } else {
                    lang.update_available_short()
                }
            }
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
        chrome::popup(ui, &button, |ui| {
            ui.label(format!("MithrilZip {}", env!("CARGO_PKG_VERSION")));
            if let Some(disabled_path) = self.disabled.clone() {
                let mut enable = active;
                let toggle_label = {
                    #[cfg(windows)]
                    {
                        t(
                            "Fechar e atualizar automaticamente",
                            "Close and update automatically",
                            "Cerrar y actualizar automáticamente",
                        )
                    }
                    #[cfg(not(windows))]
                    {
                        lang.update_check_auto()
                    }
                };
                if ui.checkbox(&mut enable, toggle_label).changed() {
                    let result = if enable {
                        match fs::remove_file(&disabled_path) {
                            Ok(()) => Ok(()),
                            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
                            Err(err) => Err(err),
                        }
                    } else {
                        if let Some(parent) = disabled_path.parent() {
                            let _ = fs::create_dir_all(parent);
                        }
                        fs::write(&disabled_path, b"")
                    };
                    self.state = result
                        .err()
                        .map_or(State::Idle, |e| State::Failed(e.to_string()));
                }
            }
            #[cfg(windows)]
            let can_check = active && !matches!(self.state, State::Checking(_) | State::Installing);
            #[cfg(not(windows))]
            let can_check = !matches!(self.state, State::Checking(_));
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
                #[cfg(windows)]
                State::Pending(pending) => {
                    ui.label(format!(
                        "{} {}",
                        t(
                            "O app fecha quando estiver ocioso para instalar a versão",
                            "The app will close when idle to install version",
                            "La aplicación se cerrará cuando esté inactiva para instalar la versión"
                        ),
                        pending.candidate.version
                    ));
                }
                State::Available(notice) => {
                    ui.label(format!(
                        "{} v{}",
                        lang.update_available_label(),
                        notice.version
                    ));
                    if chrome::primary_text(ui, lang.update_open_release_page()).clicked() {
                        let _ = platform::open(Path::new(&notice.page_url));
                        ui.close();
                    }
                }
                #[cfg(not(windows))]
                State::ReadyToRestart { version, appimage } => {
                    let version = version.clone();
                    let appimage = appimage.clone();
                    ui.label(format!("{} v{version}", lang.update_ready_restart()));
                    if chrome::primary_text(ui, lang.update_restart_now()).clicked() {
                        match spawn_detached_appimage(&appimage) {
                            Ok(()) => {
                                ui.close();
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                            Err(err) => {
                                self.state = State::Failed(err.to_string());
                            }
                        }
                    }
                }
                State::Failed(err) => {
                    ui.label(t(
                        "Falha na atualização",
                        "Update failed",
                        "Error de actualización",
                    ))
                    .on_hover_text(err);
                }
                _ => {}
            }
        });
        button
    }

    #[cfg(windows)]
    pub(crate) fn close_to_update(&mut self, ctx: &egui::Context, idle: bool) {
        let ready = idle && !egui::Popup::is_any_open(ctx);
        let input_active = ctx.input(|input| !input.events.is_empty() || input.pointer.any_down());
        if let Some(delay) = self.time_until_update(ready, input_active, Instant::now()) {
            if delay.is_zero() {
                if self.start_install() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                } else {
                    ctx.request_repaint();
                }
            } else {
                ctx.request_repaint_after(delay);
            }
        }
    }

    #[cfg(windows)]
    fn time_until_update(
        &mut self,
        ready: bool,
        input_active: bool,
        now: Instant,
    ) -> Option<Duration> {
        if !ready || !matches!(self.state, State::Pending(_)) || !self.auto_enabled() {
            self.idle_since = None;
            return None;
        }
        if input_active {
            self.idle_since = Some(now);
        }
        let since = *self.idle_since.get_or_insert(now);
        Some(AUTO_CLOSE_DELAY.saturating_sub(now.saturating_duration_since(since)))
    }

    #[cfg(windows)]
    pub(crate) fn start_install(&mut self) -> bool {
        if !self.auto_enabled() || !matches!(self.state, State::Pending(_)) {
            return false;
        }
        let State::Pending(pending) = std::mem::take(&mut self.state) else {
            unreachable!("pending installation");
        };
        let path = pending.files.path().join(SETUP);
        if let Err(error) = crate::platform::open_shared_read(&path)
            .and_then(|file| verify_stream(file, io::sink(), &pending.candidate))
            .and_then(|()| verify_authenticode(&path, AuthenticityPolicy::configured()))
        {
            self.state = State::Failed(error.to_string());
            return false;
        }
        let mut dir = std::ffi::OsString::from("/DIR=");
        dir.push(&self.dir);
        let result = Command::new(path)
            .creation_flags(0x0800_0000)
            .args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/LOG"])
            .arg(dir)
            .arg(format!("/MITHRILZIPWAIT={}", process::id()))
            .spawn();
        match result {
            Ok(_) => {
                let _saved_until_setup_exits = pending.files.keep();
                self.state = State::Installing;
                true
            }
            Err(error) => {
                self.state = State::Failed(error.to_string());
                false
            }
        }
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

    #[cfg(windows)]
    #[test]
    fn automatic_close_waits_for_continuous_idle_after_a_verified_download() {
        let dir = tempfile::tempdir().unwrap();
        let files = tempfile::tempdir().unwrap();
        fs::write(files.path().join(SETUP), b"abc").unwrap();
        let mut updater = Updater {
            repo: "publisher/product",
            dir: dir.path().to_owned(),
            disabled: Some(dir.path().join("updates-disabled")),
            state: State::Idle,
            idle_since: None,
        };
        let now = Instant::now();
        let delay = AUTO_CLOSE_DELAY;
        assert_eq!(updater.time_until_update(true, false, now), None);
        updater.state = State::Pending(Pending {
            candidate: Candidate {
                version: Version::new(9, 0, 0),
                url: String::new(),
                size: 3,
                sha: format!("{:x}", Sha256::digest(b"abc")),
            },
            files,
        });
        assert_eq!(updater.time_until_update(true, false, now), Some(delay));
        assert_eq!(updater.time_until_update(false, false, now + delay), None);
        assert_eq!(
            updater.time_until_update(true, false, now + delay),
            Some(delay)
        );
        assert_eq!(
            updater.time_until_update(true, true, now + delay * 2),
            Some(delay)
        );
        assert_eq!(
            updater.time_until_update(true, false, now + delay * 3),
            Some(Duration::ZERO)
        );
        let disabled = updater.disabled.clone().unwrap();
        fs::write(&disabled, b"").unwrap();
        assert_eq!(
            updater.time_until_update(true, false, now + delay * 4),
            None
        );
        assert!(!updater.start_install());
        fs::remove_file(&disabled).unwrap();
        // A verified file that cannot be launched must leave the app open.
        assert!(!updater.start_install());
        assert!(matches!(updater.state, State::Failed(_)));
    }

    #[cfg(windows)]
    #[test]
    fn verifies_size_and_sha256() {
        let mut archive = Candidate {
            version: Version::new(1, 0, 0),
            url: "".into(),
            size: 3,
            sha: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into(),
        };
        assert!(verify_stream(&b"abc"[..], io::sink(), &archive).is_ok());
        assert!(verify_stream(&b"xyc"[..], io::sink(), &archive).is_err());
        assert!(verify_stream(&b"abcd"[..], io::sink(), &archive).is_err());
        archive.size = 4;
        assert!(verify_stream(&b"abc"[..], io::sink(), &archive).is_err());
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

    #[cfg(windows)]
    #[test]
    fn rejects_foreign_installers_and_downgrades() {
        let release = |url: String| Release {
            tag_name: "v1.3.0".into(),
            draft: false,
            prerelease: false,
            assets: vec![Asset {
                name: SETUP.into(),
                state: "uploaded".into(),
                size: 500,
                digest: Some(format!("sha256:{}", "ab".repeat(32))),
                browser_download_url: url,
            }],
        };
        let allowed =
            format!("https://github.com/publisher/product/releases/download/v1.3.0/{SETUP}");
        assert!(
            candidate(
                "publisher/product",
                &Version::new(1, 0, 0),
                release(allowed.clone())
            )
            .unwrap()
            .is_some()
        );
        assert!(
            candidate(
                "publisher/product",
                &Version::new(1, 4, 0),
                release(allowed)
            )
            .unwrap()
            .is_none()
        );
        assert!(
            candidate(
                "publisher/product",
                &Version::new(1, 0, 0),
                release("https://example.com/setup.exe".into())
            )
            .is_err()
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn selects_linux_appimage_asset_from_digest_or_sha256sums() {
        let repo = "RafaelSannn/MithrilZip";
        let current = Version::new(0, 7, 1);
        let asset_name = "MithrilZip-0.8.0-linux-x64.AppImage";
        let asset_url = format!("https://github.com/{repo}/releases/download/v0.8.0/{asset_name}");
        let sums_url = format!("https://github.com/{repo}/releases/download/v0.8.0/SHA256SUMS.txt");
        let sha = "cd".repeat(32);

        // 1. Uses GitHub API asset.digest directly when present.
        let with_digest = Release {
            tag_name: "v0.8.0".into(),
            draft: false,
            prerelease: false,
            assets: vec![Asset {
                name: asset_name.into(),
                state: "uploaded".into(),
                size: 4096,
                digest: Some(format!("sha256:{}", sha.to_uppercase())),
                browser_download_url: asset_url.clone(),
            }],
        };
        let picked = linux_appimage_candidate(repo, &current, &with_digest, |_| {
            panic!("should not fetch SHA256SUMS.txt when asset.digest is present")
        })
        .unwrap()
        .expect("should select AppImage candidate");
        assert_eq!(picked.version, Version::new(0, 8, 0));
        assert_eq!(picked.sha, sha);
        assert_eq!(picked.size, 4096);

        // 2. Falls back to SHA256SUMS.txt when asset.digest is absent.
        let without_digest = Release {
            tag_name: "v0.8.0".into(),
            draft: false,
            prerelease: false,
            assets: vec![
                Asset {
                    name: asset_name.into(),
                    state: "uploaded".into(),
                    size: 4096,
                    digest: None,
                    browser_download_url: asset_url.clone(),
                },
                Asset {
                    name: "SHA256SUMS.txt".into(),
                    state: "uploaded".into(),
                    size: 256,
                    digest: None,
                    browser_download_url: sums_url,
                },
            ],
        };
        let picked2 = linux_appimage_candidate(repo, &current, &without_digest, |_| {
            Ok(format!(
                "{}  MithrilZip-Setup-win-x64.exe\n{sha}  {asset_name}\n",
                "11".repeat(32)
            ))
        })
        .unwrap()
        .expect("should select AppImage via SHA256SUMS.txt");
        assert_eq!(picked2.sha, sha);

        // 3. Rejects foreign download URLs.
        let spoofed = Release {
            tag_name: "v0.8.0".into(),
            draft: false,
            prerelease: false,
            assets: vec![Asset {
                name: asset_name.into(),
                state: "uploaded".into(),
                size: 4096,
                digest: Some(format!("sha256:{sha}")),
                browser_download_url: "https://evil.example/MithrilZip.AppImage".into(),
            }],
        };
        assert!(linux_appimage_candidate(repo, &current, &spoofed, |_| Ok(String::new())).is_err());
    }

    #[cfg(not(windows))]
    #[test]
    fn atomic_appimage_replace_verifies_hash_and_preserves_target_on_mismatch() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("MithrilZip-0.7.1-linux-x64.AppImage");
        let original = b"ORIGINAL-APPIMAGE-BYTES";
        fs::write(&target, original).unwrap();

        let new_bytes = b"NEW-0.8.0-APPIMAGE-PAYLOAD";
        let good_sha = format!("{:x}", Sha256::digest(new_bytes));
        let bad_candidate = Candidate {
            version: Version::new(0, 8, 0),
            url: String::new(),
            sha: "00".repeat(32),
            size: new_bytes.len() as u64,
        };

        // Bad SHA-256 must fail, leave original target untouched, and clean up temp files.
        assert!(atomic_replace_appimage(&target, &bad_candidate, &new_bytes[..]).is_err());
        assert_eq!(fs::read(&target).unwrap(), original);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);

        // Matching SHA-256 atomically replaces target in same dir and sets 0o755.
        let good_candidate = Candidate {
            version: Version::new(0, 8, 0),
            url: String::new(),
            sha: good_sha,
            size: new_bytes.len() as u64,
        };
        atomic_replace_appimage(&target, &good_candidate, &new_bytes[..]).unwrap();
        assert_eq!(fs::read(&target).unwrap(), new_bytes);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&target).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o755);
        }
    }

    #[cfg(unix)]
    #[test]
    fn readonly_appimage_directory_triggers_fallback_cleanly() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let ro_dir = dir.path().join("readonly");
        fs::create_dir_all(&ro_dir).unwrap();
        let target = ro_dir.join("MithrilZip.AppImage");
        fs::write(&target, b"appimage").unwrap();
        assert!(can_write_appimage_dir(&target));

        fs::set_permissions(&ro_dir, fs::Permissions::from_mode(0o555)).unwrap();
        let writable = can_write_appimage_dir(&target);
        // Restore permissions so TempDir cleans up cleanly.
        fs::set_permissions(&ro_dir, fs::Permissions::from_mode(0o755)).unwrap();

        // Only assert non-writable when not running as root (UID 0 bypasses DAC permissions).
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

    #[test]
    fn overlay_update_redirect_checks_version_without_auto_download() {
        let current = Version::new(0, 8, 0);
        let newer = Release {
            tag_name: "v0.9.0".into(),
            draft: false,
            prerelease: false,
            assets: Vec::new(),
        };
        let same = Release {
            tag_name: "v0.8.0".into(),
            draft: false,
            prerelease: false,
            assets: Vec::new(),
        };
        let redirect = "https://ko-fi.com/rafaelsannn";

        // Newer stable version returns redirect notice pointing to overlay URL (never GitHub download).
        let notice = redirect_notice(Some(redirect), &current, &newer)
            .expect("should alert on newer version with redirect URL");
        assert_eq!(notice.version, Version::new(0, 9, 0));
        assert_eq!(notice.page_url, redirect);

        // Same/older version produces no alert; non-HTTPS or absent redirect produces None.
        assert!(redirect_notice(Some(redirect), &current, &same).is_none());
        assert!(redirect_notice(None, &current, &newer).is_none());
        assert!(redirect_notice(Some("http://insecure.example"), &current, &newer).is_none());
    }
}
