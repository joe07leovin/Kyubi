//! The document engine behind the door. One `kyubi-documents` thread owns the documents log
//! (its sealed DocumentKept, DocumentEvidence, DocumentDecision and DocumentLinked records): at
//! start it rebuilds the read side from that log (its checkpoint is the log position) and the
//! passage index from the encrypted store; then it looks in the documents folder beside the
//! configuration (`documents/dexpi`, `datasheets`, `logbooks`, `pids`, `plc`) each refresh, stores
//! and seals each new version, and seals the decisions a person applies through the Context
//! port. Settings: config/documents.toml or the site's copy.

use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock, mpsc};
use std::time::Duration;

use anyhow::{Context as _, anyhow};
use kyubi_core::{LogId, LogStore as _, Record};
use kyubi_documents::index::Index;
mod prepare;
mod scan;
use kyubi_documents::store::Store;
use kyubi_documents::{DocumentRecord, Documents, Kind, Settings};
use kyubi_engine_api as api;
use kyubi_profiler::read::{Feed, Follower};
use kyubi_security::keyring::KeyRing;
use kyubi_wal::{LogMode, Sealing, WalConfig, WalWriter};
use sha2::{Digest as _, Sha256};

/// The folders a document kind is put in, beside the configuration.
const FOLDERS: [(&str, Kind); 7] = [
    ("dexpi", Kind::Dexpi),
    ("datasheets", Kind::Datasheet),
    ("logbooks", Kind::Logbook),
    ("pids", Kind::Pid),
    ("registers", Kind::Registers),
    ("scada", Kind::Scada),
    ("plc", Kind::Plc),
];

/// One reader run in a confined child: its task name, the child's work, its answer read back.
struct Confined {
    task: &'static str,
    input: fn(&Settings, &[u8]) -> Vec<u8>,
    work: fn(&[u8]) -> Result<Vec<u8>, String>,
    answer: fn(&[u8]) -> Result<Vec<kyubi_documents::Finding>, kyubi_documents::Refused>,
}

/// The document engine's confined readers: one registry for every untrusted parser.
const CONFINED: [Confined; 2] = [
    Confined {
        task: kyubi_documents::workbook::CONFINED_TASK,
        input: kyubi_documents::workbook::confined_input,
        work: kyubi_documents::workbook::confined_read,
        answer: kyubi_documents::workbook::confined_findings,
    },
    Confined {
        task: kyubi_documents::plc::CONFINED_TASK,
        input: kyubi_documents::plc::confined_input,
        work: kyubi_documents::plc::confined_read,
        answer: kyubi_documents::plc::confined_findings,
    },
];

/// The confined reader a document needs: a register workbook, a PLC program; none otherwise.
fn confined_for(kind: Kind, bytes: &[u8]) -> Option<&'static Confined> {
    match kind {
        Kind::Registers if kyubi_documents::workbook::is_workbook(bytes) => Some(&CONFINED[0]),
        Kind::Plc => Some(&CONFINED[1]),
        _ => None,
    }
}

/// Read one document: a workbook or a PLC program in a confined child of this program (no
/// network, bounded memory, time and answer), every other kind here.
fn read_document(
    kind: Kind,
    bytes: &[u8],
    settings: &Settings,
) -> Result<kyubi_documents::Read, kyubi_documents::Refused> {
    let Some(reader) = confined_for(kind, bytes) else {
        return kyubi_documents::read(kind, bytes, settings);
    };
    if bytes.len() > settings.document_bytes {
        return Err(kyubi_documents::Refused(
            "the document is larger than document_bytes".into(),
        ));
    }
    let failed = |e: &dyn std::fmt::Display| kyubi_documents::Refused(e.to_string());
    let program = std::env::current_exe().map_err(|e| failed(&e))?;
    let limits = kyubi_sandbox::Limits::shipped().map_err(|e| failed(&e))?;
    let answer = kyubi_sandbox::run(
        &program,
        reader.task,
        &(reader.input)(settings, bytes),
        limits,
    )
    .map_err(|e| failed(&e))?;
    kyubi_documents::Read::of(1, (reader.answer)(&answer)?, settings)
}

/// The confined child's side: when this program was started to read an untrusted document,
/// do it and return the exit code; `None` when it was started for anything else.
pub fn confined_child(args: &[std::ffi::OsString]) -> Option<i32> {
    if args.get(1).and_then(|a| a.to_str()) != Some(kyubi_sandbox::CHILD_ARGUMENT) {
        return None;
    }
    let task = args.get(2).and_then(|a| a.to_str())?;
    let reader = CONFINED.iter().find(|c| c.task == task)?;
    let limits = match kyubi_sandbox::Limits::shipped() {
        Ok(limits) => limits,
        Err(e) => {
            eprintln!("{e}");
            return Some(3);
        }
    };
    Some(kyubi_sandbox::child(limits, reader.work))
}

/// What the thread holds and the Look reads.
struct Shared {
    documents: Documents,
    receipts: Receipts,
    index: Index,
    /// Files not kept, with why.
    refused: Vec<(String, String)>,
    /// Where each name was uploaded from (`machine:P-101` on a machine's page), a filing hint
    /// for this run of the engine; filing from the content holds without it.
    hints: std::collections::BTreeMap<String, String>,
    /// Most filing places proposed for one document (settings).
    proposed: usize,
}

