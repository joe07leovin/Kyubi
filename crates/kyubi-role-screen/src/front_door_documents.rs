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
use kyubi_documents::index::{Index, passages};
use kyubi_documents::store::Store;
use kyubi_documents::{DocumentRecord, Documents, Kind, Settings};
use kyubi_engine_api as api;
use kyubi_profiler::read::Follower;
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

/// An accepted upload waiting to be sealed (audit N04): what it is, never its bytes.
#[derive(serde::Serialize, serde::Deserialize)]
struct Receipt {
    version: String,
    name: String,
    kind: String,
    at_ms: i64,
}

/// A new document version: its records to seal and its passages.
type NewVersion = (Vec<DocumentRecord>, Vec<(u32, String)>);

/// A record to seal, and where to say whether it was.
type Seal = (DocumentRecord, mpsc::SyncSender<bool>);

/// The document engine's read side and its thread.
pub(crate) struct DocumentSide {
    shared: RwLock<Shared>,
    seal: Option<mpsc::SyncSender<Seal>>,
    /// The engine's thread: joined when the side goes, so its log is closed before a next
    /// engine of this process opens it.
    thread: std::sync::Mutex<Option<std::thread::JoinHandle<()>>>,
    /// Ends (its sender is dropped) once the engine's thread has closed its log: a test that
    /// starts the engine again waits for that event (test only).
    #[cfg(test)]
    closed: std::sync::Mutex<Option<mpsc::Receiver<()>>>,
    /// Largest document kept.
    document_bytes: usize,
    /// The configuration, for the site's data keys at each upload.
    config: PathBuf,
    /// The document settings an upload is read with.
    settings: Settings,
    /// Where kept versions are stored, encrypted.
    store: Store,
    /// One receipt per accepted upload not sealed yet (audit N04): its digest, name and kind,
    /// kept durably before the upload is acknowledged; its bytes are in the store.
    receipts: PathBuf,
    /// Uploads acknowledged at once at most (the receipts waiting).
    receipts_max: usize,
    /// Receipts are written one at a time (the quota and the duplicate check hold).
    receiving: std::sync::Mutex<()>,
    /// Uploads whose receipts went without sealing, with why: shown with the refusals.
    gone: std::sync::Mutex<std::collections::VecDeque<(String, String)>>,
    /// The clock an upload is dated by.
    now: crate::front_door::Clock,
}

impl Drop for DocumentSide {
    fn drop(&mut self) {
        // Closing the queue ends the engine's loop; it closes its log, then its thread ends.
        drop(self.seal.take());
        let thread = self.thread.get_mut().ok().and_then(Option::take);
        // The engine's own thread can hold the last reference for a moment: it never joins
        // itself (it is already on its way out).
        if let Some(thread) = thread
            && thread.thread().id() != std::thread::current().id()
        {
            let _ = thread.join();
        }
    }
}

/// The site's data keys, when it has them: documents are kept only encrypted.
pub(crate) fn ring(config: &Path) -> Option<KeyRing> {
    KeyRing::existing(
        &kyubi_collector::at_rest::ring_file(config),
        &kyubi_collector::at_rest::keys(config),
        kyubi_collector::settings::bootstrap()
            .runtime
            .runtime_input_max_bytes,
    )
    .ok()
}

