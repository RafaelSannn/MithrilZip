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

    pub fn load() -> Self {
        env::var("MITHRILZIP_LANG")
            .ok()
            .or_else(|| config().and_then(|file| fs::read_to_string(file).ok()))
            .or_else(|| env::var("LANG").ok())
            .map(|value| match value.trim().get(..2) {
                Some("en") => Self::En,
                Some("es") => Self::Es,
                _ => Self::Pt,
            })
            .unwrap_or(Self::Pt)
    }

    pub fn save(self) {
        if let Some(file) = config()
            && let Some(folder) = file.parent()
            && fs::create_dir_all(folder).is_ok()
        {
            let _ = fs::write(file, self.code());
        }
    }
}

fn config() -> Option<PathBuf> {
    if cfg!(windows) {
        env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else {
        env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
    }
    .map(|root| root.join("MithrilZip").join("language"))
}
