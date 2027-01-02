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
        extension: ".lz4",
        #[cfg(any(windows, test))]
        id: "Lz4",
        #[cfg(any(windows, test))]
        label: "LZ4",
        #[cfg(any(windows, test))]
        prog_id: "MithrilZip.Lz4",
        #[cfg(any(target_os = "linux", test))]
        mime_types: &["application/x-lz4"],
        group: FormatGroup::Unix,
        most_used: false,
    },
    FormatSpec {
        extension: ".tlz4",
        #[cfg(any(windows, test))]
        id: "Lz4",
        #[cfg(any(windows, test))]
        label: "LZ4",
        #[cfg(any(windows, test))]
        prog_id: "MithrilZip.Lz4",
        #[cfg(any(target_os = "linux", test))]
        mime_types: &["application/x-lz4-compressed-tar"],
        group: FormatGroup::Unix,
        most_used: false,
    },
    FormatSpec {
        extension: ".br",
        #[cfg(any(windows, test))]
        id: "Brotli",
        #[cfg(any(windows, test))]
        label: "BR",
        #[cfg(any(windows, test))]
        prog_id: "MithrilZip.Brotli",
        #[cfg(any(target_os = "linux", test))]
        mime_types: &["application/x-brotli"],
        group: FormatGroup::Unix,
        most_used: false,
    },
    FormatSpec {
        extension: ".tbr",
        #[cfg(any(windows, test))]
        id: "Brotli",
        #[cfg(any(windows, test))]
        label: "BR",
        #[cfg(any(windows, test))]
        prog_id: "MithrilZip.Brotli",
        #[cfg(any(target_os = "linux", test))]
        mime_types: &["application/x-brotli-compressed-tar"],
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
    let template = include_str!("../../integration/linux/mithrilzip-dolphin.desktop");
    let exec = escape_desktop_exec_arg(executable);
    template.replace("Exec=mithrilzip ", &format!("Exec={exec} "))
}

#[cfg(any(target_os = "linux", test))]
pub(crate) fn render_dolphin_compress_service_menu(executable: &Path) -> String {
    let template = include_str!("../../integration/linux/mithrilzip-dolphin-compress.desktop");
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

#[cfg(any(windows, test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExplorerMenuLabels {
    pub extract_smart: &'static str,
    pub extract_here: &'static str,
    pub extract_folder: &'static str,
    pub extract_to: &'static str,
    pub open_archive: &'static str,
    pub test_integrity: &'static str,
    pub sha256: &'static str,
    pub compress: &'static str,
}

#[cfg(any(windows, test))]
impl ExplorerMenuLabels {
    /// Ordered submenu verb labels matching `MithrilZip.InstalledActions\shell\00..=06`.
    pub fn submenu_verbs(self) -> [&'static str; 7] {
        [
            self.extract_smart,
            self.extract_here,
            self.extract_folder,
            self.extract_to,
            self.open_archive,
            self.test_integrity,
            self.sha256,
        ]
    }
}

#[cfg(any(windows, test))]
pub fn explorer_menu_labels(lang: Lang) -> ExplorerMenuLabels {
    ExplorerMenuLabels {
        extract_smart: lang.text(
            "Extrair aqui (inteligente)",
            "Extract here (smart)",
            "Extraer aquí (inteligente)",
        ),
        extract_here: lang.text("Extrair aqui", "Extract here", "Extraer aquí"),
        extract_folder: lang.text(
            "Extrair para uma pasta",
            "Extract to a folder",
            "Extraer en una carpeta",
        ),
        extract_to: lang.text("Extrair para…", "Extract to…", "Extraer en…"),
        open_archive: lang.text("Abrir arquivo", "Open archive", "Abrir archivo"),
        test_integrity: lang.text("Testar integridade", "Test integrity", "Probar integridad"),
        sha256: "SHA-256",
        compress: lang.text(
            "Compactar com MithrilZip…",
            "Compress with MithrilZip…",
            "Comprimir con MithrilZip…",
        ),
    }
}

