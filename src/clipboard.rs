use crate::{
    i18n::Lang,
    paste_progress::{GlassProgress, ProgressPhase},
    platform,
    theme::Theme,
};
use mithrilzip::archive::{self, Archive, Engine, Error, Result};
use std::{
    cell::RefCell,
    fs::File,
    io::{BufReader, Read as _, Seek as _, SeekFrom},
    mem::{ManuallyDrop, size_of},
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    ptr,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};
use tempfile::TempDir;
use windows::{
    Win32::{
        Foundation::{
            COLORREF, DATA_S_SAMEFORMATETC, DRAGDROP_S_CANCEL, DRAGDROP_S_DROP,
            DRAGDROP_S_USEDEFAULTCURSORS, DV_E_DVASPECT, DV_E_FORMATETC, DV_E_LINDEX, DV_E_TYMED,
            E_INVALIDARG, E_NOTIMPL, E_POINTER, ERROR_CANCELLED, GlobalFree, HANDLE, HGLOBAL, HWND,
            OLE_E_ADVISENOTSUPPORTED, POINT, RECT, S_FALSE, S_OK, SIZE, STG_E_ACCESSDENIED,
            STG_E_INVALIDFUNCTION, STG_E_READFAULT,
        },
        Graphics::Gdi::{
            BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection,
            DIB_RGB_COLORS, DT_CALCRECT, DT_END_ELLIPSIS, DT_LEFT, DT_SINGLELINE, DT_VCENTER,
            DeleteDC, DeleteObject, DrawTextW, FONT_CHARSET, FONT_CLIP_PRECISION,
            FONT_OUTPUT_PRECISION, FONT_QUALITY, HBITMAP, HFONT, SelectObject, SetBkMode,
            SetTextColor, TRANSPARENT,
        },
        Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL},
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, CoCreateInstance, CoWaitForMultipleHandles, DATADIR_GET,
                DVASPECT_CONTENT, FORMATETC, IAdviseSink, IBindCtx, IDataObject, IDataObject_Impl,
                IEnumFORMATETC, IEnumSTATDATA, ISequentialStream_Impl, IStream, IStream_Impl,
                LOCKTYPE, Marshal::CoMarshalInterThreadInterfaceInStream, STATFLAG, STATSTG, STGC,
                STGM, STGMEDIUM, STGMEDIUM_0, STGTY_STREAM, STREAM_SEEK, STREAM_SEEK_CUR,
                STREAM_SEEK_END, STREAM_SEEK_SET, TYMED_HGLOBAL, TYMED_ISTREAM, TYMED_NULL,
            },
            DataExchange::{GetClipboardSequenceNumber, RegisterClipboardFormatW},
            Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock},
            Ole::{
                CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_MOVE, DROPEFFECT_NONE,
                DoDragDrop, IDropSource, IDropSource_Impl, IOleWindow, OleInitialize,
                OleSetClipboard, OleUninitialize, ReleaseStgMedium,
            },
            SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS},
        },
        UI::Shell::{
            CFSTR_FILECONTENTS, CFSTR_FILEDESCRIPTORW, CFSTR_LOGICALPERFORMEDDROPEFFECT,
            CFSTR_PERFORMEDDROPEFFECT, CFSTR_PREFERREDDROPEFFECT, CLSID_DragDropHelper,
            CLSID_ProgressDialog, DROPFILES, FD_ATTRIBUTES, FD_FILESIZE, FD_UNICODE,
            FILEDESCRIPTORW, IDataObjectAsyncCapability, IDataObjectAsyncCapability_Impl,
            IDragSourceHelper, IProgressDialog, PROGDLG_NOMINIMIZE, PROGDLG_NOTIME,
            SHCreateMemStream, SHCreateStdEnumFmtEtc, SHDRAGIMAGE,
        },
    },
    core::{BOOL, HRESULT, HSTRING, IUnknown, Interface, PCWSTR, PWSTR, Ref, implement},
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
    preferred_effect: u16,
    performed_effect: u16,
    logical_effect: u16,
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
            preferred_effect: register(CFSTR_PREFERREDDROPEFFECT)?,
            performed_effect: register(CFSTR_PERFORMEDDROPEFFECT)?,
            logical_effect: register(CFSTR_LOGICALPERFORMEDDROPEFFECT)?,
        })
    }

    fn advertised(self) -> [FORMATETC; 3] {
        [
            format_etc(self.descriptors, -1, TYMED_HGLOBAL.0),
            format_etc(self.contents, 0, TYMED_ISTREAM.0),
            format_etc(self.preferred_effect, -1, TYMED_HGLOBAL.0),
        ]
    }
}

fn format_etc(cf_format: u16, lindex: i32, tymed: i32) -> FORMATETC {
    FORMATETC {
        cfFormat: cf_format,
        ptd: ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex,
        tymed: tymed as u32,
    }
}

struct SyncHandle(windows_sys::Win32::Foundation::HANDLE);
unsafe impl Send for SyncHandle {}
unsafe impl Sync for SyncHandle {}

struct MarshaledObject(*mut core::ffi::c_void);
unsafe impl Send for MarshaledObject {}

impl MarshaledObject {
    fn from_data_object(object: &IDataObject) -> windows::core::Result<Self> {
        let stream = unsafe { CoMarshalInterThreadInterfaceInStream(&IDataObject::IID, object)? };
        Ok(Self(stream.into_raw()))
    }

    fn into_proxy(mut self) -> windows::core::Result<IDataObject> {
        #[link(name = "ole32")]
        unsafe extern "system" {
            fn CoGetInterfaceAndReleaseStream(
                pstm: *mut core::ffi::c_void,
                riid: *const windows_core::GUID,
                ppv: *mut *mut core::ffi::c_void,
            ) -> HRESULT;
        }
        let raw = std::mem::replace(&mut self.0, ptr::null_mut());
        let mut out = ptr::null_mut();
        // Win32 always releases `raw` inside CoGetInterfaceAndReleaseStream.
        let hr = unsafe { CoGetInterfaceAndReleaseStream(raw, &IDataObject::IID, &mut out) };
        hr.ok()?;
        Ok(unsafe { IDataObject::from_raw(out) })
    }
}

impl Drop for MarshaledObject {
    fn drop(&mut self) {
        if !self.0.is_null() {
            let raw = std::mem::replace(&mut self.0, ptr::null_mut());
            drop(unsafe { IStream::from_raw(raw) });
        }
    }
}

struct ClipboardSlot {
    token: u64,
    canceled: Arc<AtomicBool>,
    object: IDataObject,
}

#[derive(Default)]
struct OleWorkerState {
    current: Option<ClipboardSlot>,
    next_token: u64,
}

const PROGRESS_IPC_THROTTLE_MS: u64 = 75;
const STREAM_READ_BUFFER_BYTES: usize = 512 * 1024;
const TRACKER_TOUCH_STRIDE_BYTES: u64 = 256 * 1024;
const MAX_PEEK_MESSAGES_PER_SLICE: usize = 16;

struct TransferTracker {
    total_files: usize,
    total_bytes: AtomicU64,
    staging_done: AtomicBool,
    bytes_read: AtomicU64,
    files_eof: AtomicUsize,
    active_streams: AtomicUsize,
    shell_ended: AtomicBool,
    in_operation: AtomicBool,
    canceled: Arc<AtomicBool>,
    completed: AtomicBool,
    started_at: Instant,
    last_activity_ms: AtomicU64,
    last_ipc_ms: AtomicU64,
    all_eof_at_ms: AtomicU64,
}

impl TransferTracker {
    fn new(
        entries: &[(String, FILEDESCRIPTORW)],
        canceled: Arc<AtomicBool>,
        in_operation: bool,
    ) -> Self {
        let mut total_files = 0usize;
        let mut total_bytes = 0u64;
        for (_, descriptor) in entries {
            if descriptor.dwFileAttributes != FILE_ATTRIBUTE_DIRECTORY.0 {
                total_files += 1;
                let size = (u64::from(descriptor.nFileSizeHigh) << 32)
                    | u64::from(descriptor.nFileSizeLow);
                total_bytes = total_bytes.saturating_add(size);
            }
        }
        Self {
            total_files,
            total_bytes: AtomicU64::new(total_bytes),
            staging_done: AtomicBool::new(false),
            bytes_read: AtomicU64::new(0),
            files_eof: AtomicUsize::new(0),
            active_streams: AtomicUsize::new(0),
            shell_ended: AtomicBool::new(false),
            in_operation: AtomicBool::new(in_operation),
            canceled,
            completed: AtomicBool::new(false),
            started_at: Instant::now(),
            last_activity_ms: AtomicU64::new(0),
            last_ipc_ms: AtomicU64::new(0),
            all_eof_at_ms: AtomicU64::new(0),
        }
    }

    fn set_total_bytes(&self, bytes: u64) {
        if bytes > 0 {
            self.total_bytes.store(bytes, Ordering::Release);
        }
    }

    fn elapsed_ms(&self) -> u64 {
        self.started_at.elapsed().as_millis() as u64
    }

    fn touch(&self) {
        self.last_activity_ms
            .store(self.elapsed_ms().max(1), Ordering::Release);
    }

    fn try_claim_ipc_tick(&self, now_ms: u64) -> bool {
        let mut last = self.last_ipc_ms.load(Ordering::Acquire);
        loop {
            if last != 0 && now_ms.saturating_sub(last) < PROGRESS_IPC_THROTTLE_MS {
                return false;
            }
            match self.last_ipc_ms.compare_exchange_weak(
                last,
                now_ms.max(1),
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return true,
                Err(actual) => last = actual,
            }
        }
    }

    fn mark_staging_done(&self) {
        self.staging_done.store(true, Ordering::Release);
        let now = self.elapsed_ms().max(1);
        self.last_activity_ms.store(now, Ordering::Release);
        if self.total_files == 0 {
            self.all_eof_at_ms.store(now, Ordering::Release);
        }
    }

    fn on_stream_open(&self) {
        self.active_streams.fetch_add(1, Ordering::AcqRel);
        self.all_eof_at_ms.store(0, Ordering::Release);
        self.touch();
    }

    /// Lock-free hot path called from `StagingFileStream::Read` / `CopyTo`.
    /// Returns `true` at most once per `PROGRESS_IPC_THROTTLE_MS` when an IPC refresh is due.
    fn on_bytes_read(&self, count: u64) -> bool {
        if count == 0 {
            return false;
        }
        let prev = self.bytes_read.fetch_add(count, Ordering::Relaxed);
        let next = prev.saturating_add(count);
        if prev / TRACKER_TOUCH_STRIDE_BYTES == next / TRACKER_TOUCH_STRIDE_BYTES {
            return false;
        }
        let now = self.elapsed_ms().max(1);
        self.last_activity_ms.store(now, Ordering::Release);
        self.try_claim_ipc_tick(now)
    }

    fn on_stream_eof(&self) {
        self.files_eof.fetch_add(1, Ordering::AcqRel);
        self.touch();
    }

    fn on_stream_drop(&self) {
        let prev = self.active_streams.fetch_sub(1, Ordering::AcqRel);
        let now = self.elapsed_ms().max(1);
        self.last_activity_ms.store(now, Ordering::Release);
        if prev <= 1 && self.files_eof.load(Ordering::Acquire) >= self.total_files {
            let _ =
                self.all_eof_at_ms
                    .compare_exchange(0, now, Ordering::AcqRel, Ordering::Acquire);
        }
    }

    fn mark_shell_ended(&self) {
        self.in_operation.store(false, Ordering::Release);
        self.shell_ended.store(true, Ordering::Release);
        self.touch();
    }

    fn phase1_percent(extract_percent: u8) -> u8 {
        ((u32::from(extract_percent.min(100)) * 69) / 100) as u8
    }

    fn phase2_fraction(&self) -> f64 {
        if self.completed.load(Ordering::Acquire) {
            return 1.0;
        }
        let total = self.total_bytes.load(Ordering::Acquire);
        if total > 0 {
            (self.bytes_read.load(Ordering::Relaxed).min(total) as f64) / (total as f64)
        } else if self.total_files > 0 {
            (self.files_eof.load(Ordering::Acquire).min(self.total_files) as f64)
                / (self.total_files as f64)
        } else {
            1.0
        }
    }

    fn phase2_inner_percent(&self) -> u8 {
        if self.completed.load(Ordering::Acquire) {
            return 100;
        }
        (self.phase2_fraction() * 100.0).round().clamp(0.0, 99.0) as u8
    }

