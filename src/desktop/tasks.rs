use super::{
    Desktop,
    cli::{BatchRequest, Destination, Launch},
    dialogs::{ConflictDialog, ExtractDialog, Sheet, Sources},
    file_name,
};
use crate::{chrome, platform};
use eframe::egui;
use mithrilzip::archive::{
    self, Archive, CreateOptions, CreateSettings, Engine, Error, FORMATS, Result,
};
use mithrilzip::batch::{self, extraction_name};
use mithrilzip::performance::{self, Controller};
use std::{
    collections::{BTreeSet, VecDeque},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, Ordering},
        mpsc,
    },
    thread,
};
use tempfile::TempDir;

#[derive(Clone)]
pub(super) enum Task {
    Open {
        path: PathBuf,
        after: Option<Destination>,
        test: bool,
    },
    Create {
        path: PathBuf,
        form: Sources,
    },
    Add {
        archive: Arc<Archive>,
        sources: Vec<PathBuf>,
        folder: String,
    },
    Rename {
        archive: Arc<Archive>,
        id: usize,
        new_name: String,
    },
    MoveEntries {
        archive: Arc<Archive>,
        ids: Vec<usize>,
        dest_folder: String,
    },
    CopyEntries {
        archive: Arc<Archive>,
        ids: Vec<usize>,
        dest_folder: String,
    },
    Delete {
        archive: Arc<Archive>,
        ids: Vec<usize>,
    },
    Test(Arc<Archive>),
    Hash(PathBuf),
    Copy {
        archive: Arc<Archive>,
        ids: Vec<usize>,
        folder: String,
    },
    OpenItem {
        archive: Arc<Archive>,
        id: usize,
        open_with: bool,
    },
    Extract {
        archive: Arc<Archive>,
        ids: Option<Vec<usize>>,
        to: PathBuf,
        folder: bool,
        post: PostExtractOptions,
    },
    BatchItem {
        source: PathBuf,
        destination: PathBuf,
        target_folder: Option<PathBuf>,
        overwrite: bool,
        threads: Option<usize>,
    },
    BatchPair {
        sources: [PathBuf; 2],
        destination: PathBuf,
    },
}

impl Task {
    pub(super) fn path(&self) -> &Path {
        match self {
            Self::Open { path, .. }
            | Self::Create { path, .. }
            | Self::Hash(path)
            | Self::BatchItem { source: path, .. } => path,
            Self::BatchPair { sources, .. } => &sources[0],
            Self::Add { archive, .. }
            | Self::Rename { archive, .. }
            | Self::MoveEntries { archive, .. }
            | Self::CopyEntries { archive, .. }
            | Self::Delete { archive, .. }
            | Self::Test(archive)
            | Self::OpenItem { archive, .. }
            | Self::Extract { archive, .. }
            | Self::Copy { archive, .. } => &archive.path,
        }
    }