/// A file's own name: no folder, no control character, not empty, bounded.
fn plain_name(name: &str, maximum: usize) -> bool {
    !name.trim().is_empty()
        && name.len() <= maximum
        && !name.starts_with('.')
        && !name.contains(['/', '\\', ':'])
        && !name.chars().any(char::is_control)
}

/// The ask-setup lane's attachments: content-addressed files `<state>/uploads/<sha256>`, and
/// an index of entries (`index.jsonl`: one JSON object per line with `digest`, `name`).
#[derive(serde::Deserialize)]
struct Attached {
    digest: String,
    name: String,
}

/// A record to seal, and where to say whether it was.
type Seal = (DocumentRecord, mpsc::SyncSender<bool>);

/// Uploaded bytes stay in the bounded worker queue until their encrypted version and
/// sealed receipt are durable. They never enter the operator's watched folders.
struct PendingUpload {
    name: String,
    kind: Kind,
    from: Option<String>,
    content: Vec<u8>,
    at_ms: i64,
}

type UploadReply = tokio::sync::oneshot::Sender<Result<api::DocumentUploaded, api::Error>>;

enum Work {
    Record(Seal),
    Prepared(
        prepare::Ready,
        Option<PathBuf>,
        Option<UploadReply>,
        mpsc::SyncSender<()>,
    ),
    Stop,
}

enum Intake {
    Upload(PendingUpload, UploadReply),
    Stop,
}
struct Workers {
    prepare: Option<std::thread::JoinHandle<()>>,
    seal: Option<std::thread::JoinHandle<()>>,
}
struct Admission {
    uploads: Option<mpsc::SyncSender<Intake>>,
    seals: Option<mpsc::SyncSender<Work>>,
}

/// Bounded ingress, one CPU preparer, and one independently responsive sealing owner.
pub(crate) struct DocumentSide {
    shared: Arc<RwLock<Shared>>,
    admission: std::sync::Mutex<Admission>,
    workers: std::sync::Mutex<Workers>,
    document_bytes: usize,
    hint_bytes: usize,
    queries: kyubi_process::Admission,
    name_bytes: usize,
    storage_budget: kyubi_documents::store::StorageBudget,
}
impl Drop for DocumentSide {
    fn drop(&mut self) {
        self.finish();
    }
}
impl DocumentSide {
    /// Close admission, drain accepted CPU work while sealing remains available, then close WAL.
    pub(crate) fn finish(&self) {
        let Ok(mut workers) = self.workers.lock() else {
            return;
        };
        let uploads = self
            .admission
            .lock()
            .ok()
            .and_then(|mut a| a.uploads.take());
        if let Some(uploads) = uploads {
            let _ = uploads.send(Intake::Stop);
        }
        if let Some(thread) = workers.prepare.take() {
            let _ = thread.join();
        }
        let seals = self.admission.lock().ok().and_then(|mut a| a.seals.take());
        if let Some(seals) = seals {
            let _ = seals.send(Work::Stop);
        }
        if let Some(thread) = workers.seal.take() {
            let _ = thread.join();
        }
    }
}

/// The site's data keys, when it has them: documents are kept only encrypted.
pub(crate) fn ring(config: &Path) -> Option<KeyRing> {
    // Use the captured site's policy when present. An unreadable/invalid settings
    // repository is refusal, never permission to fall back to a larger shipped budget.
    let policy = kyubi_collector::settings::existing(config)
        .ok()?
        .map_or_else(kyubi_collector::settings::bootstrap, |snapshot| {
            snapshot.policy
        });
    KeyRing::existing(
        &kyubi_collector::at_rest::ring_file(config),
        &kyubi_collector::at_rest::keys(config),
        policy.runtime.runtime_input_max_bytes,
    )
    .ok()
}

/// One encrypted content store for direct uploads, watched copies and Ask attachments.
pub(crate) fn store_dir(config: &Path) -> PathBuf {
    kyubi_collector::state::dir(config).join("documents")
}

pub(crate) fn store_error(error: kyubi_documents::store::StoreError) -> api::Error {
    match error {
        kyubi_documents::store::StoreError::Busy => api::Error::TryLater,
        kyubi_documents::store::StoreError::Budget => api::Error::Budget,
        _ => api::Error::Unavailable,
    }
}

impl DocumentSide {
    pub(crate) fn storage_budget(&self) -> kyubi_documents::store::StorageBudget {
        self.storage_budget
    }

