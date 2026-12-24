use super::*;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use windows::{
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS},
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
                CoTaskMemFree, CoUninitialize,
            },
            Registry::{
                HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ, REG_VALUE_TYPE, RegCloseKey,
                RegCreateKeyW, RegDeleteTreeW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
                RegSetValueExW,
            },
        },
        UI::Shell::{
            AL_EFFECTIVE, ASSOCF_NONE, ASSOCSTR, ASSOCSTR_EXECUTABLE, ASSOCSTR_PROGID,
            AT_FILEEXTENSION, ApplicationAssociationRegistration, AssocQueryStringW,
            IApplicationAssociationRegistration, SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify,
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
        let app_shell = create_key(&format!(r"{APPLICATION_KEY}\shell"))?;
        set_sz(&app_shell, None, "open")?;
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
            let shell_k = create_key(&format!(r"{prog_key}\shell"))?;
            set_sz(&shell_k, None, "open")?;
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

    sync_explorer_menu_labels(lang);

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

fn update_sz_if_existing_differs(subkey: &str, name: Option<&str>, desired: &str) -> bool {
    if query_sz(subkey, name).as_deref() == Some(desired) {
        return false;
    }
    let Some(key) = open_key(subkey, KEY_WRITE.0) else {
        return false;
    };
    set_sz(&key, name, desired).is_ok()
}

fn remove_position_if_present(subkey: &str) -> bool {
    if !has_value(subkey, "Position") {
        return false;
    }
    delete_value_if_present(subkey, Some("Position"));
    true
}

/// Synchronizes already-installed Windows Explorer context menu `MUIVerb` labels with `lang`,
/// removes any legacy `Position = "Top"` values, and ensures the `AppliesTo` archive exclusion
/// filter is present on `*\shell\MithrilZip.Compress*`. Never creates menu keys that are not
/// already installed.
pub fn sync_explorer_menu_labels(lang: Lang) {
    let labels = explorer_menu_labels(lang);
    let verbs = labels.submenu_verbs();
    let applies_to = compress_applies_to_filter();
    let mut changed = false;

    for group in [
        r"Software\Classes\MithrilZip.InstalledActions\shell",
        r"Software\Classes\MithrilZip.ArchiveActions\shell",
    ] {
        if open_key(group, KEY_READ.0).is_none() {
            continue;
        }
        for (idx, label) in verbs.iter().enumerate() {
            let verb_key = format!(r"{group}\{idx:02}");
            if update_sz_if_existing_differs(&verb_key, Some("MUIVerb"), label) {
                changed = true;
            }
        }
    }

    for (compress_key, is_all_files) in [
        (r"Software\Classes\*\shell\MithrilZip.Compress.Setup", true),
        (r"Software\Classes\*\shell\MithrilZip.Compress", true),
        (
            r"Software\Classes\Directory\shell\MithrilZip.Compress.Setup",
            false,
        ),
        (
            r"Software\Classes\Directory\shell\MithrilZip.Compress",
            false,
        ),
    ] {
        if open_key(compress_key, KEY_READ.0).is_none() {
            continue;
        }
        if update_sz_if_existing_differs(compress_key, Some("MUIVerb"), labels.compress) {
            changed = true;
        }
        if remove_position_if_present(compress_key) {
            changed = true;
        }
        if is_all_files
            && update_sz_if_existing_differs(compress_key, Some("AppliesTo"), &applies_to)
        {
            changed = true;
        }
    }

    for spec in FORMAT_SPECS {
        for suffix in ["MithrilZip.Setup", "MithrilZip"] {
            let assoc_key = format!(
                r"Software\Classes\SystemFileAssociations\{}\shell\{suffix}",
                spec.extension
            );
            if remove_position_if_present(&assoc_key) {
                changed = true;
            }
        }
        let prog_shell = format!(r"Software\Classes\{}\shell", spec.prog_id);
        if update_sz_if_existing_differs(&prog_shell, None, "open") {
            changed = true;
        }
    }

    let description = lang.text(
        "Gerenciador de arquivos compactados",
        "Archive manager",
        "Gestor de archivos comprimidos",
    );
    if update_sz_if_existing_differs(
        CAPABILITIES_KEY,
        Some("ApplicationDescription"),
        description,
    ) {
        changed = true;
    }

    if changed {
        unsafe {
            SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
        }
    }
}
