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
    env,
    fs::{self, File},
    io::{self, Read, Write},
    os::windows::process::CommandExt,
    path::PathBuf,
    process::{self, Command},
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::Duration,
};
use tempfile::TempDir;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use windows_sys::{Win32::System::Threading::CreateMutexW, w};

const SETUP: &str = "MithrilZip-Setup-win-x64.exe";
const MAX_SETUP: u64 = 64 * 1024 * 1024;

fn installation() -> Option<PathBuf> {
    let dir = env::current_exe().ok()?.parent()?.to_path_buf();
    dir.join("managed-install").is_file().then_some(dir)
}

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

struct Candidate {
    version: Version,
    url: String,
    sha: String,
    size: u64,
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

fn candidate(repo: &str, current: &Version, release: Release) -> Result<Option<Candidate>, String> {
    let tag = &release.tag_name;
    let Some(next) = tag
        .strip_prefix('v')
        .and_then(|tag| Version::parse(tag).ok())
    else {
        return Ok(None);
    };
    if release.draft
        || release.prerelease
        || !next.pre.is_empty()
        || !next.build.is_empty()
        || next <= *current
    {
        return Ok(None);
    }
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
        .filter(|hash| hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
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

struct Pending {
    candidate: Candidate,
    files: TempDir,
}
type Check = Result<Option<Pending>, String>;

fn fetch(repo: &str) -> Check {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .timeout_global(Some(Duration::from_secs(75)))
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .build()
        .into();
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
    let current = Version::parse(env!("CARGO_PKG_VERSION")).expect("Cargo package version");
    let Some(next) = candidate(repo, &current, release)? else {
        return Ok(None);
    };
    let stage = platform::staging("update").map_err(|e| e.to_string())?;
    let mut download = agent.get(&next.url).call().map_err(|e| e.to_string())?;
    let mut output = File::create_new(stage.path().join(SETUP)).map_err(|e| e.to_string())?;
    verify_stream(download.body_mut().as_reader(), &mut output, &next)
        .map_err(|e| e.to_string())?;
    output.sync_all().map_err(|e| e.to_string())?;
    Ok(Some(Pending {
        candidate: next,
        files: stage,
    }))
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

#[derive(Default)]
enum State {
    #[default]
    Idle,
    Checking(Receiver<Check>),
    Current,
    Pending(Pending),
    Failed(String),
}

pub struct Updater {
    repo: &'static str,
    dir: PathBuf,
    disabled: PathBuf,
    state: State,
}

impl Updater {
    pub fn configured() -> Option<Self> {
        let repo = option_env!("MITHRILZIP_RELEASE_REPOSITORY").filter(|repo| valid_repo(repo))?;
        let dir = installation()?;
        let disabled = dir.join("updates-disabled");
        Some(Self {
            repo,
            dir,
            disabled,
            state: State::Idle,
        })
    }

    fn check(&mut self, ctx: &egui::Context) {
        let repo = self.repo;
        let ctx = ctx.clone();
        let (tx, rx) = mpsc::channel();
        self.state = State::Checking(rx);
        thread::spawn(move || {
            let _ = tx.send(fetch(repo));
            ctx.request_repaint();
        });
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, lang: Lang, style: ButtonStyle) {
        let t = |pt, en, es| lang.text(pt, en, es);
        let active = !self.disabled.exists();
        if active && matches!(self.state, State::Idle) {
            self.check(ctx);
        }
        if let State::Checking(rx) = &self.state {
            match rx.try_recv() {
                Ok(Ok(Some(update))) => self.state = State::Pending(update),
                Ok(Ok(None)) => self.state = State::Current,
                Ok(Err(err)) => self.state = State::Failed(err),
                Err(TryRecvError::Disconnected) => {
                    self.state = State::Failed("Update worker disconnected".into())
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        let label = if active && matches!(self.state, State::Pending(_)) {
            t("Atualização pronta", "Update ready", "Actualización lista")
        } else {
            t("Atualizações", "Updates", "Actualizaciones")
        };
        let button = chrome::action(ui, Icon::Update, label, true, style);
        if matches!(style, ButtonStyle::Compact)
            && active
            && matches!(self.state, State::Pending(_))
        {
            ui.painter().circle_filled(
                button.rect.right_top() + egui::vec2(-5.0, 5.0),
                2.5,
                ui.visuals().hyperlink_color,
            );
        }
        egui::Popup::menu(&button)
            .frame(chrome::surface_frame(ui))
            .show(|ui| {
                ui.label(format!("MithrilZip {}", env!("CARGO_PKG_VERSION")));
                let mut enable = active;
                if ui
                    .checkbox(
                        &mut enable,
                        t(
                            "Atualizar ao fechar",
                            "Update on exit",
                            "Actualizar al cerrar",
                        ),
                    )
                    .changed()
                {
                    let result = if enable {
                        fs::remove_file(&self.disabled)
                    } else {
                        fs::write(&self.disabled, b"")
                    };
                    self.state = result
                        .err()
                        .map_or(State::Idle, |e| State::Failed(e.to_string()));
                }
                if ui
                    .add_enabled(
                        active && !matches!(self.state, State::Checking(_)),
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
                    State::Pending(pending) => {
                        ui.label(format!(
                            "{} {}",
                            t(
                                "Ao fechar, instala",
                                "Will install on exit",
                                "Instalará al cerrar"
                            ),
                            pending.candidate.version
                        ));
                    }
                    State::Failed(err) => {
                        ui.label(t(
                            "Falha na verificação",
                            "Check failed",
                            "Error de comprobación",
                        ))
                        .on_hover_text(err);
                    }
                    _ => {}
                }
            });
    }

    pub fn apply_on_exit(&mut self) {
        if self.disabled.exists() {
            return;
        }
        let State::Pending(pending) = std::mem::take(&mut self.state) else {
            return;
        };
        let path = pending.files.path().join(SETUP);
        if File::open(&path)
            .and_then(|file| verify_stream(file, io::sink(), &pending.candidate))
            .is_err()
        {
            return;
        }
        let mut dir = std::ffi::OsString::from("/DIR=");
        dir.push(&self.dir);
        let result = Command::new(path)
            .creation_flags(0x0800_0000)
            .args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/LOG"])
            .arg(dir)
            .arg(format!("/MITHRILZIPWAIT={}", process::id()))
            .spawn();
        if result.is_ok() {
            let _saved_until_setup_exits = pending.files.keep();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