    /// Rebuild from the documents log and start the thread; it ends when the side is dropped.
    ///
    /// # Errors
    /// The settings are not valid, the log cannot be opened, or the thread cannot start.
    pub(crate) fn start(
        config: &Path,
        edge: kyubi_core::EdgeId,
        refresh: Duration,
        page: kyubi_core::Limit,
        now: crate::front_door::Clock,
    ) -> anyhow::Result<Arc<Self>> {
        Self::start_prepared(config, edge, refresh, page, now, Arc::new(prepare::prepare))
    }
    fn start_prepared(
        config: &Path,
        edge: kyubi_core::EdgeId,
        refresh: Duration,
        page: kyubi_core::Limit,
        now: crate::front_door::Clock,
        prepare: Preparation,
    ) -> anyhow::Result<Arc<Self>> {
        let settings = Settings::for_config(config).map_err(anyhow::Error::msg)?;
        let state = kyubi_collector::state::dir(config);
        let log_dir = state.join("documents-log");
        let store = Store::open(&store_dir(config)).map_err(|e| anyhow!("{e}"))?;
        let folder = config.parent().unwrap_or(Path::new(".")).join("documents");
        let state_dir = state.clone();
        let owners: kyubi_core::KindOwners = Arc::new(kyubi_documents::owners());
        let policy = kyubi_collector::settings::effective(config)?;
        if settings.work_items > policy.admission.max_capacity
            || settings.query_jobs > policy.admission.max_capacity
        {
            return Err(anyhow!(
                "document work_items/query_jobs exceeds the site's admission ceiling"
            ));
        }
        let queries = kyubi_process::Admission::new(settings.query_jobs)
            .map_err(|_| anyhow!("invalid document query_jobs"))?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .context("cannot start the document engine")?;
        let rebuild = Rebuild {
            config: config.to_owned(),
            log: LogId::derived(edge),
            log_dir,
            policy: policy.storage,
            owners,
            page,
        };
        let (seal, seals) = mpsc::sync_channel::<Work>(settings.work_items.get());
        let (uploads, incoming) = mpsc::sync_channel::<Intake>(settings.work_items.get());
        let shared = Arc::new(RwLock::new(Shared {
            documents: Documents::new(&settings),
            receipts: Receipts::new(settings.store_versions.get()),
            index: Index::new(&settings).map_err(|e| anyhow!("{e}"))?,
            refused: vec![],
            hints: std::collections::BTreeMap::new(),
            proposed: settings.proposed,
        }));
        let owner = shared.clone();
        let owner_settings = settings.clone();
        let config = config.to_owned();
        let prep_config = config.clone();
        let prep_store = store.clone();
        let (opened, ready) = mpsc::sync_channel(1);
        let thread = std::thread::Builder::new()
            .name("kyubi-documents".into())
            .spawn(move || {
                runtime.block_on(async move {
                    let mut wal = match rebuild.run(&config, &owner_settings, &store).await {
                        Ok((wal, documents, index, receipts)) => {
                            if let Ok(mut shared) = owner.write() {
                                (shared.documents, shared.index, shared.receipts) =
                                    (documents, index, receipts);
                            }
                            let _ = opened.send(Ok(()));
                            wal
                        }
                        Err(error) => {
                            let _ = opened.send(Err(error));
                            return;
                        }
                    };
                    while let Ok(work) = seals.recv() {
                        match work {
                            Work::Prepared(ready, legacy, reply, completed) => {
                                let name = ready.upload.name.clone();
                                let result = keep_prepared(
                                    &owner,
                                    ready,
                                    legacy,
                                    &owner_settings,
                                    &store,
                                    (&rebuild, &mut wal),
                                )
                                .await;
                                if result.is_ok()
                                    && let Ok(mut shared) = owner.write()
                                {
                                    shared.refused.retain(|(refused, _)| refused != &name);
                                }
                                if let Some(reply) = reply {
                                    let _ = reply.send(result);
                                } else if let Err(error) = result {
                                    refused(
                                        &owner,
                                        name,
                                        error.to_string(),
                                        owner_settings.scan_entries.get(),
                                    );
                                }
                                let _ = completed.send(());
                            }
                            Work::Record((record, done)) => {
                                let sealed = match rebuild.writer(&mut wal).await {
                                    Some(writer) => {
                                        seal_all(writer, std::slice::from_ref(&record)).await
                                    }
                                    None => false,
                                };
                                if sealed && let Ok(mut shared) = owner.write() {
                                    shared.documents.take(record);
                                }
                                let _ = done.send(sealed);
                            }
                            Work::Stop => break,
                        }
                    }
                    if let Some(wal) = wal {
                        let _ = wal.close().await;
                    }
                });
            })
            .context("cannot start the document engine")?;
        let opened = ready
            .recv()
            .map_err(|_| anyhow!("the document engine did not start"));
        match opened {
            Ok(Ok(())) => {}
            Ok(Err(error)) | Err(error) => {
                drop(seal);
                let _ = thread.join();
                return Err(error);
            }
        }
        let prep_shared = shared.clone();
        let prepare_settings = settings.clone();
        let prepared = seal.clone();
        let prepare_thread = std::thread::Builder::new()
            .name("kyubi-document-prepare".into())
            .spawn(move || {
                PrepareWorker {
                    shared: prep_shared,
                    settings: prepare_settings,
                    config: prep_config,
                    folder,
                    state: state_dir,
                    store: prep_store,
                    incoming,
                    seals: prepared,
                    refresh,
                    now,
                    prepare,
                }
                .run();
            });
        let prepare_thread = match prepare_thread {
            Ok(thread) => thread,
            Err(error) => {
                let _ = seal.send(Work::Stop);
                let _ = thread.join();
                return Err(error.into());
            }
        };
        Ok(Arc::new(Self {
            shared,
            admission: std::sync::Mutex::new(Admission {
                uploads: Some(uploads),
                seals: Some(seal),
            }),
            workers: std::sync::Mutex::new(Workers {
                prepare: Some(prepare_thread),
                seal: Some(thread),
            }),
            document_bytes: settings.document_bytes,
            hint_bytes: settings.hint_bytes.get(),
            queries,
            name_bytes: settings.name_bytes.get(),
            storage_budget: settings.storage_budget(),
        }))
    }

