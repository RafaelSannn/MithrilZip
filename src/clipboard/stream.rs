use crate::{
    i18n::Lang,
    paste_progress::{GlassProgress, ProgressPhase},
    platform,
    theme::Theme,
};
use mithrilzip::archive::Result;
use std::{
    cell::RefCell,
    fs::File,
    io::{BufReader, Read as _, Seek as _, SeekFrom},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
use tempfile::TempDir;
use windows::{
    Win32::{
        Foundation::{
            E_INVALIDARG, E_POINTER, ERROR_CANCELLED, HWND, S_FALSE, S_OK, STG_E_ACCESSDENIED,
            STG_E_INVALIDFUNCTION, STG_E_READFAULT,
        },
        Storage::FileSystem::FILE_ATTRIBUTE_DIRECTORY,
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, CoCreateInstance, ISequentialStream_Impl, IStream,
                IStream_Impl, LOCKTYPE, STATFLAG, STATSTG, STGC, STGM, STGTY_STREAM, STREAM_SEEK,
                STREAM_SEEK_CUR, STREAM_SEEK_END, STREAM_SEEK_SET,
            },
            Ole::IOleWindow,
        },
        UI::Shell::{
            CLSID_ProgressDialog, FILEDESCRIPTORW, IProgressDialog, PROGDLG_NOMINIMIZE,
            PROGDLG_NOTIME,
        },
    },
    core::{HRESULT, HSTRING, IUnknown, Interface, PWSTR, Ref, implement},
};

pub(super) const PROGRESS_IPC_THROTTLE_MS: u64 = 75;
pub(super) const STREAM_READ_BUFFER_BYTES: usize = 512 * 1024;
pub(super) const TRACKER_TOUCH_STRIDE_BYTES: u64 = 256 * 1024;
pub(super) const MAX_PEEK_MESSAGES_PER_SLICE: usize = 16;

pub(super) struct TransferTracker {
    pub(super) total_files: usize,
    pub(super) total_bytes: AtomicU64,
    pub(super) staging_done: AtomicBool,
    pub(super) bytes_read: AtomicU64,
    pub(super) files_eof: AtomicUsize,
    pub(super) active_streams: AtomicUsize,
    pub(super) shell_ended: AtomicBool,
    pub(super) in_operation: AtomicBool,
    pub(super) canceled: Arc<AtomicBool>,
    pub(super) completed: AtomicBool,
    pub(super) started_at: Instant,
    pub(super) last_activity_ms: AtomicU64,
    pub(super) last_ipc_ms: AtomicU64,
    pub(super) all_eof_at_ms: AtomicU64,
}