    fn phase2_percent(&self) -> u8 {
        if self.completed.load(Ordering::Acquire) {
            return 100;
        }
        (70 + (self.phase2_fraction() * 29.0).round() as u8).clamp(70, 99)
    }

    fn should_finish(&self, now_ms: u64) -> bool {
        if !self.staging_done.load(Ordering::Acquire) {
            return false;
        }
        let active = self.active_streams.load(Ordering::Acquire);
        let last = self.last_activity_ms.load(Ordering::Acquire);
        if self.canceled.load(Ordering::Acquire) {
            return active == 0 || now_ms.saturating_sub(last) >= 500;
        }
        if active > 0 {
            return false;
        }
        if self.shell_ended.load(Ordering::Acquire) {
            return true;
        }
        if self.files_eof.load(Ordering::Acquire) >= self.total_files {
            if !self.in_operation.load(Ordering::Acquire) {
                return true;
            }
            let eof_at = self.all_eof_at_ms.load(Ordering::Acquire);
            if eof_at > 0 && now_ms.saturating_sub(eof_at) >= 1_200 {
                return true;
            }
        }
        // Watchdog if Explorer aborted silently or user canceled a Shell conflict dialog.
        now_ms.saturating_sub(last) >= 8_000
    }

    fn mark_completed(&self) {
        self.completed.store(true, Ordering::Release);
    }

    #[cfg(test)]
    fn is_completed(&self) -> bool {
        self.completed.load(Ordering::Acquire)
    }
}

fn compute_staged_bytes(stage_root: &Path, entries: &[(String, FILEDESCRIPTORW)]) -> u64 {
    let mut total = 0u64;
    for (relative, descriptor) in entries {
        if descriptor.dwFileAttributes != FILE_ATTRIBUTE_DIRECTORY.0
            && let Ok(meta) = std::fs::metadata(stage_root.join(relative))
        {
            total = total.saturating_add(meta.len());
        }
    }
    total
}

struct ActiveTransfer {
    dialog: Option<PasteDialog>,
    tracker: Arc<TransferTracker>,
    storage: Arc<Mutex<Option<Arc<TempDir>>>>,
    owner: HWND,
    lang: Lang,
    last_sent: Option<(u8, u8)>,
    last_ipc_at: Instant,
    phase2_started: Instant,
}

thread_local! {
    static ACTIVE_TRANSFERS: RefCell<Vec<ActiveTransfer>> = const { RefCell::new(Vec::new()) };
}

fn register_active_transfer(transfer: ActiveTransfer) {
    ACTIVE_TRANSFERS.with(|list| {
        list.borrow_mut().push(transfer);
    });
}

fn has_active_transfers() -> bool {
    ACTIVE_TRANSFERS.with(|list| !list.borrow().is_empty())
}

fn clear_active_transfers() {
    ACTIVE_TRANSFERS.with(|list| {
        let mut items = list.borrow_mut();
        for item in items.drain(..) {
            item.tracker.canceled.store(true, Ordering::Release);
            item.tracker.mark_completed();
            if let Ok(mut storage) = item.storage.lock() {
                *storage = None;
            }
        }
    });
}

fn poll_active_transfers() {
    ACTIVE_TRANSFERS.with(|list| {
        let Ok(mut items) = list.try_borrow_mut() else {
            return;
        };
        let mut idx = 0;
        while idx < items.len() {
            let remove = {
                let item = &mut items[idx];
                let now_ms = item.tracker.elapsed_ms();
                let done = item.tracker.should_finish(now_ms);
                if !done
                    && item.dialog.is_none()
                    && item.phase2_started.elapsed() >= Duration::from_millis(300)
                {
                    item.dialog = PasteDialog::new(item.lang, item.owner);
                }
                if let Some(dialog) = &mut item.dialog {
                    if dialog.canceled() {
                        item.tracker.canceled.store(true, Ordering::Release);
                    }
                    let overall = item.tracker.phase2_percent().min(99);
                    let inner = item.tracker.phase2_inner_percent().min(99);
                    let restored = dialog.restore_shell_if_needed(item.lang, item.owner);
                    let changed = item.last_sent != Some((overall, inner));
                    let due = item.last_sent.is_none()
                        || item.last_ipc_at.elapsed()
                            >= Duration::from_millis(PROGRESS_IPC_THROTTLE_MS);
                    if restored || (changed && due) {
                        dialog.update(overall, inner, ProgressPhase::Finalizing);
                        item.last_sent = Some((overall, inner));
                        item.last_ipc_at = Instant::now();
                    }
                }
                if done {
                    item.tracker.mark_completed();
                    if let Some(mut dialog) = item.dialog.take()
                        && !item.tracker.canceled.load(Ordering::Acquire)
                    {
                        dialog.update(100, 100, ProgressPhase::Finalizing);
                    }
                    if let Ok(mut storage) = item.storage.lock() {
                        *storage = None;
                    }
                    platform::ole_log(&format!(
                        "finish transfer files_eof={}/{} bytes={}/{}",
                        item.tracker.files_eof.load(Ordering::Acquire),
                        item.tracker.total_files,
                        item.tracker.bytes_read.load(Ordering::Relaxed),
                        item.tracker.total_bytes.load(Ordering::Acquire)
                    ));
                    true
                } else {
                    false
                }
            };
            if remove {
                items.remove(idx);
            } else {
                idx += 1;
            }
        }
    });
}

impl OleWorkerState {
    fn clear_current(&mut self) {
        clear_active_transfers();
        if let Some(slot) = self.current.take() {
            slot.canceled.store(true, Ordering::Release);
            unsafe {
                if windows_sys::Win32::System::Ole::OleIsCurrentClipboard(slot.object.as_raw()) == 0
                {
                    let _ = OleSetClipboard(None::<&IDataObject>);
                }
            }
        }
    }
}

type OleJob = Box<dyn FnOnce(&mut OleWorkerState) + Send>;

struct OleApartment {
    tx: mpsc::Sender<OleJob>,
    wake: SyncHandle,
}

impl OleApartment {
    fn global() -> Result<&'static Self> {
        static WORKER: OnceLock<std::result::Result<OleApartment, String>> = OnceLock::new();
        let entry = WORKER.get_or_init(|| Self::spawn().map_err(|err| err.to_string()));
        entry.as_ref().map_err(|msg| Error::new(msg.clone()))
    }

    fn spawn() -> Result<Self> {
        let (tx, rx) = mpsc::channel::<OleJob>();
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<SyncHandle>>(1);
        thread::Builder::new()
            .name("mithrilzip-ole".into())
            .spawn(move || {
                use windows_sys::Win32::System::Threading::{CreateEventW, INFINITE};
                use windows_sys::Win32::UI::WindowsAndMessaging::{
                    DispatchMessageW, MSG, MWMO_ALERTABLE, MWMO_INPUTAVAILABLE,
                    MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW, QS_ALLINPUT,
                    TranslateMessage, WM_QUIT,
                };

                let _ole = match OleScope::enter() {
                    Ok(scope) => scope,
                    Err(err) => {
                        let _ = ready_tx.send(Err(err));
                        return;
                    }
                };
                let wake_raw = unsafe { CreateEventW(ptr::null(), 0, 0, ptr::null()) };
                if wake_raw.is_null() {
                    let _ = ready_tx.send(Err(Error::new(
                        windows::core::Error::from_thread().to_string(),
                    )));
                    return;
                }
                if ready_tx.send(Ok(SyncHandle(wake_raw))).is_err() {
                    unsafe {
                        let _ = windows_sys::Win32::Foundation::CloseHandle(wake_raw);
                    }
                    return;
                }

                // Dedicated COM STA loop keeps OleSetClipboard and marshaled drag objects off the eframe UI thread.
                let mut state = OleWorkerState::default();
                let mut msg = MSG::default();
                'outer: loop {
                    // Cap the PeekMessageW burst so back-to-back Explorer COM RPC stream reads
                    // cannot starve progress polling during multi-hundred-MB transfers.
                    let mut processed = 0usize;
                    while processed < MAX_PEEK_MESSAGES_PER_SLICE
                        && unsafe { PeekMessageW(&mut msg, ptr::null_mut(), 0, 0, PM_REMOVE) } != 0
                    {
                        if msg.message == WM_QUIT {
                            break 'outer;
                        }
                        unsafe {
                            TranslateMessage(&msg);
                            DispatchMessageW(&msg);
                        }
                        processed += 1;
                    }
                    while let Ok(job) = rx.try_recv() {
                        job(&mut state);
                    }
                    poll_active_transfers();
                    if processed >= MAX_PEEK_MESSAGES_PER_SLICE {
                        continue;
                    }
                    let timeout_ms = if has_active_transfers() { 50 } else { INFINITE };
                    unsafe {
                        MsgWaitForMultipleObjectsEx(
                            1,
                            &wake_raw,
                            timeout_ms,
                            QS_ALLINPUT,
                            MWMO_INPUTAVAILABLE | MWMO_ALERTABLE,
                        );
                    }
                }
                state.clear_current();
                unsafe {
                    let _ = windows_sys::Win32::Foundation::CloseHandle(wake_raw);
                }
            })
            .map_err(|err| Error::new(err.to_string()))?;

        let wake = ready_rx
            .recv()
            .map_err(|_| Error::new("OLE background apartment failed to start."))??;
        Ok(Self { tx, wake })
    }

    fn run_sync<R: Send + 'static>(
        &self,
        f: impl FnOnce(&mut OleWorkerState) -> R + Send + 'static,
    ) -> Result<R> {
        let (done_tx, done_rx) = mpsc::sync_channel::<R>(1);
        self.tx
            .send(Box::new(move |state| {
                let _ = done_tx.send(f(state));
            }))
            .map_err(|_| Error::new("OLE background worker is no longer running."))?;
        unsafe {
            let _ = windows_sys::Win32::System::Threading::SetEvent(self.wake.0);
        }
        done_rx
            .recv()
            .map_err(|_| Error::new("OLE background worker stopped unexpectedly."))
    }
}

pub(crate) struct Clipboard {
    entry: Option<(u64, PathBuf, u32)>,
}

impl Clipboard {
    pub(crate) fn new() -> Result<Self> {
        let _ = OleApartment::global()?;
        Ok(Self { entry: None })
    }

    pub(crate) fn copy(&mut self, selection: Selection, lang: Lang) -> Result<()> {
        platform::ole_log("OleSetClipboard begin");
        let archive_path = selection.archive.path.clone();
        let (token, seq) = OleApartment::global()?.run_sync(move |state| {
            state.clear_current();
            let formats = Formats::register().map_err(|err| Error::new(err.to_string()))?;
            let files = windows_core::ComObject::new(VirtualFiles::new(selection, formats, lang));
            let canceled = files.canceled.clone();
            let object: IDataObject = files.to_interface();
            // Register metadata now on the background COM STA thread; bytes extract only on GetData(CFSTR_FILECONTENTS).
            unsafe { OleSetClipboard(&object) }.map_err(|err| Error::new(err.to_string()))?;
            state.next_token += 1;
            let token = state.next_token;
            state.current = Some(ClipboardSlot {
                token,
                canceled,
                object,
            });
            let seq = unsafe { GetClipboardSequenceNumber() };
            platform::ole_log(&format!("OleSetClipboard ok token={token} seq={seq}"));
            Ok::<_, Error>((token, seq))
        })??;
        self.entry = Some((token, archive_path, seq));
        Ok(())
    }

    pub(crate) fn check_owner(&mut self) -> bool {
        if let Some((_, _, seq)) = &self.entry
            && unsafe { GetClipboardSequenceNumber() } != *seq
        {
            self.entry = None;
        }
        self.entry.is_some()
    }

    pub(crate) fn clear_if_matches(&mut self, targets: &[PathBuf]) {
        let Some((token, archive_path, _)) = &self.entry else {
            return;
        };
        if !targets
            .iter()
            .any(|target| same_or_ancestor(archive_path, target))
        {
            return;
        }
        let token = *token;
        self.entry = None;
        if let Ok(apt) = OleApartment::global() {
            let _ = apt.run_sync(move |state| {
                if state
                    .current
                    .as_ref()
                    .is_some_and(|slot| slot.token == token)
                {
                    state.clear_current();
                }
            });
        }
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        let Some((token, _, _)) = self.entry.take() else {
            return;
        };
        if let Ok(apt) = OleApartment::global() {
            // S_FALSE means another application owns the clipboard. Never call OleFlushClipboard.
            let _ = apt.run_sync(move |state| {
                if state
                    .current
                    .as_ref()
                    .is_some_and(|slot| slot.token == token)
                {
                    state.clear_current();
                }
            });
        }
    }
}

