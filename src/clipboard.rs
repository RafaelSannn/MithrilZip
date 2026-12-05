use crate::{i18n::Lang, paste_progress::GlassProgress, platform, theme::Theme};
use mithrilzip::archive::{self, Archive, Engine, Error, Result};
use std::{
    cell::RefCell,
    mem::{ManuallyDrop, size_of},
    os::windows::ffi::OsStrExt,
    ptr,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};
use tempfile::TempDir;
use windows::{
    Win32::{
        Foundation::{
            DV_E_DVASPECT, DV_E_FORMATETC, DV_E_LINDEX, DV_E_TYMED, E_NOTIMPL, E_POINTER,
            ERROR_CANCELLED, GlobalFree, HGLOBAL, HWND, OLE_E_ADVISENOTSUPPORTED, S_OK,
            STG_E_READFAULT,
        },
        Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL},
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, CoCreateInstance, DATADIR_GET, DVASPECT_CONTENT, FORMATETC,
                IAdviseSink, IDataObject, IDataObject_Impl, IEnumFORMATETC, IEnumSTATDATA, IStream,
                STGM_READ, STGM_SHARE_DENY_WRITE, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL,
                TYMED_ISTREAM,
            },
            DataExchange::RegisterClipboardFormatW,
            Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
            Ole::{DROPEFFECT_COPY, OleInitialize, OleSetClipboard, OleUninitialize},
        },
        UI::Shell::{
            CFSTR_FILECONTENTS, CFSTR_FILEDESCRIPTORW, CFSTR_PREFERREDDROPEFFECT,
            CLSID_ProgressDialog, FD_ATTRIBUTES, FD_FILESIZE, FD_UNICODE, FILEDESCRIPTORW,
            IProgressDialog, PROGDLG_NOTIME, SHCreateMemStream, SHCreateStdEnumFmtEtc,
            SHCreateStreamOnFileEx,
        },
    },
    core::{BOOL, HRESULT, HSTRING, IUnknown, Interface, PCWSTR, Ref, implement},
};

pub(crate) struct Selection {
    engine: Engine,
    archive: Arc<Archive>,
    ids: Vec<usize>,
    password: Option<String>,
    entries: Vec<(String, FILEDESCRIPTORW)>,
}

impl Selection {
    pub(crate) fn new(
        engine: Engine,
        archive: Arc<Archive>,
        ids: Vec<usize>,
        folder: &str,
        password: Option<String>,
    ) -> Result<Self> {
        let entries = archive
            .clipboard_entries(&ids, folder, password.as_deref())?
            .into_iter()
            .map(|(entry, relative)| {
                let mut name = [0; 260];
                for (i, unit) in relative
                    .encode_utf16()
                    .map(|unit| {
                        if unit == u16::from(b'/') {
                            u16::from(b'\\')
                        } else {
                            unit
                        }
                    })
                    .enumerate()
                {
                    *name.get_mut(i).filter(|_| i < 259).ok_or_else(|| {
                        Error::new(format!(
                            "Path is too long for Explorer clipboard: {relative}"
                        ))
                    })? = unit;
                }
                let attribute = if entry.directory {
                    FILE_ATTRIBUTE_DIRECTORY
                } else {
                    FILE_ATTRIBUTE_NORMAL
                };
                let mut descriptor = FILEDESCRIPTORW {
                    dwFlags: (FD_ATTRIBUTES.0 | FD_UNICODE.0) as u32,
                    dwFileAttributes: attribute.0,
                    cFileName: name,
                    ..Default::default()
                };
                if let Some(size) = entry.size.filter(|_| !entry.directory) {
                    descriptor.dwFlags |= FD_FILESIZE.0 as u32;
                    descriptor.nFileSizeHigh = (size >> 32) as u32;
                    descriptor.nFileSizeLow = size as u32;
                }
                Ok((entry.path.clone(), descriptor))
            })
            .collect::<Result<Vec<_>>>()?;
        if entries.is_empty() || i32::try_from(entries.len()).is_err() {
            return Err(Error::new("Invalid clipboard selection size."));
        }
        Ok(Self {
            engine,
            archive,
            ids,
            password,
            entries,
        })
    }
}