    /// Admit one upload to the existing bounded worker; success means its encrypted bytes
    /// and document records were durably published, not merely queued.
    pub(crate) async fn upload(
        &self,
        file: api::DocumentUpload,
        content: Vec<u8>,
        at_ms: i64,
    ) -> Result<api::DocumentUploaded, api::Error> {
        if !plain_name(&file.name, self.name_bytes)
            || content.is_empty()
            || content.len() > self.document_bytes
            || file
                .from
                .as_ref()
                .is_some_and(|hint| hint.len() > self.hint_bytes)
        {
            return Err(api::Error::InvalidRequest);
        }
        let kind = match file.kind.as_deref() {
            Some(word) => Kind::parse(word).ok_or(api::Error::InvalidRequest)?,
            None => kyubi_documents::filing::guess_kind(&file.name, &content)
                .ok_or(api::Error::InvalidRequest)?,
        };
        let (done, sealed) = tokio::sync::oneshot::channel();
        self.admission
            .lock()
            .map_err(|_| api::Error::Unavailable)?
            .uploads
            .as_ref()
            .ok_or(api::Error::Unavailable)?
            .try_send(Intake::Upload(
                PendingUpload {
                    name: file.name,
                    kind,
                    from: file.from,
                    content,
                    at_ms,
                },
                done,
            ))
            .map_err(|error| match error {
                mpsc::TrySendError::Full(_) => api::Error::TryLater,
                mpsc::TrySendError::Disconnected(_) => api::Error::Unavailable,
            })?;
        // The worker owns the decoded bytes; do not retain another base64 copy while waiting.
        drop(file.content);
        drop(file.kind);
        sealed.await.map_err(|_| api::Error::Unavailable)?
    }

    /// Where a kept version is proposed to be filed, among the model's `targets`.
    fn proposal(shared: &Shared, version: &str, targets: &[(String, String)]) -> Vec<String> {
        shared.documents.get(version).map_or_else(Vec::new, |kept| {
            let from = shared.hints.get(&kept.version).map(String::as_str);
            kyubi_documents::filing::proposed(kept, targets, from, shared.proposed)
        })
    }

    /// The view digest a decision on `version` is reviewed on: its version and decision.
    fn digest(documents: &Documents, version: &str, proposed: &[String]) -> Option<api::Digest> {
        let kept = documents.get(version)?;
        let mut hasher = Sha256::new();
        hasher.update(version.as_bytes());
        hasher.update(format!("{:?}", kept.decision).as_bytes());
        hasher.update(proposed.join("\n").as_bytes());
        Some(api::Digest(kyubi_core::Hash32::from_bytes(
            hasher.finalize().into(),
        )))
    }

    /// The current view digest of a kept version; none when it is not kept.
    pub(crate) fn view(
        &self,
        version: &str,
        targets: &[(String, String)],
    ) -> Result<Option<api::Digest>, api::Error> {
        let shared = self.shared.read().map_err(|_| api::Error::Unavailable)?;
        let proposed = Self::proposal(&shared, version, targets);
        Ok(Self::digest(&shared.documents, version, &proposed))
    }

    /// Seal a person's decision on a version, made on the view `view`.
    pub(crate) fn decide(
        &self,
        version: &str,
        confirmed: bool,
        by: &str,
        view: api::Digest,
        at_ms: i64,
        targets: &[(String, String)],
    ) -> Result<(), api::Error> {
        let (findings, proposed) = {
            let shared = self.shared.read().map_err(|_| api::Error::Unavailable)?;
            let proposed = Self::proposal(&shared, version, targets);
            if Self::digest(&shared.documents, version, &proposed) != Some(view) {
                return Err(api::Error::Conflict);
            }
            let findings = shared
                .documents
                .get(version)
                .map_or(0, |k| u32::try_from(k.findings.len()).unwrap_or(u32::MAX));
            (findings, proposed)
        };
        let record = DocumentRecord::DocumentDecision {
            version: version.to_owned(),
            confirmed,
            by: by.to_owned(),
            at_ms,
            findings,
        };
        // Confirming files it where it was proposed: one sealed link each, after the decision.
        let links =
            proposed
                .into_iter()
                .filter(|_| confirmed)
                .map(|to| DocumentRecord::DocumentLinked {
                    version: version.to_owned(),
                    to,
                    by: by.to_owned(),
                    at_ms,
                });
        for record in std::iter::once(record).chain(links) {
            let (done, sealed) = mpsc::sync_channel(1);
            self.admission
                .lock()
                .map_err(|_| api::Error::Unavailable)?
                .seals
                .as_ref()
                .ok_or(api::Error::TryLater)?
                .try_send(Work::Record((record, done)))
                .map_err(|_| api::Error::TryLater)?;
            if !sealed.recv().unwrap_or(false) {
                return Err(api::Error::AuditUnavailable);
            }
        }
        Ok(())
    }

