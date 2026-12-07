use crate::i18n::Lang;
use mithrilzip::archive::{Error, Result};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

#[cfg(any(windows, test))]
pub const APP_NAME: &str = "MithrilZip";
#[cfg(windows)]
pub const CAPABILITIES_KEY: &str = r"Software\MithrilZip\Capabilities";
#[cfg(windows)]
pub const CAPABILITIES_FILE_ASSOC_KEY: &str = r"Software\MithrilZip\Capabilities\FileAssociations";
#[cfg(windows)]
pub const REGISTERED_APPLICATIONS_KEY: &str = r"Software\RegisteredApplications";
#[cfg(windows)]
pub const APPLICATION_KEY: &str = r"Software\Classes\Applications\MithrilZip.exe";
#[cfg(windows)]
pub const APPLICATION_SUPPORTED_TYPES_KEY: &str =
    r"Software\Classes\Applications\MithrilZip.exe\SupportedTypes";
#[cfg(any(target_os = "linux", test))]
pub const LINUX_DESKTOP_ID: &str = "mithrilzip.desktop";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum FormatGroup {
    Primary,
    Unix,
    Other,
}

impl FormatGroup {
    pub const ALL: [Self; 3] = [Self::Primary, Self::Unix, Self::Other];

    pub fn label(self, lang: Lang) -> &'static str {
        match self {
            Self::Primary => lang.assoc_group_primary(),
            Self::Unix => lang.assoc_group_unix(),
            Self::Other => lang.assoc_group_other(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssociationStatus {
    Default,
    #[cfg_attr(not(windows), allow(dead_code))]
    Registered,
    Unassociated,
    UnsupportedPlatform,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FormatSpec {
    pub extension: &'static str,
    #[cfg(any(windows, test))]
    pub id: &'static str,
    #[cfg(any(windows, test))]
    pub label: &'static str,
    #[cfg(any(windows, test))]
    pub prog_id: &'static str,
    #[cfg(any(target_os = "linux", test))]
    pub mime_types: &'static [&'static str],
    pub group: FormatGroup,
    pub most_used: bool,
}

/// Canonical per-user archive format catalog matching `scripts/Menu-Explorer.ps1`,
/// `integration/linux/mithrilzip.desktop`, and `fs_browser::is_archive_path`.
pub const FORMAT_SPECS: &[FormatSpec] = &[
    FormatSpec {
        extension: ".zip",
        #[cfg(any(windows, test))]
        id: "Zip",
        #[cfg(any(windows, test))]
        label: "ZIP",
        #[cfg(any(windows, test))]
        prog_id: "MithrilZip.Zip",
        #[cfg(any(target_os = "linux", test))]
        mime_types: &["application/zip"],
        group: FormatGroup::Primary,
        most_used: true,
    },
    FormatSpec {
        extension: ".rar",
        #[cfg(any(windows, test))]
        id: "Rar",
        #[cfg(any(windows, test))]
        label: "RAR",
        #[cfg(any(windows, test))]
        prog_id: "MithrilZip.Rar",
        #[cfg(any(target_os = "linux", test))]
        mime_types: &["application/vnd.rar", "application/x-rar"],
        group: FormatGroup::Primary,
        most_used: true,
    },
    FormatSpec {
        extension: ".7z",
        #[cfg(any(windows, test))]
        id: "7z",
        #[cfg(any(windows, test))]
        label: "7Z",
        #[cfg(any(windows, test))]
        prog_id: "MithrilZip.7z",
        #[cfg(any(target_os = "linux", test))]
        mime_types: &["application/x-7z-compressed"],
        group: FormatGroup::Primary,
        most_used: true,
    },
    FormatSpec {
        extension: ".tar",
        #[cfg(any(windows, test))]
        id: "Tar",
        #[cfg(any(windows, test))]
        label: "TAR",
        #[cfg(any(windows, test))]
        prog_id: "MithrilZip.Tar",
        #[cfg(any(target_os = "linux", test))]
        mime_types: &["application/x-tar"],
        group: FormatGroup::Unix,
        most_used: false,
    },
    FormatSpec {
        extension: ".gz",
        #[cfg(any(windows, test))]
        id: "Gzip",
        #[cfg(any(windows, test))]
        label: "GZ",
        #[cfg(any(windows, test))]
        prog_id: "MithrilZip.Gzip",
        #[cfg(any(target_os = "linux", test))]
        mime_types: &["application/gzip"],
        group: FormatGroup::Unix,
        most_used: false,
    },
    FormatSpec {
        extension: ".gzip",
        #[cfg(any(windows, test))]
        id: "Gzip",
        #[cfg(any(windows, test))]
        label: "GZ",
        #[cfg(any(windows, test))]
        prog_id: "MithrilZip.Gzip",
        #[cfg(any(target_os = "linux", test))]
        mime_types: &["application/gzip"],
        group: FormatGroup::Unix,
        most_used: false,
    },
    FormatSpec {
        extension: ".tgz",
        #[cfg(any(windows, test))]
        id: "Gzip",
        #[cfg(any(windows, test))]
        label: "GZ",
        #[cfg(any(windows, test))]
        prog_id: "MithrilZip.Gzip",
        #[cfg(any(target_os = "linux", test))]
        mime_types: &["application/x-compressed-tar"],
        group: FormatGroup::Unix,
        most_used: false,
    },
    FormatSpec {
        extension: ".bz2",
        #[cfg(any(windows, test))]
        id: "Bzip2",
        #[cfg(any(windows, test))]
        label: "BZ2",
        #[cfg(any(windows, test))]
        prog_id: "MithrilZip.Bzip2",
        #[cfg(any(target_os = "linux", test))]
        mime_types: &["application/x-bzip2", "application/x-bzip"],
        group: FormatGroup::Unix,
        most_used: false,
    },
    FormatSpec {
        extension: ".tbz",
        #[cfg(any(windows, test))]
        id: "Bzip2",
        #[cfg(any(windows, test))]
        label: "BZ2",
        #[cfg(any(windows, test))]
        prog_id: "MithrilZip.Bzip2",
        #[cfg(any(target_os = "linux", test))]
        mime_types: &[
            "application/x-bzip-compressed-tar",
            "application/x-bzip2-compressed-tar",
        ],
        group: FormatGroup::Unix,
        most_used: false,
    },
    FormatSpec {
        extension: ".tbz2",
        #[cfg(any(windows, test))]
        id: "Bzip2",
        #[cfg(any(windows, test))]
        label: "BZ2",
        #[cfg(any(windows, test))]
        prog_id: "MithrilZip.Bzip2",
        #[cfg(any(target_os = "linux", test))]
        mime_types: &[
            "application/x-bzip-compressed-tar",
            "application/x-bzip2-compressed-tar",
        ],
        group: FormatGroup::Unix,
        most_used: false,
    },
    FormatSpec {
        extension: ".xz",
        #[cfg(any(windows, test))]
        id: "Xz",
        #[cfg(any(windows, test))]
        label: "XZ",
        #[cfg(any(windows, test))]
        prog_id: "MithrilZip.Xz",
        #[cfg(any(target_os = "linux", test))]
        mime_types: &["application/x-xz"],
        group: FormatGroup::Unix,
        most_used: false,
    },
    FormatSpec {
        extension: ".txz",
        #[cfg(any(windows, test))]
        id: "Xz",
        #[cfg(any(windows, test))]
        label: "XZ",
        #[cfg(any(windows, test))]
        prog_id: "MithrilZip.Xz",
        #[cfg(any(target_os = "linux", test))]
        mime_types: &["application/x-xz-compressed-tar"],
        group: FormatGroup::Unix,
        most_used: false,
    },
    FormatSpec {
        extension: ".zst",
        #[cfg(any(windows, test))]
        id: "Zstd",
        #[cfg(any(windows, test))]
        label: "ZST",
        #[cfg(any(windows, test))]
        prog_id: "MithrilZip.Zstd",
        #[cfg(any(target_os = "linux", test))]
        mime_types: &["application/zstd"],
        group: FormatGroup::Unix,
        most_used: false,
    },
    FormatSpec {
        extension: ".tzst",
        #[cfg(any(windows, test))]
        id: "Zstd",
        #[cfg(any(windows, test))]
        label: "ZST",
        #[cfg(any(windows, test))]
        prog_id: "MithrilZip.Zstd",
        #[cfg(any(target_os = "linux", test))]
        mime_types: &["application/x-zstd-compressed-tar"],
        group: FormatGroup::Unix,
        most_used: false,
    },
    FormatSpec {
        extension: ".zipx",
        #[cfg(any(windows, test))]
        id: "Zipx",
        #[cfg(any(windows, test))]
        label: "ZIPX",
        #[cfg(any(windows, test))]
        prog_id: "MithrilZip.Zipx",
        #[cfg(any(target_os = "linux", test))]
        mime_types: &["application/x-zipx"],
        group: FormatGroup::Other,
        most_used: false,
    },
    FormatSpec {
        extension: ".cab",
        #[cfg(any(windows, test))]
        id: "Cab",
        #[cfg(any(windows, test))]
        label: "CAB",
        #[cfg(any(windows, test))]
        prog_id: "MithrilZip.Cab",
        #[cfg(any(target_os = "linux", test))]
        mime_types: &["application/vnd.ms-cab-compressed"],
        group: FormatGroup::Other,
        most_used: false,
    },
    FormatSpec {
        extension: ".iso",
        #[cfg(any(windows, test))]
        id: "Iso",
        #[cfg(any(windows, test))]
        label: "ISO",
        #[cfg(any(windows, test))]
        prog_id: "MithrilZip.Iso",
        #[cfg(any(target_os = "linux", test))]
        mime_types: &["application/x-iso9660-image"],
        group: FormatGroup::Other,
        most_used: false,
    },
    FormatSpec {
        extension: ".wim",
        #[cfg(any(windows, test))]
        id: "Wim",
        #[cfg(any(windows, test))]
        label: "WIM",
        #[cfg(any(windows, test))]
        prog_id: "MithrilZip.Wim",
        #[cfg(any(target_os = "linux", test))]
        mime_types: &["application/x-ms-wim"],
        group: FormatGroup::Other,
        most_used: false,
    },
    FormatSpec {
        extension: ".esd",
        #[cfg(any(windows, test))]
        id: "Esd",
        #[cfg(any(windows, test))]
        label: "ESD",
        #[cfg(any(windows, test))]
        prog_id: "MithrilZip.Esd",
        #[cfg(any(target_os = "linux", test))]
        mime_types: &["application/x-ms-esd"],
        group: FormatGroup::Other,
        most_used: false,
    },
    FormatSpec {
        extension: ".lzh",
        #[cfg(any(windows, test))]
        id: "Lzh",
        #[cfg(any(windows, test))]
        label: "LZH",
        #[cfg(any(windows, test))]
        prog_id: "MithrilZip.Lzh",
        #[cfg(any(target_os = "linux", test))]
        mime_types: &["application/x-lzh-compressed"],
        group: FormatGroup::Other,
        most_used: false,
    },
    FormatSpec {
        extension: ".arj",
        #[cfg(any(windows, test))]
        id: "Arj",
        #[cfg(any(windows, test))]
        label: "ARJ",
        #[cfg(any(windows, test))]
        prog_id: "MithrilZip.Arj",
        #[cfg(any(target_os = "linux", test))]
        mime_types: &["application/x-arj"],
        group: FormatGroup::Other,
        most_used: false,
    },
    FormatSpec {
        extension: ".rpm",
        #[cfg(any(windows, test))]
        id: "Rpm",
        #[cfg(any(windows, test))]
        label: "RPM",
        #[cfg(any(windows, test))]
        prog_id: "MithrilZip.Rpm",
        #[cfg(any(target_os = "linux", test))]
        mime_types: &["application/x-rpm"],
        group: FormatGroup::Other,
        most_used: false,
    },
    FormatSpec {
        extension: ".deb",
        #[cfg(any(windows, test))]
        id: "Deb",
        #[cfg(any(windows, test))]
        label: "DEB",
        #[cfg(any(windows, test))]
        prog_id: "MithrilZip.Deb",
        #[cfg(any(target_os = "linux", test))]
        mime_types: &["application/vnd.debian.binary-package"],
        group: FormatGroup::Other,
        most_used: false,
    },
    FormatSpec {
        extension: ".dmg",
        #[cfg(any(windows, test))]
        id: "Dmg",
        #[cfg(any(windows, test))]
        label: "DMG",
        #[cfg(any(windows, test))]
        prog_id: "MithrilZip.Dmg",
        #[cfg(any(target_os = "linux", test))]
        mime_types: &["application/x-apple-diskimage"],
        group: FormatGroup::Other,
        most_used: false,
    },
    FormatSpec {
        extension: ".vhd",
        #[cfg(any(windows, test))]
        id: "Vhd",
        #[cfg(any(windows, test))]
        label: "VHD",
        #[cfg(any(windows, test))]
        prog_id: "MithrilZip.Vhd",
        #[cfg(any(target_os = "linux", test))]
        mime_types: &["application/x-vhd-disk"],
        group: FormatGroup::Other,
        most_used: false,
    },
    FormatSpec {
        extension: ".vhdx",
        #[cfg(any(windows, test))]
        id: "Vhdx",
        #[cfg(any(windows, test))]
        label: "VHDX",
        #[cfg(any(windows, test))]
        prog_id: "MithrilZip.Vhdx",
        #[cfg(any(target_os = "linux", test))]
        mime_types: &["application/x-vhdx-disk"],
        group: FormatGroup::Other,
        most_used: false,
    },
    FormatSpec {
        extension: ".vmdk",
        #[cfg(any(windows, test))]
        id: "Vmdk",
        #[cfg(any(windows, test))]
        label: "VMDK",
        #[cfg(any(windows, test))]
        prog_id: "MithrilZip.Vmdk",
        #[cfg(any(target_os = "linux", test))]
        mime_types: &["application/x-vmdk-disk"],
        group: FormatGroup::Other,
        most_used: false,
    },
    FormatSpec {
        extension: ".squashfs",
        #[cfg(any(windows, test))]
        id: "Squashfs",
        #[cfg(any(windows, test))]
        label: "SQFS",
        #[cfg(any(windows, test))]
        prog_id: "MithrilZip.Squashfs",
        #[cfg(any(target_os = "linux", test))]
        mime_types: &["application/vnd.squashfs"],
        group: FormatGroup::Other,
        most_used: false,
    },
    FormatSpec {
        extension: ".001",
        #[cfg(any(windows, test))]
        id: "Split",
        #[cfg(any(windows, test))]
        label: "001",
        #[cfg(any(windows, test))]
        prog_id: "MithrilZip.Split",
        #[cfg(any(target_os = "linux", test))]
        mime_types: &["application/x-archive-split"],
        group: FormatGroup::Other,
        most_used: false,
    },
];

pub fn normalize_extension(raw: &str) -> Option<String> {
    let trimmed = raw.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
    if trimmed.is_empty() {
        return None;
    }
    let body = trimmed.strip_prefix('.').unwrap_or(trimmed);
    if body.is_empty() || body.len() > 24 || !body.bytes().all(|byte| byte.is_ascii_alphanumeric())
    {
        return None;
    }
    Some(format!(".{}", body.to_ascii_lowercase()))
}

#[cfg(test)]
pub fn spec_for_extension(extension: &str) -> Option<&'static FormatSpec> {
    let normalized = normalize_extension(extension)?;
    FORMAT_SPECS
        .iter()
        .find(|spec| spec.extension == normalized)
}

#[cfg(any(windows, test))]
pub fn open_command_for(executable: &Path) -> String {
    format!("\"{}\" -- \"%1\"", executable.display())
}

#[cfg(windows)]
pub fn app_icon_location(executable: &Path) -> String {
    if let Some(dir) = executable.parent() {
        let icon = dir.join("mithrilzip.ico");
        if icon.is_file() {
            return format!("{},0", icon.display());
        }
    }
    format!("{},0", executable.display())
}

#[cfg(any(windows, test))]
pub fn icon_location_for(spec: &FormatSpec, executable: &Path) -> String {
    if let Some(dir) = executable.parent() {
        let relative = if spec.id == "Rar" {
            PathBuf::from("mithrilzip-rar.ico")
        } else {
            PathBuf::from("icons").join(format!("{}.ico", spec.id.to_ascii_lowercase()))
        };
        let candidate = dir.join(relative);
        if candidate.is_file() {
            return format!("{},0", candidate.display());
        }
        let app_ico = dir.join("mithrilzip.ico");
        if app_ico.is_file() {
            return format!("{},0", app_ico.display());
        }
    }
    format!("{},0", executable.display())
}

#[cfg(any(windows, test))]
pub fn prog_id_description(spec: &FormatSpec) -> String {
    format!("{} ({APP_NAME})", spec.label)
}

pub fn most_used_extensions() -> BTreeSet<String> {
    FORMAT_SPECS
        .iter()
        .filter(|spec| spec.most_used)
        .map(|spec| spec.extension.to_owned())
        .collect()
}

pub fn all_extensions() -> BTreeSet<String> {
    FORMAT_SPECS
        .iter()
        .map(|spec| spec.extension.to_owned())
        .collect()
}

#[cfg(any(windows, test))]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct EffectiveProbe {
    pub com_current_prog_id: Option<String>,
    pub assoc_prog_id: Option<String>,
    pub assoc_executable: Option<String>,
    pub user_choice_prog_id: Option<String>,
    pub registered_in_hkcu: bool,
}

#[cfg(any(windows, test))]
pub(crate) fn is_mithrilzip_prog_id(prog_id: &str, spec: &FormatSpec) -> bool {
    let trimmed = prog_id.trim();
    trimmed.eq_ignore_ascii_case(spec.prog_id)
        || trimmed.to_ascii_lowercase().starts_with("mithrilzip.")
}

#[cfg(any(windows, test))]
pub(crate) fn is_mithrilzip_executable(path: &str) -> bool {
    let trimmed = path.trim().trim_matches('"');
    trimmed
        .rsplit(['\\', '/'])
        .next()
        .is_some_and(|name| name.eq_ignore_ascii_case("mithrilzip.exe"))
}

#[cfg(any(windows, test))]
pub(crate) fn classify_extension_status(
    spec: &FormatSpec,
    probe: &EffectiveProbe,
) -> AssociationStatus {
    // Explicit UserChoice / UserChoiceLatest owned by another app always wins over HKCU\Classes.
    if let Some(uc) = probe.user_choice_prog_id.as_deref()
        && !uc.trim().is_empty()
        && !is_mithrilzip_prog_id(uc, spec)
    {
        return if probe.registered_in_hkcu {
            AssociationStatus::Registered
        } else {
            AssociationStatus::Unassociated
        };
    }

    let mut observed_effective = false;
    let mut all_effective_match = true;

    if let Some(exe) = probe.assoc_executable.as_deref()
        && !exe.trim().is_empty()
    {
        observed_effective = true;
        if !is_mithrilzip_executable(exe) {
            all_effective_match = false;
        }
    }
    if let Some(prog) = probe.assoc_prog_id.as_deref()
        && !prog.trim().is_empty()
    {
        observed_effective = true;
        if !is_mithrilzip_prog_id(prog, spec) {
            all_effective_match = false;
        }
    }
    if let Some(com_prog) = probe.com_current_prog_id.as_deref()
        && !com_prog.trim().is_empty()
    {
        observed_effective = true;
        if !is_mithrilzip_prog_id(com_prog, spec) {
            all_effective_match = false;
        }
    }

    if observed_effective && all_effective_match {
        return AssociationStatus::Default;
    }
    if !observed_effective
        && probe
            .user_choice_prog_id
            .as_deref()
            .is_some_and(|uc| is_mithrilzip_prog_id(uc, spec))
    {
        return AssociationStatus::Default;
    }

    if probe.registered_in_hkcu {
        AssociationStatus::Registered
    } else {
        AssociationStatus::Unassociated
    }
}

#[cfg(any(target_os = "linux", test))]
pub(crate) fn all_linux_mime_types() -> Vec<&'static str> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for spec in FORMAT_SPECS {
        for &mime in spec.mime_types {
            if seen.insert(mime) {
                out.push(mime);
            }
        }
    }
    out
}