#[derive(Clone, Copy)]
struct Formats {
    descriptors: u16,
    contents: u16,
    effect: u16,
}

impl Formats {
    fn register() -> windows::core::Result<Self> {
        let register = |format| {
            // These names are static, NUL-terminated shell format identifiers.
            let id = unsafe { RegisterClipboardFormatW(format) };
            u16::try_from(id)
                .ok()
                .filter(|id| *id != 0)
                .ok_or_else(windows::core::Error::from_thread)
        };
        Ok(Self {
            descriptors: register(CFSTR_FILEDESCRIPTORW)?,
            contents: register(CFSTR_FILECONTENTS)?,
            effect: register(CFSTR_PREFERREDDROPEFFECT)?,
        })
    }

    fn advertised(self) -> [FORMATETC; 3] {
        let format = |cf_format, lindex, tymed: i32| FORMATETC {
            cfFormat: cf_format,
            ptd: ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex,
            tymed: tymed as u32,
        };
        [
            format(self.descriptors, -1, TYMED_HGLOBAL.0),
            format(self.contents, 0, TYMED_ISTREAM.0),
            format(self.effect, -1, TYMED_HGLOBAL.0),
        ]
    }
}

pub(crate) struct Clipboard {
    current: Option<IDataObject>,
}

impl Clipboard {
    pub(crate) fn new() -> Result<Self> {
        // The UI event loop stays on this OLE apartment and pumps its messages.
        unsafe { OleInitialize(None) }.map_err(|err| Error::new(err.to_string()))?;
        Ok(Self { current: None })
    }

    pub(crate) fn copy(&mut self, selection: Selection, lang: Lang) -> Result<()> {
        let result = (|| -> windows::core::Result<()> {
            let object: IDataObject = VirtualFiles {
                selection,
                formats: Formats::register()?,
                storage: RefCell::new(None),
                lang,
            }
            .into();
            // Register metadata now. The data object supplies bytes only on a contents request.
            unsafe { OleSetClipboard(&object)? };
            self.current = Some(object);
            Ok(())
        })();
        result.map_err(|err| Error::new(err.to_string()))
    }

    pub(crate) fn check_owner(&mut self) -> bool {
        if let Some(object) = &self.current {
            // An S_FALSE result reports that the user has copied something else.
            if unsafe { windows_sys::Win32::System::Ole::OleIsCurrentClipboard(object.as_raw()) }
                == 1
            {
                self.current = None;
            }
        }
        self.current.is_some()
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        // S_FALSE means another application owns the clipboard. Do not flush delayed contents.
        unsafe {
            if let Some(object) = self.current.take()
                && windows_sys::Win32::System::Ole::OleIsCurrentClipboard(object.as_raw()) == 0
            {
                let _ = OleSetClipboard(None::<&IDataObject>);
            }
            OleUninitialize();
        }
    }
}

#[implement(IDataObject)]
struct VirtualFiles {
    selection: Selection,
    formats: Formats,
    storage: RefCell<Option<TempDir>>,
    lang: Lang,
}

impl VirtualFiles {
    fn validate(&self, format: &FORMATETC) -> HRESULT {
        if format.dwAspect != DVASPECT_CONTENT.0 {
            return DV_E_DVASPECT;
        }
        let content = format.cfFormat == self.formats.contents;
        let expected = if content {
            TYMED_ISTREAM
        } else if [self.formats.descriptors, self.formats.effect].contains(&format.cfFormat) {
            TYMED_HGLOBAL
        } else {
            return DV_E_FORMATETC;
        };
        if format.tymed & expected.0 as u32 == 0 {
            return DV_E_TYMED;
        }
        if (content
            && (format.lindex < 0 || format.lindex as usize >= self.selection.entries.len()))
            || (!content && format.lindex != -1)
        {
            return DV_E_LINDEX;
        }
        S_OK
    }