    /// The register map: proposals with their evidence and state, and the kept packs.
    pub(crate) fn register_map(&self, limit: usize) -> Result<api::RegisterMapView, api::Error> {
        let shared = self.shared.read().map_err(|_| api::Error::Unavailable)?;
        let all = shared.documents.register_proposals();
        let more = all.len().saturating_sub(limit);
        Ok(api::RegisterMapView {
            proposals: all
                .into_iter()
                .take(limit)
                .map(|p| api::RegisterProposalView {
                    id: p.id,
                    name: p.name,
                    point: p.point,
                    document: p.document,
                    place: p.place,
                    state: p.state,
                    reading: None,
                })
                .collect(),
            more,
            packs: shared.documents.register_packs().keys().cloned().collect(),
        })
    }

    /// Check a register decision before it is reviewed: the proposal exists, a change names a
    /// readable point, a pack has confirmed registers and checks.
    pub(crate) fn check_register(
        &self,
        decision: &api::RegisterDecision,
        edit: Option<&api::RegisterEdit>,
    ) -> Result<(), api::Error> {
        let shared = self.shared.read().map_err(|_| api::Error::Unavailable)?;
        match decision {
            api::RegisterDecision::Decide {
                version,
                line,
                action,
            } => {
                let id = format!("{version}.{line}");
                if !shared
                    .documents
                    .register_proposals()
                    .iter()
                    .any(|p| p.id == id)
                {
                    return Err(api::Error::NotFound);
                }
                let wants_edit = *action == "change";
                if wants_edit != edit.is_some() {
                    return Err(api::Error::InvalidRequest);
                }
                if let Some(e) = edit
                    && (e.name.trim().is_empty()
                        || !kyubi_register_map::valid_address(
                            e.point.split(' ').next().unwrap_or(""),
                        ))
                {
                    return Err(api::Error::InvalidRequest);
                }
                Ok(())
            }
            api::RegisterDecision::KeepPack { name } => {
                if edit.is_some() {
                    return Err(api::Error::InvalidRequest);
                }
                Self::pack(&shared.documents, name).map(|_| ())
            }
        }
    }

    fn pack(documents: &Documents, name: &str) -> Result<String, api::Error> {
        let confirmed = documents.confirmed_registers();
        if confirmed.is_empty() {
            return Err(api::Error::InvalidRequest);
        }
        let about = kyubi_register_map::About {
            name: name.to_owned(),
            maker: String::new(),
            model: name.to_owned(),
            source: "confirmed on this site from its documents".into(),
            licence: "this site's own".into(),
            identity: None,
        };
        kyubi_documents::registers::proposed_pack(about, &confirmed)
            .and_then(|p| p.to_toml().map_err(|e| kyubi_documents::Refused(e.0)))
            .map_err(|_| api::Error::InvalidRequest)
    }

    /// Seal a register decision.
    pub(crate) fn decide_register(
        &self,
        decision: &api::RegisterDecision,
        edit: Option<&api::RegisterEdit>,
        by: &str,
        at_ms: i64,
    ) -> Result<(), api::Error> {
        self.check_register(decision, edit)?;
        let record = match decision {
            api::RegisterDecision::Decide {
                version,
                line,
                action,
            } => {
                let shared = self.shared.read().map_err(|_| api::Error::Unavailable)?;
                let id = format!("{version}.{line}");
                let proposal = shared
                    .documents
                    .register_proposals()
                    .into_iter()
                    .find(|p| p.id == id)
                    .ok_or(api::Error::NotFound)?;
                let (name, point) = edit.map_or((proposal.name, proposal.point), |e| {
                    (e.name.clone(), e.point.clone())
                });
                DocumentRecord::RegisterDecision {
                    version: version.clone(),
                    line: *line,
                    action: (*action).to_owned(),
                    name,
                    point,
                    by: by.to_owned(),
                    at_ms,
                }
            }
            api::RegisterDecision::KeepPack { name } => {
                let shared = self.shared.read().map_err(|_| api::Error::Unavailable)?;
                DocumentRecord::RegisterPackKept {
                    name: name.clone(),
                    pack: Self::pack(&shared.documents, name)?,
                    by: by.to_owned(),
                    at_ms,
                }
            }
        };
        let (done, sealed) = mpsc::sync_channel(1);
        self.admission
            .lock()
            .map_err(|_| api::Error::Unavailable)?
            .seals
            .as_ref()
            .ok_or(api::Error::TryLater)?
            .try_send(Work::Record((record, done)))
            .map_err(|_| api::Error::TryLater)?;
        if !sealed.recv().unwrap_or(false) {
            return Err(api::Error::AuditUnavailable);
        }
        Ok(())
    }

    /// Admit a document read without a waiting queue.
    pub(crate) fn admit_query(&self) -> Result<tokio::sync::OwnedSemaphorePermit, api::Error> {
        self.queries.acquire().map_err(|error| match error {
            kyubi_process::AdmissionError::Busy => api::Error::TryLater,
            kyubi_process::AdmissionError::Configuration => api::Error::Unavailable,
        })
    }

    /// Preserve existing synchronous readers while using the same bounded query owner.
    pub(crate) fn look(
        &self,
        search: Option<&str>,
        limit: usize,
        targets: &[(String, String)],
    ) -> Result<api::DocumentsView, api::Error> {
        self.look_admitted(search, limit, targets, None)
    }

