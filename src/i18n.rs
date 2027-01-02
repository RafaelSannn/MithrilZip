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
            "Cyberpunk (Conforto Protanopia)",
            "Cyberpunk (Protanopia Comfort)",
            "Cyberpunk (Confort Protanopia)",
        )
    }

    pub fn arcane_protanopia(self) -> &'static str {
        self.text(
            "Arcane (Conforto Protanopia)",
            "Arcane (Protanopia Comfort)",
            "Arcane (Confort Protanopia)",
        )
    }

    pub fn paul_tol_muted(self) -> &'static str {
        self.text(
            "Paul Tol – Muted (Conforto Protanopia)",
            "Paul Tol – Muted (Protanopia Comfort)",
            "Paul Tol – Muted (Confort Protanopia)",
        )
    }

    pub fn phosphor_credit(self) -> &'static str {
        self.text(
            "Ícones por Phosphor Icons (MIT) via egui-phosphor (MIT / Apache-2.0).",
            "Icons by Phosphor Icons (MIT) via egui-phosphor (MIT / Apache-2.0).",
            "Iconos de Phosphor Icons (MIT) mediante egui-phosphor (MIT / Apache-2.0).",
        )
    }

    pub fn credits_engine_section(self) -> &'static str {
        self.text(
            "Motor e Framework",
            "Engine & Framework",
            "Motor y Framework",
        )
    }

    pub fn credits_icons_section(self) -> &'static str {
        self.text("Ícones", "Icons", "Iconos")
    }

    pub fn credits_themes_section(self) -> &'static str {
        self.text("Paletas e Temas", "Palettes & Themes", "Paletas y Temas")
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

    pub fn downloads_place(self) -> &'static str {
        self.text("Downloads", "Downloads", "Descargas")
    }

    pub fn documents_place(self) -> &'static str {
        self.text("Documentos", "Documents", "Documentos")
    }

    pub fn pictures_place(self) -> &'static str {
        self.text("Imagens", "Pictures", "Imágenes")
    }

    pub fn music_place(self) -> &'static str {
        self.text("Músicas", "Music", "Música")
    }

    pub fn videos_place(self) -> &'static str {
        self.text("Vídeos", "Videos", "Vídeos")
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

    pub fn smart_extract(self) -> &'static str {
        self.text(
            "Extração inteligente",
            "Smart extract",
            "Extracción inteligente",
        )
    }

    pub fn extract_options_title(self) -> &'static str {
        self.text("Extrair arquivos", "Extract files", "Extraer archivos")
    }

    pub fn extract_destination_label(self) -> &'static str {
        self.text(
            "Pasta de destino",
            "Destination folder",
            "Carpeta de destino",
        )
    }

    pub fn extract_choose_folder(self) -> &'static str {
        self.text("Escolher…", "Browse…", "Elegir…")
    }

    pub fn extract_smart_mode(self) -> &'static str {
        self.text(
            "Extração inteligente (evitar pasta duplicada)",
            "Smart extract (avoid duplicate folder)",
            "Extracción inteligente (evitar carpeta duplicada)",
        )
    }

    pub fn extract_open_destination(self) -> &'static str {
        self.text(
            "Abrir pasta de destino após extrair",
            "Open destination folder after extracting",
            "Abrir carpeta de destino tras extraer",
        )
    }

    pub fn extract_trash_archive(self) -> &'static str {
        self.text(
            "Mover arquivo compactado para a Lixeira após extrair",
            "Move archive to Recycle Bin after extracting",
            "Mover archivo comprimido a la Papelera tras extraer",
        )
    }

    pub fn extract_action(self) -> &'static str {
        self.text("Extrair", "Extract", "Extraer")
    }

    pub fn filter_archive_hint(self) -> &'static str {
        self.text(
            "Filtrar no arquivo",
            "Filter archive",
            "Filtrar en el archivo",
        )
    }

    pub fn show_hidden_files(self) -> &'static str {
        self.text(
            "Mostrar arquivos ocultos (Ctrl+H)",
            "Show hidden files (Ctrl+H)",
            "Mostrar archivos ocultos (Ctrl+H)",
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

    pub fn assoc_menu_entry(self) -> &'static str {
        self.text(
            "Formatos padrão…",
            "Default formats…",
            "Formatos predeterminados…",
        )
    }

    pub fn assoc_title(self) -> &'static str {
        self.text(
            "Formatos padrão e associações",
            "Default formats & file associations",
            "Formatos predeterminados y asociaciones",
        )
    }

    pub fn assoc_subtitle(self) -> &'static str {
        if cfg!(windows) {
            self.text(
                "Escolha quais formatos o MithrilZip registra no seu usuário do Windows (HKCU, sem precisar de administrador).",
                "Choose which formats MithrilZip registers for your Windows user account (per-user HKCU, no admin required).",
                "Elige qué formatos registra MithrilZip para tu usuario de Windows (por usuario en HKCU, sin administrador).",
            )
        } else {
            self.text(
                "Escolha quais formatos o MithrilZip registra no seu usuário Linux (~/.local/share/applications e xdg-mime, sem precisar de sudo).",
                "Choose which formats MithrilZip registers for your Linux user (~/.local/share/applications and xdg-mime, no sudo required).",
                "Elige qué formatos registra MithrilZip para tu usuario Linux (~/.local/share/applications y xdg-mime, sin sudo).",
            )
        }
    }

    pub fn assoc_most_used(self) -> &'static str {
        self.text(
            "Mais usados (.zip, .rar, .7z)",
            "Most used (.zip, .rar, .7z)",
            "Más usados (.zip, .rar, .7z)",
        )
    }

    pub fn assoc_select_all(self) -> &'static str {
        self.text("Selecionar todos", "Select all", "Seleccionar todos")
    }

    pub fn assoc_deselect_all(self) -> &'static str {
        self.text("Desmarcar todos", "Deselect all", "Deseleccionar todos")
    }

    pub fn assoc_apply(self) -> &'static str {
        self.text("Aplicar alterações", "Apply changes", "Aplicar cambios")
    }

    pub fn assoc_refresh(self) -> &'static str {
        self.text("Atualizar status", "Refresh status", "Actualizar estado")
    }

    pub fn assoc_group_primary(self) -> &'static str {
        self.text("Principais", "Primary", "Principales")
    }

    pub fn assoc_group_unix(self) -> &'static str {
        self.text("Unix / Linux", "Unix / Linux", "Unix / Linux")
    }

    pub fn assoc_group_other(self) -> &'static str {
        self.text("Outros formatos", "Other formats", "Otros formatos")
    }

    pub fn assoc_status_default(self) -> &'static str {
        self.text("Padrão", "Default", "Predeterminado")
    }

    pub fn assoc_status_registered(self) -> &'static str {
        self.text(
            "Registrado (confirmar no Windows)",
            "Registered (confirm in Windows)",
            "Registrado (confirmar en Windows)",
        )
    }

    pub fn assoc_status_unassociated(self) -> &'static str {
        self.text("Não associado", "Not associated", "No asociado")
    }

    pub fn assoc_badge_registered(self) -> &'static str {
        self.text("Registrado", "Registered", "Registrado")
    }

    #[cfg(any(windows, test))]
    pub fn assoc_confirm_banner(self) -> &'static str {
        self.text(
            "O Windows 10/11 protege algumas extensões com UserChoice. Clique abaixo para confirmar os formatos marcados na página do MithrilZip; o status aqui atualiza ao voltar.",
            "Windows 10/11 protects some extensions with UserChoice. Click below to confirm checked formats on MithrilZip's page; statuses refresh automatically when you return.",
            "Windows 10/11 protege algunas extensiones con UserChoice. Haz clic abajo para confirmar los formatos marcados en la página de MithrilZip; el estado se actualiza al volver.",
        )
    }

    #[cfg(any(windows, test))]
    pub fn assoc_confirm_button(self) -> &'static str {
        self.text(
            "Confirmar no Windows (Apps padrão)",
            "Confirm in Windows (Default apps)",
            "Confirmar en Windows (Apps predeterminadas)",
        )
    }

    pub fn assoc_applied_ok(self) -> &'static str {
        self.text(
            "Associações aplicadas para este usuário.",
            "File associations applied for this user.",
            "Asociaciones de archivos aplicadas para este usuario.",
        )
    }

    pub fn assoc_unsupported_platform(self) -> &'static str {
        self.text(
            "Associações automáticas de arquivos não são suportadas nesta plataforma.",
            "Automatic file associations are not supported on this platform.",
            "Las asociaciones automáticas de archivos no son compatibles en esta plataforma.",
        )
    }

    #[cfg(any(target_os = "linux", test))]
    pub fn assoc_dolphin_button(self) -> &'static str {
        self.text(
            "Instalar/atualizar menu do KDE Dolphin",
            "Install/update KDE Dolphin menu",
            "Instalar/actualizar menú de KDE Dolphin",
        )
    }

    #[cfg(any(target_os = "linux", test))]
    pub fn assoc_dolphin_installed(self) -> &'static str {
        self.text(
            "Menu de serviço do KDE Dolphin instalado/atualizado.",
            "KDE Dolphin service menu installed/updated.",
            "Menú de servicio de KDE Dolphin instalado/actualizado.",
        )
    }

    #[cfg(any(target_os = "linux", test))]
    pub fn assoc_dolphin_hint(self) -> &'static str {
        self.text(
            "Integração opcional com o menu de contexto do Dolphin (~/.local/share/kio/servicemenus).",
            "Optional KDE Dolphin context-menu integration (~/.local/share/kio/servicemenus).",
            "Integración opcional con el menú contextual de Dolphin (~/.local/share/kio/servicemenus).",
        )
    }

    pub fn clipboard_ready_archive(self) -> &'static str {
        if cfg!(windows) {
            self.text(
                "Seleção pronta. Cole no Explorador com o MithrilZip aberto.",
                "Selection ready. Paste in File Explorer while MithrilZip is open.",
                "Selección lista. Pega en el Explorador con MithrilZip abierto.",
            )
        } else {
            self.text(
                "Seleção copiada. Cole no gerenciador de arquivos com Ctrl+V.",
                "Selection copied. Paste in your file manager with Ctrl+V.",
                "Selección copiada. Pega en el gestor de archivos con Ctrl+V.",
            )
        }
    }

    pub fn clipboard_ready_local(self) -> &'static str {
        self.text(
            "Itens copiados para a área de transferência.",
            "Items copied to clipboard.",
            "Elementos copiados al portapapeles.",
        )
    }

    #[cfg(any(not(windows), test))]
    pub fn clipboard_linux_missing_tool(self) -> &'static str {
        self.text(
            "Nenhum utilitário de área de transferência encontrado (wl-copy no Wayland ou xclip/xsel no X11). Instale wl-clipboard ou xclip para copiar arquivos.",
            "No clipboard helper found (wl-copy on Wayland or xclip/xsel on X11). Install wl-clipboard or xclip to copy files.",
            "No se encontró ninguna herramienta de portapapeles (wl-copy en Wayland o xclip/xsel en X11). Instala wl-clipboard o xclip para copiar archivos.",
        )
    }

    #[cfg(any(not(windows), test))]
    pub fn clipboard_linux_no_display(self) -> &'static str {
        self.text(
            "Nenhuma sessão gráfica Wayland ou X11 detectada (WAYLAND_DISPLAY/DISPLAY ausentes).",
            "No Wayland or X11 display session detected (WAYLAND_DISPLAY/DISPLAY not set).",
            "No se detectó ninguna sesión gráfica Wayland o X11 (WAYLAND_DISPLAY/DISPLAY no definidos).",
        )
    }

    pub fn archive_paste_title(self) -> &'static str {
        if cfg!(windows) {
            self.text(
                "Colar no Explorer",
                "Paste in Explorer",
                "Pegar en el Explorador",
            )
        } else {
            self.text(
                "Colar no gerenciador",
                "Paste in file manager",
                "Pegar en el gestor",
            )
        }
    }

    pub fn archive_paste_hint(self) -> &'static str {
        if cfg!(windows) {
            self.text(
                "Selecione e copie com Ctrl+C. Cole no Explorer com Ctrl+V.",
                "Select and copy with Ctrl+C. Paste in Explorer with Ctrl+V.",
                "Selecciona y copia con Ctrl+C. Pega con Ctrl+V en el Explorador.",
            )
        } else {
            self.text(
                "Selecione e copie com Ctrl+C. Cole no Dolphin, Nautilus ou outro gerenciador com Ctrl+V.",
                "Select and copy with Ctrl+C. Paste into Dolphin, Nautilus, or another file manager with Ctrl+V.",
                "Selecciona y copia con Ctrl+C. Pega en Dolphin, Nautilus u otro gestor con Ctrl+V.",
            )
        }
    }

    pub fn update_available_short(self) -> &'static str {
        self.text("Nova versão", "New version", "Nueva versión")
    }

    pub fn update_available_label(self) -> &'static str {
        self.text(
            "Nova versão disponível:",
            "New version available:",
            "Nueva versión disponible:",
        )
    }

    pub fn update_open_release_page(self) -> &'static str {
        self.text(
            "Abrir página da release",
            "Open release page",
            "Abrir página de la versión",
        )
    }

    pub fn update_check_auto(self) -> &'static str {
        self.text(
            "Verificar atualizações automaticamente",
            "Check for updates automatically",
            "Buscar actualizaciones automáticamente",
        )
    }

    pub fn update_now(self) -> &'static str {
        self.text("Atualizar agora", "Update now", "Actualizar ahora")
    }

    pub fn update_downloading(self) -> &'static str {
        self.text(
            "Baixando atualização…",
            "Downloading update…",
            "Descargando actualización…",
        )
    }

    pub fn update_verifying(self) -> &'static str {
        self.text(
            "Verificando integridade (SHA-256)…",
            "Verifying integrity (SHA-256)…",
            "Verificando integridad (SHA-256)…",
        )
    }

    pub fn update_applying(self) -> &'static str {
        self.text(
            "Aplicando atualização…",
            "Applying update…",
            "Aplicando actualización…",
        )
    }

    pub fn update_restarting(self) -> &'static str {
        self.text(
            "Atualização aplicada! Reiniciando MithrilZip…",
            "Update applied! Restarting MithrilZip…",
            "¡Actualización aplicada! Reiniciando MithrilZip…",
        )
    }

    pub fn update_busy_wait(self) -> &'static str {
        self.text(
            "Aguarde a conclusão da operação em andamento para atualizar.",
            "Wait for the active operation to finish before updating.",
            "Espera a que termine la operación actual antes de actualizar.",
        )
    }

    pub fn update_readonly_hint(self) -> &'static str {
        self.text(
            "Instalação gerenciada pelo sistema (somente leitura). Baixe pela página da release ou use seu gerenciador de pacotes.",
            "System-managed (read-only) installation. Download from the release page or use your package manager.",
            "Instalación gestionada por el sistema (solo lectura). Descarga desde la página de la versión o usa tu gestor de paquetes.",
        )
    }

    pub fn update_ready_restart(self) -> &'static str {
        self.text(
            "Atualização aplicada — reiniciando para a versão",
            "Update applied — restarting into version",
            "Actualización aplicada — reiniciando a la versión",
        )
    }

    pub fn update_restart_now(self) -> &'static str {
        self.text("Reiniciar agora", "Restart now", "Reiniciar ahora")
    }

    pub fn conflict_title(self) -> &'static str {
        self.text(
            "O destino já contém este item",
            "Destination already contains this item",
            "El destino ya contiene este elemento",
        )
    }

    pub fn conflict_subtitle(self) -> &'static str {
        self.text(
            "Escolha como deseja resolver o conflito antes de concluir a extração:",
            "Choose how to resolve the conflict before finishing extraction:",
            "Elige cómo resolver el conflicto antes de finalizar la extracción:",
        )
    }

    pub fn conflict_rename_label(self) -> &'static str {
        self.text("Novo nome:", "New name:", "Nuevo nombre:")
    }

    pub fn conflict_rename(self) -> &'static str {
        self.text("Renomear", "Rename", "Renombrar")
    }

    pub fn conflict_auto_rename(self) -> &'static str {
        self.text(
            "Renomear automaticamente",
            "Auto-rename",
            "Renombrar automáticamente",
        )
    }

    pub fn conflict_overwrite(self) -> &'static str {
        self.text("Substituir", "Overwrite", "Reemplazar")
    }

    pub fn conflict_skip(self) -> &'static str {
        self.text("Pular", "Skip", "Omitir")
    }

    pub fn conflict_apply_all(self) -> &'static str {
        self.text(
            "Aplicar a todos os conflitos",
            "Apply to all conflicts",
            "Aplicar a todos los conflictos",
        )
    }

    pub fn conflict_exists_error(self) -> &'static str {
        self.text(
            "Já existe um item com esse nome nesta pasta.",
            "An item with that name already exists in this folder.",
            "Ya existe un elemento con ese nombre en esta carpeta.",
        )
    }

    pub fn conflict_invalid_name(self) -> &'static str {
        self.text(
            "Nome inválido para arquivo ou pasta.",
            "Invalid file or folder name.",
            "Nombre no válido para archivo o carpeta.",
        )
    }

    fn from_locale(locale: &str) -> Option<Self> {
        let language = locale
            .trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
            .split(['-', '_', '.', '@'])
            .next()?;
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

    pub fn preview_button(self) -> &'static str {
        self.text("Espiar", "Preview", "Vista rápida")
    }

    pub fn preview_tooltip(self) -> &'static str {
        self.text(
            "Espiar item (Space)",
            "Quick preview (Space)",
            "Vista rápida (Space)",
        )
    }

    pub fn preview_close_tooltip(self) -> &'static str {
        self.text(
            "Fechar preview (Space ou Esc)",
            "Close preview (Space or Esc)",
            "Cerrar vista previa (Space o Esc)",
        )
    }

    pub fn preview_empty(self) -> &'static str {
        self.text(
            "Selecione um item para visualizar.",
            "Select an item to preview.",
            "Selecciona un elemento para previsualizar.",
        )
    }

    pub fn preview_loading(self) -> &'static str {
        self.text(
            "Carregando preview…",
            "Loading preview…",
            "Cargando vista previa…",
        )
    }

    pub fn preview_copy_text(self) -> &'static str {
        self.text("Copiar texto", "Copy text", "Copiar texto")
    }

    pub fn preview_copied(self) -> &'static str {
        self.text("Copiado!", "Copied!", "¡Copiado!")
    }

    pub fn preview_truncated_notice(self) -> &'static str {
        self.text(
            "Conteúdo truncado — exibindo os primeiros",
            "Content truncated — showing the first",
            "Contenido truncado — mostrando los primeros",
        )
    }

    pub fn preview_reason_directory(self) -> &'static str {
        self.text(
            "Pasta — pressione Enter ou clique duas vezes para abrir.",
            "Folder — press Enter or double-click to open.",
            "Carpeta — pulsa Enter o haz doble clic para abrir.",
        )
    }

    pub fn preview_reason_binary(self) -> &'static str {
        self.text(
            "Arquivo binário — visualização direta indisponível.",
            "Binary file — direct preview is not available.",
            "Archivo binario — vista previa directa no disponible.",
        )
    }

    pub fn preview_reason_too_large(self) -> &'static str {
        self.text(
            "Arquivo grande demais para preview rápido.",
            "File is too large for quick preview.",
            "Archivo demasiado grande para vista rápida.",
        )
    }

    pub fn preview_reason_password(self) -> &'static str {
        self.text(
            "Desbloqueie o pacote com senha para visualizar.",
            "Unlock the archive with its password to preview.",
            "Desbloquea el archivo con contraseña para visualizar.",
        )
    }

    pub fn preview_reason_special(self) -> &'static str {
        self.text(
            "Link ou item especial — visualização direta desativada por segurança.",
            "Link or special item — direct preview disabled for safety.",
            "Enlace o elemento especial — vista previa desactivada por seguridad.",
        )
    }

    pub fn preview_reason_unsupported(self) -> &'static str {
        self.text(
            "Este formato não suporta streaming direto para preview rápido.",
            "This format does not support direct streaming for quick preview.",
            "Este formato no admite streaming directo para vista rápida.",
        )
    }

    pub fn preview_reason_decode_failed(self) -> &'static str {
        self.text(
            "Não foi possível decodificar este arquivo para visualização.",
            "Could not decode this file for preview.",
            "No se pudo decodificar este archivo para visualizar.",
        )
    }

    pub fn preview_meta_name(self) -> &'static str {
        self.text("Nome", "Name", "Nombre")
    }

    pub fn preview_meta_uncompressed(self) -> &'static str {
        self.text("Tamanho", "Uncompressed", "Tamaño")
    }

    pub fn preview_meta_compressed(self) -> &'static str {
        self.text("Compactado", "Compressed", "Comprimido")
    }

    pub fn preview_meta_ratio(self) -> &'static str {
        self.text(
            "Taxa de compressão",
            "Compression ratio",
            "Tasa de compresión",
        )
    }

    pub fn preview_meta_modified(self) -> &'static str {
        self.text("Modificado", "Modified", "Modificado")
    }

    pub fn ark_extract_here(self) -> &'static str {
        self.text("Extrair aqui", "Extract here", "Extraer aquí")
    }

    pub fn ark_extract_all(self) -> &'static str {
        self.text("Extrair tudo…", "Extract all…", "Extraer todo…")
    }

    pub fn ark_extract_to(self) -> &'static str {
        self.text("Extrair para…", "Extract to…", "Extraer en…")
    }

    pub fn ark_extract_selection(self) -> &'static str {
        self.text(
            "Extrair seleção para…",
            "Extract selection to…",
            "Extraer selección en…",
        )
    }

    pub fn ark_add_files(self) -> &'static str {
        self.text("Adicionar arquivos…", "Add Files…", "Añadir archivos…")
    }

    pub fn ark_add_folder(self) -> &'static str {
        self.text("Adicionar pasta…", "Add Folder…", "Añadir carpeta…")
    }

    pub fn ark_find(self) -> &'static str {
        self.text("Buscar", "Find", "Buscar")
    }

    pub fn ark_open_external(self) -> &'static str {
        self.text(
            "Abrir em aplicativo externo",
            "Open in External Application",
            "Abrir en aplicación externa",
        )
    }

    pub fn ark_open_short(self) -> &'static str {
        self.text("Abrir externo", "Open", "Abrir externo")
    }

    pub fn ark_open_with(self) -> &'static str {
        self.text("Abrir com…", "Open With…", "Abrir con…")
    }

    pub fn ark_rename(self) -> &'static str {
        self.text("Renomear…", "Rename…", "Renombrar…")
    }

    pub fn ark_rename_title(self) -> &'static str {
        self.text(
            "Renomear no arquivo",
            "Rename in archive",
            "Renombrar en el archivo",
        )
    }

    pub fn ark_remove_from_archive(self) -> &'static str {
        self.text(
            "Remover do arquivo",
            "Remove from Archive",
            "Eliminar del archivo",
        )
    }

    pub fn ark_remove_short(self) -> &'static str {
        self.text("Remover", "Remove", "Eliminar")
    }

    pub fn ark_cut(self) -> &'static str {
        self.text("Recortar", "Cut", "Cortar")
    }

    pub fn ark_copy(self) -> &'static str {
        self.text("Copiar", "Copy", "Copiar")
    }

    pub fn ark_paste(self) -> &'static str {
        self.text("Colar", "Paste", "Pegar")
    }

    pub fn ark_comment_header(self) -> &'static str {
        self.text("Comentário", "Comment", "Comentario")
    }

    pub fn ark_columns(self) -> &'static str {
        self.text("Colunas", "Columns", "Columnas")
    }

    pub fn ark_col_compressed(self) -> &'static str {
        self.text("Comprimido", "Compressed", "Comprimido")
    }

    pub fn ark_col_rate(self) -> &'static str {
        self.text("Taxa", "Rate", "Tasa")
    }

    pub fn ark_col_crc(self) -> &'static str {
        self.text("CRC", "CRC", "CRC")
    }

    pub fn ark_col_method(self) -> &'static str {
        self.text("Método", "Method", "Método")
    }

    pub fn ark_col_mode(self) -> &'static str {
        self.text("Atributos", "Mode", "Modo")
    }

    pub fn ark_menu(self) -> &'static str {
        self.text("Menu", "Menu", "Menú")
    }

    pub fn readonly_multivolume(self) -> &'static str {
        self.text(
            "Arquivos divididos (multi-volume) são somente-leitura.",
            "Split / multi-volume archives are read-only.",
            "Los archivos divididos (multivolumen) son de solo lectura.",
        )
    }

    pub fn readonly_compressed_tar(self) -> &'static str {
        self.text(
            "Arquivos TAR compactados são somente-leitura.",
            "Compressed TAR archives are read-only.",
            "Los archivos TAR comprimidos son de solo lectura.",
        )
    }

    pub fn readonly_format(self, ext: &str) -> String {
        let label = if ext.is_empty() {
            self.text("Este formato", "This format", "Este formato")
        } else {
            ext
        };
        match self {
            Self::Pt => format!("Formato {label} é somente-leitura."),
            Self::En => format!("Format {label} is read-only."),
            Self::Es => format!("El formato {label} es de solo lectura."),
        }
    }

    pub fn disabled_select_file(self) -> &'static str {
        self.text(
            "Selecione um arquivo para esta ação.",
            "Select a single file for this action.",
            "Selecciona un archivo para esta acción.",
        )
    }

    pub fn disabled_folder_preview(self) -> &'static str {
        self.text(
            "Pastas não possuem preview direto.",
            "Folders do not support direct preview.",
            "Las carpetas no admiten vista previa directa.",
        )
    }

    pub fn disabled_select_item(self) -> &'static str {
        self.text(
            "Selecione ao menos um item.",
            "Select at least one item.",
            "Selecciona al menos un elemento.",
        )
    }

    pub fn disabled_clipboard_empty(self) -> &'static str {
        self.text(
            "Nada recortado ou copiado para colar.",
            "Nothing cut or copied to paste.",
            "No hay nada cortado o copiado para pegar.",
        )
    }

    pub fn status_cut_ready(self) -> &'static str {
        self.text(
            "Itens marcados para mover (Ctrl+V na pasta de destino).",
            "Items marked to move (Ctrl+V in the target folder).",
            "Elementos marcados para mover (Ctrl+V en la carpeta destino).",
        )
    }

    pub fn status_renamed(self) -> &'static str {
        self.text(
            "Item renomeado no arquivo",
            "Item renamed in archive",
            "Elemento renombrado en el archivo",
        )
    }

    pub fn status_moved(self) -> &'static str {
        self.text(
            "Itens movidos no arquivo",
            "Items moved in archive",
            "Elementos movidos en el archivo",
        )
    }

    pub fn status_duplicated(self) -> &'static str {
        self.text(
            "Itens colados no arquivo",
            "Items pasted into archive",
            "Elementos pegados en el archivo",
        )
    }

    pub fn status_opened_from_volume_one(self, primary_name: &str) -> String {
        match self {
            Lang::Pt => format!("Aberto a partir do volume 1 ({primary_name})"),
            Lang::En => format!("Opened from volume 1 ({primary_name})"),
            Lang::Es => format!("Abierto desde el volumen 1 ({primary_name})"),
        }
    }

    pub fn format_archive_error(self, error: &mithrilzip::archive::Error) -> String {
        use mithrilzip::archive::ErrorKind;

        let tech_label = self.text("Detalhe técnico:", "Technical detail:", "Detalle técnico:");
        let with_detail = |friendly: &str| {
            let detail = error.detail.trim();
            if detail.is_empty() {
                friendly.to_owned()
            } else {
                format!("{friendly}\n\n{tech_label} {detail}")
            }
        };

        match &error.kind {
            ErrorKind::MissingPrimaryVolume { expected_name } => match self {
                Lang::Pt => format!(
                    "Este arquivo é um volume secundário, mas o volume 1 ({expected_name}) não foi encontrado na mesma pasta.\n\nMantenha todas as partes na mesma pasta e abra o volume 1."
                ),
                Lang::En => format!(
                    "This file is a secondary volume, but volume 1 ({expected_name}) was not found in the same folder.\n\nKeep all parts in the same folder and open volume 1."
                ),
                Lang::Es => format!(
                    "Este archivo es un volumen secundario, pero no se encontró el volumen 1 ({expected_name}) en la misma carpeta.\n\nMantén todas las partes en la misma carpeta y abre el volumen 1."
                ),
            },
            ErrorKind::HeadersError => with_detail(self.text(
                "O cabeçalho do arquivo está corrompido ou incompleto (ou falta uma parte de um arquivo dividido).",
                "The archive header is corrupted or incomplete (or a part of a split archive is missing).",
                "La cabecera del archivo está dañada o incompleta (o falta una parte de un archivo dividido).",
            )),
            ErrorKind::UnexpectedEndOfArchive => with_detail(self.text(
                "Fim inesperado do arquivo. O download pode estar incompleto ou o arquivo foi truncado.",
                "Unexpected end of archive. The download may be incomplete or the file is truncated.",
                "Fin inesperado del archivo. La descarga puede estar incompleta o el archivo está truncado.",
            )),
            ErrorKind::CannotOpenAsArchive => with_detail(self.text(
                "Não foi possível abrir este item como um arquivo compactado válido.",
                "Could not open this file as a valid archive.",
                "No se pudo abrir este elemento como un archivo comprimido válido.",
            )),
            ErrorKind::MissingVolume => with_detail(self.text(
                "Falta um ou mais volumes deste arquivo dividido na mesma pasta.",
                "One or more volumes of this split archive are missing from the folder.",
                "Falta uno o más volúmenes de este archivo dividido en la misma carpeta.",
            )),
            ErrorKind::WrongPassword => with_detail(self.text(
                "Senha incorreta para este arquivo compactado.",
                "Incorrect password for this archive.",
                "Contraseña incorrecta para este archivo comprimido.",
            )),
            ErrorKind::Generic => error.to_string(),
        }
    }

    pub fn engine_label(self) -> &'static str {
        self.text("Motor", "Engine", "Motor")
    }

    pub fn engine_backend_name(self, kind: mithrilzip::archive::BackendKind) -> &'static str {
        match kind {
            mithrilzip::archive::BackendKind::NativeZip
            | mithrilzip::archive::BackendKind::NativeTar
            | mithrilzip::archive::BackendKind::NativeSevenZip
            | mithrilzip::archive::BackendKind::NativeIso
            | mithrilzip::archive::BackendKind::NativeDeb
            | mithrilzip::archive::BackendKind::NativeCab => {
                self.text("Rust nativo", "Native Rust", "Rust nativo")
            }
            mithrilzip::archive::BackendKind::SevenZip => "7-Zip",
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
                lang.credits_engine_section(),
                lang.credits_icons_section(),
                lang.credits_themes_section(),
                lang.assoc_menu_entry(),
                lang.assoc_title(),
                lang.assoc_subtitle(),
                lang.assoc_most_used(),
                lang.assoc_select_all(),
                lang.assoc_deselect_all(),
                lang.assoc_apply(),
                lang.assoc_refresh(),
                lang.assoc_group_primary(),
                lang.assoc_group_unix(),
                lang.assoc_group_other(),
                lang.assoc_status_default(),
                lang.assoc_status_registered(),
                lang.assoc_status_unassociated(),
                lang.assoc_badge_registered(),
                lang.assoc_confirm_banner(),
                lang.assoc_confirm_button(),
                lang.assoc_applied_ok(),
                lang.assoc_unsupported_platform(),
                lang.assoc_dolphin_button(),
                lang.assoc_dolphin_installed(),
                lang.assoc_dolphin_hint(),
                lang.clipboard_ready_archive(),
                lang.clipboard_ready_local(),
                lang.clipboard_linux_missing_tool(),
                lang.clipboard_linux_no_display(),
                lang.archive_paste_title(),
                lang.archive_paste_hint(),
                lang.update_available_short(),
                lang.update_available_label(),
                lang.update_open_release_page(),
                lang.update_check_auto(),
                lang.update_ready_restart(),
                lang.update_restart_now(),
                lang.preview_button(),
                lang.preview_tooltip(),
                lang.preview_close_tooltip(),
                lang.preview_empty(),
                lang.preview_loading(),
                lang.preview_copy_text(),
                lang.preview_copied(),
                lang.preview_truncated_notice(),
                lang.preview_reason_directory(),
                lang.preview_reason_binary(),
                lang.preview_reason_too_large(),
                lang.preview_reason_password(),
                lang.preview_reason_special(),
                lang.preview_reason_unsupported(),
                lang.preview_reason_decode_failed(),
                lang.preview_meta_name(),
                lang.preview_meta_uncompressed(),
                lang.preview_meta_compressed(),
                lang.preview_meta_ratio(),
                lang.preview_meta_modified(),
                lang.ark_extract_here(),
                lang.ark_extract_all(),
                lang.ark_extract_to(),
                lang.ark_extract_selection(),
                lang.ark_add_files(),
                lang.ark_add_folder(),
                lang.ark_find(),
                lang.ark_open_external(),
                lang.ark_open_short(),
                lang.ark_open_with(),
                lang.ark_rename(),
                lang.ark_rename_title(),
                lang.ark_remove_from_archive(),
                lang.ark_remove_short(),
                lang.ark_cut(),
                lang.ark_copy(),
                lang.ark_paste(),
                lang.ark_comment_header(),
                lang.ark_columns(),
                lang.ark_col_compressed(),
                lang.ark_col_rate(),
                lang.ark_col_crc(),
                lang.ark_col_method(),
                lang.ark_col_mode(),
                lang.ark_menu(),
                lang.readonly_multivolume(),
                lang.readonly_compressed_tar(),
                lang.disabled_select_file(),
                lang.disabled_folder_preview(),
                lang.disabled_select_item(),
                lang.disabled_clipboard_empty(),
                lang.status_cut_ready(),
                lang.status_renamed(),
                lang.status_moved(),
                lang.status_duplicated(),
            ] {
                assert!(!value.trim().is_empty());
            }
            assert!(
                lang.status_opened_from_volume_one("game.part1.rar")
                    .contains("game.part1.rar")
            );
            let missing_err = mithrilzip::archive::Error {
                detail: String::new(),
                needs_password: false,
                canceled: false,
                kind: mithrilzip::archive::ErrorKind::MissingPrimaryVolume {
                    expected_name: "game.part1.rar".to_owned(),
                },
            };
            assert!(
                lang.format_archive_error(&missing_err)
                    .contains("game.part1.rar")
            );
            for kind in [
                mithrilzip::archive::ErrorKind::HeadersError,
                mithrilzip::archive::ErrorKind::UnexpectedEndOfArchive,
                mithrilzip::archive::ErrorKind::CannotOpenAsArchive,
                mithrilzip::archive::ErrorKind::MissingVolume,
                mithrilzip::archive::ErrorKind::WrongPassword,
            ] {
                let err = mithrilzip::archive::Error {
                    detail: "Headers Error".to_owned(),
                    needs_password: false,
                    canceled: false,
                    kind,
                };
                let formatted = lang.format_archive_error(&err);
                assert!(formatted.contains("Headers Error"));
                assert!(formatted.lines().count() >= 3);
            }
        }
    }
}