impl TransferTracker {
    pub(super) fn new(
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

    pub(super) fn set_total_bytes(&self, bytes: u64) {
        if bytes > 0 {
            self.total_bytes.store(bytes, Ordering::Release);
        }
    }

    pub(super) fn elapsed_ms(&self) -> u64 {
        self.started_at.elapsed().as_millis() as u64
    }

    pub(super) fn touch(&self) {
        self.last_activity_ms
            .store(self.elapsed_ms().max(1), Ordering::Release);
    }

    pub(super) fn try_claim_ipc_tick(&self, now_ms: u64) -> bool {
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

    pub(super) fn mark_staging_done(&self) {
        self.staging_done.store(true, Ordering::Release);
        let now = self.elapsed_ms().max(1);
        self.last_activity_ms.store(now, Ordering::Release);
        if self.total_files == 0 {
            self.all_eof_at_ms.store(now, Ordering::Release);
        }
    }

    pub(super) fn on_stream_open(&self) {
        self.active_streams.fetch_add(1, Ordering::AcqRel);
        self.all_eof_at_ms.store(0, Ordering::Release);
        self.touch();
    }

    /// Lock-free hot path called from `StagingFileStream::Read` / `CopyTo`.
    /// Returns `true` at most once per `PROGRESS_IPC_THROTTLE_MS` when an IPC refresh is due.
    pub(super) fn on_bytes_read(&self, count: u64) -> bool {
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

    pub(super) fn on_stream_eof(&self) {
        self.files_eof.fetch_add(1, Ordering::AcqRel);
        self.touch();
    }

    pub(super) fn on_stream_drop(&self) {
        let prev = self.active_streams.fetch_sub(1, Ordering::AcqRel);
        let now = self.elapsed_ms().max(1);
        self.last_activity_ms.store(now, Ordering::Release);
        if prev <= 1 && self.files_eof.load(Ordering::Acquire) >= self.total_files {
            let _ =
                self.all_eof_at_ms
                    .compare_exchange(0, now, Ordering::AcqRel, Ordering::Acquire);
        }
    }

    pub(super) fn mark_shell_ended(&self) {
        self.in_operation.store(false, Ordering::Release);
        self.shell_ended.store(true, Ordering::Release);
        self.touch();
    }

    pub(super) fn phase1_percent(extract_percent: u8) -> u8 {
        ((u32::from(extract_percent.min(100)) * 69) / 100) as u8
    }

    pub(super) fn phase2_fraction(&self) -> f64 {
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

    pub(super) fn phase2_inner_percent(&self) -> u8 {
        if self.completed.load(Ordering::Acquire) {
            return 100;
        }
        (self.phase2_fraction() * 100.0).round().clamp(0.0, 99.0) as u8
    }

    pub(super) fn phase2_percent(&self) -> u8 {
        if self.completed.load(Ordering::Acquire) {
            return 100;
        }
        (70 + (self.phase2_fraction() * 29.0).round() as u8).clamp(70, 99)
    }

    pub(super) fn should_finish(&self, now_ms: u64) -> bool {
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

    pub(super) fn mark_completed(&self) {
        self.completed.store(true, Ordering::Release);
    }

    #[cfg(test)]
    pub(super) fn is_completed(&self) -> bool {
        self.completed.load(Ordering::Acquire)
    }
}

pub(super) fn compute_staged_bytes(
    stage_root: &Path,
    entries: &[(String, FILEDESCRIPTORW)],
) -> u64 {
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

pub(super) struct ActiveTransfer {
    pub(super) dialog: Option<PasteDialog>,
    pub(super) tracker: Arc<TransferTracker>,
    pub(super) storage: Arc<Mutex<Option<Arc<TempDir>>>>,
    pub(super) owner: HWND,
    pub(super) lang: Lang,
    pub(super) last_sent: Option<(u8, u8)>,
    pub(super) last_ipc_at: Instant,
    pub(super) phase2_started: Instant,
}

thread_local! {
    static ACTIVE_TRANSFERS: RefCell<Vec<ActiveTransfer>> = const { RefCell::new(Vec::new()) };
}

pub(super) fn register_active_transfer(transfer: ActiveTransfer) {
    ACTIVE_TRANSFERS.with(|list| {
        list.borrow_mut().push(transfer);
    });
}

pub(super) fn has_active_transfers() -> bool {
    ACTIVE_TRANSFERS.with(|list| !list.borrow().is_empty())
}

pub(super) fn clear_active_transfers() {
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

pub(super) fn poll_active_transfers() {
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

#[implement(IStream)]
pub(super) struct StagingFileStream {
    path: PathBuf,
    file: Mutex<Option<BufReader<File>>>,
    pos: AtomicU64,
    size: u64,
    stage: Mutex<Option<Arc<TempDir>>>,
    pub(super) canceled: Arc<AtomicBool>,
    pub(super) tracker: Option<Arc<TransferTracker>>,
    eof_recorded: AtomicBool,
    logged_read: AtomicBool,
}

impl StagingFileStream {
    pub(super) fn open(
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

pub(super) enum PasteDialog {
    Glass(GlassProgress),
    Shell(PasteProgress),
}

impl PasteDialog {
    pub(super) fn new(lang: Lang, owner: HWND) -> Option<Self> {
        let theme = Theme::load();
        if let Ok(dialog) = GlassProgress::start(theme, lang, owner.0) {
            return Some(Self::Glass(dialog));
        }
        PasteProgress::new(lang, owner).ok().map(Self::Shell)
    }

    pub(super) fn canceled(&self) -> bool {
        match self {
            Self::Glass(dialog) => dialog.canceled(),
            Self::Shell(dialog) => unsafe { dialog.dialog.HasUserCancelled() }.as_bool(),
        }
    }

    pub(super) fn restore_shell_if_needed(&mut self, lang: Lang, owner: HWND) -> bool {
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

    pub(super) fn update(&mut self, overall_percent: u8, phase_percent: u8, phase: ProgressPhase) {
        match self {
            Self::Glass(dialog) => dialog.update(overall_percent, phase_percent, phase),
            Self::Shell(dialog) => dialog.update(overall_percent, phase),
        }
    }
}

pub(super) struct PasteProgress {
    pub(super) dialog: IProgressDialog,
    pub(super) lang: Lang,
    phase: Option<ProgressPhase>,
}

impl PasteProgress {
    pub(super) fn new(lang: Lang, owner: HWND) -> windows::core::Result<Self> {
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

    pub(super) fn update(&mut self, percent: u8, phase: ProgressPhase) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use windows::Win32::{
        Storage::FileSystem::FILE_ATTRIBUTE_NORMAL, UI::Shell::SHCreateMemStream,
    };

    #[test]
    fn phase2_progress_tracks_real_bytes_across_read_and_copy_to_with_ipc_throttle() {
        let _ole = super::super::win32_ole::OleScope::enter().unwrap();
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