fn same_or_ancestor(candidate: &Path, root: &Path) -> bool {
    let norm = |p: &Path| p.to_string_lossy().replace('/', "\\").to_ascii_lowercase();
    let cand = norm(candidate);
    let base = norm(root);
    let base = base.trim_end_matches('\\');
    cand == base
        || cand
            .strip_prefix(base)
            .is_some_and(|rest| rest.starts_with('\\'))
}

pub(crate) fn drag_threshold() -> f32 {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXDRAG, SM_CYDRAG};
    let cx = unsafe { GetSystemMetrics(SM_CXDRAG) };
    let cy = unsafe { GetSystemMetrics(SM_CYDRAG) };
    (cx.max(cy) as f32).max(6.0)
}

pub(crate) fn drag_archive(
    selection: Selection,
    badge_label: &str,
    count: usize,
    is_dir: bool,
    is_archive: bool,
    theme: Theme,
    lang: Lang,
) -> Result<()> {
    let _ole = OleScope::enter()?;
    let label = badge_label.to_owned();
    let marshaled = OleApartment::global()?.run_sync(move |_| {
        let formats = Formats::register().map_err(|err| Error::new(err.to_string()))?;
        let object: IDataObject = VirtualFiles::new(selection, formats, lang).into();
        attach_drag_image(&object, &label, count, is_dir, is_archive, theme);
        MarshaledObject::from_data_object(&object).map_err(|err| Error::new(err.to_string()))
    })??;
    let proxy = marshaled
        .into_proxy()
        .map_err(|err| Error::new(err.to_string()))?;
    let source: IDropSource = DragSource.into();
    let mut effect = DROPEFFECT_NONE;
    platform::ole_log("DoDragDrop archive start");
    let hr = unsafe { DoDragDrop(&proxy, &source, DROPEFFECT_COPY, &mut effect) };
    platform::ole_log(&format!(
        "DoDragDrop archive end hr=0x{:08x} effect={}",
        hr.0 as u32, effect.0
    ));
    if hr != DRAGDROP_S_DROP && hr != DRAGDROP_S_CANCEL && hr.is_err() {
        return Err(Error::new(hr.message()));
    }
    Ok(())
}

pub(crate) fn drag_local(
    paths: &[PathBuf],
    badge_label: &str,
    is_dir: bool,
    is_archive: bool,
    theme: Theme,
) -> Result<bool> {
    if paths.is_empty() {
        return Ok(false);
    }
    let _ole = OleScope::enter()?;
    let owned_paths = paths.to_vec();
    let label = badge_label.to_owned();
    let count = owned_paths.len();
    let (marshaled, performed) = OleApartment::global()?.run_sync(move |_| {
        let formats = Formats::register().map_err(|err| Error::new(err.to_string()))?;
        let local = windows_core::ComObject::new(LocalFiles::new(owned_paths, formats));
        let performed = local.performed_effect.clone();
        let object: IDataObject = local.to_interface();
        attach_drag_image(&object, &label, count, is_dir, is_archive, theme);
        let stream = MarshaledObject::from_data_object(&object)
            .map_err(|err| Error::new(err.to_string()))?;
        Ok::<_, Error>((stream, performed))
    })??;
    let proxy = marshaled
        .into_proxy()
        .map_err(|err| Error::new(err.to_string()))?;
    let source: IDropSource = DragSource.into();
    let mut effect = DROPEFFECT_NONE;
    platform::ole_log("DoDragDrop local start");
    let hr = unsafe {
        DoDragDrop(
            &proxy,
            &source,
            DROPEFFECT_COPY | DROPEFFECT_MOVE,
            &mut effect,
        )
    };
    platform::ole_log(&format!(
        "DoDragDrop local end hr=0x{:08x} effect={}",
        hr.0 as u32, effect.0
    ));
    if hr != DRAGDROP_S_DROP && hr != DRAGDROP_S_CANCEL && hr.is_err() {
        return Err(Error::new(hr.message()));
    }
    let moved = effect == DROPEFFECT_MOVE || performed.load(Ordering::Acquire) == DROPEFFECT_MOVE.0;
    Ok(hr == DRAGDROP_S_DROP && moved)
}

struct OleScope;

impl OleScope {
    fn enter() -> Result<Self> {
        unsafe { OleInitialize(None) }.map_err(|err| Error::new(err.to_string()))?;
        Ok(Self)
    }
}

impl Drop for OleScope {
    fn drop(&mut self) {
        unsafe { OleUninitialize() };
    }
}

struct EventHandle(HANDLE);

impl EventHandle {
    fn manual_reset() -> Result<Self> {
        let handle = unsafe {
            windows_sys::Win32::System::Threading::CreateEventW(ptr::null(), 1, 0, ptr::null())
        };
        if handle.is_null() {
            return Err(Error::new(windows::core::Error::from_thread().to_string()));
        }
        Ok(Self(HANDLE(handle)))
    }

    fn wait_pumping(&self, timeout_ms: u32) -> bool {
        // Pump COM STA RPC messages while waiting so Explorer never deadlocks on cross-process calls.
        unsafe { CoWaitForMultipleHandles(0, timeout_ms, &[self.0]).is_ok() }
    }
}

impl Drop for EventHandle {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

struct StoredFormat(FORMATETC, STGMEDIUM);
unsafe impl Send for StoredFormat {}
unsafe impl Sync for StoredFormat {}

struct ExtraFormats {
    items: Mutex<Vec<StoredFormat>>,
}

impl ExtraFormats {
    fn new() -> Self {
        Self {
            items: Mutex::new(Vec::new()),
        }
    }

    fn matches(stored: &FORMATETC, query: &FORMATETC) -> bool {
        let tymed_ok = if stored.tymed == TYMED_NULL.0 as u32 && query.tymed == 0 {
            true
        } else {
            (query.tymed & stored.tymed) != 0
        };
        let lindex_ok = stored.lindex == query.lindex || stored.lindex == -1 || query.lindex == -1;
        stored.cfFormat == query.cfFormat
            && stored.dwAspect == query.dwAspect
            && lindex_ok
            && tymed_ok
    }

    fn has(&self, format: &FORMATETC) -> bool {
        self.items
            .lock()
            .is_ok_and(|items| items.iter().any(|item| Self::matches(&item.0, format)))
    }

    fn get(&self, format: &FORMATETC) -> windows::core::Result<Option<STGMEDIUM>> {
        let items = self.items.lock().map_err(|_| E_POINTER)?;
        let Some(StoredFormat(_, medium)) =
            items.iter().find(|item| Self::matches(&item.0, format))
        else {
            return Ok(None);
        };
        clone_medium(medium).map(Some)
    }

    fn set(
        &self,
        format: &FORMATETC,
        medium: &STGMEDIUM,
        release: bool,
    ) -> windows::core::Result<()> {
        let mut stored_format = *format;
        stored_format.ptd = ptr::null_mut();
        let owned = if release {
            unsafe { ptr::read(medium) }
        } else {
            clone_medium(medium)?
        };
        let mut items = self.items.lock().map_err(|_| E_POINTER)?;
        if let Some(pos) = items.iter().position(|StoredFormat(existing, _)| {
            existing.cfFormat == stored_format.cfFormat
                && existing.dwAspect == stored_format.dwAspect
                && existing.lindex == stored_format.lindex
        }) {
            let mut old = std::mem::replace(&mut items[pos], StoredFormat(stored_format, owned));
            unsafe { ReleaseStgMedium(&mut old.1) };
        } else {
            items.push(StoredFormat(stored_format, owned));
        }
        Ok(())
    }

    fn append_formats(&self, target: &mut Vec<FORMATETC>) {
        let Ok(items) = self.items.lock() else {
            return;
        };
        for StoredFormat(fmt, _) in items.iter() {
            if !target.iter().any(|existing| {
                existing.cfFormat == fmt.cfFormat
                    && existing.dwAspect == fmt.dwAspect
                    && existing.lindex == fmt.lindex
            }) {
                target.push(*fmt);
            }
        }
    }
}

impl Drop for ExtraFormats {
    fn drop(&mut self) {
        if let Ok(mut items) = self.items.lock() {
            for StoredFormat(_, mut medium) in items.drain(..) {
                unsafe { ReleaseStgMedium(&mut medium) };
            }
        }
    }
}

fn clone_medium(medium: &STGMEDIUM) -> windows::core::Result<STGMEDIUM> {
    if medium.tymed == TYMED_NULL.0 as u32 {
        return Ok(STGMEDIUM::default());
    }
    if medium.tymed == TYMED_HGLOBAL.0 as u32 {
        let src = unsafe { medium.u.hGlobal };
        let bytes = clone_hglobal(src)?;
        return Ok(STGMEDIUM {
            tymed: TYMED_HGLOBAL.0 as u32,
            u: STGMEDIUM_0 { hGlobal: bytes },
            pUnkForRelease: ManuallyDrop::new(None),
        });
    }
    if medium.tymed == TYMED_ISTREAM.0 as u32 {
        let stream_opt = unsafe { &*medium.u.pstm };
        if let Some(stream) = stream_opt {
            return Ok(STGMEDIUM {
                tymed: TYMED_ISTREAM.0 as u32,
                u: STGMEDIUM_0 {
                    pstm: ManuallyDrop::new(Some(stream.clone())),
                },
                pUnkForRelease: ManuallyDrop::new(None),
            });
        }
    }
    Err(DV_E_TYMED.into())
}

fn clone_hglobal(src: HGLOBAL) -> windows::core::Result<HGLOBAL> {
    if src.0.is_null() {
        return Err(E_POINTER.into());
    }
    let size = unsafe { GlobalSize(src) };
    let dst = unsafe { GlobalAlloc(GMEM_MOVEABLE, size.max(1))? };
    let src_ptr = unsafe { GlobalLock(src) };
    if src_ptr.is_null() {
        unsafe {
            let _ = GlobalFree(Some(dst));
        }
        return Err(windows::core::Error::from_thread());
    }
    let dst_ptr = unsafe { GlobalLock(dst) };
    if dst_ptr.is_null() {
        unsafe {
            let _ = GlobalUnlock(src);
            let _ = GlobalFree(Some(dst));
        }
        return Err(windows::core::Error::from_thread());
    }
    if size > 0 {
        unsafe { ptr::copy_nonoverlapping(src_ptr.cast::<u8>(), dst_ptr.cast::<u8>(), size) };
    }
    unsafe {
        let _ = GlobalUnlock(dst);
        let _ = GlobalUnlock(src);
    }
    Ok(dst)
}

fn read_effect_from_medium(medium: &STGMEDIUM) -> Option<u32> {
    if medium.tymed != TYMED_HGLOBAL.0 as u32 {
        return None;
    }
    let hglobal = unsafe { medium.u.hGlobal };
    if hglobal.0.is_null() || unsafe { GlobalSize(hglobal) } < size_of::<u32>() {
        return None;
    }
    let locked = unsafe { GlobalLock(hglobal) };
    if locked.is_null() {
        return None;
    }
    let value = unsafe { locked.cast::<u32>().read_unaligned() };
    unsafe {
        let _ = GlobalUnlock(hglobal);
    }
    Some(value)
}

#[implement(IStream)]
struct StagingFileStream {
    path: PathBuf,
    file: Mutex<Option<BufReader<File>>>,
    pos: AtomicU64,
    size: u64,
    stage: Mutex<Option<Arc<TempDir>>>,
    canceled: Arc<AtomicBool>,
    tracker: Option<Arc<TransferTracker>>,
    eof_recorded: AtomicBool,
    logged_read: AtomicBool,
}

impl StagingFileStream {
    fn open(
        path: &std::path::Path,
        stage: Arc<TempDir>,
        canceled: Arc<AtomicBool>,
        tracker: Option<Arc<TransferTracker>>,
    ) -> Result<Self> {
        let file = platform::open_shared_read(path)?;
        let size = file.metadata()?.len();
        if let Some(tracker) = &tracker {
            tracker.on_stream_open();
        }
        Ok(Self {
            path: path.to_path_buf(),
            file: Mutex::new(Some(BufReader::with_capacity(
                STREAM_READ_BUFFER_BYTES,
                file,
            ))),
            pos: AtomicU64::new(0),
            size,
            stage: Mutex::new(Some(stage)),
            canceled,
            tracker,
            eof_recorded: AtomicBool::new(false),
            logged_read: AtomicBool::new(false),
        })
    }

