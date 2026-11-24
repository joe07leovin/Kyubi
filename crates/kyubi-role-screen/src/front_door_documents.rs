//! The document engine behind the door. One `kyubi-documents` thread owns the documents log
//! (its sealed DocumentKept, DocumentEvidence, DocumentDecision and DocumentLinked records): at
//! start it rebuilds the read side from that log (its checkpoint is the log position) and the
//! passage index from the encrypted store; then it looks in the documents folder beside the
//! configuration (`documents/dexpi`, `datasheets`, `logbooks`, `pids`) each refresh, stores
//! and seals each new version, and seals the decisions a person applies through the Context
//! port. Settings: config/documents.toml or the site's copy.

use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock, mpsc};
use std::time::Duration;

use anyhow::{Context as _, anyhow};
use kyubi_core::{LogId, LogStore as _, Record};
use kyubi_documents::index::{Index, passages};
use kyubi_documents::store::Store;
use kyubi_documents::{DocumentRecord, Documents, Kind, Settings};
use kyubi_engine_api as api;
use kyubi_profiler::read::Follower;
use kyubi_security::keyring::KeyRing;
use kyubi_wal::{LogMode, Sealing, WalConfig, WalWriter};
use sha2::{Digest as _, Sha256};

/// The folders a document kind is put in, beside the configuration.
const FOLDERS: [(&str, Kind); 4] = [
    ("dexpi", Kind::Dexpi),
    ("datasheets", Kind::Datasheet),
    ("logbooks", Kind::Logbook),
    ("pids", Kind::Pid),
];

