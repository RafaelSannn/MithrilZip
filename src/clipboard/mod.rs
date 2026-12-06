#[cfg(windows)]
mod stream;
#[cfg(windows)]
mod win32_ole;

#[cfg(windows)]
pub(crate) use win32_ole::{Clipboard, Selection, drag_archive, drag_local, drag_threshold};

/// Platform-agnostic clipboard/drag facade stub for non-Windows hosts (implemented in Phase 3 for Linux).
#[cfg(not(windows))]
#[allow(dead_code)]
mod unix_stub {
    use crate::{i18n::Lang, theme::Theme};
    use mithrilzip::archive::{Archive, Engine, Error, Result};
    use std::{
        path::{Path, PathBuf},
        sync::Arc,
    };

    pub(crate) struct Selection;

    impl Selection {
        pub(crate) fn new(
            _engine: Engine,
            _archive: Arc<Archive>,
            _ids: Vec<usize>,
            _folder: &str,
            _password: Option<String>,
        ) -> Result<Self> {
            Err(Error::new(
                "Selective clipboard copy is not yet supported on this platform.",
            ))
        }
    }

    pub(crate) struct Clipboard;

    impl Clipboard {
        pub(crate) fn new() -> Result<Self> {
            Ok(Self)
        }

        pub(crate) fn copy(&mut self, _selection: Selection, _lang: Lang) -> Result<()> {
            Err(Error::new(
                "Selective clipboard copy is not yet supported on this platform.",
            ))
        }

        pub(crate) fn check_owner(&mut self) -> bool {
            false
        }

        pub(crate) fn clear_if_matches(&mut self, _targets: &[PathBuf]) {}
    }

    pub(crate) fn drag_threshold() -> f32 {
        8.0
    }

    pub(crate) fn drag_archive(
        _selection: Selection,
        _lang: Lang,
        _label: &str,
        _count: usize,
        _is_dir: bool,
        _theme: Theme,
    ) -> Result<()> {
        Err(Error::new(
            "Drag-and-drop export is not yet supported on this platform.",
        ))
    }

    pub(crate) fn drag_local(
        _paths: &[PathBuf],
        _label: &str,
        _is_dir: bool,
        _is_archive: bool,
        _theme: Theme,
    ) -> Result<bool> {
        let _ = Path::new("");
        Ok(false)
    }
}

#[cfg(not(windows))]
#[allow(unused_imports)]
pub(crate) use unix_stub::{Clipboard, Selection, drag_archive, drag_local, drag_threshold};