    fn record_eof(&self) {
        if !self.eof_recorded.swap(true, Ordering::AcqRel)
            && let Some(tracker) = &self.tracker
        {
            tracker.on_stream_eof();
        }
    }
}

impl Drop for StagingFileStream {
    fn drop(&mut self) {
        if let Ok(mut file) = self.file.lock() {
            *file = None;
        }
        if let Ok(mut stage) = self.stage.lock() {
            *stage = None;
        }
        if self.size == 0 {
            self.record_eof();
        }
        if let Some(tracker) = &self.tracker {
            tracker.on_stream_drop();
        }
    }
}

impl ISequentialStream_Impl for StagingFileStream_Impl {
    fn Read(&self, pv: *mut core::ffi::c_void, cb: u32, pcbread: *mut u32) -> HRESULT {
        if !pcbread.is_null() {
            unsafe { *pcbread = 0 };
        }
        if cb == 0 {
            return S_OK;
        }
        if pv.is_null() {
            return E_POINTER;
        }
        if self.canceled.load(Ordering::Acquire) {
            return HRESULT::from_win32(ERROR_CANCELLED.0);
        }
        if !self.logged_read.swap(true, Ordering::AcqRel) {
            platform::ole_log(&format!("IStream::Read first size={}", self.size));
        }
        let Ok(mut guard) = self.file.lock() else {
            return STG_E_READFAULT;
        };
        let current_pos = self.pos.load(Ordering::Acquire);
        if current_pos >= self.size {
            *guard = None;
            self.record_eof();
            platform::ole_log("IStream::Read eof read=0");
            return S_FALSE;
        }
        if guard.is_none() {
            let Ok(mut reopened) = platform::open_shared_read(&self.path) else {
                return STG_E_READFAULT;
            };
            if reopened.seek(SeekFrom::Start(current_pos)).is_err() {
                return STG_E_READFAULT;
            }
            *guard = Some(BufReader::with_capacity(STREAM_READ_BUFFER_BYTES, reopened));
        }
        let buf = unsafe { std::slice::from_raw_parts_mut(pv.cast::<u8>(), cb as usize) };
        let mut total = 0usize;
        let mut hit_eof = false;
        while total < buf.len() {
            if self.canceled.load(Ordering::Acquire) {
                return HRESULT::from_win32(ERROR_CANCELLED.0);
            }
            let Some(file) = guard.as_mut() else {
                hit_eof = true;
                break;
            };
            match file.read(&mut buf[total..]) {
                Ok(0) => {
                    hit_eof = true;
                    break;
                }
                Ok(n) => {
                    total += n;
                }
                Err(_) => return STG_E_READFAULT,
            }
        }
        let new_pos = if total > 0 {
            self.pos
                .fetch_add(total as u64, Ordering::AcqRel)
                .saturating_add(total as u64)
        } else {
            current_pos
        };
        // Release the OS file handle immediately upon reaching EOF instead of waiting for IUnknown::Release.
        if hit_eof || new_pos >= self.size {
            *guard = None;
            self.record_eof();
        }
        drop(guard);
        if total > 0
            && let Some(tracker) = &self.tracker
            && tracker.on_bytes_read(total as u64)
        {
            poll_active_transfers();
        }
        if !pcbread.is_null() {
            unsafe { *pcbread = total as u32 };
        }
        if total < cb as usize {
            platform::ole_log(&format!("IStream::Read eof read={total}"));
            S_FALSE
        } else {
            S_OK
        }
    }

    fn Write(&self, _: *const core::ffi::c_void, _: u32, pcbwritten: *mut u32) -> HRESULT {
        if !pcbwritten.is_null() {
            unsafe { *pcbwritten = 0 };
        }
        STG_E_ACCESSDENIED
    }
}

impl IStream_Impl for StagingFileStream_Impl {
    fn Seek(
        &self,
        dlibmove: i64,
        dworigin: STREAM_SEEK,
        plibnewposition: *mut u64,
    ) -> windows::core::Result<()> {
        let current = self.pos.load(Ordering::Acquire);
        let target = match dworigin {
            STREAM_SEEK_SET => u64::try_from(dlibmove).map_err(|_| E_INVALIDARG)?,
            STREAM_SEEK_CUR => current.checked_add_signed(dlibmove).ok_or(E_INVALIDARG)?,
            STREAM_SEEK_END => self.size.checked_add_signed(dlibmove).ok_or(E_INVALIDARG)?,
            _ => return Err(E_INVALIDARG.into()),
        };
        let mut guard = self.file.lock().map_err(|_| STG_E_READFAULT)?;
        if let Some(file) = guard.as_mut() {
            file.seek(SeekFrom::Start(target))
                .map_err(|_| STG_E_INVALIDFUNCTION)?;
        }
        self.pos.store(target, Ordering::Release);
        if !plibnewposition.is_null() {
            unsafe { *plibnewposition = target };
        }
        Ok(())
    }

    fn SetSize(&self, _: u64) -> windows::core::Result<()> {
        Err(STG_E_ACCESSDENIED.into())
    }

    fn CopyTo(
        &self,
        pstm: Ref<IStream>,
        cb: u64,
        pcbread: *mut u64,
        pcbwritten: *mut u64,
    ) -> windows::core::Result<()> {
        let dst = pstm.ok()?;
        let mut total_read = 0u64;
        let mut total_written = 0u64;
        let mut buf = vec![0u8; STREAM_READ_BUFFER_BYTES];
        while total_read < cb {
            if self.canceled.load(Ordering::Acquire) {
                return Err(HRESULT::from_win32(ERROR_CANCELLED.0).into());
            }
            let chunk_len = ((cb - total_read) as usize).min(buf.len()) as u32;
            let mut got = 0u32;
            let hr = self.Read(buf.as_mut_ptr().cast(), chunk_len, &mut got);
            if hr.is_err() {
                return Err(hr.into());
            }
            if got == 0 {
                break;
            }
            total_read += u64::from(got);
            let mut written_total = 0usize;
            while written_total < got as usize {
                let mut wrote = 0u32;
                let part = &buf[written_total..got as usize];
                let whr =
                    unsafe { dst.Write(part.as_ptr().cast(), part.len() as u32, Some(&mut wrote)) };
                if whr.is_err() {
                    return Err(whr.into());
                }
                if wrote == 0 {
                    return Err(STG_E_READFAULT.into());
                }
                written_total += wrote as usize;
                total_written += u64::from(wrote);
            }
        }
        if !pcbread.is_null() {
            unsafe { *pcbread = total_read };
        }
        if !pcbwritten.is_null() {
            unsafe { *pcbwritten = total_written };
        }
        Ok(())
    }

    fn Commit(&self, _: &STGC) -> windows::core::Result<()> {
        Ok(())
    }

    fn Revert(&self) -> windows::core::Result<()> {
        Err(STG_E_ACCESSDENIED.into())
    }

    fn LockRegion(&self, _: u64, _: u64, _: &LOCKTYPE) -> windows::core::Result<()> {
        Err(STG_E_INVALIDFUNCTION.into())
    }

    fn UnlockRegion(&self, _: u64, _: u64, _: u32) -> windows::core::Result<()> {
        Err(STG_E_INVALIDFUNCTION.into())
    }

    fn Stat(&self, pstatstg: *mut STATSTG, _grfstatflag: &STATFLAG) -> windows::core::Result<()> {
        let stat = unsafe { pstatstg.as_mut() }.ok_or(E_POINTER)?;
        *stat = STATSTG {
            pwcsName: PWSTR::null(),
            r#type: STGTY_STREAM.0 as u32,
            cbSize: self.size,
            grfMode: STGM(0),
            ..Default::default()
        };
        Ok(())
    }

    fn Clone(&self) -> windows::core::Result<IStream> {
        let pos = self.pos.load(Ordering::Acquire);
        let stage = self.stage.lock().map_err(|_| STG_E_READFAULT)?.clone();
        let file = if pos < self.size {
            let mut reopened =
                platform::open_shared_read(&self.path).map_err(|_| STG_E_READFAULT)?;
            if pos > 0 {
                reopened
                    .seek(SeekFrom::Start(pos))
                    .map_err(|_| STG_E_READFAULT)?;
            }
            Some(BufReader::with_capacity(STREAM_READ_BUFFER_BYTES, reopened))
        } else {
            None
        };
        Ok(StagingFileStream {
            path: self.path.clone(),
            file: Mutex::new(file),
            pos: AtomicU64::new(pos),
            size: self.size,
            stage: Mutex::new(stage),
            canceled: self.canceled.clone(),
            tracker: None,
            eof_recorded: AtomicBool::new(self.eof_recorded.load(Ordering::Acquire)),
            logged_read: AtomicBool::new(false),
        }
        .into())
    }
}

#[implement(IDataObject, IDataObjectAsyncCapability)]
struct VirtualFiles {
    selection: Selection,
    formats: Formats,
    storage: Arc<Mutex<Option<Arc<TempDir>>>>,
    tracker: Mutex<Option<Arc<TransferTracker>>>,
    prepare_lock: Mutex<()>,
    preparing_tid: AtomicU32,
    canceled: Arc<AtomicBool>,
    lang: Lang,
    async_mode: AtomicBool,
    in_operation: AtomicBool,
    performed_effect: AtomicU32,
    extra: ExtraFormats,
}

impl VirtualFiles {
    fn new(selection: Selection, formats: Formats, lang: Lang) -> Self {
        Self {
            selection,
            formats,
            storage: Arc::new(Mutex::new(None)),
            tracker: Mutex::new(None),
            prepare_lock: Mutex::new(()),
            preparing_tid: AtomicU32::new(0),
            canceled: Arc::new(AtomicBool::new(false)),
            lang,
            async_mode: AtomicBool::new(true),
            in_operation: AtomicBool::new(false),
            performed_effect: AtomicU32::new(0),
            extra: ExtraFormats::new(),
        }
    }

    fn validate(&self, format: &FORMATETC) -> HRESULT {
        if self.extra.has(format) {
            return S_OK;
        }
        if format.dwAspect != DVASPECT_CONTENT.0 {
            return DV_E_DVASPECT;
        }
        let content = format.cfFormat == self.formats.contents;
        let expected = if content {
            TYMED_ISTREAM
        } else if [
            self.formats.descriptors,
            self.formats.preferred_effect,
            self.formats.performed_effect,
            self.formats.logical_effect,
        ]
        .contains(&format.cfFormat)
        {
            TYMED_HGLOBAL
        } else {
            return DV_E_FORMATETC;
        };
        if format.tymed & expected.0 as u32 == 0 {
            return DV_E_TYMED;
        }
        if (content
            && (format.lindex < 0 || format.lindex as usize >= self.selection.entries.len()))
            || (!content && format.lindex != -1 && format.lindex != 0)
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
        let stage = if let Some(existing) = self
            .storage
            .lock()
            .map_err(|_| STG_E_READFAULT)?
            .as_ref()
            .cloned()
        {
            existing
        } else {
            let tid = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
            if self.preparing_tid.load(Ordering::Acquire) == tid {
                return Err(STG_E_READFAULT.into());
            }
            let _prep = self.prepare_lock.lock().map_err(|_| STG_E_READFAULT)?;
            if let Some(existing) = self
                .storage
                .lock()
                .map_err(|_| STG_E_READFAULT)?
                .as_ref()
                .cloned()
            {
                existing
            } else {
                self.preparing_tid.store(tid, Ordering::Release);
                let res = self.prepare_selection();
                self.preparing_tid.store(0, Ordering::Release);
                let (staged, active_transfer) = res.map_err(|err| {
                    let code = if err.canceled {
                        HRESULT::from_win32(ERROR_CANCELLED.0)
                    } else {
                        STG_E_READFAULT
                    };
                    windows::core::Error::new(code, err.to_string())
                })?;
                let arc = Arc::new(staged);
                *self.storage.lock().map_err(|_| STG_E_READFAULT)? = Some(arc.clone());
                register_active_transfer(active_transfer);
                arc
            }
        };
        let tracker = self.tracker.lock().map_err(|_| STG_E_READFAULT)?.clone();
        let path = stage.path().join(relative);
        let stream = StagingFileStream::open(&path, stage, self.canceled.clone(), tracker)
            .map_err(|_| windows::core::Error::from(STG_E_READFAULT))?;
        poll_active_transfers();
        Ok(stream.into())
    }

