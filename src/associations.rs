use crate::i18n::Lang;
use mithrilzip::archive::{Error, Result};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

pub const APP_NAME: &str = "MithrilZip";
pub const CAPABILITIES_KEY: &str = r"Software\MithrilZip\Capabilities";
pub const CAPABILITIES_FILE_ASSOC_KEY: &str = r"Software\MithrilZip\Capabilities\FileAssociations";
pub const REGISTERED_APPLICATIONS_KEY: &str = r"Software\RegisteredApplications";
pub const APPLICATION_KEY: &str = r"Software\Classes\Applications\MithrilZip.exe";
pub const APPLICATION_SUPPORTED_TYPES_KEY: &str =
    r"Software\Classes\Applications\MithrilZip.exe\SupportedTypes";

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
    Registered,
    Unassociated,
    UnsupportedPlatform,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FormatSpec {
    pub extension: &'static str,
    pub id: &'static str,
    pub label: &'static str,
    pub prog_id: &'static str,
    pub group: FormatGroup,
    pub most_used: bool,
}

/// Canonical per-user archive format catalog matching `scripts/Menu-Explorer.ps1`
/// and `fs_browser::is_archive_path`.
pub const FORMAT_SPECS: &[FormatSpec] = &[
    FormatSpec {
        extension: ".zip",
        id: "Zip",
        label: "ZIP",
        prog_id: "MithrilZip.Zip",
        group: FormatGroup::Primary,
        most_used: true,
    },
    FormatSpec {
        extension: ".rar",
        id: "Rar",
        label: "RAR",
        prog_id: "MithrilZip.Rar",
        group: FormatGroup::Primary,
        most_used: true,
    },
    FormatSpec {
        extension: ".7z",
        id: "7z",
        label: "7Z",
        prog_id: "MithrilZip.7z",
        group: FormatGroup::Primary,
        most_used: true,
    },
    FormatSpec {
        extension: ".tar",
        id: "Tar",
        label: "TAR",
        prog_id: "MithrilZip.Tar",
        group: FormatGroup::Unix,
        most_used: false,
    },
    FormatSpec {
        extension: ".gz",
        id: "Gzip",
        label: "GZ",
        prog_id: "MithrilZip.Gzip",
        group: FormatGroup::Unix,
        most_used: false,
    },
    FormatSpec {
        extension: ".gzip",
        id: "Gzip",
        label: "GZ",
        prog_id: "MithrilZip.Gzip",
        group: FormatGroup::Unix,
        most_used: false,
    },
    FormatSpec {
        extension: ".tgz",
        id: "Gzip",
        label: "GZ",
        prog_id: "MithrilZip.Gzip",
        group: FormatGroup::Unix,
        most_used: false,
    },
    FormatSpec {
        extension: ".bz2",
        id: "Bzip2",
        label: "BZ2",
        prog_id: "MithrilZip.Bzip2",
        group: FormatGroup::Unix,
        most_used: false,
    },
    FormatSpec {
        extension: ".tbz",
        id: "Bzip2",
        label: "BZ2",
        prog_id: "MithrilZip.Bzip2",
        group: FormatGroup::Unix,
        most_used: false,
    },
    FormatSpec {
        extension: ".tbz2",
        id: "Bzip2",
        label: "BZ2",
        prog_id: "MithrilZip.Bzip2",
        group: FormatGroup::Unix,
        most_used: false,
    },
    FormatSpec {
        extension: ".xz",
        id: "Xz",
        label: "XZ",
        prog_id: "MithrilZip.Xz",
        group: FormatGroup::Unix,
        most_used: false,
    },
    FormatSpec {
        extension: ".txz",
        id: "Xz",
        label: "XZ",
        prog_id: "MithrilZip.Xz",
        group: FormatGroup::Unix,
        most_used: false,
    },
    FormatSpec {
        extension: ".zst",
        id: "Zstd",
        label: "ZST",
        prog_id: "MithrilZip.Zstd",
        group: FormatGroup::Unix,
        most_used: false,
    },
    FormatSpec {
        extension: ".tzst",
        id: "Zstd",
        label: "ZST",
        prog_id: "MithrilZip.Zstd",
        group: FormatGroup::Unix,
        most_used: false,
    },
    FormatSpec {
        extension: ".zipx",
        id: "Zipx",
        label: "ZIPX",
        prog_id: "MithrilZip.Zipx",
        group: FormatGroup::Other,
        most_used: false,
    },
    FormatSpec {
        extension: ".cab",
        id: "Cab",
        label: "CAB",
        prog_id: "MithrilZip.Cab",
        group: FormatGroup::Other,
        most_used: false,
    },
    FormatSpec {
        extension: ".iso",
        id: "Iso",
        label: "ISO",
        prog_id: "MithrilZip.Iso",
        group: FormatGroup::Other,
        most_used: false,
    },
    FormatSpec {
        extension: ".wim",
        id: "Wim",
        label: "WIM",
        prog_id: "MithrilZip.Wim",
        group: FormatGroup::Other,
        most_used: false,
    },
    FormatSpec {
        extension: ".esd",
        id: "Esd",
        label: "ESD",
        prog_id: "MithrilZip.Esd",
        group: FormatGroup::Other,
        most_used: false,
    },
    FormatSpec {
        extension: ".lzh",
        id: "Lzh",
        label: "LZH",
        prog_id: "MithrilZip.Lzh",
        group: FormatGroup::Other,
        most_used: false,
    },
    FormatSpec {
        extension: ".arj",
        id: "Arj",
        label: "ARJ",
        prog_id: "MithrilZip.Arj",
        group: FormatGroup::Other,
        most_used: false,
    },
    FormatSpec {
        extension: ".rpm",
        id: "Rpm",
        label: "RPM",
        prog_id: "MithrilZip.Rpm",
        group: FormatGroup::Other,
        most_used: false,
    },
    FormatSpec {
        extension: ".deb",
        id: "Deb",
        label: "DEB",
        prog_id: "MithrilZip.Deb",
        group: FormatGroup::Other,
        most_used: false,
    },
    FormatSpec {
        extension: ".dmg",
        id: "Dmg",
        label: "DMG",
        prog_id: "MithrilZip.Dmg",
        group: FormatGroup::Other,
        most_used: false,
    },
    FormatSpec {
        extension: ".vhd",
        id: "Vhd",
        label: "VHD",
        prog_id: "MithrilZip.Vhd",
        group: FormatGroup::Other,
        most_used: false,
    },
    FormatSpec {
        extension: ".vhdx",
        id: "Vhdx",
        label: "VHDX",
        prog_id: "MithrilZip.Vhdx",
        group: FormatGroup::Other,
        most_used: false,
    },
    FormatSpec {
        extension: ".vmdk",
        id: "Vmdk",
        label: "VMDK",
        prog_id: "MithrilZip.Vmdk",
        group: FormatGroup::Other,
        most_used: false,
    },
    FormatSpec {
        extension: ".squashfs",
        id: "Squashfs",
        label: "SQFS",
        prog_id: "MithrilZip.Squashfs",
        group: FormatGroup::Other,
        most_used: false,
    },
    FormatSpec {
        extension: ".001",
        id: "Split",
        label: "001",
        prog_id: "MithrilZip.Split",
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

pub fn open_command_for(executable: &Path) -> String {
    format!("\"{}\" -- \"%1\"", executable.display())
}

pub fn app_icon_location(executable: &Path) -> String {
    if let Some(dir) = executable.parent() {
        let icon = dir.join("mithrilzip.ico");
        if icon.is_file() {
            return format!("{},0", icon.display());
        }
    }
    format!("{},0", executable.display())
}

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

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct EffectiveProbe {
    pub com_current_prog_id: Option<String>,
    pub assoc_prog_id: Option<String>,
    pub assoc_executable: Option<String>,
    pub user_choice_prog_id: Option<String>,
    pub registered_in_hkcu: bool,
}

pub(crate) fn is_mithrilzip_prog_id(prog_id: &str, spec: &FormatSpec) -> bool {
    let trimmed = prog_id.trim();
    trimmed.eq_ignore_ascii_case(spec.prog_id)
        || trimmed.to_ascii_lowercase().starts_with("mithrilzip.")
}

pub(crate) fn is_mithrilzip_executable(path: &str) -> bool {
    let trimmed = path.trim().trim_matches('"');
    Path::new(trimmed)
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case("mithrilzip.exe"))
}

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

#[derive(Clone, Debug)]
pub struct ApplyReport {
    pub statuses: Vec<(&'static str, AssociationStatus)>,
    pub needs_windows_confirm: Vec<&'static str>,
}

pub fn is_supported_platform() -> bool {
    cfg!(windows)
}

pub fn query_statuses() -> Result<Vec<(&'static str, AssociationStatus)>> {
    #[cfg(windows)]
    {
        win::query_statuses()
    }
    #[cfg(not(windows))]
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
    #[cfg(not(windows))]
    {
        let _ = (selected, lang);
        Err(Error::new(lang.assoc_unsupported_platform()))
    }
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
        #[cfg(not(windows))]
        assert!(
            statuses
                .iter()
                .all(|(_, s)| *s == AssociationStatus::UnsupportedPlatform)
        );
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