#[cfg(any(target_os = "linux", test))]
pub(crate) fn escape_desktop_exec_arg(exe: &Path) -> String {
    let raw = exe.to_string_lossy();
    let needs_quotes = raw.is_empty()
        || raw.chars().any(|c| {
            c.is_whitespace()
                || matches!(
                    c,
                    '"' | '\''
                        | '\\'
                        | '`'
                        | '$'
                        | '>'
                        | '<'
                        | '~'
                        | '|'
                        | '&'
                        | ';'
                        | '*'
                        | '?'
                        | '#'
                        | '('
                        | ')'
                )
        });
    if !needs_quotes {
        return raw.into_owned();
    }
    let mut escaped = String::with_capacity(raw.len() + 4);
    escaped.push('"');
    for ch in raw.chars() {
        if matches!(ch, '"' | '\\' | '`' | '$') {
            escaped.push('\\');
        }
        escaped.push(ch);
    }
    escaped.push('"');
    escaped
}

#[cfg(any(target_os = "linux", test))]
pub(crate) fn render_linux_desktop_entry(executable: &Path) -> String {
    let exec = escape_desktop_exec_arg(executable);
    let mimes = all_linux_mime_types().join(";");
    format!(
        "[Desktop Entry]\n\
         Version=1.0\n\
         Type=Application\n\
         Name=MithrilZip\n\
         GenericName=Archive Manager\n\
         GenericName[pt_BR]=Gerenciador de Arquivos Compactados\n\
         GenericName[es]=Gestor de Archivos Comprimidos\n\
         Comment=Fast archive manager with selective extraction and copy-paste\n\
         Comment[pt_BR]=Gerenciador rápido de arquivos compactados com extração seletiva e copiar/colar\n\
         Comment[es]=Gestor rápido de archivos comprimidos con extracción selectiva y copiar/pegar\n\
         Exec={exec} %F\n\
         Icon=mithrilzip\n\
         Terminal=false\n\
         Categories=Utility;Archiving;Compression;\n\
         Keywords=zip;rar;7z;tar;archive;extract;compress;\n\
         StartupWMClass=mithrilzip\n\
         MimeType={mimes};\n"
    )
}