    fn prepare_selection(&self) -> Result<(TempDir, ActiveTransfer)> {
        let owner =
            HWND(unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() });
        let selection = &self.selection;
        let cancel = &*self.canceled;
        cancel.store(false, Ordering::Release);
        let tracker = Arc::new(TransferTracker::new(
            &selection.entries,
            self.canceled.clone(),
            self.in_operation.load(Ordering::Acquire),
        ));
        if let Ok(mut slot) = self.tracker.lock() {
            *slot = Some(tracker.clone());
        }
        let percent = Arc::new(AtomicU8::new(0));
        let engine = selection
            .engine
            .clone()
            .with_extract_progress(percent.clone());
        let event = EventHandle::manual_reset()?;
        let done = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::sync_channel::<Result<TempDir>>(1);
        thread::scope(|scope| {
            let done_flag = done.clone();
            let event_ptr = event.0.0 as usize;
            scope.spawn(move || {
                let res = (|| -> Result<TempDir> {
                    let stage = platform::staging("clipboard")?;
                    engine.extract(
                        &selection.archive,
                        stage.path(),
                        Some(&selection.ids),
                        selection.password.as_deref(),
                        cancel,
                    )?;
                    Ok(stage)
                })();
                done_flag.store(true, Ordering::Release);
                let _ = tx.send(res);
                unsafe {
                    let _ = windows_sys::Win32::System::Threading::SetEvent(event_ptr as _);
                }
            });

            if !done.load(Ordering::Acquire) {
                event.wait_pumping(300);
            }
            let mut dialog = if !done.load(Ordering::Acquire) {
                PasteDialog::new(self.lang, owner)
            } else {
                None
            };
            if let Some(dialog) = &mut dialog {
                let mut last_sent = None;
                let mut last_ipc_at = Instant::now();
                while !done.load(Ordering::Acquire) {
                    if dialog.canceled() {
                        cancel.store(true, Ordering::Release);
                    }
                    let raw = percent.load(Ordering::Relaxed).min(100);
                    let overall = TransferTracker::phase1_percent(raw);
                    let restored = dialog.restore_shell_if_needed(self.lang, owner);
                    let changed = last_sent != Some((overall, raw));
                    let due = last_sent.is_none()
                        || last_ipc_at.elapsed() >= Duration::from_millis(PROGRESS_IPC_THROTTLE_MS);
                    if restored || (changed && due) {
                        dialog.update(overall, raw, ProgressPhase::Extracting);
                        last_sent = Some((overall, raw));
                        last_ipc_at = Instant::now();
                    }
                    event.wait_pumping(50);
                }
            } else {
                while !done.load(Ordering::Acquire) {
                    event.wait_pumping(50);
                }
            }
            let stage = rx
                .recv()
                .map_err(|_| Error::new("Clipboard extraction worker failed."))??;
            archive::check(cancel)?;
            // Recompute exact total bytes from the actual extracted staging files so Phase 2
            // reflects real transfer volume even when archive headers omitted sizes.
            let staged_bytes = compute_staged_bytes(stage.path(), &selection.entries);
            tracker.set_total_bytes(staged_bytes);
            tracker.mark_staging_done();
            let now = Instant::now();
            let mut last_sent = None;
            if let Some(dialog) = &mut dialog {
                dialog.update(70, 0, ProgressPhase::Finalizing);
                last_sent = Some((70, 0));
            }
            let active = ActiveTransfer {
                dialog,
                tracker,
                storage: self.storage.clone(),
                owner,
                lang: self.lang,
                last_sent,
                last_ipc_at: now,
                phase2_started: now,
            };
            Ok((stage, active))
        })
    }

    fn release_storage(&self) {
        if let Ok(mut storage) = self.storage.lock() {
            *storage = None;
        }
    }
}

impl IDataObjectAsyncCapability_Impl for VirtualFiles_Impl {
    fn SetAsyncMode(&self, fdoopasync: BOOL) -> windows::core::Result<()> {
        self.async_mode
            .store(fdoopasync.as_bool(), Ordering::Release);
        Ok(())
    }

    fn GetAsyncMode(&self) -> windows::core::Result<BOOL> {
        Ok(BOOL::from(self.async_mode.load(Ordering::Acquire)))
    }

    fn StartOperation(&self, _: Ref<IBindCtx>) -> windows::core::Result<()> {
        platform::ole_log("StartOperation VirtualFiles");
        self.in_operation.store(true, Ordering::Release);
        if let Ok(slot) = self.tracker.lock()
            && let Some(tracker) = slot.as_ref()
        {
            tracker.in_operation.store(true, Ordering::Release);
        }
        Ok(())
    }

    fn InOperation(&self) -> windows::core::Result<BOOL> {
        Ok(BOOL::from(self.in_operation.load(Ordering::Acquire)))
    }

    fn EndOperation(
        &self,
        hr: HRESULT,
        _: Ref<IBindCtx>,
        effect: u32,
    ) -> windows::core::Result<()> {
        platform::ole_log(&format!(
            "EndOperation VirtualFiles hr=0x{:08x} effect={effect}",
            hr.0 as u32
        ));
        self.in_operation.store(false, Ordering::Release);
        if let Ok(slot) = self.tracker.lock()
            && let Some(tracker) = slot.as_ref()
        {
            tracker.mark_shell_ended();
        }
        self.release_storage();
        poll_active_transfers();
        Ok(())
    }
}