    fn descriptors(&self) -> windows::core::Result<STGMEDIUM> {
        let count = self.selection.entries.len();
        let size = size_of::<u32>() + count * size_of::<FILEDESCRIPTORW>();
        global_medium(size, |buffer| {
            // FILEGROUPDESCRIPTORW is a count followed by packed FILEDESCRIPTORW records.
            unsafe {
                buffer.cast::<u32>().write_unaligned(count as u32);
                let array = buffer.add(size_of::<u32>()).cast::<FILEDESCRIPTORW>();
                for (i, (_, descriptor)) in self.selection.entries.iter().enumerate() {
                    array.add(i).write_unaligned(*descriptor);
                }
            }
        })
    }

    fn contents(&self, index: usize) -> windows::core::Result<IStream> {
        let (relative, descriptor) = &self.selection.entries[index];
        if descriptor.dwFileAttributes == FILE_ATTRIBUTE_DIRECTORY.0 {
            return unsafe { SHCreateMemStream(None) }.ok_or_else(|| STG_E_READFAULT.into());
        }
        let mut storage = self.storage.try_borrow_mut().map_err(|_| STG_E_READFAULT)?;
        if storage.is_none() {
            let staged = self.prepare_selection().map_err(|err| {
                let code = if err.canceled {
                    HRESULT::from_win32(ERROR_CANCELLED.0)
                } else {
                    STG_E_READFAULT
                };
                windows::core::Error::new(code, err.to_string())
            })?;
            *storage = Some(staged);
        }
        let stage = storage.as_ref().ok_or(STG_E_READFAULT)?;
        let path = stage.path().join(relative);
        let name = path
            .as_os_str()
            .encode_wide()
            .chain([0])
            .collect::<Vec<_>>();
        unsafe {
            SHCreateStreamOnFileEx(
                PCWSTR(name.as_ptr()),
                STGM_READ.0 | STGM_SHARE_DENY_WRITE.0,
                0,
                false,
                None::<&IStream>,
            )
        }
    }

    fn prepare_selection(&self) -> Result<TempDir> {
        // Capture the paste target before the user can switch windows during extraction.
        let owner =
            HWND(unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() });
        let selection = &self.selection;
        let cancel = &AtomicBool::new(false);
        let percent = Arc::new(AtomicU8::new(0));
        let engine = selection
            .engine
            .clone()
            .with_extract_progress(percent.clone());
        let (running, completion) = mpsc::channel::<()>();
        thread::scope(|scope| {
            let worker = scope.spawn(move || -> Result<TempDir> {
                let _running = running;
                let stage = platform::staging("clipboard")?;
                engine.extract(
                    &selection.archive,
                    stage.path(),
                    Some(&selection.ids),
                    selection.password.as_deref(),
                    cancel,
                )?;
                Ok(stage)
            });

            // GetData blocks the app's event loop, so the paste dialog renders independently.
            let mut dialog = if completion.recv_timeout(Duration::from_millis(300))
                == Err(mpsc::RecvTimeoutError::Timeout)
            {
                PasteDialog::new(self.lang, owner)
            } else {
                None
            };
            if let Some(dialog) = &mut dialog {
                let mut last_percent = None;
                let mut finished = false;
                loop {
                    if dialog.canceled() {
                        cancel.store(true, Ordering::Relaxed);
                    }
                    if finished {
                        break;
                    }
                    let value = percent.load(Ordering::Relaxed).min(99);
                    if dialog.restore_shell_if_needed(self.lang, owner)
                        || last_percent != Some(value)
                    {
                        dialog.update(value);
                        last_percent = Some(value);
                    }
                    finished = completion.recv_timeout(Duration::from_millis(50))
                        != Err(mpsc::RecvTimeoutError::Timeout);
                }
            }
            let stage = worker
                .join()
                .map_err(|_| Error::new("Clipboard extraction worker failed."))??;
            archive::check(cancel)?;
            if let Some(mut dialog) = dialog {
                dialog.update(100);
            }
            Ok(stage)
        })
    }
}