    /// A bounded document view. A queued blocking request moves its admission here, so
    /// disconnecting the HTTP caller cannot release capacity while computation continues.
    pub(crate) fn look_admitted(
        &self,
        search: Option<&str>,
        limit: usize,
        targets: &[(String, String)],
        admission: Option<tokio::sync::OwnedSemaphorePermit>,
    ) -> Result<api::DocumentsView, api::Error> {
        let _admission = match admission {
            Some(admission) => admission,
            None => self.admit_query()?,
        };
        // Hold the shared metadata lock only to capture the immutable index. Ranking
        // does not prevent a publisher from recording a new document or answering metadata.
        let hits = match search.filter(|words| !words.trim().is_empty()) {
            Some(words) => {
                let snapshot = self
                    .shared
                    .read()
                    .map_err(|_| api::Error::Unavailable)?
                    .index
                    .snapshot();
                snapshot
                    .search(words, limit)
                    .map_err(|_| api::Error::Budget)?
            }
            None => Vec::new(),
        };
        let shared = self.shared.read().map_err(|_| api::Error::Unavailable)?;
        let look = shared.documents.borrowed();
        let mut names = std::collections::BTreeSet::new();
        let newest: Vec<_> = look
            .documents
            .iter()
            .filter(|k| names.insert(k.name.as_str()))
            .collect();
        let documents = newest
            .iter()
            .take(limit)
            .map(|k| api::DocumentView {
                name: k.name.clone(),
                kind: k.kind.as_str().to_owned(),
                version: k.version.clone(),
                versions: u32::try_from(shared.documents.history(&k.name).len())
                    .unwrap_or(u32::MAX),
                pages: k.pages,
                bytes: k.bytes,
                at_ms: k.at_ms,
                links: k.links.clone(),
                proposed: Self::proposal(&shared, &k.version, targets),
                findings: k
                    .findings
                    .iter()
                    .take(limit)
                    .map(|f| api::DocumentFindingView {
                        kind: f.kind.clone(),
                        subject: f.subject.clone(),
                        value: f.value.clone(),
                        page: f.page,
                        place: f.place.clone(),
                        sure: f.sure.as_str().to_owned(),
                        how: f.how.clone(),
                    })
                    .collect(),
                not_shown: k.findings.len().saturating_sub(limit) as u64,
                decision: k.decision.as_ref().map(|(confirmed, by, at_ms)| {
                    api::DocumentDecisionView {
                        confirmed: *confirmed,
                        by: by.clone(),
                        at_ms: *at_ms,
                    }
                }),
                digest: Self::digest(
                    &shared.documents,
                    &k.version,
                    &Self::proposal(&shared, &k.version, targets),
                )
                .unwrap_or(api::Digest(kyubi_core::Hash32::from_bytes([0; 32]))),
            })
            .collect();
        let passages = hits
            .into_iter()
            .map(|hit| api::DocumentPassageView {
                name: shared
                    .documents
                    .get(&hit.version)
                    .map(|k| k.name.clone())
                    .unwrap_or_default(),
                version: hit.version,
                page: hit.page,
                text: hit.text,
                score: (hit.score.clamp(0.0, 1.0) * 1000.0).round() as u32,
            })
            .collect();
        Ok(api::DocumentsView {
            documents,
            not_shown: (newest.len().saturating_sub(limit) as u64).saturating_add(look.not_kept),
            passages,
            refused: shared
                .refused
                .iter()
                .take(limit)
                .map(|(name, reason)| api::RefusedDocument {
                    name: name.clone(),
                    reason: reason.clone(),
                })
                .collect(),
            model: shared.index.model().to_owned(),
            indexed: shared.index.len() as u64,
            index_bytes: shared.index.memory_bytes() as u64,
        })
    }
}

fn refused(shared: &RwLock<Shared>, name: String, why: String, limit: usize) {
    if let Ok(mut shared) = shared.write() {
        if shared.refused.len() >= limit {
            shared.refused.remove(0);
        }
        shared.refused.push((name, why));
    }
}

type Preparation = Arc<
    dyn Fn(&RwLock<Shared>, &Settings, PendingUpload) -> Result<prepare::Ready, prepare::Error>
        + Send
        + Sync,