/// What the thread holds and the Look reads.
struct Shared {
    documents: Documents,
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
fn plain_name(name: &str) -> bool {
    !name.trim().is_empty()
        && name.len() <= 255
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

/// A new document version: its records to seal and its passages.
type NewVersion = (Vec<DocumentRecord>, Vec<(u32, String)>, Option<PathBuf>);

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
    Upload(PendingUpload, UploadReply),
    Stop,
}

/// The document engine's read side and its thread.
pub(crate) struct DocumentSide {
    shared: RwLock<Shared>,
    seal: Option<mpsc::SyncSender<Work>>,
    /// The engine's thread: joined when the side goes, so its log is closed before a next
    /// engine of this process opens it.
    thread: std::sync::Mutex<Option<std::thread::JoinHandle<()>>>,
    /// Largest document kept.
    document_bytes: usize,
    storage_budget: kyubi_documents::store::StorageBudget,
}

impl Drop for DocumentSide {
    fn drop(&mut self) {
        // Closing the queue ends the engine's loop; it closes its log, then its thread ends.
        drop(self.seal.take());
        self.finish();
    }
}

impl DocumentSide {
    /// Drain admitted work and close the log while its owner is still alive. A worker may
    /// temporarily hold the last read-side Arc, so dropping an Arc alone is not a barrier.
    pub(crate) fn finish(&self) {
        let thread = self.thread.lock().ok().and_then(|mut slot| slot.take());
        // A worker dropping its last read-side reference never joins itself.
        if let Some(thread) = thread
            && thread.thread().id() != std::thread::current().id()
        {
            if let Some(seal) = &self.seal {
                let _ = seal.send(Work::Stop);
            }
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
        let settings = Settings::for_config(config).map_err(anyhow::Error::msg)?;
        let state = kyubi_collector::state::dir(config);
        let log_dir = state.join("documents-log");
        let store = Store::open(&store_dir(config)).map_err(|e| anyhow!("{e}"))?;
        let folder = config.parent().unwrap_or(Path::new(".")).join("documents");
        let state_dir = state.clone();
        let owners: kyubi_core::KindOwners = Arc::new(kyubi_documents::owners());
        let policy = kyubi_collector::settings::effective(config)?;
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
        let (seal, seals) = mpsc::sync_channel::<Work>(16);
        let side = Arc::new(Self {
            shared: RwLock::new(Shared {
                documents: Documents::new(&settings),
                index: Index::new(&settings).map_err(|e| anyhow!("{e}"))?,
                refused: vec![],
                hints: std::collections::BTreeMap::new(),
                proposed: settings.proposed,
            }),
            seal: Some(seal),
            thread: std::sync::Mutex::new(None),
            document_bytes: settings.document_bytes,
            storage_budget: settings.storage_budget(),
        });
        let worker = Arc::downgrade(&side);
        let config = config.to_owned();
        let (opened, ready) = mpsc::sync_channel(1);
        let thread = std::thread::Builder::new()
            .name("kyubi-documents".into())
            .spawn(move || {
                runtime.block_on(async move {
                    let state = state_dir;
                    let mut wal = match rebuild.run(&config, &settings, &store).await {
                        Ok((wal, documents, index)) => {
                            if let Some(side) = worker.upgrade()
                                && let Ok(mut shared) = side.shared.write()
                            {
                                (shared.documents, shared.index) = (documents, index);
                            }
                            let _ = opened.send(Ok(()));
                            wal
                        }
                        Err(e) => {
                            let _ = opened.send(Err(e));
                            return;
                        }
                    };
                    loop {
                        let Some(side) = worker.upgrade() else { break };
                        let records =
                            side.scan(&config, &folder, &state, &settings, &store, now().get());
                        for (records, version_passages, legacy) in records {
                            let sealed = match rebuild.writer(&mut wal).await {
                                Some(writer) => seal_all(writer, &records).await,
                                None => false,
                            };
                            if sealed {
                                let version = records.first().and_then(version_of);
                                let _ = side.publish(records, version_passages);
                                if let (Some(path), Some(version)) = (legacy, version) {
                                    let _ = crate::ask_setup::retire_plaintext(
                                        &path,
                                        std::num::NonZeroUsize::new(settings.document_bytes)
                                            .unwrap_or(std::num::NonZeroUsize::MIN),
                                        &version,
                                    );
                                }
                            }
                        }
                        drop(side);
                        match seals.recv_timeout(refresh) {
                            Ok(Work::Upload(upload, done)) => {
                                let result = match worker.upgrade() {
                                    Some(side) => {
                                        side.keep_upload(
                                            upload, &settings, &store, &rebuild, &mut wal,
                                        )
                                        .await
                                    }
                                    None => Err(api::Error::Unavailable),
                                };
                                let _ = done.send(result);
                            }
                            Ok(Work::Record((record, done))) => {
                                let sealed = match rebuild.writer(&mut wal).await {
                                    Some(writer) => {
                                        seal_all(writer, std::slice::from_ref(&record)).await
                                    }
                                    None => false,
                                };
                                if sealed && let Some(side) = worker.upgrade() {
                                    let _ = side.publish(vec![record], Vec::new());
                                }
                                let _ = done.send(sealed);
                            }
                            Ok(Work::Stop) => break,
                            Err(mpsc::RecvTimeoutError::Timeout) => {}
                            Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        }
                    }
                    if let Some(wal) = wal {
                        let _ = wal.close().await;
                    }
                });
            })
            .context("cannot start the document engine")?;
        if let Ok(mut slot) = side.thread.lock() {
            *slot = Some(thread);
        }
        ready
            .recv()
            .map_err(|_| anyhow!("the document engine did not start"))??;
        Ok(side)
    }

    /// New document versions in the folder, and the ask-setup lane's attachments: their
    /// records to seal and their passages. Files that cannot be kept are noted with why.
    fn scan(
        &self,
        config: &Path,
        folder: &Path,
        state: &Path,
        settings: &Settings,
        store: &Store,
        at_ms: i64,
    ) -> Vec<NewVersion> {
        let mut found = Vec::new();
        let mut refused = Vec::new();
        let ring = ring(config);
        // What `take` could not keep; merged with the folder's refusals below.
        let mut rejected: Vec<(String, String)> = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        let mut take = |name: String, kind: Kind, bytes: Vec<u8>, legacy: Option<PathBuf>| {
            let version = kyubi_documents::version(&bytes);
            if !seen.insert(version.clone()) {
                return;
            }
            let Some(ring) = ring.as_ref() else {
                rejected.push((
                    name,
                    "this site has no data keys yet; documents are kept only encrypted".to_owned(),
                ));
                return;
            };
            if self.shared.read().is_ok_and(|s| s.documents.has(&version)) {
                // A crash after sealing may have left only this owned duplicate to retire.
                if let Some(path) = legacy {
                    let limit = std::num::NonZeroUsize::new(settings.document_bytes)
                        .unwrap_or(std::num::NonZeroUsize::MIN);
                    match store.get_bounded(ring, &version, limit) {
                        Ok(_) => {
                            if let Err(error) =
                                crate::ask_setup::retire_plaintext(&path, limit, &version)
                            {
                                rejected.push((name, error.to_string()));
                            }
                        }
                        Err(error) => rejected.push((name, error.to_string())),
                    }
                }
                return;
            }
            let read = self.shared.read().map(|s| {
                s.documents
                    .keep(&name, kind, &bytes, settings, at_ms)
                    .and_then(|records| passages(kind, &bytes, settings).map(|p| (records, p)))
            });
            match read {
                Ok(Ok((records, version_passages))) if !records.is_empty() => {
                    if let Err(e) = store.put_with_budget(ring, &bytes, self.storage_budget) {
                        rejected.push((name, e.to_string()));
                        return;
                    }
                    found.push((records, version_passages, legacy));
                }
                Ok(Err(why)) => rejected.push((name, why.0)),
                _ => {}
            }
        };
        let read = |path: &Path| -> Result<Vec<u8>, &'static str> {
            let limit = std::num::NonZeroUsize::new(settings.document_bytes)
                .ok_or("invalid document_bytes")?;
            kyubi_fs::read_bounded(path, limit).map_err(|_| "cannot be read within document_bytes")
        };
        for (sub, kind) in FOLDERS {
            let Ok(entries) = std::fs::read_dir(folder.join(sub)) else {
                continue;
            };
            let mut files: Vec<PathBuf> = entries
                .filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| p.is_file())
                .collect();
            files.sort();
            for path in files {
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                if name.starts_with('.') {
                    continue;
                }
                match read(&path) {
                    Ok(bytes) => take(name, kind, bytes, None),
                    Err(why) => refused.push((name, why.to_owned())),
                }
            }
        }
        // The ask-setup lane's attachments, taken over by the same digest: a file is adopted
        // only when its bytes hash to its name, under the name its index gives.
        let uploads = state.join("uploads");
        if let Ok(entries) = std::fs::read_dir(&uploads) {
            let names: std::collections::BTreeMap<String, String> =
                // Read within the same bound as a document; a larger index is not read at all.
                std::num::NonZeroUsize::new(settings.document_bytes)
                    .and_then(|limit| kyubi_fs::read_bounded(&uploads.join("index.jsonl"), limit).ok())
                    .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
                    .unwrap_or_default()
                    .lines()
                    .filter_map(|line| serde_json::from_str::<Attached>(line).ok())
                    .filter(|a| plain_name(&a.name))
                    .map(|a| (a.digest.to_ascii_lowercase(), a.name))
                    .collect();
            let mut files: Vec<PathBuf> = entries
                .filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| {
                    p.is_file()
                        && p.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                            n.len() == 64 && n.bytes().all(|b| b.is_ascii_hexdigit())
                        })
                })
                .collect();
            files.sort();
            let ask = crate::ask_setup::Settings::load(config);
            for path in files {
                let digest = path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_ascii_lowercase())
                    .unwrap_or_default();
                let name = names
                    .get(&digest)
                    .cloned()
                    .or_else(|| {
                        ask.as_ref().ok().and_then(|ask| {
                            crate::ask_setup::upload_name(&uploads, &ask.uploads, &digest).ok()
                        })
                    })
                    .unwrap_or_else(|| digest.clone());
                match read(&path) {
                    Ok(bytes) if kyubi_documents::version(&bytes) != digest => {
                        refused.push((name, "its bytes do not match its digest".to_owned()));
                    }
                    Ok(bytes) => match kyubi_documents::filing::guess_kind(&name, &bytes) {
                        Some(kind) => take(name, kind, bytes, Some(path.clone())),
                        None => refused.push((name, "no reader for this kind of file".to_owned())),
                    },
                    Err(why) => refused.push((name, why.to_owned())),
                }
            }
            // New attachments use the same encrypted store format. Their metadata names
            // the reader; an unfinished upload without metadata is not silently adopted.
            if let (Some(ring), Ok(ask)) = (ring.as_ref(), ask) {
                match crate::ask_setup::attachment_digests(&uploads, &ask.uploads) {
                    Ok(versions) => {
                        for version in versions {
                            let name = match crate::ask_setup::upload_name(
                                &uploads,
                                &ask.uploads,
                                &version,
                            )
                            .or_else(|_| names.get(&version).cloned().ok_or(api::Error::NotFound))
                            {
                                Ok(name) if plain_name(&name) => name,
                                _ => {
                                    refused.push((
                                        version,
                                        "attachment metadata is unavailable".into(),
                                    ));
                                    continue;
                                }
                            };
                            if !store.has(&version) && uploads.join(&version).is_file() {
                                // The legacy reader above already reports any damaged raw copy.
                                continue;
                            }
                            let limit = std::num::NonZeroUsize::new(settings.document_bytes)
                                .unwrap_or(std::num::NonZeroUsize::MIN);
                            match store.get_bounded(ring, &version, limit) {
                                Ok(bytes) => {
                                    match kyubi_documents::filing::guess_kind(&name, &bytes) {
                                        Some(kind) => take(name, kind, bytes.to_vec(), None),
                                        None => refused
                                            .push((name, "no reader for this kind of file".into())),
                                    }
                                }
                                Err(error) => refused.push((name, error.to_string())),
                            }
                        }
                    }
                    Err(error) => refused.push(("attachments".into(), error.to_string())),
                }
            }
        }
        drop(take);
        refused.extend(rejected);
        if let Ok(mut shared) = self.shared.write() {
            shared.refused = refused;
        }
        found
    }

    /// Admit one upload to the existing bounded worker; success means its encrypted bytes
    /// and document records were durably published, not merely queued.
    pub(crate) async fn upload(
        &self,
        file: api::DocumentUpload,
        content: Vec<u8>,
        at_ms: i64,
    ) -> Result<api::DocumentUploaded, api::Error> {
        if !plain_name(&file.name) || content.is_empty() || content.len() > self.document_bytes {
            return Err(api::Error::InvalidRequest);
        }
        let kind = match file.kind.as_deref() {
            Some(word) => Kind::parse(word).ok_or(api::Error::InvalidRequest)?,
            None => kyubi_documents::filing::guess_kind(&file.name, &content)
                .ok_or(api::Error::InvalidRequest)?,
        };
        let (done, sealed) = tokio::sync::oneshot::channel();
        self.seal
            .as_ref()
            .ok_or(api::Error::Unavailable)?
            .try_send(Work::Upload(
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

    async fn keep_upload(
        &self,
        upload: PendingUpload,
        settings: &Settings,
        store: &Store,
        rebuild: &Rebuild,
        wal: &mut Option<WalWriter<Sealing>>,
    ) -> Result<api::DocumentUploaded, api::Error> {
        let ring = ring(&rebuild.config).ok_or(api::Error::Unavailable)?;
        let version = kyubi_documents::version(&upload.content);
        let known = self
            .shared
            .read()
            .map_err(|_| api::Error::Unavailable)?
            .documents
            .has(&version);
        if !known {
            let records = self
                .shared
                .read()
                .map_err(|_| api::Error::Unavailable)?
                .documents
                .keep(
                    &upload.name,
                    upload.kind,
                    &upload.content,
                    settings,
                    upload.at_ms,
                )
                .map_err(|_| api::Error::InvalidRequest)?;
            let version_passages = passages(upload.kind, &upload.content, settings)
                .map_err(|_| api::Error::InvalidRequest)?;
            store
                .put_with_budget(&ring, &upload.content, self.storage_budget)
                .map_err(store_error)?;
            let writer = rebuild
                .writer(wal)
                .await
                .ok_or(api::Error::AuditUnavailable)?;
            if !seal_all(writer, &records).await {
                return Err(api::Error::AuditUnavailable);
            }
            self.publish(records, version_passages)?;
        } else {
            store
                .get_bounded(
                    &ring,
                    &version,
                    std::num::NonZeroUsize::new(settings.document_bytes)
                        .ok_or(api::Error::Unavailable)?,
                )
                .map_err(|_| api::Error::Unavailable)?;
        }
        if let Some(from) = upload.from
            && let Ok(mut shared) = self.shared.write()
        {
            shared.hints.insert(upload.name.clone(), from);
        }
        Ok(api::DocumentUploaded {
            version,
            name: upload.name,
            kind: upload.kind.as_str().to_owned(),
            known,
        })
    }

    /// Publish only records whose batch has already been sealed.
    fn publish(
        &self,
        records: Vec<DocumentRecord>,
        version_passages: Vec<(u32, String)>,
    ) -> Result<(), api::Error> {
        let mut shared = self.shared.write().map_err(|_| api::Error::Unavailable)?;
        let version = records.first().and_then(version_of);
        for record in records {
            shared.documents.take(record);
        }
        if let Some(version) = version {
            shared.index.add(&version, &version_passages);
        }
        Ok(())
    }

    /// Where a kept version is proposed to be filed, among the model's `targets`.
    fn proposal(shared: &Shared, version: &str, targets: &[(String, String)]) -> Vec<String> {
        shared.documents.get(version).map_or_else(Vec::new, |kept| {
            let from = shared.hints.get(&kept.name).map(String::as_str);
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
            self.seal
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

    /// The Look: the newest version of each name, newest first, and passages for a search.
    pub(crate) fn look(
        &self,
        search: Option<&str>,
        limit: usize,
        targets: &[(String, String)],
    ) -> Result<api::DocumentsView, api::Error> {
        let shared = self.shared.read().map_err(|_| api::Error::Unavailable)?;
        let look = shared.documents.look();
        let mut names = std::collections::BTreeSet::new();
        let newest: Vec<_> = look
            .documents
            .iter()
            .filter(|k| names.insert(k.name.clone()))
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
        let passages = search
            .filter(|s| !s.trim().is_empty())
            .map(|words| {
                shared
                    .index
                    .search(words, limit)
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
                    .collect()
            })
            .unwrap_or_default();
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
    ) -> anyhow::Result<(Option<WalWriter<Sealing>>, Documents, Index)> {
        let mut documents = Documents::new(settings);
        // No log yet: nothing was ever kept, and none is made until a document is.
        if !self.log_dir.join(kyubi_wal::names::MANIFEST_FILE).exists() {
            return Ok((
                None,
                documents,
                Index::new(settings).map_err(|e| anyhow!("{e}"))?,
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
                .advance(&mut documents, &reader, self.page)
                .await
                .map_err(|e| anyhow!("cannot read the documents log: {e}"))?
                .caught_up
            {}
        }
        let index = match ring(config) {
            Some(ring) => Index::rebuild(settings, store, &ring, &documents.versions())
                .map_err(|e| anyhow!("cannot rebuild the passage index: {e}"))?,
            None => Index::new(settings).map_err(|e| anyhow!("{e}"))?,
        };
        Ok((Some(wal), documents, index))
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