    pub(super) fn execute(
        &self,
        password: Option<&str>,
        cancel: &AtomicBool,
        performance: Controller,
        progress: Arc<AtomicU8>,
    ) -> Result<Answer> {
        let base_engine = Engine::discover()?.with_performance(performance.clone());
        let engine = base_engine.clone().with_extract_progress(progress.clone());
        match self {
            Self::Open { path, .. } => Ok(Answer::Opened(engine.open(path, password, cancel)?)),
            Self::Create { path, form } => {
                let output = engine.create_with_settings(
                    path,
                    &form.paths,
                    CreateOptions {
                        format: FORMATS[form.format],
                        level: form.level,
                        password,
                        headers: form.headers,
                    },
                    CreateSettings {
                        verify: form.verify,
                        solid: form.solid,
                        volume_bytes: (form.volume_mib > 0)
                            .then_some(u64::from(form.volume_mib) * 1024 * 1024),
                    },
                    cancel,
                )?;
                Ok(Answer::Opened(base_engine.open(
                    &output,
                    password,
                    &AtomicBool::new(false),
                )?))
            }
            Self::Add {
                archive,
                sources,
                folder,
            } => {
                engine.add_in_folder(archive, sources, folder, password, cancel)?;
                Ok(Answer::Opened(base_engine.open(
                    &archive.path,
                    password,
                    &AtomicBool::new(false),
                )?))
            }
            Self::Rename {
                archive,
                id,
                new_name,
            } => {
                engine.rename(archive, *id, new_name, password, cancel)?;
                Ok(Answer::Opened(base_engine.open(
                    &archive.path,
                    password,
                    &AtomicBool::new(false),
                )?))
            }
            Self::MoveEntries {
                archive,
                ids,
                dest_folder,
            } => {
                engine.move_entries(archive, ids, dest_folder, password, cancel)?;
                Ok(Answer::Opened(base_engine.open(
                    &archive.path,
                    password,
                    &AtomicBool::new(false),
                )?))
            }
            Self::CopyEntries {
                archive,
                ids,
                dest_folder,
            } => {
                engine.copy_entries(archive, ids, dest_folder, password, cancel)?;
                Ok(Answer::Opened(base_engine.open(
                    &archive.path,
                    password,
                    &AtomicBool::new(false),
                )?))
            }
            Self::Delete { archive, ids } => {
                engine.delete(archive, ids, password, cancel)?;
                Ok(Answer::Opened(base_engine.open(
                    &archive.path,
                    password,
                    &AtomicBool::new(false),
                )?))
            }
            Self::Test(archive) => {
                engine.test(archive, password, cancel)?;
                Ok(Answer::Tested)
            }
            Self::Hash(path) => Ok(Answer::Hash(engine.hash(path, cancel)?)),
            Self::BatchItem {
                source,
                destination,
                target_folder,
                overwrite,
                threads,
            } => {
                let engine = if let Some(threads) = threads {
                    engine.with_extract_threads(*threads)
                } else {
                    engine
                };
                let extraction = if let Some(target_folder) = target_folder {
                    batch::extract_archive_to(
                        &engine,
                        source,
                        target_folder,
                        *overwrite,
                        password,
                        cancel,
                    )?
                } else {
                    batch::extract_archive(&engine, source, destination, password, cancel)?
                };
                Ok(Answer::BatchItem(extraction))
            }
            Self::BatchPair {
                sources,
                destination,
            } => Ok(Answer::BatchPair(batch::extract_pair(
                &engine,
                [&sources[0], &sources[1]],
                destination,
                &performance,
                cancel,
            ))),
            Self::Copy {
                archive,
                ids,
                folder,
            } => {
                #[cfg(windows)]
                {
                    Ok(Answer::Clipboard(crate::clipboard::Selection::new(
                        base_engine,
                        archive.clone(),
                        ids.clone(),
                        folder,
                        password.map(str::to_owned),
                    )?))
                }
                #[cfg(not(windows))]
                {
                    Ok(Answer::Clipboard(crate::clipboard::Selection::stage(
                        base_engine,
                        archive.clone(),
                        ids.clone(),
                        folder,
                        password.map(str::to_owned),
                        cancel,
                        progress,
                    )?))
                }
            }
            Self::OpenItem {
                archive,
                id,
                open_with,
            } => {
                let storage = platform::staging("open")?;
                let paths = engine.extract(
                    archive,
                    storage.path(),
                    Some(std::slice::from_ref(id)),
                    password,
                    cancel,
                )?;
                Ok(Answer::Transfer {
                    storage,
                    paths,
                    open_with: *open_with,
                })
            }
            Self::Extract {
                archive,
                ids,
                to,
                folder,
                post,
            } => {
                let stage = archive::temporary(if *folder {
                    to.parent()
                } else {
                    Some(to.as_path())
                })?;
                let files =
                    engine.extract(archive, stage.path(), ids.as_deref(), password, cancel)?;
                archive::check(cancel)?;
                let mut items = VecDeque::new();
                if *folder {
                    let parent = to
                        .parent()
                        .ok_or_else(|| Error::new("Invalid destination folder."))?
                        .to_path_buf();
                    let name = file_name(to);
                    items.push_back(PendingItem {
                        source: stage.path().to_path_buf(),
                        destination_dir: parent,
                        original_name: name,
                        is_dir: true,
                    });
                } else {
                    for source in files {
                        let name = file_name(&source);
                        let is_dir = std::fs::symlink_metadata(&source)
                            .is_ok_and(|meta| meta.file_type().is_dir());
                        items.push_back(PendingItem {
                            source,
                            destination_dir: to.clone(),
                            original_name: name,
                            is_dir,
                        });
                    }
                }
                let has_collision = items.iter().any(|item| {
                    std::fs::symlink_metadata(item.destination_dir.join(&item.original_name))
                        .is_ok()
                });
                if has_collision {
                    return Ok(Answer::StagedPublish(PendingPublish {
                        _stage: stage,
                        items,
                        output_folder: to.clone(),
                        archive_path: archive.path.clone(),
                        post: *post,
                        policy: None,
                        moved_any: false,
                    }));
                }
                if *folder {
                    archive::move_new(stage.path(), to)?;
                } else {
                    let sources: Vec<PathBuf> = items.into_iter().map(|item| item.source).collect();
                    platform::publish(&sources, to)?;
                }
                Ok(Answer::Extracted {
                    folder: to.clone(),
                    archive_path: archive.path.clone(),
                    post: *post,
                })
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ConflictPolicy {
    AutoRename,
    Overwrite,
    Skip,
}

pub(super) struct PendingItem {
    pub(super) source: PathBuf,
    pub(super) destination_dir: PathBuf,
    pub(super) original_name: String,
    pub(super) is_dir: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct PostExtractOptions {
    pub(super) open_destination: bool,
    pub(super) trash_archive: bool,
}

pub(super) struct PendingPublish {
    pub(super) _stage: TempDir,
    pub(super) items: VecDeque<PendingItem>,
    pub(super) output_folder: PathBuf,
    pub(super) archive_path: PathBuf,
    pub(super) post: PostExtractOptions,
    pub(super) policy: Option<ConflictPolicy>,
    pub(super) moved_any: bool,
}

pub(super) enum Answer {
    Opened(Archive),
    Tested,
    Hash(String),
    Extracted {
        folder: PathBuf,
        archive_path: PathBuf,
        post: PostExtractOptions,
    },
    StagedPublish(PendingPublish),
    BatchItem(batch::Extraction),
    BatchPair([Result<batch::Extraction>; 2]),
    Clipboard(crate::clipboard::Selection),
    Transfer {
        storage: TempDir,
        paths: Vec<PathBuf>,
        open_with: bool,
    },
}

pub(super) struct BatchQueue {
    pub(super) remaining: VecDeque<PathBuf>,
    pub(super) results: Vec<(PathBuf, Result<batch::Extraction>)>,
    pub(super) destination: PathBuf,
    pub(super) threads: Option<usize>,
    pub(super) fast_disk: bool,
    pub(super) passwords: VecDeque<PathBuf>,
    pub(super) total: usize,
    pub(super) canceled: bool,
    pub(super) conflict_policy: Option<ConflictPolicy>,
}

pub(super) struct Running {
    pub(super) task: Task,
    pub(super) password: Option<String>,
    pub(super) stop: Arc<AtomicBool>,
    pub(super) progress: Arc<AtomicU8>,
    pub(super) eta: chrome::EtaEstimator,
    pub(super) result: mpsc::Receiver<Result<Answer>>,
}

impl Desktop {
    pub(super) fn start(&mut self, ctx: &egui::Context, task: Task, password: Option<String>) {
        if self.running.is_some() {
            return;
        }
        let (send, result) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(AtomicU8::new(archive::PROGRESS_UNKNOWN));
        let worker_task = task.clone();
        let cancel = stop.clone();
        let worker_progress = progress.clone();
        let secret = password.clone();
        let performance = self.performance.clone();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let result =
                worker_task.execute(secret.as_deref(), &cancel, performance, worker_progress);
            let _ = send.send(result);
            ctx.request_repaint();
        });
        self.status = match &task {
            Task::Open { .. } => {
                self.text("Abrindo arquivo…", "Opening archive…", "Abriendo archivo…")
            }
            Task::Create { .. } => self.text("Compactando…", "Compressing…", "Comprimiendo…"),
            Task::Add { .. }
            | Task::Rename { .. }
            | Task::MoveEntries { .. }
            | Task::CopyEntries { .. }
            | Task::Delete { .. } => self.text(
                "Atualizando arquivo…",
                "Updating archive…",
                "Actualizando archivo…",
            ),
            Task::Test(_) => self.text(
                "Testando integridade…",
                "Testing integrity…",
                "Probando integridad…",
            ),
            Task::Hash(_) => self.text(
                "Calculando SHA-256…",
                "Computing SHA-256…",
                "Calculando SHA-256…",
            ),
            Task::Extract { .. } | Task::BatchItem { .. } | Task::BatchPair { .. } => {
                self.text("Extraindo…", "Extracting…", "Extrayendo…")
            }
            Task::Copy { .. } | Task::OpenItem { .. } => self.text(
                "Preparando itens…",
                "Preparing items…",
                "Preparando elementos…",
            ),
        }
        .into();
        self.running = Some(Running {
            task,
            password,
            stop,
            progress,
            eta: chrome::EtaEstimator::start(),
            result,
        });
    }

    pub(super) fn open_archive(
        &mut self,
        ctx: &egui::Context,
        path: PathBuf,
        after: Option<Destination>,
        test: bool,
    ) {
        let secret = self
            .archive
            .as_ref()
            .filter(|archive| archive.path == path)
            .and(self.password.clone());
        self.start(ctx, Task::Open { path, after, test }, secret);
    }

    pub(super) fn launch(&mut self, ctx: &egui::Context) {
        match self.launch.take() {
            Some(Launch::Open(path)) => self.open_archive(ctx, path, None, false),
            Some(Launch::Extract(path, mode)) => self.open_archive(ctx, path, Some(mode), false),
            Some(Launch::Test(path)) => self.open_archive(ctx, path, None, true),
            Some(Launch::Hash(path)) => self.start(ctx, Task::Hash(path), None),
            Some(Launch::Add(paths)) => {
                self.sheet = Some(Sheet::Sources(Sources::new(paths, false)))
            }
            Some(Launch::QuickCreate(paths, format)) => self.quick_create(ctx, paths, format),
            Some(Launch::Batch(request)) if request.destination.is_some() => {
                self.start_batch(ctx, request)
            }
            Some(Launch::Batch(request)) => self.sheet = Some(Sheet::Batch(request)),
            Some(Launch::Error(detail)) => self.error(Error::new(detail)),
            _ => {}
        }
    }

    pub(super) fn quick_create(&mut self, ctx: &egui::Context, paths: Vec<PathBuf>, format: usize) {
        let path = match super::compact_extract::resolve_quick_create_target(&paths, format) {
            Ok(path) => path,
            Err(error) => {
                self.error(error);
                return;
            }
        };
        let mut form = Sources::new(paths, false);
        form.format = format;
        self.start(ctx, Task::Create { path, form }, None);
    }

    pub(super) fn start_batch(&mut self, ctx: &egui::Context, request: BatchRequest) {
        let Some(destination) = request.destination else {
            return;
        };
        let destination = match destination.canonicalize() {
            Ok(path) if path.is_dir() => path,
            _ => {
                self.error(Error::new("Choose an existing destination folder."));
                return;
            }
        };
        let mut seen = BTreeSet::new();
        let remaining: VecDeque<_> = request
            .paths
            .into_iter()
            .filter(|path| seen.insert(path.clone()))
            .collect();
        if remaining.is_empty() {
            return;
        }
        if let Some(profile) = request.profile {
            self.performance.set_profile(profile);
        }
        let fast_disk = request.threads.is_none() && performance::fast_destination(&destination);
        self.batch = Some(BatchQueue {
            total: remaining.len(),
            remaining,
            results: Vec::new(),
            destination,
            threads: request
                .threads
                .map(|threads| batch::thread_budget(Some(threads))),
            fast_disk,
            passwords: VecDeque::new(),
            canceled: false,
            conflict_policy: None,
        });
        self.next_batch_item(ctx);
    }

    pub(super) fn next_batch_item(&mut self, ctx: &egui::Context) {
        let lang = self.lang;
        let Some(queue) = self.batch.as_mut() else {
            return;
        };
        if !queue.canceled
            && let Some(source) = queue.passwords.pop_front()
        {
            self.sheet = Some(Sheet::Password {
                task: Task::BatchItem {
                    source,
                    destination: queue.destination.clone(),
                    target_folder: None,
                    overwrite: false,
                    threads: queue.threads,
                },
                value: String::new(),
                retry: false,
                focus: true,
            });
            return;
        }
        while !queue.canceled
            && let Some(source) = queue.remaining.pop_front()
        {
            let status = format!(
                "{}/{} · {}",
                queue.results.len() + 1,
                queue.total,
                file_name(&source)
            );
            let default_name = extraction_name(&source);
            let default_target = queue.destination.join(&default_name);
            if std::fs::symlink_metadata(&default_target).is_ok() {
                match queue.conflict_policy {
                    Some(ConflictPolicy::AutoRename) => {
                        let unique =
                            platform::suggest_unique_name(&queue.destination, &default_name, true);
                        let task = Task::BatchItem {
                            source,
                            destination: queue.destination.clone(),
                            target_folder: Some(queue.destination.join(unique)),
                            overwrite: false,
                            threads: queue.threads,
                        };
                        self.start(ctx, task, None);
                        self.status = status;
                        return;
                    }
                    Some(ConflictPolicy::Overwrite) => {
                        let task = Task::BatchItem {
                            source,
                            destination: queue.destination.clone(),
                            target_folder: Some(default_target),
                            overwrite: true,
                            threads: queue.threads,
                        };
                        self.start(ctx, task, None);
                        self.status = status;
                        return;
                    }
                    Some(ConflictPolicy::Skip) => {
                        let skipped = Error::new(lang.text(
                            "Pulado pelo usuário.",
                            "Skipped by user.",
                            "Omitido por el usuario.",
                        ));
                        queue.results.push((source, Err(skipped)));
                        continue;
                    }
                    None => {
                        let dest = queue.destination.clone();
                        self.sheet = Some(Sheet::Conflict(ConflictDialog::new_batch(
                            source,
                            dest,
                            default_name,
                        )));
                        return;
                    }
                }
            }
            let plan = self.performance.plan();
            let second_collides = queue.remaining.front().is_some_and(|next| {
                std::fs::symlink_metadata(queue.destination.join(extraction_name(next))).is_ok()
            });
            let task = if queue.fast_disk
                && plan.parallel
                && !second_collides
                && let Some(other) = queue.remaining.pop_front()
            {
                Task::BatchPair {
                    sources: [source, other],
                    destination: queue.destination.clone(),
                }
            } else {
                Task::BatchItem {
                    source,
                    destination: queue.destination.clone(),
                    target_folder: Some(default_target),
                    overwrite: false,
                    threads: queue.threads,
                }
            };
            self.start(ctx, task, None);
            self.status = status;
            return;
        }
        let queue = self.batch.take().expect("active batch");
        self.output = Some(queue.destination.clone());
        self.status = if queue.canceled {
            self.text("Lote cancelado", "Batch canceled", "Lote cancelado")
        } else {
            self.text("Lote concluído", "Batch complete", "Lote completado")
        }
        .into();
        self.sheet = Some(Sheet::BatchReport(queue));
    }

    pub(super) fn record_batch_item(
        &mut self,
        ctx: &egui::Context,
        source: PathBuf,
        result: Result<batch::Extraction>,
        canceled: bool,
    ) {
        if let Some(queue) = self.batch.as_mut() {
            queue.results.push((source, result));
            queue.canceled |= canceled;
        }
        self.next_batch_item(ctx);
    }

    pub(super) fn poll(&mut self, ctx: &egui::Context) {
        let Some(running) = &self.running else {
            return;
        };
        let result = match running.result.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {
                Err(Error::new("The archive worker ended unexpectedly."))
            }
        };
        let Running {
            task,
            password,
            stop,
            ..
        } = self.running.take().expect("active operation");
        if let Task::BatchPair { sources, .. } = task {
            if let Some(queue) = self.batch.as_mut() {
                queue.canceled |= stop.load(Ordering::Relaxed);
                let results = match result {
                    Ok(Answer::BatchPair(results)) => results,
                    Err(error) => [Err(Error::new(error.to_string())), Err(error)],
                    _ => std::array::from_fn(|_| Err(Error::new("Invalid batch result."))),
                };
                for (source, result) in sources.into_iter().zip(results) {
                    if !queue.canceled && result.as_ref().is_err_and(|error| error.needs_password) {
                        queue.passwords.push_back(source);
                    } else {
                        queue.results.push((source, result));
                    }
                }
            }
            self.next_batch_item(ctx);
            return;
        }
        if let Task::BatchItem { source, .. } = &task {
            let canceled = stop.load(Ordering::Relaxed);
            match result {
                Ok(Answer::BatchItem(output)) => {
                    self.record_batch_item(ctx, source.clone(), Ok(output), canceled)
                }
                Err(error) if error.needs_password && !canceled => {
                    self.sheet = Some(Sheet::Password {
                        task,
                        value: String::new(),
                        retry: password.is_some(),
                        focus: true,
                    });
                }
                Err(error) => {
                    let canceled = canceled || error.canceled;
                    self.record_batch_item(ctx, source.clone(), Err(error), canceled);
                }
                Ok(_) => self.record_batch_item(
                    ctx,
                    source.clone(),
                    Err(Error::new("Invalid batch result.")),
                    canceled,
                ),
            }
            return;
        }
        let answer = match result {
            Ok(answer) => answer,
            Err(error) if error.canceled => {
                self.status = self
                    .text(
                        "Operação cancelada",
                        "Operation canceled",
                        "Operación cancelada",
                    )
                    .into();
                return;
            }
            Err(error) if error.needs_password => {
                self.sheet = Some(Sheet::Password {
                    task,
                    value: String::new(),
                    retry: password.is_some(),
                    focus: true,
                });
                return;
            }
            Err(error) => {
                if let Some(archive) = &self.archive
                    && !archive.path.is_file()
                {
                    let missing = archive.path.clone();
                    self.close_missing_archive(ctx, &missing, true);
                    return;
                }
                self.error(error);
                return;
            }
        };

        if !matches!(
            task,
            Task::Open { .. } | Task::Create { .. } | Task::Hash(_)
        ) {
            self.password = password.clone();
        }
        match answer {
            Answer::BatchItem(_) | Answer::BatchPair(_) => unreachable!("batch handled above"),
            Answer::Opened(archive) => {
                let same = self
                    .archive
                    .as_ref()
                    .is_some_and(|old| old.path == archive.path);
                let folder = if same && archive.has_folder(&self.folder) {
                    self.folder.clone()
                } else {
                    String::new()
                };
                ctx.send_viewport_cmd(egui::ViewportCommand::Title(format!(
                    "{} — MithrilZip",
                    file_name(&archive.path)
                )));
                if same {
                    self.preview.reset_contents();
                } else {
                    self.preview.close();
                    self.open_sessions.clear();
                    self.comment_expanded = true;
                }
                self.internal_clipboard = None;
                let redirected_name = archive
                    .redirected_from
                    .as_ref()
                    .map(|_| file_name(&archive.path));
                self.archive = Some(Arc::new(archive));
                self.password = password;
                self.navigate(folder);
                self.status = match task {
                    Task::Create { .. } => self
                        .text("Arquivo criado", "Archive created", "Archivo creado")
                        .into(),
                    Task::Rename { .. } => self.lang.status_renamed().into(),
                    Task::MoveEntries { .. } => self.lang.status_moved().into(),
                    Task::CopyEntries { .. } => self.lang.status_duplicated().into(),
                    Task::Add { .. } | Task::Delete { .. } => self
                        .text(
                            "Arquivo atualizado",
                            "Archive updated",
                            "Archivo actualizado",
                        )
                        .into(),
                    _ => match redirected_name {
                        Some(primary_name) => {
                            self.lang.status_opened_from_volume_one(&primary_name)
                        }
                        None => self
                            .text("Arquivo aberto", "Archive opened", "Archivo abierto")
                            .into(),
                    },
                };
                if let Task::Open { after, test, .. } = task {
                    if let Some(mode) = after {
                        self.extract(ctx, false, mode);
                    }
                    if test && let Some(archive) = self.archive.clone() {
                        self.start(ctx, Task::Test(archive), self.password.clone());
                    }
                }
            }
            Answer::Tested => {
                self.status = self
                    .text(
                        "Teste de integridade concluído",
                        "Integrity test passed",
                        "Prueba de integridad superada",
                    )
                    .into()
            }
            Answer::Hash(digest) => {
                self.status = self
                    .text(
                        "SHA-256 calculado",
                        "SHA-256 calculated",
                        "SHA-256 calculado",
                    )
                    .into();
                self.sheet = Some(Sheet::Hash {
                    digest,
                    expected: String::new(),
                    file: file_name(task.path()),
                    import_failed: false,
                });
            }
            Answer::Extracted {
                folder,
                archive_path,
                post,
            } => {
                self.output = Some(folder.clone());
                let _ = self.fs_browser.reload();
                self.status = self
                    .text(
                        "Extração concluída",
                        "Extraction complete",
                        "Extracción completada",
                    )
                    .into();
                self.apply_post_extract(ctx, &folder, &archive_path, post);
            }
            Answer::StagedPublish(pending) => {
                self.advance_pending_publish(ctx, pending);
            }
            Answer::Clipboard(selection) => {
                let result = (|| -> Result<()> {
                    if self.clipboard.is_none() {
                        self.clipboard = Some(crate::clipboard::Clipboard::new()?);
                    }
                    if let Some(clipboard) = &mut self.clipboard {
                        clipboard.copy(selection, self.lang)?;
                    }
                    Ok(())
                })();
                match result {
                    Ok(()) => {
                        self.status = self.lang.clipboard_ready_archive().into();
                    }
                    Err(error) => self.error(error),
                }
            }
            Answer::Transfer {
                storage,
                paths,
                open_with,
            } => {
                let open_result = if open_with {
                    platform::open_with(&paths[0])
                } else {
                    platform::open(&paths[0])
                };
                match open_result {
                    Ok(()) => {
                        self.open_sessions.push(storage);
                        self.status = self
                            .text("Item aberto", "Item opened", "Elemento abierto")
                            .into();
                    }
                    Err(error) => self.error(error),
                }
            }
        }
    }

    pub(super) fn apply_post_extract(
        &mut self,
        ctx: &egui::Context,
        destination: &Path,
        archive_path: &Path,
        post: PostExtractOptions,
    ) {
        if post.open_destination {
            let _ = platform::open(destination);
        }
        if post.trash_archive {
            self.clear_clipboard_for_paths(&[archive_path.to_path_buf()]);
            let was_open = self
                .archive
                .as_ref()
                .is_some_and(|open| open.path == archive_path);
            if was_open {
                self.archive = None;
                self.password = None;
                self.folder.clear();
                self.filter.clear();
                self.rows.clear();
                self.selected.clear();
                self.anchor = None;
                self.archive_drag = None;
                ctx.send_viewport_cmd(egui::ViewportCommand::Title("MithrilZip".into()));
                self.fs_browser.return_to_existing_parent(archive_path);
            }
            match platform::move_to_recycle_bin(archive_path) {
                Ok(()) => {
                    let _ = self.fs_browser.reload();
                }
                Err(err) => self.error(err),
            }
        }
    }

    pub(super) fn advance_pending_publish(
        &mut self,
        ctx: &egui::Context,
        mut pending: PendingPublish,
    ) {
        while let Some(item) = pending.items.pop_front() {
            let target = item.destination_dir.join(&item.original_name);
            let exists = std::fs::symlink_metadata(&target).is_ok();
            if !exists {
                if let Err(err) = archive::move_new(&item.source, &target) {
                    self.error(err.into());
                    return;
                }
                pending.moved_any = true;
                continue;
            }
            match pending.policy {
                Some(ConflictPolicy::AutoRename) => {
                    let unique = platform::suggest_unique_name(
                        &item.destination_dir,
                        &item.original_name,
                        item.is_dir,
                    );
                    let renamed = item.destination_dir.join(unique);
                    if let Err(err) = archive::move_new(&item.source, &renamed) {
                        self.error(err.into());
                        return;
                    }
                    if pending.items.is_empty() && pending.output_folder == target {
                        pending.output_folder = renamed;
                    }
                    pending.moved_any = true;
                }
                Some(ConflictPolicy::Overwrite) => {
                    if let Err(err) = platform::replace_path(&item.source, &target) {
                        self.error(err);
                        return;
                    }
                    pending.moved_any = true;
                }
                Some(ConflictPolicy::Skip) => {}
                None => {
                    pending.items.push_front(item);
                    self.sheet = Some(Sheet::Conflict(ConflictDialog::new_extract(pending)));
                    return;
                }
            }
        }
        let _ = self.fs_browser.reload();
        if pending.moved_any {
            let output_folder = pending.output_folder.clone();
            let archive_path = pending.archive_path.clone();
            let post = pending.post;
            self.output = Some(output_folder.clone());
            self.status = self
                .text(
                    "Extração concluída",
                    "Extraction complete",
                    "Extracción completada",
                )
                .into();
            self.apply_post_extract(ctx, &output_folder, &archive_path, post);
        } else {
            self.status = self
                .text(
                    "Nenhum item extraído",
                    "No items extracted",
                    "No se extrajo ningún elemento",
                )
                .into();
        }
    }

    pub(super) fn error(&mut self, error: Error) {
        self.status = self
            .text(
                "Não foi possível concluir a operação",
                "The operation could not be completed",
                "No se pudo completar la operación",
            )
            .into();
        self.sheet = Some(Sheet::Error(self.lang.format_archive_error(&error)));
    }

    pub(super) fn extract(&mut self, ctx: &egui::Context, selection: bool, mode: Destination) {
        if !self.check_open_archive_exists(ctx, true) {
            return;
        }
        let Some(archive) = self.archive.clone() else {
            return;
        };
        if selection && self.selected.is_empty() {
            return;
        }
        let parent = archive.path.parent().unwrap_or(Path::new("."));
        let ids = selection.then(|| self.selected.iter().copied().collect());
        if matches!(mode, Destination::Chosen) {
            let initial_dest = self
                .output
                .clone()
                .filter(|dir| dir.is_dir())
                .unwrap_or_else(|| parent.to_path_buf());
            self.sheet = Some(Sheet::ExtractOptions(ExtractDialog {
                archive,
                ids,
                destination: initial_dest,
                smart_subfolder: !selection,
                post: PostExtractOptions::default(),
            }));
            return;
        }
        let auto_folder = matches!(mode, Destination::Folder)
            || (matches!(mode, Destination::Smart) && archive.smart_needs_subfolder());
        let to = if auto_folder {
            parent.join(extraction_name(&archive.path))
        } else {
            parent.to_path_buf()
        };
        self.start(
            ctx,
            Task::Extract {
                archive,
                ids,
                to,
                folder: auto_folder,
                post: PostExtractOptions::default(),
            },
            self.password.clone(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::super::cli::Launch;
    use super::super::dialogs::ConflictKind;
    use super::*;

    #[test]
    fn pending_publish_opens_conflict_modal_and_auto_renames_without_overwriting() {
        let dest = tempfile::tempdir().unwrap();
        let existing = dest.path().join("notes.txt");
        std::fs::write(&existing, b"original-content").unwrap();

        let stage = tempfile::tempdir_in(dest.path()).unwrap();
        let staged_file = stage.path().join("notes.txt");
        std::fs::write(&staged_file, b"new-content").unwrap();

        let mut items = VecDeque::new();
        items.push_back(PendingItem {
            source: staged_file,
            destination_dir: dest.path().to_path_buf(),
            original_name: "notes.txt".into(),
            is_dir: false,
        });
        let pending = PendingPublish {
            _stage: stage,
            items,
            output_folder: dest.path().to_path_buf(),
            archive_path: dest.path().join("sample.zip"),
            post: PostExtractOptions::default(),
            policy: None,
            moved_any: false,
        };

        let ctx = egui::Context::default();
        let mut desktop = Desktop::new(Launch::Empty);
        desktop.advance_pending_publish(&ctx, pending);
        let Some(Sheet::Conflict(mut dialog)) = desktop.sheet.take() else {
            panic!("collision must open Conflict modal");
        };
        assert_eq!(dialog.rename_input, "notes (2).txt");

        // Applying AutoRename must keep original file untouched and write "notes (2).txt".
        let ConflictKind::Extract(mut pending) = dialog.kind else {
            panic!("expected extract conflict");
        };
        pending.policy = Some(ConflictPolicy::AutoRename);
        desktop.advance_pending_publish(&ctx, pending);
        assert!(desktop.sheet.is_none());
        assert_eq!(std::fs::read(&existing).unwrap(), b"original-content");
        assert_eq!(
            std::fs::read(dest.path().join("notes (2).txt")).unwrap(),
            b"new-content"
        );
        dialog.error = None;
    }
}