enum PasteDialog {
    Glass(GlassProgress),
    Shell(PasteProgress),
}

impl PasteDialog {
    fn new(lang: Lang, owner: HWND) -> Option<Self> {
        let theme = Theme::load();
        if theme.is_glass()
            && let Ok(dialog) = GlassProgress::start(theme, lang, owner.0)
        {
            return Some(Self::Glass(dialog));
        }
        PasteProgress::new(lang, owner).ok().map(Self::Shell)
    }

    fn canceled(&self) -> bool {
        match self {
            Self::Glass(dialog) => dialog.canceled(),
            Self::Shell(dialog) => unsafe { dialog.0.HasUserCancelled() }.as_bool(),
        }
    }

    fn restore_shell_if_needed(&mut self, lang: Lang, owner: HWND) -> bool {
        if let Self::Glass(dialog) = self
            && dialog.failed()
            && let Ok(fallback) = PasteProgress::new(lang, owner)
        {
            *self = Self::Shell(fallback);
            true
        } else {
            false
        }
    }

    fn update(&mut self, percent: u8) {
        match self {
            Self::Glass(dialog) => dialog.update(percent),
            Self::Shell(dialog) => dialog.update(percent),
        }
    }
}

struct PasteProgress(IProgressDialog);

impl PasteProgress {
    fn new(lang: Lang, owner: HWND) -> windows::core::Result<Self> {
        unsafe {
            let dialog: IProgressDialog = CoCreateInstance(
                &CLSID_ProgressDialog,
                None::<&IUnknown>,
                CLSCTX_INPROC_SERVER,
            )?;
            dialog.SetTitle(windows::core::w!("MithrilZip"))?;
            let message = HSTRING::from(lang.text(
                "Preparando arquivos para colar no Explorador…",
                "Preparing files to paste in File Explorer…",
                "Preparando archivos para pegar en el Explorador…",
            ));
            dialog.SetLine(1, &message, false, None)?;
            dialog.StartProgressDialog(
                (!owner.0.is_null()).then_some(owner),
                None::<&IUnknown>,
                PROGDLG_NOTIME,
                None,
            )?;
            Ok(Self(dialog))
        }
    }

    fn update(&self, percent: u8) {
        let label = HSTRING::from(format!("{percent}%"));
        unsafe {
            let _ = self.0.SetProgress(u32::from(percent), 100);
            let _ = self.0.SetLine(2, &label, false, None);
        }
    }
}

impl Drop for PasteProgress {
    fn drop(&mut self) {
        unsafe {
            let _ = self.0.StopProgressDialog();
        }
    }
}

fn global_medium(size: usize, fill: impl FnOnce(*mut u8)) -> windows::core::Result<STGMEDIUM> {
    // OLE owns a movable allocation on success and releases it through ReleaseStgMedium.
    unsafe {
        let handle: HGLOBAL = GlobalAlloc(GMEM_MOVEABLE, size)?;
        let buffer = GlobalLock(handle).cast::<u8>();
        if buffer.is_null() {
            let error = windows::core::Error::from_thread();
            let _ = GlobalFree(Some(handle));
            return Err(error);
        }
        fill(buffer);
        let _ = GlobalUnlock(handle);
        Ok(STGMEDIUM {
            tymed: TYMED_HGLOBAL.0 as u32,
            u: STGMEDIUM_0 { hGlobal: handle },
            pUnkForRelease: ManuallyDrop::new(None),
        })
    }
}