#[cfg(any(target_os = "linux", test))]
pub(crate) fn render_dolphin_service_menu(executable: &Path) -> String {
    let template = include_str!("../integration/linux/mithrilzip-dolphin.desktop");
    let exec = escape_desktop_exec_arg(executable);
    template.replace("Exec=mithrilzip ", &format!("Exec={exec} "))
}

#[cfg(any(target_os = "linux", test))]
pub(crate) fn render_dolphin_compress_service_menu(executable: &Path) -> String {
    let template = include_str!("../integration/linux/mithrilzip-dolphin-compress.desktop");
    let exec = escape_desktop_exec_arg(executable);
    template.replace("Exec=mithrilzip ", &format!("Exec={exec} "))
}

#[cfg(any(target_os = "linux", test))]
pub(crate) fn resolve_linux_desktop_executable(
    appimage: Option<std::ffi::OsString>,
    current_exe: std::io::Result<PathBuf>,
) -> Result<PathBuf> {
    // Inside an AppImage, current_exe() points into an ephemeral /tmp/.mount_* directory.
    if let Some(raw) = appimage
        && !raw.is_empty()
    {
        let path = PathBuf::from(raw);
        if path.starts_with("/") {
            return Ok(path);
        }
    }
    current_exe.map_err(|err| Error::new(format!("Could not locate MithrilZip binary: {err}")))
}

#[cfg(any(target_os = "linux", test))]
pub(crate) fn is_mithrilzip_desktop_id(id: &str) -> bool {
    id.trim().eq_ignore_ascii_case(LINUX_DESKTOP_ID)
}

#[cfg(any(target_os = "linux", test))]
pub(crate) fn parse_mimeapps_default(contents: &str, mime: &str) -> Option<String> {
    let mut in_defaults = false;
    for raw_line in contents.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_defaults = line == "[Default Applications]";
            continue;
        }
        if !in_defaults {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if key.trim() != mime {
            continue;
        }
        return value
            .split(';')
            .map(str::trim)
            .find(|entry| !entry.is_empty())
            .map(str::to_owned);
    }
    None
}