#[cfg(any(windows, test))]
pub fn compress_applies_to_filter() -> String {
    let clauses: Vec<String> = FORMAT_SPECS
        .iter()
        .map(|spec| format!("System.FileExtension:=\"{}\"", spec.extension))
        .collect();
    format!("NOT ({})", clauses.join(" OR "))
}

pub fn sync_explorer_menu_labels(lang: Lang) {
    #[cfg(windows)]
    {
        win::sync_explorer_menu_labels(lang);
    }
    #[cfg(not(windows))]
    {
        let _ = lang;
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
mod win;

#[cfg(target_os = "linux")]
mod linux;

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
        for ext in [".gz", ".bz2", ".tbz", ".tbz2", ".xz", ".txz", ".zst"] {
            assert!(all.contains(ext), "missing {ext}");
        }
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
        assert!(dolphin.contains("X-KDE-Priority=TopLevel"));
        assert!(dolphin.contains(
            "Actions=01-extract-smart;02-extract-here;03-extract-folder;04-extract-to;05-open;06-batch;07-test;08-hash;"
        ));
        assert!(dolphin.contains("Exec=/home/alice/bin/mithrilzip --extract-smart %f"));
        assert!(dolphin.contains("Exec=/home/alice/bin/mithrilzip --extract-here %f"));
        assert!(dolphin.contains("Exec=/home/alice/bin/mithrilzip --extract-folder %f"));
        assert!(dolphin.contains("Exec=/home/alice/bin/mithrilzip --extract-batch -- %F"));
        assert!(dolphin.contains("Icon=mithrilzip-action-extract"));
        assert!(dolphin.contains("Icon=mithrilzip-action-folder"));
        assert!(dolphin.contains("Icon=mithrilzip-action-test"));
        assert!(dolphin.contains("Icon=mithrilzip-action-hash"));
        assert!(dolphin.contains("Exec=/home/alice/bin/mithrilzip --test %f"));
        assert!(dolphin.contains("Exec=/home/alice/bin/mithrilzip --hash %f"));
        assert!(!dolphin.contains("--quick-zip"));
        assert!(!dolphin.contains("--quick-7z"));

        let dolphin_compress =
            render_dolphin_compress_service_menu(Path::new("/home/alice/bin/mithrilzip"));
        assert!(dolphin_compress.contains("MimeType=all/all;"));
        assert!(dolphin_compress.contains("X-KDE-Priority=TopLevel"));
        assert!(dolphin_compress.contains("X-KDE-Submenu=MithrilZip"));
        assert!(dolphin_compress.contains("Icon=mithrilzip-action-compress"));
        assert!(
            dolphin_compress.contains("Actions=20-compress-zip;21-compress-7z;22-compress-custom;")
        );
        assert!(dolphin_compress.contains("Exec=/home/alice/bin/mithrilzip --add -- %F"));
        assert!(dolphin_compress.contains("Exec=/home/alice/bin/mithrilzip --quick-zip -- %F"));
        assert!(dolphin_compress.contains("Exec=/home/alice/bin/mithrilzip --quick-7z -- %F"));

        // Verify merged KIO alphabetical action-ID order keeps Extract first, Test+SHA-256 together, and Compress last.
        let extract_actions = |src: &str| -> Vec<String> {
            src.lines()
                .find_map(|line| line.strip_prefix("Actions="))
                .unwrap()
                .split(';')
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect()
        };
        let mut merged = extract_actions(&dolphin);
        merged.extend(extract_actions(&dolphin_compress));
        let mut sorted = merged.clone();
        sorted.sort();
        assert_eq!(merged, sorted);
        let test_idx = merged.iter().position(|id| id == "07-test").unwrap();
        let hash_idx = merged.iter().position(|id| id == "08-hash").unwrap();
        assert_eq!(hash_idx, test_idx + 1);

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

    #[test]
    fn explorer_menu_labels_localize_cleanly_across_all_languages() {
        let pt = explorer_menu_labels(Lang::Pt);
        assert_eq!(
            pt.submenu_verbs(),
            [
                "Extrair aqui (inteligente)",
                "Extrair aqui",
                "Extrair para uma pasta",
                "Extrair para…",
                "Abrir arquivo",
                "Testar integridade",
                "SHA-256",
            ]
        );
        assert_eq!(pt.compress, "Compactar com MithrilZip…");

        let en = explorer_menu_labels(Lang::En);
        assert_eq!(
            en.submenu_verbs(),
            [
                "Extract here (smart)",
                "Extract here",
                "Extract to a folder",
                "Extract to…",
                "Open archive",
                "Test integrity",
                "SHA-256",
            ]
        );
        assert_eq!(en.compress, "Compress with MithrilZip…");

        let es = explorer_menu_labels(Lang::Es);
        assert_eq!(
            es.submenu_verbs(),
            [
                "Extraer aquí (inteligente)",
                "Extraer aquí",
                "Extraer en una carpeta",
                "Extraer en…",
                "Abrir archivo",
                "Probar integridad",
                "SHA-256",
            ]
        );
        assert_eq!(es.compress, "Comprimir con MithrilZip…");

        // Ensure PT-BR and ES never fall back to English labels (except universal "SHA-256").
        for i in 0..6 {
            assert_ne!(pt.submenu_verbs()[i], en.submenu_verbs()[i]);
            assert_ne!(es.submenu_verbs()[i], en.submenu_verbs()[i]);
        }
        assert_ne!(pt.compress, en.compress);
        assert_ne!(es.compress, en.compress);
    }

    #[test]
    fn explorer_menu_script_avoids_position_top_sets_open_default_and_filters_archives() {
        let script = include_str!("../../scripts/Menu-Explorer.ps1");

        // Never force MithrilZip above the OS default "Open" verb.
        assert!(
            !script.contains("Position = 'Top'")
                && !script.contains("ValueName: \"Position\"; ValueData: \"Top\""),
            "Menu-Explorer.ps1 must not write Position = Top"
        );
        // Clean up any legacy Position value from pre-0.9.1 upgrades.
        assert!(script.contains("ValueName: \"Position\"; Flags: deletevalue"));
        // Default verb for MithrilZip ProgIDs and Applications\MithrilZip.exe must be "open".
        assert!(script.contains(r#"Subkey: "{0}\shell"; ValueType: string; ValueData: "open""#));
        // Detect Windows UI culture via Get-UICulture.
        assert!(script.contains("(Get-UICulture).Name"));
        // AppliesTo filter on *\shell\MithrilZip.Compress prevents duplicate root menu item on archives
        // (must match literal * rather than PowerShell wildcard -like, so Directory is unaffected).
        assert!(script.contains("ValueName: \"AppliesTo\""));
        assert!(script.contains("$props.AppliesTo = $compressAppliesTo"));
        assert!(!script.contains(r#"-like "$classes\*\*""#));

        // Verify Rust AppliesTo filter matches every supported archive extension.
        let filter = compress_applies_to_filter();
        assert!(filter.starts_with("NOT (") && filter.ends_with(')'));
        for spec in FORMAT_SPECS {
            let expected_clause = format!("System.FileExtension:=\"{}\"", spec.extension);
            assert!(
                filter.contains(&expected_clause),
                "missing AppliesTo clause for {}",
                spec.extension
            );
        }

        // Verify all localized MUIVerb strings stay in lockstep between Rust and Menu-Explorer.ps1.
        for lang in Lang::ALL {
            let labels = explorer_menu_labels(lang);
            for label in labels.submenu_verbs() {
                assert!(
                    script.contains(label),
                    "Menu-Explorer.ps1 missing localized submenu label {label:?}"
                );
            }
            assert!(
                script.contains(labels.compress),
                "Menu-Explorer.ps1 missing localized compress label {:?}",
                labels.compress
            );
        }
    }
}