>;
struct PrepareWorker {
    shared: Arc<RwLock<Shared>>,
    settings: Settings,
    config: PathBuf,
    folder: PathBuf,
    state: PathBuf,
    store: Store,
    incoming: mpsc::Receiver<Intake>,
    seals: mpsc::SyncSender<Work>,
    refresh: Duration,
    now: crate::front_door::Clock,
    prepare: Preparation,
}
impl PrepareWorker {
    fn run(self) {
        let mut scanner =
            scan::Scanner::new(&self.config, &self.folder, &self.state, &self.settings);
        loop {
            // At most one upload before giving the owned folder continuation another turn.
            match self.incoming.try_recv() {
                Ok(Intake::Upload(upload, reply)) => {
                    if !self.one(upload, None, Some(reply)) {
                        break;
                    }
                }
                Ok(Intake::Stop) | Err(mpsc::TryRecvError::Disconnected) => break,
                Err(mpsc::TryRecvError::Empty) => {}
            }
            match scanner.next(
                &self.settings,
                &self.store,
                &self.config,
                (self.now)().get(),
            ) {
                Some(Ok((upload, legacy))) => {
                    if !self.one(upload, legacy, None) {
                        break;
                    }
                }
                Some(Err((name, why))) => {
                    refused(&self.shared, name, why, self.settings.scan_entries.get())
                }
                None => {
                    match self.incoming.recv_timeout(self.refresh) {
                        Ok(Intake::Upload(upload, reply)) => {
                            if !self.one(upload, None, Some(reply)) {
                                break;
                            }
                        }
                        Ok(Intake::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                    }
                    scanner.turn(&self.settings);
                }
            }
        }
    }
    fn one(
        &self,
        upload: PendingUpload,
        legacy: Option<PathBuf>,
        reply: Option<UploadReply>,
    ) -> bool {
        let name = upload.name.clone();
        if ring(&self.config).is_none() {
            refused(
                &self.shared,
                name,
                "this site has no usable data keys; documents are kept only encrypted".into(),
                self.settings.scan_entries.get(),
            );
            if let Some(reply) = reply {
                let _ = reply.send(Err(api::Error::Unavailable));
            }
            return true;
        }
        let ready = match (self.prepare)(&self.shared, &self.settings, upload) {
            Ok(ready) => ready,
            Err(error) => {
                refused(
                    &self.shared,
                    name,
                    error.reason().to_owned(),
                    self.settings.scan_entries.get(),
                );
                if let Some(reply) = reply {
                    let _ = reply.send(Err(error.api()));
                }
                return true;
            }
        };
        let (done, published) = mpsc::sync_channel(1);
        // One prepared document in flight, regardless of the upload queue's capacity.
        if self
            .seals
            .send(Work::Prepared(ready, legacy, reply, done))
            .is_err()
        {
            return false;
        }
        published.recv().is_ok()
    }
}

async fn keep_prepared(
    shared: &RwLock<Shared>,
    ready: prepare::Ready,
    legacy: Option<PathBuf>,
    settings: &Settings,
    store: &Store,
    writer: (&Rebuild, &mut Option<WalWriter<Sealing>>),
) -> Result<api::DocumentUploaded, api::Error> {
    let (rebuild, wal) = writer;
    let ring = ring(&rebuild.config).ok_or(api::Error::Unavailable)?;
    let prepare::Ready {
        upload,
        version,
        records,
        index,
    } = ready;
    let known = shared
        .read()
        .map_err(|_| api::Error::Unavailable)?
        .receipts
        .has(&version);
    if !known {
        if !shared
            .read()
            .map_err(|_| api::Error::Unavailable)?
            .receipts
            .admits(&version)
        {
            return Err(api::Error::Budget);
        }
        if records.is_empty() {
            return Err(api::Error::Conflict);
        }
        store
            .put_with_budget(&ring, &upload.content, settings.storage_budget())
            .map_err(store_error)?;
        let writer = rebuild
            .writer(wal)
            .await
            .ok_or(api::Error::AuditUnavailable)?;
        if !seal_all(writer, &records).await {
            return Err(api::Error::AuditUnavailable);
        }
        let mut shared = shared.write().map_err(|_| api::Error::Unavailable)?;
        shared.receipts.note(version.clone());
        for record in records {
            shared.documents.take(record);
        }
        if let Some(index) = index {
            shared
                .index
                .add_prepared(index)
                .map_err(|_| api::Error::Unavailable)?;
        }
    } else {
        store
            .get_bounded(
                &ring,
                &version,
                std::num::NonZeroUsize::new(settings.document_bytes)
                    .ok_or(api::Error::Unavailable)?,
            )
            .map_err(store_error)?;
    }
    if let Some(path) = legacy {
        crate::ask_setup::retire_plaintext(
            &path,
            std::num::NonZeroUsize::new(settings.document_bytes).ok_or(api::Error::Unavailable)?,
            &version,
        )
        .map_err(|_| api::Error::Unavailable)?;
    }
    if let Ok(mut shared) = shared.write() {
        if let Some(from) = upload.from
            && shared.documents.has(&version)
        {
            shared.hints.insert(version.clone(), from);
        }
        let versions = shared
            .documents
            .versions()
            .into_iter()
            .map(|(version, _)| version)
            .collect::<std::collections::BTreeSet<_>>();
        shared.hints.retain(|version, _| versions.contains(version));
    }
    Ok(api::DocumentUploaded {
        version,
        name: upload.name,
        kind: upload.kind.as_str().to_owned(),
        known,
    })
}

/// Sealed identities are independent of the smaller display cache. Never re-seal an old
/// watched version merely because its display row was evicted. An older corpus larger than
/// today's receipt allowance stays readable; further unknown admissions refuse until policy
/// is raised. No receipt or encrypted content is deleted to make room.
struct Receipts {
    versions: std::collections::BTreeSet<String>,
    limit: usize,
    complete: bool,
}
impl Receipts {
    fn new(limit: usize) -> Self {
        Self {
            versions: Default::default(),
            limit,
            complete: true,
        }
    }
    fn has(&self, version: &str) -> bool {
        self.versions.contains(version)
    }
    fn admits(&self, version: &str) -> bool {
        self.has(version) || (self.complete && self.versions.len() < self.limit)
    }
    fn note(&mut self, version: String) {
        if self.has(&version) {
            return;
        }
        if self.versions.len() >= self.limit {
            self.complete = false;
        } else {
            self.versions.insert(version);
        }
    }
}
struct Replay {
    documents: Documents,
    receipts: Receipts,
}
impl Feed for Replay {
    fn feed(&mut self, envelope: &kyubi_core::Envelope) {
        if let Some(Ok(record)) = envelope.open::<DocumentRecord>() {
            if let Some(version) = version_of(&record) {
                self.receipts.note(version);
            }
            self.documents.take(record);
        }
    }
}

/// What the thread needs to open its log and rebuild from it.
struct Rebuild {
    config: PathBuf,
    log: LogId,
    log_dir: PathBuf,
    policy: kyubi_adapter_contract::configuration::StoragePolicy,
    owners: kyubi_core::KindOwners,
    page: kyubi_core::Limit,
}

impl Rebuild {
    /// Open the writer first, so the read side is rebuilt from exactly what it holds (an
    /// earlier engine of this process may still be closing it); then the read side from the
    /// first record of the log, and the passage index from the store.
    async fn run(
        &self,
        config: &Path,
        settings: &Settings,
        store: &Store,
    ) -> anyhow::Result<(Option<WalWriter<Sealing>>, Documents, Index, Receipts)> {
        let mut replay = Replay {
            documents: Documents::new(settings),
            receipts: Receipts::new(settings.store_versions.get()),
        };
        // No log yet: nothing was ever kept, and none is made until a document is.
        if !self.log_dir.join(kyubi_wal::names::MANIFEST_FILE).exists() {
            return Ok((
                None,
                replay.documents,
                Index::new(settings).map_err(|e| anyhow!("{e}"))?,
                replay.receipts,
            ));
        }
        let mut wal = None;
        self.writer(&mut wal).await;
        let wal = wal.ok_or_else(|| anyhow!("cannot open the documents log"))?;
        {
            // Use the writer's verified head and cipher, never silently rebuild an empty
            // projection when a detached reader cannot open encrypted evidence.
            let reader = wal.reader();
            let mut follower = Follower::default();
            while !follower
                .advance(&mut replay, &reader, self.page)
                .await
                .map_err(|e| anyhow!("cannot read the documents log: {e}"))?
                .caught_up
            {}
        }
        let index = match ring(config) {
            Some(ring) => Index::rebuild(settings, store, &ring, &replay.documents.versions())
                .map_err(|e| anyhow!("cannot rebuild the passage index: {e}"))?,
            None => Index::new(settings).map_err(|e| anyhow!("{e}"))?,
        };
        Ok((Some(wal), replay.documents, index, replay.receipts))
    }