#[cfg(any(target_os = "linux", test))]
pub(crate) fn update_mimeapps_list(
    existing: &str,
    add_mimes: &BTreeSet<&str>,
    remove_mimes: &BTreeSet<&str>,
    desktop_id: &str,
) -> String {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Section {
        Other,
        DefaultApplications,
        AddedAssociations,
    }

    let mut out_lines: Vec<String> = Vec::new();
    let mut section = Section::Other;
    let mut saw_defaults = false;
    let mut written_adds: BTreeSet<String> = BTreeSet::new();

    let flush_missing_adds = |out: &mut Vec<String>, written: &mut BTreeSet<String>| {
        for &mime in add_mimes {
            if !written.contains(mime) {
                out.push(format!("{mime}={desktop_id};"));
                written.insert(mime.to_owned());
            }
        }
    };

    for raw_line in existing.lines() {
        let trimmed = raw_line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            if section == Section::DefaultApplications {
                flush_missing_adds(&mut out_lines, &mut written_adds);
            }
            section = match trimmed {
                "[Default Applications]" => {
                    saw_defaults = true;
                    Section::DefaultApplications
                }
                "[Added Associations]" => Section::AddedAssociations,
                _ => Section::Other,
            };
            out_lines.push(raw_line.to_owned());
            continue;
        }

        if let Some((key_raw, val_raw)) = raw_line.split_once('=')
            && !trimmed.starts_with('#')
        {
            let key = key_raw.trim();
            match section {
                Section::DefaultApplications => {
                    if add_mimes.contains(key) {
                        let mut handlers = vec![desktop_id.to_owned()];
                        for item in val_raw.split(';').map(str::trim).filter(|s| !s.is_empty()) {
                            if !item.eq_ignore_ascii_case(desktop_id)
                                && !handlers.iter().any(|h| h.eq_ignore_ascii_case(item))
                            {
                                handlers.push(item.to_owned());
                            }
                        }
                        out_lines.push(format!("{key}={};", handlers.join(";")));
                        written_adds.insert(key.to_owned());
                        continue;
                    }
                    if remove_mimes.contains(key) {
                        let items: Vec<&str> = val_raw
                            .split(';')
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .collect();
                        if !items
                            .iter()
                            .any(|item| item.eq_ignore_ascii_case(desktop_id))
                        {
                            out_lines.push(raw_line.to_owned());
                            continue;
                        }
                        let remaining: Vec<&str> = items
                            .into_iter()
                            .filter(|item| !item.eq_ignore_ascii_case(desktop_id))
                            .collect();
                        if !remaining.is_empty() {
                            out_lines.push(format!("{key}={};", remaining.join(";")));
                        }
                        continue;
                    }
                }
                Section::AddedAssociations => {
                    if remove_mimes.contains(key) {
                        let items: Vec<&str> = val_raw
                            .split(';')
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .collect();
                        if !items
                            .iter()
                            .any(|item| item.eq_ignore_ascii_case(desktop_id))
                        {
                            out_lines.push(raw_line.to_owned());
                            continue;
                        }
                        let remaining: Vec<&str> = items
                            .into_iter()
                            .filter(|item| !item.eq_ignore_ascii_case(desktop_id))
                            .collect();
                        if !remaining.is_empty() {
                            out_lines.push(format!("{key}={};", remaining.join(";")));
                        }
                        continue;
                    }
                }
                Section::Other => {}
            }
        }

        out_lines.push(raw_line.to_owned());
    }

    if section == Section::DefaultApplications {
        flush_missing_adds(&mut out_lines, &mut written_adds);
    }
    if !saw_defaults && !add_mimes.is_empty() {
        if !out_lines.is_empty() && !out_lines.last().is_some_and(String::is_empty) {
            out_lines.push(String::new());
        }
        out_lines.push("[Default Applications]".to_owned());
        flush_missing_adds(&mut out_lines, &mut written_adds);
    }

    if out_lines.is_empty() {
        String::new()
    } else {
        format!("{}\n", out_lines.join("\n"))
    }
}

#[derive(Clone, Debug)]
pub struct ApplyReport {
    pub statuses: Vec<(&'static str, AssociationStatus)>,
    pub needs_windows_confirm: Vec<&'static str>,
}

pub fn is_supported_platform() -> bool {
    cfg!(any(windows, target_os = "linux"))
}

pub fn query_statuses() -> Result<Vec<(&'static str, AssociationStatus)>> {
    #[cfg(windows)]
    {
        win::query_statuses()
    }
    #[cfg(target_os = "linux")]
    {
        linux::query_statuses()
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        Ok(FORMAT_SPECS
            .iter()
            .map(|spec| (spec.extension, AssociationStatus::UnsupportedPlatform))
            .collect())
    }
}

pub fn apply_selections(selected: &BTreeSet<String>, lang: Lang) -> Result<ApplyReport> {
    #[cfg(windows)]
    {
        win::apply_selections(selected, lang)
    }
    #[cfg(target_os = "linux")]
    {
        linux::apply_selections(selected, lang)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (selected, lang);
        Err(Error::new(lang.assoc_unsupported_platform()))
    }
}

#[cfg(target_os = "linux")]
pub fn dolphin_kio_available() -> bool {
    linux::dolphin_kio_available()
}

#[cfg(target_os = "linux")]
pub fn dolphin_service_menu_installed() -> bool {
    linux::dolphin_service_menu_installed()
}

#[cfg(target_os = "linux")]
pub fn install_dolphin_service_menu() -> Result<PathBuf> {
    linux::install_dolphin_service_menu()
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::{
        Win32::{
            Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS},
            System::{
                Com::{
                    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance,
                    CoInitializeEx, CoTaskMemFree, CoUninitialize,
                },
                Registry::{
                    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ, REG_VALUE_TYPE,
                    RegCloseKey, RegCreateKeyW, RegDeleteTreeW, RegDeleteValueW, RegOpenKeyExW,
                    RegQueryValueExW, RegSetValueExW,
                },
            },
            UI::Shell::{
                AL_EFFECTIVE, ASSOCF_NONE, ASSOCSTR, ASSOCSTR_EXECUTABLE, ASSOCSTR_PROGID,
                AT_FILEEXTENSION, ApplicationAssociationRegistration, AssocQueryStringW,
                IApplicationAssociationRegistration, SHCNE_ASSOCCHANGED, SHCNF_IDLIST,
                SHChangeNotify,
            },
        },
        core::{PCWSTR, PWSTR},
    };

    fn to_wide(value: &str) -> Vec<u16> {
        OsStr::new(value).encode_wide().chain([0]).collect()
    }

    struct ComScope(bool);

    impl ComScope {
        fn enter() -> Self {
            let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            Self(hr.is_ok())
        }
    }

    impl Drop for ComScope {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    struct RegKey(HKEY);