impl IDataObject_Impl for VirtualFiles_Impl {
    fn GetData(&self, format: *const FORMATETC) -> windows::core::Result<STGMEDIUM> {
        let format = unsafe { format.as_ref() }.ok_or(E_POINTER)?;
        if platform::ole_log_enabled() {
            platform::ole_log(&format!(
                "GetData cf={} lindex={} tymed={}",
                format.cfFormat, format.lindex, format.tymed
            ));
        }
        if let Some(extra) = self.extra.get(format)? {
            return Ok(extra);
        }
        self.validate(format).ok()?;
        if format.cfFormat == self.formats.descriptors {
            self.descriptors()
        } else if format.cfFormat == self.formats.preferred_effect {
            effect_medium(DROPEFFECT_COPY.0)
        } else if [self.formats.performed_effect, self.formats.logical_effect]
            .contains(&format.cfFormat)
        {
            effect_medium(self.performed_effect.load(Ordering::Acquire))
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
        let hr = unsafe { format.as_ref() }.map_or(E_POINTER, |format| self.validate(format));
        if platform::ole_log_enabled()
            && let Some(format) = unsafe { format.as_ref() }
        {
            platform::ole_log(&format!(
                "QueryGetData cf={} lindex={} hr=0x{:08x}",
                format.cfFormat, format.lindex, hr.0 as u32
            ));
        }
        hr
    }

    fn EnumFormatEtc(&self, direction: u32) -> windows::core::Result<IEnumFORMATETC> {
        if direction == DATADIR_GET.0 as u32 {
            let mut list = self.formats.advertised().to_vec();
            self.extra.append_formats(&mut list);
            unsafe { SHCreateStdEnumFmtEtc(&list) }
        } else {
            Err(E_NOTIMPL.into())
        }
    }

    fn GetDataHere(&self, _: *const FORMATETC, _: *mut STGMEDIUM) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn GetCanonicalFormatEtc(&self, input: *const FORMATETC, output: *mut FORMATETC) -> HRESULT {
        let Some(output) = (unsafe { output.as_mut() }) else {
            return E_POINTER;
        };
        if let Some(input) = unsafe { input.as_ref() } {
            *output = *input;
        }
        output.ptd = ptr::null_mut();
        DATA_S_SAMEFORMATETC
    }

    fn SetData(
        &self,
        format: *const FORMATETC,
        medium: *const STGMEDIUM,
        frelease: BOOL,
    ) -> windows::core::Result<()> {
        let format = unsafe { format.as_ref() }.ok_or(E_POINTER)?;
        let medium = unsafe { medium.as_ref() }.ok_or(E_POINTER)?;
        if platform::ole_log_enabled() {
            platform::ole_log(&format!(
                "SetData VirtualFiles cf={} lindex={} tymed={}",
                format.cfFormat, format.lindex, medium.tymed
            ));
        }
        if [self.formats.performed_effect, self.formats.logical_effect].contains(&format.cfFormat) {
            if let Some(effect) = read_effect_from_medium(medium) {
                self.performed_effect.store(effect, Ordering::Release);
                if effect != DROPEFFECT_NONE.0 {
                    let can_release = self
                        .tracker
                        .lock()
                        .ok()
                        .and_then(|slot| slot.as_ref().cloned())
                        .is_none_or(|tracker| {
                            let active = tracker.active_streams.load(Ordering::Acquire);
                            if active == 0
                                && (!self.in_operation.load(Ordering::Acquire)
                                    || tracker.files_eof.load(Ordering::Acquire)
                                        >= tracker.total_files)
                            {
                                tracker.mark_shell_ended();
                            }
                            active == 0
                        });
                    if can_release {
                        self.release_storage();
                    }
                    poll_active_transfers();
                }
            }
            if frelease.as_bool() {
                let mut owned = unsafe { ptr::read(medium) };
                unsafe { ReleaseStgMedium(&mut owned) };
            }
            return Ok(());
        }
        self.extra.set(format, medium, frelease.as_bool())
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

#[implement(IDataObject, IDataObjectAsyncCapability)]
struct LocalFiles {
    paths: Vec<PathBuf>,
    formats: Formats,
    async_mode: AtomicBool,
    in_operation: AtomicBool,
    performed_effect: Arc<AtomicU32>,
    extra: ExtraFormats,
}

impl LocalFiles {
    fn new(paths: Vec<PathBuf>, formats: Formats) -> Self {
        Self {
            paths,
            formats,
            async_mode: AtomicBool::new(true),
            in_operation: AtomicBool::new(false),
            performed_effect: Arc::new(AtomicU32::new(0)),
            extra: ExtraFormats::new(),
        }
    }

    fn validate(&self, format: &FORMATETC) -> HRESULT {
        if self.extra.has(format) {
            return S_OK;
        }
        if format.dwAspect != DVASPECT_CONTENT.0 {
            return DV_E_DVASPECT;
        }
        let known = format.cfFormat == CF_HDROP.0
            || format.cfFormat == self.formats.preferred_effect
            || format.cfFormat == self.formats.performed_effect
            || format.cfFormat == self.formats.logical_effect;
        if !known {
            return DV_E_FORMATETC;
        }
        if (format.tymed & TYMED_HGLOBAL.0 as u32) == 0 {
            return DV_E_TYMED;
        }
        if format.lindex != -1 && format.lindex != 0 {
            return DV_E_LINDEX;
        }
        S_OK
    }

    fn hdrop(&self) -> windows::core::Result<STGMEDIUM> {
        let wide: Vec<u16> = self
            .paths
            .iter()
            .flat_map(|p| p.as_os_str().encode_wide().chain([0]))
            .chain([0])
            .collect();
        let header_size = size_of::<DROPFILES>();
        let total_bytes = header_size + wide.len() * size_of::<u16>();
        global_medium(total_bytes, |buffer| unsafe {
            buffer.cast::<DROPFILES>().write_unaligned(DROPFILES {
                pFiles: header_size as u32,
                pt: POINT::default(),
                fNC: false.into(),
                fWide: true.into(),
            });
            ptr::copy_nonoverlapping(
                wide.as_ptr().cast::<u8>(),
                buffer.add(header_size),
                wide.len() * size_of::<u16>(),
            );
        })
    }
}

impl IDataObjectAsyncCapability_Impl for LocalFiles_Impl {
    fn SetAsyncMode(&self, fdoopasync: BOOL) -> windows::core::Result<()> {
        self.async_mode
            .store(fdoopasync.as_bool(), Ordering::Release);
        Ok(())
    }

    fn GetAsyncMode(&self) -> windows::core::Result<BOOL> {
        Ok(BOOL::from(self.async_mode.load(Ordering::Acquire)))
    }

    fn StartOperation(&self, _: Ref<IBindCtx>) -> windows::core::Result<()> {
        self.in_operation.store(true, Ordering::Release);
        Ok(())
    }

    fn InOperation(&self) -> windows::core::Result<BOOL> {
        Ok(BOOL::from(self.in_operation.load(Ordering::Acquire)))
    }

    fn EndOperation(&self, _: HRESULT, _: Ref<IBindCtx>, _: u32) -> windows::core::Result<()> {
        self.in_operation.store(false, Ordering::Release);
        Ok(())
    }
}

impl IDataObject_Impl for LocalFiles_Impl {
    fn GetData(&self, format: *const FORMATETC) -> windows::core::Result<STGMEDIUM> {
        let format = unsafe { format.as_ref() }.ok_or(E_POINTER)?;
        if let Some(extra) = self.extra.get(format)? {
            return Ok(extra);
        }
        self.validate(format).ok()?;
        if format.cfFormat == CF_HDROP.0 {
            self.hdrop()
        } else if format.cfFormat == self.formats.preferred_effect {
            effect_medium(DROPEFFECT_COPY.0)
        } else {
            effect_medium(self.performed_effect.load(Ordering::Acquire))
        }
    }

    fn QueryGetData(&self, format: *const FORMATETC) -> HRESULT {
        unsafe { format.as_ref() }.map_or(E_POINTER, |format| self.validate(format))
    }

    fn EnumFormatEtc(&self, direction: u32) -> windows::core::Result<IEnumFORMATETC> {
        if direction == DATADIR_GET.0 as u32 {
            let mut list = vec![
                format_etc(CF_HDROP.0, -1, TYMED_HGLOBAL.0),
                format_etc(self.formats.preferred_effect, -1, TYMED_HGLOBAL.0),
            ];
            self.extra.append_formats(&mut list);
            unsafe { SHCreateStdEnumFmtEtc(&list) }
        } else {
            Err(E_NOTIMPL.into())
        }
    }

    fn GetDataHere(&self, _: *const FORMATETC, _: *mut STGMEDIUM) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn GetCanonicalFormatEtc(&self, input: *const FORMATETC, output: *mut FORMATETC) -> HRESULT {
        let Some(output) = (unsafe { output.as_mut() }) else {
            return E_POINTER;
        };
        if let Some(input) = unsafe { input.as_ref() } {
            *output = *input;
        }
        output.ptd = ptr::null_mut();
        DATA_S_SAMEFORMATETC
    }

    fn SetData(
        &self,
        format: *const FORMATETC,
        medium: *const STGMEDIUM,
        frelease: BOOL,
    ) -> windows::core::Result<()> {
        let format = unsafe { format.as_ref() }.ok_or(E_POINTER)?;
        let medium = unsafe { medium.as_ref() }.ok_or(E_POINTER)?;
        if [self.formats.performed_effect, self.formats.logical_effect].contains(&format.cfFormat) {
            if let Some(effect) = read_effect_from_medium(medium) {
                self.performed_effect.store(effect, Ordering::Release);
            }
            if frelease.as_bool() {
                let mut owned = unsafe { ptr::read(medium) };
                unsafe { ReleaseStgMedium(&mut owned) };
            }
            return Ok(());
        }
        self.extra.set(format, medium, frelease.as_bool())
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

#[implement(IDropSource)]
struct DragSource;

impl IDropSource_Impl for DragSource_Impl {
    fn QueryContinueDrag(&self, fescapepressed: BOOL, grfkeystate: MODIFIERKEYS_FLAGS) -> HRESULT {
        if fescapepressed.as_bool() {
            DRAGDROP_S_CANCEL
        } else if (grfkeystate.0 & MK_LBUTTON.0) == 0 {
            DRAGDROP_S_DROP
        } else {
            S_OK
        }
    }

    fn GiveFeedback(&self, _: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

fn attach_drag_image(
    data_object: &IDataObject,
    label: &str,
    count: usize,
    is_dir: bool,
    is_archive: bool,
    theme: Theme,
) {
    let Ok(helper) = (unsafe {
        CoCreateInstance::<_, IDragSourceHelper>(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER)
    }) else {
        return;
    };
    let text = if count > 1 {
        format!("{count} {label}")
    } else {
        label.to_owned()
    };
    let Some((hbmp, size)) = render_drag_bitmap(&text, is_dir, is_archive, theme) else {
        return;
    };
    let info = SHDRAGIMAGE {
        sizeDragImage: size,
        ptOffset: POINT {
            x: size.cx / 2,
            y: size.cy / 2,
        },
        hbmpDragImage: hbmp,
        crColorKey: COLORREF(0xffff_ffff),
    };
    if unsafe { helper.InitializeFromBitmap(&info, data_object) }.is_err() {
        unsafe {
            let _ = DeleteObject(hbmp.into());
        }
    }
}

fn render_drag_bitmap(
    text: &str,
    is_dir: bool,
    is_archive: bool,
    theme: Theme,
) -> Option<(HBITMAP, SIZE)> {
    let width = 228_i32;
    let height = 42_i32;
    let p = theme.palette();
    let (bg_rgb, border_rgb, accent_rgb, text_rgb) = if theme == Theme::LiquidGlass {
        (0xf4fcf8_u32, 0x059669_u32, 0x059669_u32, 0x0a221c_u32)
    } else if theme == Theme::LiquidGlassDark {
        (0x102c24_u32, 0x34d399_u32, 0x34d399_u32, 0xf2fbf8_u32)
    } else {
        (p.card, p.selected_line, p.accent, p.text)
    };
    let split = |hex: u32| -> (u8, u8, u8) {
        let [_, r, g, b] = hex.to_be_bytes();
        (r, g, b)
    };
    let (bg_r, bg_g, bg_b) = split(bg_rgb);
    let (bd_r, bd_g, bd_b) = split(border_rgb);
    let (ac_r, ac_g, ac_b) = split(accent_rgb);
    let (tx_r, tx_g, tx_b) = split(text_rgb);

    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut core::ffi::c_void = ptr::null_mut();
    let hbmp = unsafe { CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits, None, 0).ok()? };
    if bits.is_null() {
        unsafe {
            let _ = DeleteObject(hbmp.into());
        }
        return None;
    }

    let pixels =
        unsafe { std::slice::from_raw_parts_mut(bits.cast::<u8>(), (width * height * 4) as usize) };
    let radius = 12.0_f32;
    let w = width as f32;
    let h = height as f32;

    // Paint an anti-aliased rounded translucent badge onto the 32bpp DIB.
    for y in 0..height {
        for x in 0..width {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let qx = (px - w * 0.5).abs() - (w * 0.5 - radius - 1.0);
            let qy = (py - h * 0.5).abs() - (h * 0.5 - radius - 1.0);
            let dist = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - radius;
            let fill_cov = (0.5 - dist).clamp(0.0, 1.0);
            let border_cov = (1.0 - (dist + 0.5).abs()).clamp(0.0, 1.0) * fill_cov;
            let idx = ((y * width + x) * 4) as usize;
            if fill_cov <= 0.0 {
                pixels[idx..idx + 4].fill(0);
                continue;
            }
            let alpha = (fill_cov * 232.0).round() as u8;
            let r = (bg_r as f32 * (1.0 - border_cov * 0.7) + bd_r as f32 * (border_cov * 0.7))
                .round() as u8;
            let g = (bg_g as f32 * (1.0 - border_cov * 0.7) + bd_g as f32 * (border_cov * 0.7))
                .round() as u8;
            let b = (bg_b as f32 * (1.0 - border_cov * 0.7) + bd_b as f32 * (border_cov * 0.7))
                .round() as u8;
            let a = f32::from(alpha) / 255.0;
            pixels[idx] = (f32::from(b) * a) as u8;
            pixels[idx + 1] = (f32::from(g) * a) as u8;
            pixels[idx + 2] = (f32::from(r) * a) as u8;
            pixels[idx + 3] = alpha;
        }
    }

    // Simple crisp glyph badge on the left (folder/archive/file box).
    let (icon_x0, icon_y0, icon_x1, icon_y1) = (12, 13, 28, 29);
    for y in icon_y0..icon_y1 {
        for x in icon_x0..icon_x1 {
            let filled = if is_dir {
                y > icon_y0 + 2 || x < icon_x0 + 8
            } else if is_archive {
                x == icon_x0
                    || x == icon_x1 - 1
                    || y == icon_y0
                    || y == icon_y1 - 1
                    || (x >= icon_x0 + 6 && x <= icon_x0 + 9 && y % 3 == 0)
            } else {
                x == icon_x0 || x == icon_x1 - 1 || y == icon_y0 || y == icon_y1 - 1
            };
            if filled {
                let idx = ((y * width + x) * 4) as usize;
                let a = 240_u8;
                let af = f32::from(a) / 255.0;
                pixels[idx] = (f32::from(ac_b) * af) as u8;
                pixels[idx + 1] = (f32::from(ac_g) * af) as u8;
                pixels[idx + 2] = (f32::from(ac_r) * af) as u8;
                pixels[idx + 3] = a;
            }
        }
    }

    // Draw antialiased text via GDI over a clean copy, then recover glyph alpha cleanly.
    unsafe {
        let dc = CreateCompatibleDC(None);
        if !dc.is_invalid() {
            let old_bmp = SelectObject(dc, hbmp.into());
            let font_name: Vec<u16> = "Segoe UI\0".encode_utf16().collect();
            let font: HFONT = windows::Win32::Graphics::Gdi::CreateFontW(
                17,
                0,
                0,
                0,
                600,
                0,
                0,
                0,
                FONT_CHARSET(0),
                FONT_OUTPUT_PRECISION(0),
                FONT_CLIP_PRECISION(0),
                FONT_QUALITY(5),
                0,
                PCWSTR(font_name.as_ptr()),
            );
            let old_font = if !font.is_invalid() {
                SelectObject(dc, font.into())
            } else {
                Default::default()
            };
            SetBkMode(dc, TRANSPARENT);
            let color =
                COLORREF(u32::from(tx_r) | (u32::from(tx_g) << 8) | (u32::from(tx_b) << 16));
            SetTextColor(dc, color);
            let mut text_rect = RECT {
                left: 36,
                top: 4,
                right: width - 14,
                bottom: height - 4,
            };
            let mut wide: Vec<u16> = text.encode_utf16().collect();
            let mut measure = text_rect;
            DrawTextW(dc, &mut wide, &mut measure, DT_CALCRECT | DT_SINGLELINE);
            DrawTextW(
                dc,
                &mut wide,
                &mut text_rect,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            // GDI sets alpha=0 on antialiased pixels it writes; restore crisp alpha on the text box.
            for y in text_rect.top.max(2)..text_rect.bottom.min(height - 2) {
                for x in text_rect.left.max(34)..text_rect.right.min(width - 10) {
                    let idx = ((y * width + x) * 4) as usize;
                    if pixels[idx + 3] == 0 {
                        pixels[idx + 3] = 240;
                    }
                }
            }
            if !font.is_invalid() {
                SelectObject(dc, old_font);
                let _ = DeleteObject(font.into());
            }
            SelectObject(dc, old_bmp);
            let _ = DeleteDC(dc);
        }
    }

    Some((
        hbmp,
        SIZE {
            cx: width,
            cy: height,
        },
    ))
}

enum PasteDialog {
    Glass(GlassProgress),
    Shell(PasteProgress),
}

impl PasteDialog {
    fn new(lang: Lang, owner: HWND) -> Option<Self> {
        let theme = Theme::load();
        if let Ok(dialog) = GlassProgress::start(theme, lang, owner.0) {
            return Some(Self::Glass(dialog));
        }
        PasteProgress::new(lang, owner).ok().map(Self::Shell)
    }

    fn canceled(&self) -> bool {
        match self {
            Self::Glass(dialog) => dialog.canceled(),
            Self::Shell(dialog) => unsafe { dialog.dialog.HasUserCancelled() }.as_bool(),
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

    fn update(&mut self, overall_percent: u8, phase_percent: u8, phase: ProgressPhase) {
        match self {
            Self::Glass(dialog) => dialog.update(overall_percent, phase_percent, phase),
            Self::Shell(dialog) => dialog.update(overall_percent, phase),
        }
    }
}

struct PasteProgress {
    dialog: IProgressDialog,
    lang: Lang,
    phase: Option<ProgressPhase>,
}

impl PasteProgress {
    fn new(lang: Lang, owner: HWND) -> windows::core::Result<Self> {
        platform::ole_log("spawn_progress fallback IProgressDialog");
        unsafe {
            let dialog: IProgressDialog = CoCreateInstance(
                &CLSID_ProgressDialog,
                None::<&IUnknown>,
                CLSCTX_INPROC_SERVER,
            )?;
            dialog.SetTitle(windows::core::w!("MithrilZip"))?;
            let message = HSTRING::from(lang.text(
                "Extraindo arquivos…",
                "Extracting files…",
                "Extrayendo archivos…",
            ));
            dialog.SetLine(1, &message, false, None)?;
            // Run without owning Explorer's HWND so UI input never locks up,
            // then raise HWND_TOPMOST over the cursor/Explorer monitor to defeat Foreground Lock.
            dialog.StartProgressDialog(
                None,
                None::<&IUnknown>,
                PROGDLG_NOTIME | PROGDLG_NOMINIMIZE,
                None,
            )?;
            if let Ok(win) = dialog.cast::<IOleWindow>()
                && let Ok(hwnd) = win.GetWindow()
            {
                crate::paste_progress::promote_window_topmost(hwnd.0 as _, owner.0);
            }
            Ok(Self {
                dialog,
                lang,
                phase: Some(ProgressPhase::Extracting),
            })
        }
    }

    fn update(&mut self, percent: u8, phase: ProgressPhase) {
        let label = HSTRING::from(format!("{percent}%"));
        unsafe {
            if self.phase != Some(phase) {
                let text = match phase {
                    ProgressPhase::Extracting => self.lang.text(
                        "Extraindo arquivos…",
                        "Extracting files…",
                        "Extrayendo archivos…",
                    ),
                    ProgressPhase::Finalizing => self.lang.text(
                        "Finalizando cópia no destino…",
                        "Finalizing copy to destination…",
                        "Finalizando copia en destino…",
                    ),
                };
                let _ = self.dialog.SetLine(1, &HSTRING::from(text), false, None);
                self.phase = Some(phase);
            }
            let _ = self.dialog.SetProgress(u32::from(percent), 100);
            let _ = self.dialog.SetLine(2, &label, false, None);
        }
    }
}

impl Drop for PasteProgress {
    fn drop(&mut self) {
        platform::ole_log("finish progress fallback");
        unsafe {
            if let Ok(win) = self.dialog.cast::<IOleWindow>()
                && let Ok(hwnd) = win.GetWindow()
            {
                crate::paste_progress::hide_window(hwnd.0 as _);
            }
            let _ = self.dialog.StopProgressDialog();
        }
    }
}

fn effect_medium(effect: u32) -> windows::core::Result<STGMEDIUM> {
    global_medium(size_of::<u32>(), |buffer| unsafe {
        buffer.cast::<u32>().write_unaligned(effect);
    })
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

#[cfg(test)]
mod tests {
    use super::*;
    use mithrilzip::archive::{CreateOptions, FORMATS};
    use std::fs;
    use windows::Win32::System::Com::STATFLAG_NONAME;
    use windows::Win32::System::Ole::ReleaseStgMedium;

    fn sample_virtual_files() -> Option<(tempfile::TempDir, windows_core::ComObject<VirtualFiles>)>
    {
        let Ok(engine) = Engine::discover() else {
            return None;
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
        let selection = Selection::new(engine, archive, vec![id], "", None).unwrap();
        let obj = windows_core::ComObject::new(VirtualFiles::new(
            selection,
            Formats::register().unwrap(),
            Lang::En,
        ));
        Some((temp, obj))
    }

    #[test]
    fn only_a_contents_request_extracts_the_selection() {
        let _apartment = Clipboard::new().unwrap();
        let Some((_temp, files)) = sample_virtual_files() else {
            return;
        };
        let data_object: IDataObject = files.to_interface();
        let [descriptor, content, _] = files.formats.advertised();
        assert_eq!(unsafe { data_object.QueryGetData(&descriptor) }, S_OK);
        assert_eq!(unsafe { data_object.QueryGetData(&content) }, S_OK);
        let enum_fmt = unsafe { data_object.EnumFormatEtc(DATADIR_GET.0 as u32) }.unwrap();
        let mut probed = [FORMATETC::default(); 3];
        let mut fetched = 0;
        let _ = unsafe { enum_fmt.Next(&mut probed, Some(&mut fetched)) };
        assert!(fetched >= 2);
        let mut canonical = FORMATETC::default();
        assert_eq!(
            unsafe { data_object.GetCanonicalFormatEtc(&descriptor, &mut canonical) },
            DATA_S_SAMEFORMATETC
        );
        let mut metadata = unsafe { data_object.GetData(&descriptor) }.unwrap();
        unsafe { ReleaseStgMedium(&mut metadata) };
        assert!(files.storage.lock().unwrap().is_none());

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
        let staging = files.storage.lock().unwrap();
        assert!(!staging.as_ref().unwrap().path().join("ignore.txt").exists());
    }

    #[test]
    fn async_capability_tracks_operation_and_set_data_releases_staging() {
        let _ole = OleScope::enter().unwrap();
        let Some((_temp, files)) = sample_virtual_files() else {
            return;
        };
        let async_cap: IDataObjectAsyncCapability = files.to_interface();
        let data_object: IDataObject = files.to_interface();
        assert!(unsafe { async_cap.GetAsyncMode() }.unwrap().as_bool());
        assert!(!unsafe { async_cap.InOperation() }.unwrap().as_bool());
        unsafe { async_cap.StartOperation(None) }.unwrap();
        assert!(unsafe { async_cap.InOperation() }.unwrap().as_bool());

        let [_, content, _] = files.formats.advertised();
        let mut medium = unsafe { data_object.GetData(&content) }.unwrap();
        assert!(files.storage.lock().unwrap().is_some());
        unsafe { ReleaseStgMedium(&mut medium) };

        let performed_fmt = format_etc(files.formats.performed_effect, -1, TYMED_HGLOBAL.0);
        let effect = effect_medium(DROPEFFECT_COPY.0).unwrap();
        unsafe { data_object.SetData(&performed_fmt, &effect, true) }.unwrap();
        assert!(files.storage.lock().unwrap().is_none());

        unsafe { async_cap.EndOperation(S_OK, None, DROPEFFECT_COPY.0) }.unwrap();
        assert!(!unsafe { async_cap.InOperation() }.unwrap().as_bool());
    }

    #[test]
    fn stream_stat_and_read_deliver_exact_bytes_until_eof_and_respect_cancel() {
        let _ole = OleScope::enter().unwrap();
        let Some((_temp, files)) = sample_virtual_files() else {
            return;
        };
        let stream = files.contents(0).unwrap();
        let mut stat = STATSTG::default();
        unsafe { stream.Stat(&mut stat, STATFLAG_NONAME) }.unwrap();
        assert_eq!(stat.cbSize, 17);

        let mut all = Vec::new();
        let mut chunk = [0u8; 8];
        loop {
            let mut n = 0;
            let hr =
                unsafe { stream.Read(chunk.as_mut_ptr().cast(), chunk.len() as u32, Some(&mut n)) };
            if n == 0 {
                assert_eq!(hr, S_FALSE);
                break;
            }
            all.extend_from_slice(&chunk[..n as usize]);
        }
        assert_eq!(all, b"clipboard payload");

        files.canceled.store(true, Ordering::Release);
        let canceled_stream = files.contents(0).unwrap();
        let mut n = 0;
        let hr = unsafe {
            canceled_stream.Read(chunk.as_mut_ptr().cast(), chunk.len() as u32, Some(&mut n))
        };
        assert_eq!(hr, HRESULT::from_win32(ERROR_CANCELLED.0));
    }

    #[test]
    fn local_files_hdrop_and_drag_threshold_helpers() {
        let _ole = OleScope::enter().unwrap();
        let temp = tempfile::tempdir().unwrap();
        let a = temp.path().join("alpha.txt");
        let b = temp.path().join("beta.txt");
        fs::write(&a, b"a").unwrap();
        fs::write(&b, b"b").unwrap();
        let formats = Formats::register().unwrap();
        let obj: IDataObject = LocalFiles::new(vec![a.clone(), b.clone()], formats).into();
        let fmt = format_etc(CF_HDROP.0, -1, TYMED_HGLOBAL.0);
        assert_eq!(unsafe { obj.QueryGetData(&fmt) }, S_OK);
        let mut medium = unsafe { obj.GetData(&fmt) }.unwrap();
        let ptr = unsafe { GlobalLock(medium.u.hGlobal) };
        let dropfiles = unsafe { ptr.cast::<DROPFILES>().read_unaligned() };
        assert_eq!(dropfiles.pFiles as usize, size_of::<DROPFILES>());
        assert!(dropfiles.fWide.as_bool());
        unsafe {
            let _ = GlobalUnlock(medium.u.hGlobal);
            ReleaseStgMedium(&mut medium);
        }

        let thr = drag_threshold();
        assert!(thr >= 6.0);
        assert!(!crate::chrome::should_start_drag(
            eframe::egui::pos2(10.0, 10.0),
            eframe::egui::pos2(12.0, 13.0),
        ));
        assert!(crate::chrome::should_start_drag(
            eframe::egui::pos2(10.0, 10.0),
            eframe::egui::pos2(10.0 + thr, 10.0),
        ));
    }

    #[test]
    fn stream_copy_to_and_empty_file_and_long_path_checks() {
        let _ole = OleScope::enter().unwrap();
        let Some((_temp, files)) = sample_virtual_files() else {
            return;
        };
        let stream = files.contents(0).unwrap();
        let mem = unsafe { SHCreateMemStream(None) }.unwrap();
        let mut read = 0u64;
        let mut written = 0u64;
        unsafe { stream.CopyTo(&mem, u64::MAX, Some(&mut read), Some(&mut written)) }.unwrap();
        assert_eq!(read, 17);
        assert_eq!(written, 17);

        let Ok(engine) = Engine::discover() else {
            return;
        };
        let work = mithrilzip::archive::temporary(None).unwrap();
        let empty = work.path().join("empty.bin");
        fs::write(&empty, b"").unwrap();
        let zip = work.path().join("empty.zip");
        let stop = AtomicBool::new(false);
        engine
            .create(
                &zip,
                std::slice::from_ref(&empty),
                mithrilzip::archive::CreateOptions {
                    format: mithrilzip::archive::FORMATS[0],
                    level: 1,
                    password: None,
                    headers: false,
                },
                &stop,
            )
            .unwrap();
        let archive = Arc::new(engine.open(&zip, None, &stop).unwrap());
        let sel = Selection::new(engine.clone(), archive, vec![0], "", None).unwrap();
        let vfiles: VirtualFiles = VirtualFiles::new(sel, Formats::register().unwrap(), Lang::En);
        let zstream = vfiles.contents(0).unwrap();
        let mut stat = STATSTG::default();
        unsafe { zstream.Stat(&mut stat, STATFLAG_NONAME) }.unwrap();
        assert_eq!(stat.cbSize, 0);

        let long_root = work.path().join("long-tree");
        let nested_parent = long_root.join("a".repeat(90)).join("b".repeat(90));
        fs::create_dir_all(&nested_parent).unwrap();
        let long_file = nested_parent.join(format!("{}.txt", "c".repeat(90)));
        // Use \\?\ prefix when creating >260-char nested test fixtures on non-long-path runners.
        let win_long = PathBuf::from(format!(r"\\?\{}", long_file.display()));
        fs::write(&win_long, b"x").unwrap();
        let long_zip = work.path().join("long.zip");
        engine
            .create(
                &long_zip,
                std::slice::from_ref(&long_root),
                mithrilzip::archive::CreateOptions {
                    format: mithrilzip::archive::FORMATS[0],
                    level: 1,
                    password: None,
                    headers: false,
                },
                &stop,
            )
            .unwrap();
        let long_archive = Arc::new(engine.open(&long_zip, None, &stop).unwrap());
        let deep_ids: Vec<usize> = (0..long_archive.entries.len())
            .filter(|&i| !long_archive.entries[i].directory)
            .collect();
        assert!(Selection::new(engine, long_archive, deep_ids, "", None).is_err());
    }

    #[test]
    fn virtual_files_stores_and_clones_arbitrary_drag_shell_formats() {
        let _ole = OleScope::enter().unwrap();
        let Some((_temp, files)) = sample_virtual_files() else {
            return;
        };
        let async_cap: IDataObjectAsyncCapability = files.to_interface();
        assert!(unsafe { async_cap.GetAsyncMode() }.unwrap().as_bool());
        let data_object: IDataObject = files.to_interface();

        let register = |name: PCWSTR| unsafe { RegisterClipboardFormatW(name) as u16 };
        let drag_bits = register(windows::core::w!("DragImageBits"));
        let drop_desc = register(windows::core::w!("DropDescription"));
        let in_loop = register(windows::core::w!("InShellDragLoop"));

        for (cf, val) in [
            (drag_bits, 0x1234_5678u32),
            (drop_desc, 0xCAFE_BABEu32),
            (in_loop, 1u32),
        ] {
            let fmt = format_etc(cf, -1, TYMED_HGLOBAL.0);
            let medium = effect_medium(val).unwrap();
            unsafe { data_object.SetData(&fmt, &medium, false) }.unwrap();
            let mut caller_owned = medium;
            unsafe { ReleaseStgMedium(&mut caller_owned) };

            let query = format_etc(cf, 0, TYMED_HGLOBAL.0);
            assert_eq!(unsafe { data_object.QueryGetData(&query) }, S_OK);
            let mut got = unsafe { data_object.GetData(&query) }.unwrap();
            assert_eq!(read_effect_from_medium(&got), Some(val));
            unsafe { ReleaseStgMedium(&mut got) };
        }
    }

    #[test]
    fn marshaled_virtual_files_serves_stream_off_ui_thread_without_blocking_ui() {
        let _ole = OleScope::enter().unwrap();
        let Some((_temp, files)) = sample_virtual_files() else {
            return;
        };
        let marshaled = OleApartment::global()
            .unwrap()
            .run_sync(move |_| {
                let obj: IDataObject = files.to_interface();
                MarshaledObject::from_data_object(&obj).unwrap()
            })
            .unwrap();
        let proxy = marshaled.into_proxy().unwrap();
        let content_fmt = format_etc(Formats::register().unwrap().contents, 0, TYMED_ISTREAM.0);
        let mut medium = unsafe { proxy.GetData(&content_fmt) }.unwrap();
        let stream = unsafe { (*medium.u.pstm).as_ref().unwrap().clone() };
        let mut buf = [0u8; 32];
        let mut read = 0u32;
        let hr = unsafe { stream.Read(buf.as_mut_ptr().cast(), buf.len() as u32, Some(&mut read)) };
        assert_eq!(hr, S_FALSE);
        assert_eq!(&buf[..read as usize], b"clipboard payload");
        unsafe { ReleaseStgMedium(&mut medium) };
    }

    #[test]
    fn clipboard_clear_if_matches_releases_owner_and_allows_archive_delete() {
        let Ok(engine) = Engine::discover() else {
            return;
        };
        let work = mithrilzip::archive::temporary(None).unwrap();
        let src = work.path().join("doc.txt");
        fs::write(&src, b"doc").unwrap();
        let zip = work.path().join("doc.zip");
        let stop = AtomicBool::new(false);
        engine
            .create(
                &zip,
                std::slice::from_ref(&src),
                mithrilzip::archive::CreateOptions {
                    format: mithrilzip::archive::FORMATS[0],
                    level: 1,
                    password: None,
                    headers: false,
                },
                &stop,
            )
            .unwrap();
        let archive = Arc::new(engine.open(&zip, None, &stop).unwrap());
        let sel = Selection::new(engine, archive, vec![0], "", None).unwrap();
        let mut clipboard = Clipboard::new().unwrap();
        clipboard.copy(sel, Lang::En).unwrap();
        assert!(clipboard.check_owner());

        clipboard.clear_if_matches(std::slice::from_ref(&zip));
        assert!(!clipboard.check_owner());
        fs::remove_file(&zip).unwrap();
        assert!(!zip.exists());
    }

    #[test]
    fn two_phase_transfer_waits_for_all_streams_and_end_operation_and_releases_handles() {
        let _ole = OleScope::enter().unwrap();
        let Ok(engine) = Engine::discover() else {
            return;
        };
        let work = mithrilzip::archive::temporary(None).unwrap();
        let folder = work.path().join("R.E.P.O");
        fs::create_dir_all(&folder).unwrap();
        let file_a = folder.join("a.bin");
        let file_b = folder.join("b.bin");
        fs::write(&file_a, vec![0xAAu8; 4096]).unwrap();
        fs::write(&file_b, vec![0xBBu8; 8192]).unwrap();
        let zip = work.path().join("repo.zip");
        let stop = AtomicBool::new(false);
        engine
            .create(
                &zip,
                std::slice::from_ref(&folder),
                mithrilzip::archive::CreateOptions {
                    format: mithrilzip::archive::FORMATS[0],
                    level: 1,
                    password: None,
                    headers: false,
                },
                &stop,
            )
            .unwrap();

        let archive = Arc::new(engine.open(&zip, None, &stop).unwrap());
        let root_ids = archive.children("").to_vec();
        let selection = Selection::new(engine, archive, root_ids, "", None).unwrap();
        let files = windows_core::ComObject::new(VirtualFiles::new(
            selection,
            Formats::register().unwrap(),
            Lang::Pt,
        ));
        let async_cap: IDataObjectAsyncCapability = files.to_interface();
        let data_object: IDataObject = files.to_interface();
        let formats = files.formats;

        // Phase 1 percent stays in 0..=69 until 7z finishes.
        assert_eq!(TransferTracker::phase1_percent(0), 0);
        assert_eq!(TransferTracker::phase1_percent(100), 69);

        unsafe { async_cap.StartOperation(None) }.unwrap();
        let dest = work.path().join("pasted");
        fs::create_dir_all(&dest).unwrap();

        let mut file_indices = Vec::new();
        for (idx, (_, desc)) in files.selection.entries.iter().enumerate() {
            if desc.dwFileAttributes != FILE_ATTRIBUTE_DIRECTORY.0 {
                file_indices.push(idx);
            }
        }
        assert_eq!(file_indices.len(), 2);

        // Read first file completely into destination; transfer must NOT be complete yet.
        for (step, &idx) in file_indices.iter().enumerate() {
            let fmt = format_etc(formats.contents, idx as i32, TYMED_ISTREAM.0);
            let mut medium = unsafe { data_object.GetData(&fmt) }.unwrap();
            let tracker = files.tracker.lock().unwrap().clone().unwrap();
            assert!(!tracker.is_completed());
            assert!(!tracker.should_finish(tracker.elapsed_ms()));

            let stream = unsafe { (*medium.u.pstm).as_ref().unwrap().clone() };
            let mut out = Vec::new();
            let mut buf = [0u8; 2048];
            loop {
                let mut n = 0u32;
                let hr =
                    unsafe { stream.Read(buf.as_mut_ptr().cast(), buf.len() as u32, Some(&mut n)) };
                if n > 0 {
                    out.extend_from_slice(&buf[..n as usize]);
                }
                if hr == S_FALSE || n == 0 {
                    break;
                }
            }
            let out_path = dest.join(format!("item-{step}.bin"));
            fs::write(&out_path, &out).unwrap();
            // Even before dropping `stream`, the underlying staging file handle was closed at EOF.
            let stage_file = files
                .storage
                .lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .path()
                .join(&files.selection.entries[idx].0);
            fs::remove_file(&stage_file).unwrap();

            drop(stream);
            unsafe { ReleaseStgMedium(&mut medium) };
            poll_active_transfers();
            if step == 0 {
                assert!(tracker.phase2_percent() >= 70 && tracker.phase2_percent() < 100);
                assert!(!tracker.is_completed());
            }
        }

        let tracker = files.tracker.lock().unwrap().clone().unwrap();
        // Still waiting for Explorer's EndOperation while StartOperation is active.
        assert!(!tracker.is_completed());

        unsafe { async_cap.EndOperation(S_OK, None, DROPEFFECT_COPY.0) }.unwrap();
        assert!(tracker.is_completed());
        assert_eq!(tracker.phase2_percent(), 100);
        assert!(files.storage.lock().unwrap().is_none());

        // Destination folder must be immediately deletable with zero open handles.
        fs::remove_dir_all(&dest).unwrap();
        assert!(!dest.exists());
    }

    #[test]
    fn phase2_progress_tracks_real_bytes_across_read_and_copy_to_with_ipc_throttle() {
        let _ole = OleScope::enter().unwrap();
        let stage = Arc::new(tempfile::tempdir().unwrap());
        let file_a = stage.path().join("chunk_a.assets");
        let file_b = stage.path().join("chunk_b.assets");
        let size_a = 1024 * 1024usize;
        let size_b = 1024 * 1024usize;
        fs::write(&file_a, vec![0x11u8; size_a]).unwrap();
        fs::write(&file_b, vec![0x22u8; size_b]).unwrap();

        let entries = vec![
            (
                "chunk_a.assets".to_owned(),
                FILEDESCRIPTORW {
                    dwFileAttributes: FILE_ATTRIBUTE_NORMAL.0,
                    nFileSizeLow: 0,
                    nFileSizeHigh: 0,
                    ..Default::default()
                },
            ),
            (
                "chunk_b.assets".to_owned(),
                FILEDESCRIPTORW {
                    dwFileAttributes: FILE_ATTRIBUTE_NORMAL.0,
                    nFileSizeLow: 0,
                    nFileSizeHigh: 0,
                    ..Default::default()
                },
            ),
        ];
        let canceled = Arc::new(AtomicBool::new(false));
        let tracker = Arc::new(TransferTracker::new(&entries, canceled.clone(), true));

        // Exact byte total comes from actual staged files even when descriptor sizes were 0.
        let staged_bytes = compute_staged_bytes(stage.path(), &entries);
        assert_eq!(staged_bytes, (size_a + size_b) as u64);
        tracker.set_total_bytes(staged_bytes);
        tracker.mark_staging_done();
        assert_eq!(tracker.phase2_percent(), 70);
        assert_eq!(tracker.phase2_inner_percent(), 0);

        // Verify IPC throttle rate-limits updates to PROGRESS_IPC_THROTTLE_MS.
        assert!(tracker.try_claim_ipc_tick(100));
        assert!(!tracker.try_claim_ipc_tick(120));
        assert!(!tracker.try_claim_ipc_tick(174));
        assert!(tracker.try_claim_ipc_tick(175));

        // Stream 1 via IStream::Read advances mid-file in bytes (not waiting for EOF).
        let stream_a: IStream = StagingFileStream::open(
            &file_a,
            stage.clone(),
            canceled.clone(),
            Some(tracker.clone()),
        )
        .unwrap()
        .into();
        let mut buf = vec![0u8; 512 * 1024];
        let mut got = 0u32;
        assert_eq!(
            unsafe { stream_a.Read(buf.as_mut_ptr().cast(), buf.len() as u32, Some(&mut got)) },
            S_OK
        );
        assert_eq!(got as usize, 512 * 1024);
        assert_eq!(tracker.phase2_inner_percent(), 25);
        assert!(tracker.phase2_percent() > 70 && tracker.phase2_percent() < 85);

        assert_eq!(
            unsafe { stream_a.Read(buf.as_mut_ptr().cast(), buf.len() as u32, Some(&mut got)) },
            S_OK
        );
        assert_eq!(tracker.phase2_inner_percent(), 50);
        assert!(tracker.phase2_percent() >= 84 && tracker.phase2_percent() <= 86);
        drop(stream_a);

        // Stream 2 via IStream::CopyTo advances remaining 50% -> 99% before completion.
        let stream_b: IStream = StagingFileStream::open(
            &file_b,
            stage.clone(),
            canceled.clone(),
            Some(tracker.clone()),
        )
        .unwrap()
        .into();
        let dst = unsafe { SHCreateMemStream(None) }.unwrap();
        let mut copied_read = 0u64;
        let mut copied_written = 0u64;
        unsafe {
            stream_b.CopyTo(
                &dst,
                size_b as u64,
                Some(&mut copied_read),
                Some(&mut copied_written),
            )
        }
        .unwrap();
        assert_eq!(copied_read, size_b as u64);
        assert_eq!(copied_written, size_b as u64);
        assert_eq!(tracker.phase2_inner_percent(), 99);
        assert_eq!(tracker.phase2_percent(), 99);
        drop(stream_b);

        tracker.mark_completed();
        assert_eq!(tracker.phase2_inner_percent(), 100);
        assert_eq!(tracker.phase2_percent(), 100);
    }
}