    /// The open writer, opened (and its folder made) on first use. An earlier engine of this
    /// process has closed it: dropping its side joins its thread after the log is closed.
    async fn writer<'a>(
        &self,
        wal: &'a mut Option<WalWriter<Sealing>>,
    ) -> Option<&'a mut WalWriter<Sealing>> {
        if wal.is_none() {
            let ring = ring(&self.config)?;
            if std::fs::create_dir_all(&self.log_dir).is_err() {
                return None;
            }
            // Document evidence can contain excerpts: it is always encrypted even when
            // the site's general telemetry encryption is disabled. Legacy records still open.
            let config = WalConfig::builder(
                &self.log_dir,
                self.log.clone(),
                LogMode::Sealing,
                Arc::new(kyubi_collector::log_view::NoAlarms),
            )
            .cipher(Arc::new(kyubi_collector::at_rest::AtRest(ring)))
            .policy(self.policy)
            .owners(self.owners.clone())
            .build()
            .ok()?;
            match WalWriter::<Sealing>::open(config).await {
                Ok(opened) => *wal = Some(opened),
                Err(e) => tracing::warn!("the documents log cannot be opened: {e}"),
            }
        }
        wal.as_mut()
    }
}

fn version_of(record: &DocumentRecord) -> Option<String> {
    match record {
        DocumentRecord::DocumentKept { version, .. } => Some(version.clone()),
        _ => None,
    }
}

async fn seal_all(wal: &mut WalWriter<Sealing>, records: &[DocumentRecord]) -> bool {
    let Ok(records) = records
        .iter()
        .map(Record::of)
        .collect::<Result<Vec<_>, _>>()
    else {
        return false;
    };
    let sealed = wal.append(records).await.is_ok();
    if !sealed {
        tracing::warn!("document records could not be sealed");
    }
    sealed
}

#[cfg(test)]
pub(crate) mod query_fixture {
    #![allow(clippy::unwrap_used)]
    use super::*;

    pub(crate) fn hold_state(
        side: &DocumentSide,
        held: mpsc::SyncSender<()>,
        release: mpsc::Receiver<()>,
    ) {
        let _state = side.shared.write().unwrap();
        held.send(()).unwrap();
        let _ = release.recv();
    }

    pub(crate) fn available(side: &DocumentSide) -> usize {
        side.queries.available()
    }
}

#[cfg(test)]
#[path = "document_work_tests.rs"]
mod work_tests;
