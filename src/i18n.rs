use std::{env, fs, path::PathBuf};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Pt,
    En,
    Es,
}

impl Lang {
    pub const ALL: [Self; 3] = [Self::Pt, Self::En, Self::Es];

    pub fn text(self, pt: &'static str, en: &'static str, es: &'static str) -> &'static str {
        match self {
            Self::Pt => pt,
            Self::En => en,
            Self::Es => es,
        }
    }

    pub fn code(self) -> &'static str {
        self.text("pt-BR", "en", "es")
    }
    pub fn name(self) -> &'static str {
        self.text("Português (Brasil)", "English", "Español")
    }

    pub fn nord_frost(self) -> &'static str {
        self.text("Nord Frost", "Nord Frost", "Nord Frost")
    }

    pub fn solarized_dark(self) -> &'static str {
        self.text("Solarized Dark", "Solarized Dark", "Solarized Dark")
    }

    pub fn cyberpunk_protanopia(self) -> &'static str {
        self.text(
            "Cyberpunk (Protanopia Comfort)",
            "Cyberpunk (Protanopia Comfort)",
            "Cyberpunk (Protanopia Comfort)",
        )
    }

    pub fn arcane_protanopia(self) -> &'static str {
        self.text(
            "Arcane (Protanopia Comfort)",
            "Arcane (Protanopia Comfort)",
            "Arcane (Protanopia Comfort)",
        )
    }

    pub fn paul_tol_muted(self) -> &'static str {
        self.text("Paul Tol – Muted", "Paul Tol – Muted", "Paul Tol – Muted")
    }

    pub fn phosphor_credit(self) -> &'static str {
        self.text(
            "A interface usa Phosphor Icons por meio da biblioteca egui-phosphor.",
            "The interface uses Phosphor Icons through the egui-phosphor library.",
            "La interfaz usa Phosphor Icons mediante la biblioteca egui-phosphor.",
        )
    }

    pub fn liquid_glass(self) -> &'static str {
        self.text("Liquid Glass", "Liquid Glass", "Liquid Glass")
    }

    pub fn liquid_glass_dark(self) -> &'static str {
        self.text(
            "Liquid Glass Dark",
            "Liquid Glass Dark",
            "Liquid Glass Dark",
        )
    }

    pub fn back(self) -> &'static str {
        self.text("Voltar", "Back", "Atrás")
    }

    pub fn forward(self) -> &'static str {
        self.text("Avançar", "Forward", "Adelante")
    }

    pub fn refresh(self) -> &'static str {
        self.text("Atualizar", "Refresh", "Actualizar")
    }

    pub fn quick_access(self) -> &'static str {
        self.text("Locais rápidos", "Quick access", "Acceso rápido")
    }

    pub fn drives(self) -> &'static str {
        self.text("Unidades", "Drives", "Unidades")
    }

    pub fn home_place(self) -> &'static str {
        self.text("Início", "Home", "Inicio")
    }

    pub fn desktop_place(self) -> &'static str {
        self.text("Área de Trabalho", "Desktop", "Escritorio")
    }

    pub fn documents_place(self) -> &'static str {
        self.text("Documentos", "Documents", "Documentos")
    }

    pub fn edit_path(self) -> &'static str {
        self.text("Editar caminho", "Edit path", "Editar ruta")
    }

    pub fn kind_column(self) -> &'static str {
        self.text("Tipo", "Type", "Tipo")
    }

    pub fn folder_kind(self) -> &'static str {
        self.text("Pasta", "Folder", "Carpeta")
    }

    pub fn file_kind(self) -> &'static str {
        self.text("Arquivo", "File", "Archivo")
    }

    pub fn empty_folder(self) -> &'static str {
        self.text(
            "Nenhum item nesta pasta",
            "No items in this folder",
            "No hay elementos en esta carpeta",
        )
    }

    pub fn create_from_selection(self) -> &'static str {
        self.text(
            "Criar arquivo com seleção",
            "Create archive from selection",
            "Crear archivo con selección",
        )
    }

    pub fn batch_extract_selected(self) -> &'static str {
        self.text(
            "Extrair selecionados em lote",
            "Batch extract selected",
            "Extraer seleccionados en lote",
        )
    }

    pub fn open_in_os(self) -> &'static str {
        if cfg!(windows) {
            self.text(
                "Abrir no Explorador",
                "Open in Explorer",
                "Abrir en el Explorador",
            )
        } else {
            self.text(
                "Abrir no gerenciador de arquivos",
                "Open in file manager",
                "Abrir en el gestor de archivos",
            )
        }
    }

    pub fn font_size_menu(self) -> &'static str {
        self.text("Tamanho da fonte", "Font size", "Tamaño de fuente")
    }

    pub fn font_normal(self) -> &'static str {
        self.text("Padrão (100%)", "Normal (100%)", "Normal (100%)")
    }

    pub fn font_large(self) -> &'static str {
        self.text("Grande (115%)", "Large (115%)", "Grande (115%)")
    }

    pub fn font_extra_large(self) -> &'static str {
        self.text(
            "Extra grande (130%)",
            "Extra large (130%)",
            "Extra grande (130%)",
        )
    }

    fn from_locale(locale: &str) -> Option<Self> {
        let language = locale.trim().split(['-', '_', '.', '@']).next()?;
        if language.eq_ignore_ascii_case("pt") {
            Some(Self::Pt)
        } else if language.eq_ignore_ascii_case("es") {
            Some(Self::Es)
        } else if language.eq_ignore_ascii_case("en") {
            Some(Self::En)
        } else {
            None
        }
    }

    pub fn preference() -> Option<Self> {
        env::var("MITHRILZIP_LANG")
            .ok()
            .and_then(|value| Self::from_locale(&value))
            .or_else(|| {
                let value = fs::read_to_string(config()?).ok()?;
                Self::from_locale(&value)
            })
    }

    pub fn system() -> Self {
        system_language().unwrap_or(Self::En)
    }

    pub fn save_preference(language: Option<Self>) {
        let Some(file) = config() else { return };
        let Some(language) = language else {
            let _ = fs::remove_file(file);
            return;
        };
        if let Some(folder) = file.parent()
            && fs::create_dir_all(folder).is_ok()
        {
            let _ = fs::write(file, language.code());
        }
    }
}