    impl Drop for RegKey {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                unsafe {
                    let _ = RegCloseKey(self.0);
                }
            }
        }
    }

    fn open_key(subkey: &str, access: u32) -> Option<RegKey> {
        let wide = to_wide(subkey);
        let mut hkey = HKEY::default();
        let status = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(wide.as_ptr()),
                Some(0),
                windows::Win32::System::Registry::REG_SAM_FLAGS(access),
                &mut hkey,
            )
        };
        if status == ERROR_SUCCESS {
            Some(RegKey(hkey))
        } else {
            None
        }
    }

    fn create_key(subkey: &str) -> Result<RegKey> {
        let wide = to_wide(subkey);
        let mut hkey = HKEY::default();
        let status = unsafe { RegCreateKeyW(HKEY_CURRENT_USER, PCWSTR(wide.as_ptr()), &mut hkey) };
        if status == ERROR_SUCCESS {
            Ok(RegKey(hkey))
        } else {
            Err(Error::new(format!(
                "Registry create failed for {subkey} ({}).",
                status.0
            )))
        }
    }

    fn set_sz(key: &RegKey, name: Option<&str>, value: &str) -> Result<()> {
        let wide_name = name.map(to_wide);
        let wide_val = to_wide(value);
        let bytes = unsafe {
            std::slice::from_raw_parts(
                wide_val.as_ptr().cast::<u8>(),
                wide_val.len() * std::mem::size_of::<u16>(),
            )
        };
        let status = unsafe {
            RegSetValueExW(
                key.0,
                wide_name
                    .as_ref()
                    .map_or(PCWSTR::null(), |buf| PCWSTR(buf.as_ptr())),
                Some(0),
                REG_SZ,
                Some(bytes),
            )
        };
        if status == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(Error::new(format!("Registry write failed ({}).", status.0)))
        }
    }

    fn query_sz(subkey: &str, name: Option<&str>) -> Option<String> {
        let key = open_key(subkey, KEY_READ.0)?;
        let wide_name = name.map(to_wide);
        let name_ptr = wide_name
            .as_ref()
            .map_or(PCWSTR::null(), |buf| PCWSTR(buf.as_ptr()));
        let mut reg_type = REG_VALUE_TYPE::default();
        let mut byte_len = 0u32;
        let probe = unsafe {
            RegQueryValueExW(
                key.0,
                name_ptr,
                None,
                Some(&mut reg_type),
                None,
                Some(&mut byte_len),
            )
        };
        if probe != ERROR_SUCCESS || byte_len == 0 {
            return None;
        }
        let mut buf = vec![0u8; byte_len as usize];
        let read = unsafe {
            RegQueryValueExW(
                key.0,
                name_ptr,
                None,
                Some(&mut reg_type),
                Some(buf.as_mut_ptr()),
                Some(&mut byte_len),
            )
        };
        if read != ERROR_SUCCESS {
            return None;
        }
        let u16_len = (byte_len as usize) / 2;
        let (chunks, _) = buf[..u16_len * 2].as_chunks::<2>();
        let units: Vec<u16> = chunks
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .collect();
        let end = units.iter().position(|&c| c == 0).unwrap_or(units.len());
        Some(String::from_utf16_lossy(&units[..end]))
    }

    fn has_value(subkey: &str, name: &str) -> bool {
        let Some(key) = open_key(subkey, KEY_READ.0) else {
            return false;
        };
        let wide_name = to_wide(name);
        let status =
            unsafe { RegQueryValueExW(key.0, PCWSTR(wide_name.as_ptr()), None, None, None, None) };
        status == ERROR_SUCCESS
    }

    fn delete_value_if_present(subkey: &str, name: Option<&str>) {
        let Some(key) = open_key(subkey, KEY_WRITE.0) else {
            return;
        };
        let wide_name = name.map(to_wide);
        let status = unsafe {
            RegDeleteValueW(
                key.0,
                wide_name
                    .as_ref()
                    .map_or(PCWSTR::null(), |buf| PCWSTR(buf.as_ptr())),
            )
        };
        let _ = status == ERROR_SUCCESS || status == ERROR_FILE_NOT_FOUND;
    }

    fn delete_tree_if_present(subkey: &str) {
        let wide = to_wide(subkey);
        let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(wide.as_ptr())) };
    }

    fn pwstr_to_string_and_free(ptr: PWSTR) -> Option<String> {
        if ptr.is_null() {
            return None;
        }
        let text = unsafe { ptr.to_string().ok() };
        unsafe { CoTaskMemFree(Some(ptr.0.cast())) };
        text
    }

    fn create_registration_com() -> Option<IApplicationAssociationRegistration> {
        unsafe {
            CoCreateInstance(
                &ApplicationAssociationRegistration,
                None,
                CLSCTX_INPROC_SERVER,
            )
            .ok()
        }
    }

    fn query_user_choice_prog_id(extension: &str) -> Option<String> {
        // Windows 11 24H2+ stores protected per-user overrides in UserChoiceLatest\ProgId.
        query_sz(
            &format!(
                r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\{extension}\UserChoiceLatest\ProgId"
            ),
            Some("ProgId"),
        )
        .filter(|val| !val.trim().is_empty())
        .or_else(|| {
            query_sz(
                &format!(
                    r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\{extension}\UserChoice"
                ),
                Some("ProgId"),
            )
            .filter(|val| !val.trim().is_empty())
        })
    }

    fn assoc_query_string(extension: &str, kind: ASSOCSTR) -> Option<String> {
        let ext_wide = to_wide(extension);
        let mut len = 0u32;
        let _ = unsafe {
            AssocQueryStringW(
                ASSOCF_NONE,
                kind,
                PCWSTR(ext_wide.as_ptr()),
                PCWSTR::null(),
                None,
                &mut len,
            )
        };
        if len == 0 || len > 4096 {
            return None;
        }
        let mut buf = vec![0u16; len as usize];
        let hr = unsafe {
            AssocQueryStringW(
                ASSOCF_NONE,
                kind,
                PCWSTR(ext_wide.as_ptr()),
                PCWSTR::null(),
                Some(PWSTR(buf.as_mut_ptr())),
                &mut len,
            )
        };
        if hr.is_err() {
            return None;
        }
        let end = buf.iter().position(|&ch| ch == 0).unwrap_or(buf.len());
        let text = String::from_utf16_lossy(&buf[..end]).trim().to_owned();
        (!text.is_empty()).then_some(text)
    }

    fn query_extension_status(
        reg: Option<&IApplicationAssociationRegistration>,
        spec: &FormatSpec,
    ) -> AssociationStatus {
        let ext_wide = to_wide(spec.extension);
        let com_current_prog_id = reg.and_then(|iface| {
            let current = unsafe {
                iface.QueryCurrentDefault(PCWSTR(ext_wide.as_ptr()), AT_FILEEXTENSION, AL_EFFECTIVE)
            };
            current.ok().and_then(pwstr_to_string_and_free)
        });
        let assoc_prog_id = assoc_query_string(spec.extension, ASSOCSTR_PROGID);
        let assoc_executable = assoc_query_string(spec.extension, ASSOCSTR_EXECUTABLE);
        let user_choice_prog_id = query_user_choice_prog_id(spec.extension);

        let open_with_key = format!(r"Software\Classes\{}\OpenWithProgids", spec.extension);
        let cap_registered = query_sz(CAPABILITIES_FILE_ASSOC_KEY, Some(spec.extension))
            .is_some_and(|val| is_mithrilzip_prog_id(&val, spec));
        let open_with_registered = has_value(&open_with_key, spec.prog_id);
        let prog_exists =
            open_key(&format!(r"Software\Classes\{}", spec.prog_id), KEY_READ.0).is_some();

        let probe = EffectiveProbe {
            com_current_prog_id,
            assoc_prog_id,
            assoc_executable,
            user_choice_prog_id,
            registered_in_hkcu: prog_exists && (cap_registered || open_with_registered),
        };
        classify_extension_status(spec, &probe)
    }

    pub fn query_statuses() -> Result<Vec<(&'static str, AssociationStatus)>> {
        let _com = ComScope::enter();
        let reg = create_registration_com();
        Ok(FORMAT_SPECS
            .iter()
            .map(|spec| (spec.extension, query_extension_status(reg.as_ref(), spec)))
            .collect())
    }

    pub fn apply_selections(selected: &BTreeSet<String>, lang: Lang) -> Result<ApplyReport> {
        let _com = ComScope::enter();
        let exe = std::env::current_exe()
            .map_err(|err| Error::new(format!("Could not locate MithrilZip.exe: {err}")))?;
        let command = open_command_for(&exe);
        let app_icon = app_icon_location(&exe);
        let description = lang.text(
            "Gerenciador de arquivos compactados",
            "Archive manager",
            "Gestor de archivos comprimidos",
        );

        let normalized_selected: BTreeSet<String> = selected
            .iter()
            .filter_map(|ext| normalize_extension(ext))
            .collect();

        if !normalized_selected.is_empty() {
            let reg_apps = create_key(REGISTERED_APPLICATIONS_KEY)?;
            set_sz(&reg_apps, Some(APP_NAME), CAPABILITIES_KEY)?;

            let caps = create_key(CAPABILITIES_KEY)?;
            set_sz(&caps, Some("ApplicationName"), APP_NAME)?;
            set_sz(&caps, Some("ApplicationDescription"), description)?;
            set_sz(&caps, Some("ApplicationIcon"), &app_icon)?;
            let _ = create_key(CAPABILITIES_FILE_ASSOC_KEY)?;

            let app = create_key(APPLICATION_KEY)?;
            set_sz(&app, Some("FriendlyAppName"), APP_NAME)?;
            let app_icon_key = create_key(&format!(r"{APPLICATION_KEY}\DefaultIcon"))?;
            set_sz(&app_icon_key, None, &app_icon)?;
            let app_cmd = create_key(&format!(r"{APPLICATION_KEY}\shell\open\command"))?;
            set_sz(&app_cmd, None, &command)?;
            let _ = create_key(APPLICATION_SUPPORTED_TYPES_KEY)?;
        }

        let reg = create_registration_com();

        for spec in FORMAT_SPECS {
            let want = normalized_selected.contains(spec.extension);
            let ext_key = format!(r"Software\Classes\{}", spec.extension);
            let open_with_key = format!(r"{ext_key}\OpenWithProgids");
            let prog_key = format!(r"Software\Classes\{}", spec.prog_id);

            if want {
                let pk = create_key(&prog_key)?;
                set_sz(&pk, None, &prog_id_description(spec))?;
                let icon_k = create_key(&format!(r"{prog_key}\DefaultIcon"))?;
                set_sz(&icon_k, None, &icon_location_for(spec, &exe))?;
                let cmd_k = create_key(&format!(r"{prog_key}\shell\open\command"))?;
                set_sz(&cmd_k, None, &command)?;

                let ow = create_key(&open_with_key)?;
                set_sz(&ow, Some(spec.prog_id), "")?;

                let caps_fa = create_key(CAPABILITIES_FILE_ASSOC_KEY)?;
                set_sz(&caps_fa, Some(spec.extension), spec.prog_id)?;

                let supp = create_key(APPLICATION_SUPPORTED_TYPES_KEY)?;
                set_sz(&supp, Some(spec.extension), "")?;

                // Official COM registration (succeeds cleanly when Windows allows takeover).
                if let Some(iface) = &reg {
                    let app_wide = to_wide(APP_NAME);
                    let ext_wide = to_wide(spec.extension);
                    let _ = unsafe {
                        iface.SetAppAsDefault(
                            PCWSTR(app_wide.as_ptr()),
                            PCWSTR(ext_wide.as_ptr()),
                            AT_FILEEXTENSION,
                        )
                    };
                }

                // On uncontested extensions (no UserChoice/UserChoiceLatest and no conflicting HKCU ProgID),
                // set HKCU\Software\Classes\.ext (Default) so clean systems associate immediately.
                let user_choice_prog = query_user_choice_prog_id(spec.extension);
                let current_hkcu_default = query_sz(&ext_key, None);
                let uncontested_user_choice = user_choice_prog
                    .as_deref()
                    .is_none_or(|p| is_mithrilzip_prog_id(p, spec));
                let uncontested_hkcu = current_hkcu_default
                    .as_deref()
                    .is_none_or(|p| p.is_empty() || is_mithrilzip_prog_id(p, spec));
                if uncontested_user_choice && uncontested_hkcu {
                    let ek = create_key(&ext_key)?;
                    set_sz(&ek, None, spec.prog_id)?;
                }
            } else {
                delete_value_if_present(&open_with_key, Some(spec.prog_id));
                if query_sz(&ext_key, None)
                    .as_deref()
                    .is_some_and(|val| val == spec.prog_id || val.starts_with("MithrilZip."))
                {
                    delete_value_if_present(&ext_key, None);
                }
                delete_value_if_present(CAPABILITIES_FILE_ASSOC_KEY, Some(spec.extension));
                delete_value_if_present(APPLICATION_SUPPORTED_TYPES_KEY, Some(spec.extension));

                let prog_still_used = FORMAT_SPECS.iter().any(|other| {
                    other.prog_id == spec.prog_id && normalized_selected.contains(other.extension)
                });
                if !prog_still_used {
                    delete_tree_if_present(&prog_key);
                }
            }
        }

        if normalized_selected.is_empty() {
            delete_value_if_present(REGISTERED_APPLICATIONS_KEY, Some(APP_NAME));
            delete_tree_if_present(CAPABILITIES_KEY);
            delete_tree_if_present(APPLICATION_KEY);
        }

        unsafe {
            SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
        }

        let statuses = query_statuses()?;
        let needs_windows_confirm = statuses
            .iter()
            .filter_map(|(ext, status)| {
                if normalized_selected.contains(*ext) && *status != AssociationStatus::Default {
                    Some(*ext)
                } else {
                    None
                }
            })
            .collect();

        Ok(ApplyReport {
            statuses,
            needs_windows_confirm,
        })
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use std::{
        collections::HashMap,
        env, fs,
        os::unix::fs::PermissionsExt,
        process::{Command, Stdio},
        thread,
        time::{Duration, Instant},
    };

    const APP_ICON_PNG: &[u8] = include_bytes!("../assets/mithrilzip.png");
    const DOLPHIN_ARCHIVE_MENU: &str = "mithrilzip-dolphin.desktop";
    const DOLPHIN_COMPRESS_MENU: &str = "mithrilzip-dolphin-compress.desktop";

    fn desktop_executable() -> Result<PathBuf> {
        resolve_linux_desktop_executable(env::var_os("APPIMAGE"), env::current_exe())
    }

    fn xdg_config_home() -> Result<PathBuf> {
        if let Some(dir) = env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
            return Ok(PathBuf::from(dir));
        }
        let home = env::var_os("HOME")
            .filter(|v| !v.is_empty())
            .ok_or_else(|| Error::new("HOME is not set; cannot locate XDG config directory."))?;
        Ok(PathBuf::from(home).join(".config"))
    }

    fn xdg_data_home() -> Result<PathBuf> {
        if let Some(dir) = env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
            return Ok(PathBuf::from(dir));
        }
        let home = env::var_os("HOME")
            .filter(|v| !v.is_empty())
            .ok_or_else(|| Error::new("HOME is not set; cannot locate XDG data directory."))?;
        Ok(PathBuf::from(home).join(".local").join("share"))
    }

    fn desktop_prefixes() -> Vec<String> {
        env::var("XDG_CURRENT_DESKTOP")
            .ok()
            .map(|raw| {
                raw.split(':')
                    .map(|part| part.trim().to_ascii_lowercase())
                    .filter(|part| !part.is_empty())
                    .collect()
            })
            .unwrap_or_default()
    }

    fn mimeapps_search_paths() -> Vec<PathBuf> {
        let desktops = desktop_prefixes();
        let mut paths = Vec::new();
        let mut push_dir = |dir: PathBuf| {
            for desktop in &desktops {
                paths.push(dir.join(format!("{desktop}-mimeapps.list")));
            }
            paths.push(dir.join("mimeapps.list"));
        };

        if let Ok(config_home) = xdg_config_home() {
            push_dir(config_home);
        }
        let config_dirs = env::var("XDG_CONFIG_DIRS")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| "/etc/xdg".to_owned());
        for dir in config_dirs.split(':').filter(|d| !d.is_empty()) {
            push_dir(PathBuf::from(dir));
        }
        if let Ok(data_home) = xdg_data_home() {
            push_dir(data_home.join("applications"));
        }
        let data_dirs = env::var("XDG_DATA_DIRS")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| "/usr/local/share:/usr/share".to_owned());
        for dir in data_dirs.split(':').filter(|d| !d.is_empty()) {
            push_dir(PathBuf::from(dir).join("applications"));
        }
        paths
    }

    fn desktop_entry_exists() -> bool {
        if let Ok(data_home) = xdg_data_home()
            && data_home
                .join("applications")
                .join(LINUX_DESKTOP_ID)
                .is_file()
        {
            return true;
        }
        [
            Path::new("/usr/local/share/applications"),
            Path::new("/usr/share/applications"),
        ]
        .iter()
        .any(|dir| dir.join(LINUX_DESKTOP_ID).is_file())
    }

    fn run_command_bounded(program: &str, args: &[&str], timeout_ms: u64) -> Option<String> {
        let mut child = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    if !status.success() {
                        return None;
                    }
                    let output = child.wait_with_output().ok()?;
                    let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
                    return (!text.is_empty()).then_some(text);
                }
                Ok(None) => {
                    if Instant::now() >= deadline {
                        let _ = child.kill();
                        let _ = child.wait();
                        return None;
                    }
                    thread::sleep(Duration::from_millis(10));
                }
                Err(_) => return None,
            }
        }
    }

    fn query_xdg_mime_default(mime: &str) -> Option<String> {
        run_command_bounded("xdg-mime", &["query", "default", mime], 500)
    }

    fn write_atomic(path: &Path, bytes: &[u8], mode: Option<u32>) -> Result<()> {
        let parent = path
            .parent()
            .ok_or_else(|| Error::new("Invalid target path."))?;
        fs::create_dir_all(parent)?;
        let temp = parent.join(format!(
            ".{}.tmp.{}",
            path.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("mithrilzip"),
            std::process::id()
        ));
        fs::write(&temp, bytes)?;
        if let Some(mode) = mode {
            fs::set_permissions(&temp, fs::Permissions::from_mode(mode))?;
        }
        if let Err(err) = fs::rename(&temp, path) {
            let _ = fs::remove_file(&temp);
            return Err(err.into());
        }
        Ok(())
    }

    fn install_user_icon(data_home: &Path) -> Result<()> {
        let icon_path = data_home
            .join("icons")
            .join("hicolor")
            .join("256x256")
            .join("apps")
            .join("mithrilzip.png");
        write_atomic(&icon_path, APP_ICON_PNG, None)
    }

    fn run_quiet(program: &str, args: &[&str]) {
        let _ = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }

    fn refresh_desktop_caches(data_home: &Path) {
        let hicolor = data_home.join("icons").join("hicolor");
        if let Some(dir) = hicolor.to_str() {
            run_quiet("gtk-update-icon-cache", &["-f", "-t", dir]);
        }
        let apps_dir = data_home.join("applications");
        if let Some(dir) = apps_dir.to_str() {
            run_quiet("update-desktop-database", &[dir]);
        }
        if Command::new("kbuildsycoca6")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_err()
        {
            run_quiet("kbuildsycoca5", &[]);
        }
        if env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some() {
            run_quiet(
                "dbus-send",
                &[
                    "--session",
                    "--type=signal",
                    "/KIconLoader",
                    "org.kde.KIconLoader.iconChanged",
                    "int32:0",
                ],
            );
        }
    }

    pub fn query_statuses() -> Result<Vec<(&'static str, AssociationStatus)>> {
        let mimeapps_files: Vec<String> = mimeapps_search_paths()
            .into_iter()
            .filter_map(|path| fs::read_to_string(path).ok())
            .collect();
        let has_desktop = desktop_entry_exists();
        let mut cache: HashMap<&'static str, Option<String>> = HashMap::new();

        let mut statuses = Vec::with_capacity(FORMAT_SPECS.len());
        for spec in FORMAT_SPECS {
            let primary_mime = spec.mime_types[0];
            let default_handler = cache.entry(primary_mime).or_insert_with(|| {
                mimeapps_files
                    .iter()
                    .find_map(|contents| parse_mimeapps_default(contents, primary_mime))
                    .or_else(|| {
                        has_desktop
                            .then(|| query_xdg_mime_default(primary_mime))
                            .flatten()
                    })
            });
            let status = if default_handler
                .as_deref()
                .is_some_and(is_mithrilzip_desktop_id)
            {
                AssociationStatus::Default
            } else {
                AssociationStatus::Unassociated
            };
            statuses.push((spec.extension, status));
        }
        Ok(statuses)
    }

    pub fn apply_selections(selected: &BTreeSet<String>, _lang: Lang) -> Result<ApplyReport> {
        let exe = desktop_executable()?;
        let data_home = xdg_data_home()?;
        let config_home = xdg_config_home()?;
        let apps_dir = data_home.join("applications");

        install_user_icon(&data_home)?;
        let desktop_path = apps_dir.join(LINUX_DESKTOP_ID);
        write_atomic(
            &desktop_path,
            render_linux_desktop_entry(&exe).as_bytes(),
            None,
        )?;

        let normalized_selected: BTreeSet<String> = selected
            .iter()
            .filter_map(|ext| normalize_extension(ext))
            .collect();
        let mut wanted_mimes: BTreeSet<&'static str> = BTreeSet::new();
        for spec in FORMAT_SPECS {
            if normalized_selected.contains(spec.extension) {
                wanted_mimes.extend(spec.mime_types.iter().copied());
            }
        }
        let mut unwanted_mimes: BTreeSet<&'static str> = BTreeSet::new();
        for spec in FORMAT_SPECS {
            for &mime in spec.mime_types {
                if !wanted_mimes.contains(mime) {
                    unwanted_mimes.insert(mime);
                }
            }
        }

        let mut xdg_mime_applied = false;
        if !wanted_mimes.is_empty() {
            let mut cmd = Command::new("xdg-mime");
            cmd.args(["default", LINUX_DESKTOP_ID]);
            for &mime in &wanted_mimes {
                cmd.arg(mime);
            }
            xdg_mime_applied = cmd
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|status| status.success());
        }

        let mimeapps_path = config_home.join("mimeapps.list");
        let existing = fs::read_to_string(&mimeapps_path).unwrap_or_default();
        let fallback_adds = if xdg_mime_applied {
            BTreeSet::new()
        } else {
            wanted_mimes
        };
        if !fallback_adds.is_empty() || !unwanted_mimes.is_empty() {
            let updated =
                update_mimeapps_list(&existing, &fallback_adds, &unwanted_mimes, LINUX_DESKTOP_ID);
            if updated != existing && (!updated.is_empty() || mimeapps_path.exists()) {
                write_atomic(&mimeapps_path, updated.as_bytes(), None)?;
            }
        }

        // Best-effort refresh of user desktop, icon, and KDE Plasma caches.
        refresh_desktop_caches(&data_home);

        let statuses = query_statuses()?;
        Ok(ApplyReport {
            statuses,
            needs_windows_confirm: Vec::new(),
        })
    }

    pub fn dolphin_kio_available() -> bool {
        xdg_data_home().is_ok_and(|dir| dir.join("kio").is_dir())
            || desktop_prefixes().iter().any(|part| part.contains("kde"))
    }

    fn is_executable_file(path: &Path) -> bool {
        fs::metadata(path)
            .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
    }

    pub fn dolphin_service_menu_installed() -> bool {
        xdg_data_home().is_ok_and(|dir| {
            let menus = dir.join("kio").join("servicemenus");
            is_executable_file(&menus.join(DOLPHIN_ARCHIVE_MENU))
                && is_executable_file(&menus.join(DOLPHIN_COMPRESS_MENU))
        })
    }

    pub fn install_dolphin_service_menu() -> Result<PathBuf> {
        let exe = desktop_executable()?;
        let data_home = xdg_data_home()?;
        install_user_icon(&data_home)?;
        let menus = data_home.join("kio").join("servicemenus");
        let target = menus.join(DOLPHIN_ARCHIVE_MENU);
        // KDE Plasma 6 KIO requires user servicemenus to be executable (0755).
        write_atomic(
            &target,
            render_dolphin_service_menu(&exe).as_bytes(),
            Some(0o755),
        )?;
        write_atomic(
            &menus.join(DOLPHIN_COMPRESS_MENU),
            render_dolphin_compress_service_menu(&exe).as_bytes(),
            Some(0o755),
        )?;
        refresh_desktop_caches(&data_home);
        Ok(target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_extensions_safely() {
        assert_eq!(normalize_extension(".ZIP"), Some(".zip".into()));
        assert_eq!(normalize_extension("  rar "), Some(".rar".into()));
        assert_eq!(normalize_extension("\u{feff}.7Z"), Some(".7z".into()));
        assert_eq!(normalize_extension("001"), Some(".001".into()));

        for bad in [
            "", ".", "..zip", "zip/evil", r"a\b", ".tar\0", "*.zip", "a b",
        ] {
            assert_eq!(normalize_extension(bad), None, "{bad:?} should fail");
        }
    }

    #[test]
    fn catalog_has_unique_extensions_valid_prog_ids_and_presets() {
        let mut seen = BTreeSet::new();
        for spec in FORMAT_SPECS {
            assert!(
                seen.insert(spec.extension),
                "duplicate extension {}",
                spec.extension
            );
            assert!(spec.extension.starts_with('.'));
            assert!(spec.prog_id.starts_with("MithrilZip."));
            assert!(!spec.label.is_empty());
        }

        let most_used = most_used_extensions();
        assert_eq!(most_used.len(), 3);
        assert!(most_used.contains(".zip"));
        assert!(most_used.contains(".rar"));
        assert!(most_used.contains(".7z"));

        let all = all_extensions();
        assert_eq!(all.len(), FORMAT_SPECS.len());
        assert!(all.contains(".tar"));
        assert!(all.contains(".zst"));
        assert!(all.contains(".iso"));
        assert!(all.contains(".wim"));
        assert_eq!(spec_for_extension("ZIP").unwrap().prog_id, "MithrilZip.Zip");
        assert_eq!(
            spec_for_extension(".tar").unwrap().prog_id,
            "MithrilZip.Tar"
        );
    }

    #[test]
    fn generates_safe_open_command_and_fallback_icons() {
        let exe = PathBuf::from(r"C:\Program Files\MithrilZip\MithrilZip.exe");
        assert_eq!(
            open_command_for(&exe),
            r#""C:\Program Files\MithrilZip\MithrilZip.exe" -- "%1""#
        );
        let zip = spec_for_extension(".zip").unwrap();
        let icon = icon_location_for(zip, &exe);
        assert!(icon.ends_with(",0"));
        assert_eq!(prog_id_description(zip), "ZIP (MithrilZip)");
    }

    #[test]
    fn queries_association_statuses_without_panicking() {
        let statuses = query_statuses().unwrap();
        assert_eq!(statuses.len(), FORMAT_SPECS.len());
        #[cfg(target_os = "linux")]
        assert!(statuses.iter().all(|(_, s)| {
            matches!(
                s,
                AssociationStatus::Default | AssociationStatus::Unassociated
            )
        }));
        #[cfg(not(any(windows, target_os = "linux")))]
        assert!(
            statuses
                .iter()
                .all(|(_, s)| *s == AssociationStatus::UnsupportedPlatform)
        );
    }

    #[test]
    fn maps_linux_mime_types_and_renders_safe_desktop_entries() {
        for spec in FORMAT_SPECS {
            assert!(
                !spec.mime_types.is_empty(),
                "missing Linux MIME type for {}",
                spec.extension
            );
            for mime in spec.mime_types {
                assert!(
                    mime.contains('/') && !mime.contains(';'),
                    "invalid MIME type {mime:?}"
                );
            }
        }
        let all_mimes = all_linux_mime_types();
        assert!(all_mimes.contains(&"application/zip"));
        assert!(all_mimes.contains(&"application/x-7z-compressed"));
        assert!(all_mimes.contains(&"application/vnd.rar"));
        assert!(all_mimes.contains(&"application/x-zstd-compressed-tar"));

        assert_eq!(
            escape_desktop_exec_arg(Path::new("/usr/bin/mithrilzip")),
            "/usr/bin/mithrilzip"
        );
        assert_eq!(
            escape_desktop_exec_arg(Path::new("/home/alice/My Apps/mithrilzip")),
            "\"/home/alice/My Apps/mithrilzip\""
        );

        let desktop = render_linux_desktop_entry(Path::new("/opt/My Apps/mithrilzip"));
        assert!(desktop.contains("Name=MithrilZip\n"));
        assert!(desktop.contains("Exec=\"/opt/My Apps/mithrilzip\" %F\n"));
        assert!(desktop.contains("Icon=mithrilzip\n"));
        assert!(desktop.contains("StartupWMClass=mithrilzip\n"));
        assert!(desktop.contains("Categories=Utility;Archiving;Compression;\n"));
        assert!(desktop.contains("Comment[pt_BR]="));
        assert!(desktop.contains("Comment[es]="));
        assert!(desktop.contains("application/zip;"));

        let dolphin = render_dolphin_service_menu(Path::new("/home/alice/bin/mithrilzip"));
        assert!(dolphin.contains("Exec=/home/alice/bin/mithrilzip --extract-smart %f"));
        assert!(dolphin.contains("Exec=/home/alice/bin/mithrilzip --extract-here %f"));
        assert!(dolphin.contains("Exec=/home/alice/bin/mithrilzip --extract-folder %f"));
        assert!(dolphin.contains("Exec=/home/alice/bin/mithrilzip --extract-batch -- %F"));
        assert!(dolphin.contains("Exec=/home/alice/bin/mithrilzip --test %f"));
        assert!(!dolphin.contains("--quick-zip"));
        assert!(!dolphin.contains("--quick-7z"));

        let dolphin_compress =
            render_dolphin_compress_service_menu(Path::new("/home/alice/bin/mithrilzip"));
        assert!(dolphin_compress.contains("MimeType=all/all;"));
        assert!(dolphin_compress.contains("X-KDE-Submenu=MithrilZip"));
        assert!(dolphin_compress.contains("Exec=/home/alice/bin/mithrilzip --add -- %F"));
        assert!(dolphin_compress.contains("Exec=/home/alice/bin/mithrilzip --quick-zip -- %F"));
        assert!(dolphin_compress.contains("Exec=/home/alice/bin/mithrilzip --quick-7z -- %F"));

        // AppImage path must win over the ephemeral /tmp/.mount_* current_exe().
        assert_eq!(
            resolve_linux_desktop_executable(
                Some("/home/alice/Apps/MithrilZip-0.7.0-linux-x64.AppImage".into()),
                Ok(PathBuf::from("/tmp/.mount_Mithri123456/usr/bin/mithrilzip")),
            )
            .unwrap(),
            PathBuf::from("/home/alice/Apps/MithrilZip-0.7.0-linux-x64.AppImage")
        );
        assert_eq!(
            resolve_linux_desktop_executable(
                None,
                Ok(PathBuf::from(
                    "/home/alice/.local/lib/mithrilzip/mithrilzip"
                )),
            )
            .unwrap(),
            PathBuf::from("/home/alice/.local/lib/mithrilzip/mithrilzip")
        );
        assert_eq!(
            resolve_linux_desktop_executable(
                Some("relative/MithrilZip.AppImage".into()),
                Ok(PathBuf::from("/usr/bin/mithrilzip")),
            )
            .unwrap(),
            PathBuf::from("/usr/bin/mithrilzip")
        );
    }

    #[test]
    fn parses_and_updates_mimeapps_list_without_clobbering_other_apps() {
        let initial = "\
[Default Applications]
text/plain=org.kde.kate.desktop;
application/zip=org.kde.ark.desktop;
application/x-rar=mithrilzip.desktop;org.kde.ark.desktop;
application/x-7z-compressed=mithrilzip.desktop;

[Added Associations]
application/x-rar=mithrilzip.desktop;org.kde.ark.desktop;
text/plain=org.kde.kate.desktop;
";
        assert_eq!(
            parse_mimeapps_default(initial, "application/zip").as_deref(),
            Some("org.kde.ark.desktop")
        );
        assert_eq!(
            parse_mimeapps_default(initial, "application/x-7z-compressed").as_deref(),
            Some("mithrilzip.desktop")
        );
        assert!(is_mithrilzip_desktop_id("mithrilzip.desktop"));
        assert!(!is_mithrilzip_desktop_id("org.kde.ark.desktop"));
        assert!(parse_mimeapps_default(initial, "application/zstd").is_none());

        // Add .zip and .zst; remove .rar and .7z; keep unrelated text/plain and Ark untouched.
        let add = BTreeSet::from(["application/zip", "application/zstd"]);
        let remove = BTreeSet::from([
            "application/x-rar",
            "application/x-7z-compressed",
            "application/x-tar",
        ]);
        let updated = update_mimeapps_list(initial, &add, &remove, LINUX_DESKTOP_ID);

        assert_eq!(
            parse_mimeapps_default(&updated, "text/plain").as_deref(),
            Some("org.kde.kate.desktop")
        );
        assert_eq!(
            parse_mimeapps_default(&updated, "application/zip").as_deref(),
            Some("mithrilzip.desktop")
        );
        assert!(updated.contains("application/zip=mithrilzip.desktop;org.kde.ark.desktop;"));
        assert_eq!(
            parse_mimeapps_default(&updated, "application/zstd").as_deref(),
            Some("mithrilzip.desktop")
        );
        // Removing mithrilzip from x-rar preserves Ark fallback; removing from x-7z drops empty line.
        assert_eq!(
            parse_mimeapps_default(&updated, "application/x-rar").as_deref(),
            Some("org.kde.ark.desktop")
        );
        assert!(parse_mimeapps_default(&updated, "application/x-7z-compressed").is_none());
        // Added Associations retains Ark and text/plain while stripping only mithrilzip.desktop.
        assert!(updated.contains("application/x-rar=org.kde.ark.desktop;"));
        assert!(updated.contains("text/plain=org.kde.kate.desktop;"));
    }

    #[test]
    fn classify_never_reports_false_positive_default_when_other_handler_is_effective() {
        let zip = spec_for_extension(".zip").unwrap();
        let rar = spec_for_extension(".rar").unwrap();

        // Registered in HKCU, but UserChoice points to Windows Explorer (CompressedFolder).
        let explorer_owned = EffectiveProbe {
            com_current_prog_id: Some("CompressedFolder".into()),
            assoc_prog_id: Some("CompressedFolder".into()),
            assoc_executable: Some(r"C:\Windows\explorer.exe".into()),
            user_choice_prog_id: Some("CompressedFolder".into()),
            registered_in_hkcu: true,
        };
        assert_eq!(
            classify_extension_status(zip, &explorer_owned),
            AssociationStatus::Registered
        );

        // Even if UserChoice is absent, AssocQueryStringW pointing to WinRAR must NOT report Default.
        let winrar_effective = EffectiveProbe {
            com_current_prog_id: Some("MithrilZip.Rar".into()),
            assoc_prog_id: Some("WinRAR".into()),
            assoc_executable: Some(r"C:\Program Files\WinRAR\WinRAR.exe".into()),
            user_choice_prog_id: None,
            registered_in_hkcu: true,
        };
        assert_eq!(
            classify_extension_status(rar, &winrar_effective),
            AssociationStatus::Registered
        );

        // Only when effective handler genuinely resolves to MithrilZip does it report Default.
        let mithril_effective = EffectiveProbe {
            com_current_prog_id: Some("MithrilZip.Zip".into()),
            assoc_prog_id: Some("MithrilZip.Zip".into()),
            assoc_executable: Some(
                r"C:\Users\Dev\AppData\Local\Programs\MithrilZip\MithrilZip.exe".into(),
            ),
            user_choice_prog_id: Some("MithrilZip.Zip".into()),
            registered_in_hkcu: true,
        };
        assert_eq!(
            classify_extension_status(zip, &mithril_effective),
            AssociationStatus::Default
        );

        // Unregistered and owned by another app -> Unassociated.
        let unassociated = EffectiveProbe {
            com_current_prog_id: Some("7-Zip.7z".into()),
            assoc_prog_id: Some("7-Zip.7z".into()),
            assoc_executable: Some(r"C:\Program Files\7-Zip\7zFM.exe".into()),
            user_choice_prog_id: Some("7-Zip.7z".into()),
            registered_in_hkcu: false,
        };
        assert_eq!(
            classify_extension_status(zip, &unassociated),
            AssociationStatus::Unassociated
        );
    }
}