impl DocumentSide {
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
        let store = Store::open(&state.join("documents")).map_err(|e| anyhow!("{e}"))?;
        let folder = config.parent().unwrap_or(Path::new(".")).join("documents");
        let state_dir = state.clone();
        let owners: kyubi_core::KindOwners = Arc::new(kyubi_documents::owners());
        let policy = kyubi_collector::settings::effective(config)?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .context("cannot start the document engine")?;
        let wal = kyubi_collector::at_rest::chosen(WalConfig::builder(
            &log_dir,
            LogId::derived(edge),
            LogMode::Sealing,
            Arc::new(kyubi_collector::log_view::NoAlarms),
        ))
        .policy(policy.storage)
        .owners(owners.clone())
        .build()
        .map_err(|e| anyhow!("{e}"))?;
        let rebuild = Rebuild {
            wal,
            log_dir,
            policy: policy.storage,
            owners,
            page,
        };
        let (seal, seals) = mpsc::sync_channel::<Seal>(16);
        let (closing, closed) = mpsc::channel::<()>();
        #[cfg(not(test))]
        drop(closed);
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
            config: config.to_owned(),
            settings: settings.clone(),
            store: Store::open(&state.join("documents")).map_err(|e| anyhow!("{e}"))?,
            receipts: state.join("documents-uploads"),
            receipts_max: settings.documents,
            receiving: std::sync::Mutex::new(()),
            gone: std::sync::Mutex::new(std::collections::VecDeque::new()),
            #[cfg(test)]
            closed: std::sync::Mutex::new(Some(closed)),
            now,
        });
        let worker = Arc::downgrade(&side);
        let config = config.to_owned();
        let (opened, ready) = mpsc::sync_channel(1);
        let thread = std::thread::Builder::new()
            .name("kyubi-documents".into())
            .spawn(move || {
                let _closing = closing;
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
                        for (records, version_passages) in records {
                            let sealed = match rebuild.writer(&mut wal).await {
                                Some(writer) => seal_all(writer, &records).await,
                                None => false,
                            };
                            if sealed && let Ok(mut shared) = side.shared.write() {
                                let version = records.first().and_then(version_of);
                                for r in records {
                                    shared.documents.take(r);
                                }
                                if let Some(version) = version {
                                    shared.index.add(&version, &version_passages);
                                }
                            }
                        }
                        drop(side);
                        match seals.recv_timeout(refresh) {
                            Ok((record, done)) => {
                                let sealed = match rebuild.writer(&mut wal).await {
                                    Some(writer) => {
                                        seal_all(writer, std::slice::from_ref(&record)).await
                                    }
                                    None => false,
                                };
                                if sealed
                                    && let Some(side) = worker.upgrade()
                                    && let Ok(mut shared) = side.shared.write()
                                {
                                    shared.documents.take(record);
                                }
                                let _ = done.send(sealed);
                            }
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
        let mut take = |name: String, kind: Kind, bytes: Vec<u8>| {
            let version = kyubi_documents::version(&bytes);
            if self.shared.read().is_ok_and(|s| s.documents.has(&version)) {
                return;
            }
            let Some(ring) = ring.as_ref() else {
                rejected.push((
                    name,
                    "this site has no data keys yet; documents are kept only encrypted".to_owned(),
                ));
                return;
            };
            let read = self.shared.read().map(|s| {
                s.documents
                    .keep_with(&name, kind, &bytes, settings, at_ms, read_document)
                    .and_then(|records| passages(kind, &bytes, settings).map(|p| (records, p)))
            });
            match read {
                Ok(Ok((records, version_passages))) if !records.is_empty() => {
                    if let Err(e) = store.put(ring, &bytes) {
                        rejected.push((name, e.to_string()));
                        return;
                    }
                    found.push((records, version_passages));
                }
                Ok(Err(why)) => rejected.push((name, why.0)),
                _ => {}
            }
        };
        let read = |path: &Path| -> Result<Vec<u8>, &'static str> {
            let too_big = std::fs::metadata(path)
                .map(|m| m.len() > settings.document_bytes as u64)
                .unwrap_or(true);
            if too_big {
                return Err("larger than document_bytes");
            }
            std::fs::read(path).map_err(|_| "cannot be read")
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
                    Ok(bytes) => take(name, kind, bytes),
                    Err(why) => refused.push((name, why.to_owned())),
                }
            }
        }
        // The ask-setup lane's attachments, taken over by the same digest. Their bytes are kept
        // encrypted in this store and their entries (names) in the uploads folder (audit N03).
        // A plaintext attachment an earlier version left there is moved into the store and its
        // plaintext removed; one whose bytes do not hash to its name is refused and left.
        let uploads = state.join("uploads");
        if let Ok(entries) = std::fs::read_dir(&uploads) {
            let mut names: std::collections::BTreeMap<String, String> =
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
            let is_digest = |n: &str| n.len() == 64 && n.bytes().all(|b| b.is_ascii_hexdigit());
            let mut plaintext = Vec::new();
            let mut held = Vec::new();
            for path in entries
                .filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| p.is_file())
            {
                let Some(file) = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .map(str::to_ascii_lowercase)
                else {
                    continue;
                };
                if is_digest(&file) {
                    plaintext.push((file, path));
                } else if let Some(digest) = file.strip_suffix(".json").filter(|d| is_digest(d)) {
                    // The newest entry's name; the entries are the ask lane's own record.
                    let name = std::num::NonZeroUsize::new(settings.document_bytes)
                        .and_then(|limit| kyubi_fs::read_bounded(&path, limit).ok())
                        .and_then(|bytes| {
                            serde_json::from_slice::<Vec<serde_json::Value>>(&bytes).ok()
                        })
                        .and_then(|e| e.last()?.get("name")?.as_str().map(str::to_owned))
                        .filter(|n| plain_name(n));
                    if let Some(name) = name {
                        names.entry(digest.to_owned()).or_insert(name);
                    }
                    held.push(digest.to_owned());
                }
            }
            plaintext.sort();
            for (digest, path) in plaintext {
                let name = names
                    .get(&digest)
                    .cloned()
                    .unwrap_or_else(|| digest.clone());
                match read(&path) {
                    Ok(bytes) if kyubi_documents::version(&bytes) != digest => {
                        refused.push((name, "its bytes do not match its digest".to_owned()));
                    }
                    Ok(bytes) => {
                        let Some(ring) = ring.as_ref() else {
                            refused.push((
                                name,
                                "this site has no data keys yet; documents are kept only encrypted"
                                    .to_owned(),
                            ));
                            continue;
                        };
                        match store.put(ring, &bytes) {
                            Ok(_) => {
                                if let Err(e) = std::fs::remove_file(&path) {
                                    tracing::warn!(path = %path.display(), "documents: a plaintext upload could not be removed: {e}");
                                }
                                held.push(digest);
                            }
                            Err(e) => refused.push((name, e.to_string())),
                        }
                    }
                    Err(why) => refused.push((name, why.to_owned())),
                }
            }
            held.sort();
            held.dedup();
            for digest in held {
                let name = names
                    .get(&digest)
                    .cloned()
                    .unwrap_or_else(|| digest.clone());
                if self.shared.read().is_ok_and(|s| s.documents.has(&digest)) || !store.has(&digest)
                {
                    continue;
                }
                let Some(ring) = ring.as_ref() else {
                    continue;
                };
                match store.get(ring, &digest) {
                    Ok(bytes) => match kyubi_documents::filing::guess_kind(&name, &bytes) {
                        Some(kind) => take(name, kind, bytes.to_vec()),
                        None => refused.push((name, "no reader for this kind of file".to_owned())),
                    },
                    Err(e) => refused.push((name, e.to_string())),
                }
            }
        }
        drop(take);
        refused.extend(rejected);
        found.extend(self.take_receipts(store, settings, at_ms, &mut refused));
        if let Ok(mut shared) = self.shared.write() {
            shared.refused = refused;
        }
        found
    }

    /// Take one uploaded file of its kind (said, or guessed from its name and first bytes): it
    /// is read and kept encrypted in the document store at once, and the engine seals it and
    /// proposes where it belongs. Nothing is written in plaintext (audit N03): without the
    /// site's data keys the upload is refused. The same bytes again are known, not kept twice.
    pub(crate) fn upload(
        &self,
        file: &api::DocumentUpload,
        content: &[u8],
    ) -> Result<api::DocumentUploaded, api::Error> {
        if !plain_name(&file.name) || content.is_empty() || content.len() > self.document_bytes {
            return Err(api::Error::InvalidRequest);
        }
        let kind = match file.kind.as_deref() {
            Some(word) => Kind::parse(word).ok_or(api::Error::InvalidRequest)?,
            None => kyubi_documents::filing::guess_kind(&file.name, content)
                .ok_or(api::Error::InvalidRequest)?,
        };
        let version = kyubi_documents::version(content);
        let known = self
            .shared
            .read()
            .map_err(|_| api::Error::Unavailable)?
            .documents
            .has(&version);
        if !known {
            let ring = ring(&self.config).ok_or(api::Error::Refused(api::Reason::NoDataKeys))?;
            // Read now, so a file no reader takes is refused before it is acknowledged; the
            // engine reads it again when it seals it.
            self.shared
                .read()
                .map_err(|_| api::Error::Unavailable)?
                .documents
                .keep_with(
                    &file.name,
                    kind,
                    content,
                    &self.settings,
                    (self.now)().get(),
                    read_document,
                )
                .and_then(|_| passages(kind, content, &self.settings))
                .map_err(|_| api::Error::InvalidRequest)?;
            let _receiving = self.receiving.lock().map_err(|_| api::Error::Unavailable)?;
            let receipt = self.receipts.join(format!("{version}.json"));
            if !receipt.is_file() {
                std::fs::create_dir_all(&self.receipts).map_err(|_| api::Error::Unavailable)?;
                let waiting = std::fs::read_dir(&self.receipts)
                    .map_err(|_| api::Error::Unavailable)?
                    .filter_map(Result::ok)
                    .filter(|e| e.file_name().to_string_lossy().ends_with(".json"))
                    .count();
                // Kept and waiting together within the documents limit: past it a version would
                // never be kept, so it is refused before it is acknowledged.
                let kept = self
                    .shared
                    .read()
                    .map_err(|_| api::Error::Unavailable)?
                    .documents
                    .kept_count();
                if waiting.saturating_add(kept) >= self.receipts_max {
                    return Err(api::Error::Budget);
                }
                // The bytes first (encrypted, by their digest), then the receipt: an
                // acknowledged upload always has both.
                self.store
                    .put(&ring, content)
                    .map_err(|_| api::Error::Unavailable)?;
                let bytes = serde_json::to_vec(&Receipt {
                    version: version.clone(),
                    name: file.name.clone(),
                    kind: kind.as_str().to_owned(),
                    at_ms: (self.now)().get(),
                })
                .map_err(|_| api::Error::Unavailable)?;
                kyubi_fs::save(&receipt, &bytes).map_err(|_| api::Error::Unavailable)?;
            }
        }
        if let Some(from) = &file.from
            && let Ok(mut shared) = self.shared.write()
        {
            shared.hints.insert(file.name.clone(), from.clone());
        }
        Ok(api::DocumentUploaded {
            version,
            name: file.name.clone(),
            kind: kind.as_str().to_owned(),
            known,
        })
    }

    /// The accepted uploads to seal, oldest first, from their receipts: a receipt whose version
    /// is sealed is removed; at most one version of a name is taken per turn, so its versions
    /// are sealed one after another, each reading the one before.
    fn take_receipts(
        &self,
        store: &Store,
        settings: &Settings,
        at_ms: i64,
        refused: &mut Vec<(String, String)>,
    ) -> Vec<NewVersion> {
        let Ok(entries) = std::fs::read_dir(&self.receipts) else {
            return Vec::new();
        };
        let mut receipts: Vec<(Receipt, PathBuf)> = entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "json"))
            .filter_map(|path| {
                let bytes =
                    kyubi_fs::read_bounded(&path, std::num::NonZeroUsize::new(4096)?).ok()?;
                Some((serde_json::from_slice::<Receipt>(&bytes).ok()?, path))
            })
            .collect();
        receipts.sort_by(|a, b| (a.0.at_ms, &a.0.version).cmp(&(b.0.at_ms, &b.0.version)));
        if let Ok(gone) = self.gone.lock() {
            refused.extend(gone.iter().cloned());
        }
        let ring = ring(&self.config);
        let mut found = Vec::new();
        let mut names = std::collections::BTreeSet::new();
        for (receipt, path) in receipts {
            let sealed = self
                .shared
                .read()
                .is_ok_and(|s| s.documents.has(&receipt.version));
            if sealed {
                if let Err(e) = std::fs::remove_file(&path) {
                    tracing::warn!(path = %path.display(), "documents: a sealed upload's receipt stays: {e}");
                }
                continue;
            }
            if !names.insert(receipt.name.clone()) {
                continue;
            }
            let (Some(ring), Some(kind)) = (ring.as_ref(), Kind::parse(&receipt.kind)) else {
                refused.push((
                    receipt.name,
                    "waiting: this site has no data keys now".to_owned(),
                ));
                continue;
            };
            let bytes = match store.get(ring, &receipt.version) {
                Ok(bytes) => bytes,
                Err(e) => {
                    refused.push((
                        receipt.name,
                        format!("waiting: an accepted upload cannot be read from the store: {e}"),
                    ));
                    continue;
                }
            };
            let read = self.shared.read().map(|s| {
                s.documents
                    .keep_with(&receipt.name, kind, &bytes, settings, at_ms, read_document)
                    .and_then(|records| passages(kind, &bytes, settings).map(|p| (records, p)))
            });
            // A receipt that will never seal goes, said why, so it cannot hold a place in the
            // queue for ever; one that may seal later (the store or the keys) stays, shown as
            // waiting with its reason.
            let done = |why: String, _: &mut Vec<(String, String)>| {
                if let Ok(mut gone) = self.gone.lock() {
                    gone.push_back((receipt.name.clone(), why));
                    // The newest few: the screen says what went, the log is not this list.
                    while gone.len() > settings.findings.max(1) {
                        gone.pop_front();
                    }
                }
                if let Err(e) = std::fs::remove_file(&path) {
                    tracing::warn!(path = %path.display(), "documents: an upload's receipt stays: {e}");
                }
            };
            match read {
                Ok(Ok((records, version_passages))) if !records.is_empty() => {
                    found.push((records, version_passages));
                }
                Ok(Ok(_)) => done(
                    "this version is kept already; its upload adds nothing".to_owned(),
                    refused,
                ),
                Ok(Err(why)) => done(format!("refused: {}", why.0), refused),
                Err(_) => refused.push((
                    receipt.name.clone(),
                    "waiting: the documents engine cannot read its own state".to_owned(),
                )),
            }
        }
        found
    }

    /// The event of the engine's log being closed (test only), taken once.
    #[cfg(test)]
    pub(crate) fn closed(&self) -> Option<mpsc::Receiver<()>> {
        self.closed.lock().ok()?.take()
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
                .try_send((record, done))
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
        self.seal
            .as_ref()
            .ok_or(api::Error::TryLater)?
            .try_send((record, done))
            .map_err(|_| api::Error::TryLater)?;
        if !sealed.recv().unwrap_or(false) {
            return Err(api::Error::AuditUnavailable);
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
    wal: WalConfig,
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
        if let Ok(reader) =
            kyubi_collector::log_view::open_with_policy(&self.log_dir, self.policy, &self.owners)
        {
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
            if std::fs::create_dir_all(&self.log_dir).is_err() {
                return None;
            }
            match WalWriter::<Sealing>::open(self.wal.clone()).await {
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