#[cfg(windows)]
fn system_language() -> Option<Lang> {
    use windows_sys::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};

    let mut count = 0;
    let mut size = 0;
    // A null buffer queries the number of UTF-16 code units required, including terminators.
    if unsafe {
        GetUserPreferredUILanguages(
            MUI_LANGUAGE_NAME,
            &mut count,
            std::ptr::null_mut(),
            &mut size,
        )
    } == 0
    {
        return None;
    }
    let mut languages = vec![0u16; size as usize];
    // The allocated buffer has the capacity requested by the API.
    if unsafe {
        GetUserPreferredUILanguages(
            MUI_LANGUAGE_NAME,
            &mut count,
            languages.as_mut_ptr(),
            &mut size,
        )
    } == 0
    {
        return None;
    }
    preferred_windows_language(&languages)
}

#[cfg(windows)]
fn preferred_windows_language(languages: &[u16]) -> Option<Lang> {
    languages
        .split(|unit| *unit == 0)
        .take_while(|language| !language.is_empty())
        .find_map(|language| Lang::from_locale(&String::from_utf16_lossy(language)))
}

#[cfg(not(windows))]
fn system_language() -> Option<Lang> {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .find_map(|key| env::var(key).ok().filter(|value| !value.is_empty()))
        .and_then(|value| Lang::from_locale(&value))
}

fn config() -> Option<PathBuf> {
    settings_dir().map(|root| root.join("language"))
}

pub(crate) fn settings_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else {
        env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
    }
    .map(|root| root.join("MithrilZip"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_language_tags_and_unix_locales() {
        for (value, expected) in [
            ("pt-PT", Some("pt-BR")),
            ("es-419", Some("es")),
            (" EN_GB.UTF-8\n", Some("en")),
            ("fr-CA", None),
            ("C.UTF-8", None),
            ("english", None),
        ] {
            assert_eq!(Lang::from_locale(value).map(Lang::code), expected);
        }
    }

    #[cfg(windows)]
    #[test]
    fn checks_windows_preferences_in_order() {
        let languages: Vec<_> = "fr-CA\0es-MX\0en-US\0\0".encode_utf16().collect();
        assert_eq!(
            preferred_windows_language(&languages).map(Lang::code),
            Some("es")
        );
        let unsupported: Vec<_> = "fr-CA\0ja-JP\0\0".encode_utf16().collect();
        assert!(preferred_windows_language(&unsupported).is_none());
    }

    #[test]
    fn browser_labels_are_localized_in_all_languages() {
        for lang in Lang::ALL {
            for value in [
                lang.back(),
                lang.forward(),
                lang.refresh(),
                lang.quick_access(),
                lang.drives(),
                lang.home_place(),
                lang.desktop_place(),
                lang.documents_place(),
                lang.edit_path(),
                lang.kind_column(),
                lang.folder_kind(),
                lang.file_kind(),
                lang.empty_folder(),
                lang.create_from_selection(),
                lang.batch_extract_selected(),
                lang.open_in_os(),
                lang.font_size_menu(),
                lang.font_normal(),
                lang.font_large(),
                lang.font_extra_large(),
            ] {
                assert!(!value.trim().is_empty());
            }
        }
    }
}