impl IDataObject_Impl for VirtualFiles_Impl {
    fn GetData(&self, format: *const FORMATETC) -> windows::core::Result<STGMEDIUM> {
        let format = unsafe { format.as_ref() }.ok_or(E_POINTER)?;
        self.validate(format).ok()?;
        if format.cfFormat == self.formats.descriptors {
            self.descriptors()
        } else if format.cfFormat == self.formats.effect {
            global_medium(size_of::<u32>(), |buffer| unsafe {
                buffer.cast::<u32>().write_unaligned(DROPEFFECT_COPY.0);
            })
        } else {
            let stream = self.contents(format.lindex as usize)?;
            Ok(STGMEDIUM {
                tymed: TYMED_ISTREAM.0 as u32,
                u: STGMEDIUM_0 {
                    pstm: ManuallyDrop::new(Some(stream)),
                },
                pUnkForRelease: ManuallyDrop::new(None),
            })
        }
    }

    fn QueryGetData(&self, format: *const FORMATETC) -> HRESULT {
        unsafe { format.as_ref() }.map_or(E_POINTER, |format| self.validate(format))
    }

    fn EnumFormatEtc(&self, direction: u32) -> windows::core::Result<IEnumFORMATETC> {
        if direction == DATADIR_GET.0 as u32 {
            unsafe { SHCreateStdEnumFmtEtc(&self.formats.advertised()) }
        } else {
            Err(E_NOTIMPL.into())
        }
    }

    fn GetDataHere(&self, _: *const FORMATETC, _: *mut STGMEDIUM) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn GetCanonicalFormatEtc(&self, _: *const FORMATETC, output: *mut FORMATETC) -> HRESULT {
        if let Some(output) = unsafe { output.as_mut() } {
            output.ptd = ptr::null_mut();
        }
        E_NOTIMPL
    }

    fn SetData(
        &self,
        _: *const FORMATETC,
        _: *const STGMEDIUM,
        _: BOOL,
    ) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn DAdvise(
        &self,
        _: *const FORMATETC,
        _: u32,
        _: Ref<IAdviseSink>,
    ) -> windows::core::Result<u32> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }

    fn DUnadvise(&self, _: u32) -> windows::core::Result<()> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }

    fn EnumDAdvise(&self) -> windows::core::Result<IEnumSTATDATA> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mithrilzip::archive::{CreateOptions, FORMATS};
    use std::fs;
    use windows::Win32::System::Ole::ReleaseStgMedium;

    #[test]
    fn only_a_contents_request_extracts_the_selection() {
        let Ok(engine) = Engine::discover() else {
            return;
        };
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("files.zip");
        let first = temp.path().join("paste.txt");
        let second = temp.path().join("ignore.txt");
        fs::write(&first, b"clipboard payload").unwrap();
        fs::write(&second, b"unselected").unwrap();
        let cancel = AtomicBool::new(false);
        engine
            .create(
                &path,
                &[first, second],
                CreateOptions {
                    format: FORMATS[0],
                    level: 1,
                    password: None,
                    headers: false,
                },
                &cancel,
            )
            .unwrap();
        let archive = Arc::new(engine.open(&path, None, &cancel).unwrap());
        let id = archive
            .entries
            .iter()
            .position(|entry| entry.path == "paste.txt")
            .unwrap();
        let _apartment = Clipboard::new().unwrap();
        let files = VirtualFiles {
            selection: Selection::new(engine, archive, vec![id], "", None).unwrap(),
            formats: Formats::register().unwrap(),
            storage: RefCell::new(None),
            lang: Lang::En,
        };
        let [descriptor, content, _] = files.formats.advertised();
        assert_eq!(files.validate(&descriptor), S_OK);
        assert_eq!(files.validate(&content), S_OK);
        let mut metadata = files.descriptors().unwrap();
        unsafe { ReleaseStgMedium(&mut metadata) };
        assert!(files.storage.borrow().is_none());

        let stream = files.contents(0).unwrap();
        let mut bytes = [0u8; 17];
        let mut read = 0;
        unsafe {
            stream.Read(
                bytes.as_mut_ptr().cast(),
                bytes.len() as u32,
                Some(&mut read),
            )
        }
        .ok()
        .unwrap();
        assert_eq!(&bytes[..read as usize], b"clipboard payload");
        drop(stream);
        let staging = files.storage.borrow();
        assert!(!staging.as_ref().unwrap().path().join("ignore.txt").exists());
    }
}
