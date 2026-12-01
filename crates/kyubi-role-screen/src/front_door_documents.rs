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
use kyubi_wal::{BatchPolicy, Batcher, LogMode, Sealing, WalConfig, WalWriter};
use sha2::{Digest as _, Sha256};

/// The folders a document kind is put in, beside the configuration.
const FOLDERS: &[(&str, Kind)] = &[
    ("drawings", Kind::Drawing),
    ("dexpi", Kind::Dexpi),
    ("datasheets", Kind::Datasheet),
    ("logbooks", Kind::Logbook),
    ("pids", Kind::Pid),
    ("registers", Kind::Registers),
    ("scada", Kind::Scada),
    ("plc", Kind::Plc),
];

/// The worker retains its directory position across refreshes, including entries it skips.
struct WatchedFolders {
    root: PathBuf,
    folder: usize,
    entries: Option<std::fs::ReadDir>,
    uploads: Option<std::fs::ReadDir>,
    receipts: ReceiptScan,
    entries_per_refresh: usize,
    /// Looks in a row at which a file must look the same before it is read (settings).
    stable_looks: usize,
    /// How each watched file looked, by path: files of the folders now, never more.
    looks: std::collections::HashMap<PathBuf, Look>,
    /// The pass over all folders now; a file not looked at in the last pass is forgotten.
    pass: u64,
}

/// How a watched file looked: its length and modified time, how many looks in a row it has
/// looked so, and the pass it was last looked at in.
struct Look {
    len: u64,
    modified: Option<std::time::SystemTime>,
    looks: usize,
    pass: u64,
}

impl WatchedFolders {
    fn new(root: PathBuf, entries_per_refresh: usize, stable_looks: usize) -> Self {
        Self {
            root,
            folder: 0,
            entries: None,
            uploads: None,
            receipts: ReceiptScan::default(),
            entries_per_refresh,
            stable_looks,
            looks: std::collections::HashMap::new(),
            pass: 0,
        }
    }

    fn upload_batch(&mut self, dir: &Path) -> Vec<PathBuf> {
        if self.uploads.is_none() {
            self.uploads = std::fs::read_dir(dir).ok();
        }
        let mut files = Vec::new();
        for _ in 0..self.entries_per_refresh {
            match self.uploads.as_mut().and_then(Iterator::next) {
                Some(Ok(entry)) if entry.path().is_file() => files.push(entry.path()),
                Some(_) => {}
                None => {
                    self.uploads = None;
                    break;
                }
            }
        }
        files
    }

    /// A slow reader holds one input. Each later file is opened only when requested.
    /// A file still being written is not an input yet: it is read only once it has looked the
    /// same (length, modified time) at `stable_looks` looks in a row, no writer holds it where
    /// the system tells us, it did not change while read and its bytes are the length it had.
    fn inputs(
        &mut self,
        limit: usize,
    ) -> impl Iterator<Item = (String, Kind, Result<Vec<u8>, &'static str>)> + '_ {
        let batch = self.batch();
        let (looks, stable, pass) = (&mut self.looks, self.stable_looks, self.pass);
        batch.into_iter().filter_map(move |(kind, path)| {
            let name = path.file_name()?.to_string_lossy().into_owned();
            if name.starts_with('.') {
                return None;
            }
            let metadata = std::fs::metadata(&path).ok()?;
            let (len, modified) = (metadata.len(), metadata.modified().ok());
            let look = looks.entry(path.clone()).or_insert(Look {
                len,
                modified,
                looks: 0,
                pass,
            });
            if look.len == len && look.modified == modified {
                look.looks = look.looks.saturating_add(1);
            } else {
                (look.len, look.modified, look.looks) = (len, modified, 1);
            }
            look.pass = pass;
            if look.looks < stable {
                return None;
            }
            // Where the system says whether a writer holds the file (Windows), a held file is
            // not taken; everywhere this proves the file did not change while it was read. A
            // file that changed looks different at the next look and waits again from there.
            let unchanged = kyubi_fs::Unchanged::take(&path, std::time::SystemTime::now()).ok()?;
            let read = read_watched(&path, limit);
            let settled = unchanged.as_ref().is_none_or(|u| u.holds(&path))
                && !read.as_ref().is_ok_and(|bytes| bytes.len() as u64 != len);
            settled.then_some((name, kind, read))
        })
    }

    fn batch(&mut self) -> Vec<(Kind, PathBuf)> {
        let mut files = Vec::new();
        let mut remaining = self.entries_per_refresh;
        while remaining > 0 {
            let Some(&(sub, kind)) = FOLDERS.get(self.folder) else {
                self.folder = 0;
                // A pass is over: a file not looked at in it is gone from the folders.
                let pass = self.pass;
                self.looks.retain(|_, look| look.pass == pass);
                self.pass = pass.wrapping_add(1);
                break;
            };
            if self.entries.is_none() {
                self.entries = std::fs::read_dir(self.root.join(sub)).ok();
            }
            match self.entries.as_mut().and_then(Iterator::next) {
                None => {
                    self.folder += 1;
                    self.entries = None;
                }
                Some(entry) => {
                    remaining -= 1;
                    if let Ok(entry) = entry
                        && entry.path().is_file()
                    {
                        files.push((kind, entry.path()));
                    }
                }
            }
        }
        files
    }
}

fn read_watched(path: &Path, document_bytes: usize) -> Result<Vec<u8>, &'static str> {
    let limit = std::num::NonZeroUsize::new(document_bytes).ok_or("larger than document_bytes")?;
    kyubi_fs::read_bounded(path, limit).map_err(|_| {
        if path.metadata().is_ok_and(|m| m.len() > limit.get() as u64) {
            "larger than document_bytes"
        } else {
            "cannot be read"
        }
    })
}

/// One reader run in a confined child: its task name, the child's work, its answer read back.
/// The plant machine of a program's instance name, with its live tags.
pub(crate) type PlantOf<'a> = dyn Fn(&str) -> Option<(api::PlantNode, Vec<PlantTag>)> + 'a;

/// A live tag of a plant machine, for what a program file explains.
pub(crate) struct PlantTag {
    /// As the screens show it (`DRV-A1/speed`).
    pub(crate) shown: String,
    pub(crate) tag: String,
    pub(crate) signal: String,
}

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
    // A unit test's program cannot be the confined child: it reads in place. The child itself,
    // with the same findings, is proved in crates/kyubi-bin/tests/it/confined_plc.rs.
    let Some(reader) = confined_for(kind, bytes).filter(|_| !cfg!(test)) else {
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
            kyubi_fs::say!("{e}");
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
    /// Path names an item's name must hold to be proposed for a machine (settings).
    item_name_parts: usize,
    /// Most findings of one document shown at once (settings).
    findings_shown: usize,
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

/// What an attached file's read from the store says to the asker: a file larger than the limit
/// is over budget, a disk that could not be read is its own refusal in plain words.
fn attach_error(e: kyubi_documents::store::StoreError) -> api::Error {
    use kyubi_documents::store::StoreError;
    match e {
        StoreError::Missing(_) => api::Error::NotFound,
        StoreError::Damaged(_) => api::Error::Unavailable,
        StoreError::Budget => api::Error::Budget,
        StoreError::Disk(_) => api::Error::Refused(api::Reason::DocumentStoreDisk),
    }
}

/// An accepted upload waiting to be sealed (audit N04): what it is, never its bytes.
#[derive(serde::Serialize, serde::Deserialize)]
struct Receipt {
    version: String,
    name: String,
    kind: String,
    at_ms: i64,
}

/// Inspect one directory slice per refresh. Only the oldest receipt for each name
/// can advance. Page by name so waiting receipts cannot starve unrelated uploads.
#[derive(Default)]
struct ReceiptScan {
    entries: Option<std::fs::ReadDir>,
    after_name: Option<String>,
    more_names: bool,
    oldest: std::collections::BTreeMap<String, (Receipt, PathBuf)>,
}

impl ReceiptScan {
    fn batch(
        &mut self,
        dir: &Path,
        limit: usize,
        receipt_bytes: std::num::NonZeroUsize,
    ) -> Vec<(Receipt, PathBuf)> {
        if self.entries.is_none() {
            self.entries = std::fs::read_dir(dir).ok();
        }
        for _ in 0..limit {
            let Some(entry) = self.entries.as_mut().and_then(Iterator::next) else {
                self.entries = None;
                self.after_name = if std::mem::take(&mut self.more_names) {
                    self.oldest.last_key_value().map(|(name, _)| name.clone())
                } else {
                    None
                };
                let mut batch: Vec<_> = std::mem::take(&mut self.oldest).into_values().collect();
                batch.sort_by(|(a, _), (b, _)| (a.at_ms, &a.version).cmp(&(b.at_ms, &b.version)));
                return batch;
            };
            let Ok(entry) = entry else { continue };
            let path = entry.path();
            if !path.extension().is_some_and(|ext| ext == "json") {
                continue;
            }
            let Ok(bytes) = kyubi_fs::read_bounded(&path, receipt_bytes) else {
                continue;
            };
            let Ok(receipt) = serde_json::from_slice::<Receipt>(&bytes) else {
                continue;
            };
            if self
                .after_name
                .as_ref()
                .is_some_and(|name| receipt.name <= *name)
                || self.oldest.get(&receipt.name).is_some_and(|(old, _)| {
                    (old.at_ms, &old.version) <= (receipt.at_ms, &receipt.version)
                })
            {
                continue;
            }
            self.oldest.insert(receipt.name.clone(), (receipt, path));
            if self.oldest.len() > limit {
                self.more_names = true;
                self.oldest.pop_last();
            }
        }
        Vec::new()
    }
}

/// A new document version: its name, its records to seal (`DocumentKept` first) and its
/// passages.
struct NewVersion {
    name: String,
    version: String,
    records: Vec<DocumentRecord>,
    passages: Vec<(u32, String)>,
}

/// A version that could not be sealed: why, how many times, and when it is tried again.
struct Wait {
    reason: String,
    failures: u32,
    /// On this process's monotonic clock: a wall clock that jumps never shortens a wait.
    next: std::time::Instant,
}

/// What the confirmed documents say exists, read at one count of changes.
#[derive(Debug, Default)]
pub(crate) struct Said {
    /// The count of changes it was read at.
    pub(crate) changes: u64,
    /// The open declarations.
    pub(crate) declared: Vec<kyubi_documents::declared::Declaration>,
    /// Items matched to a machine of the plant: the item's identity and the machine as its
    /// link names it.
    pub(crate) matched: Vec<(String, String)>,
}

/// Records to seal in one append, and where to say whether they were.
type Seal = (Vec<DocumentRecord>, mpsc::SyncSender<bool>);

/// The owner-captured queue is also the path used by document decisions.
fn seal_channel(settings: &Settings) -> (mpsc::SyncSender<Seal>, mpsc::Receiver<Seal>) {
    mpsc::sync_channel(settings.seal_queue.get())
}

/// The document engine's read side and its thread.
pub(crate) struct DocumentSide {
    searches: Arc<tokio::sync::Semaphore>,
    search_bytes: usize,
    shared: RwLock<Shared>,
    seal: std::sync::Mutex<Option<mpsc::SyncSender<Seal>>>,
    /// The engine's thread: joined when the side goes, so its log is closed before a next
    /// engine of this process opens it.
    thread: std::sync::Mutex<Option<std::thread::JoinHandle<()>>>,
    /// Ends (its sender is dropped) once the engine's thread has closed its log: a test that
    /// starts the engine again waits for that event (test only).
    #[cfg(test)]
    closed: std::sync::Mutex<Option<mpsc::Receiver<()>>>,
    /// Each version's digest, sent once the engine has sealed it and it is kept (test only): a
    /// test waits for that event, never for time.
    #[cfg(test)]
    sealed_tx: std::sync::Mutex<mpsc::Sender<String>>,
    #[cfg(test)]
    sealed: std::sync::Mutex<Option<mpsc::Receiver<String>>>,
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
    /// The documents log's batch limits: a version is sealed in batches within them.
    batch: BatchPolicy,
    /// Versions that could not be sealed, by version: tried again after a wait that doubles
    /// at each failure (`seal_retry_first_ms` to `seal_retry_max_ms`), never in a tight loop.
    waits: std::sync::Mutex<std::collections::BTreeMap<String, Wait>>,
}

impl Drop for DocumentSide {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The documents log of a site: where it is and how it is written.
///
/// # Errors
/// The site's settings are not valid.
pub(crate) fn documents_log(config: &Path, edge: kyubi_core::EdgeId) -> anyhow::Result<WalConfig> {
    let log_dir = kyubi_collector::state::dir(config).join("documents-log");
    let policy = kyubi_collector::settings::effective(config)?;
    kyubi_collector::at_rest::chosen(WalConfig::builder(
        &log_dir,
        LogId::derived(edge),
        LogMode::Sealing,
        Arc::new(kyubi_collector::log_view::NoAlarms),
    ))
    .policy(policy.storage)
    .owners(Arc::new(kyubi_documents::owners()))
    .build()
    .map_err(|e| anyhow!("{e}"))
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
    /// Inspect a consistent snapshot of the replayed document records while building a review.
    pub(super) fn with_filed_documents<T>(
        &self,
        read: impl FnOnce(&Documents) -> T,
    ) -> Result<T, api::Error> {
        let shared = self.shared.read().map_err(|_| api::Error::Unavailable)?;
        Ok(read(&shared.documents))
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
        let (searches, search_bytes) = settings.search_budget().map_err(anyhow::Error::msg)?;
        anyhow::ensure!(
            searches.get() <= tokio::sync::Semaphore::MAX_PERMITS,
            "document searches exceeds the runtime admission capacity"
        );
        let state = kyubi_collector::state::dir(config);
        let log_dir = state.join("documents-log");
        let store = Store::with_settings(&state.join("documents"), &settings)
            .map_err(|e| anyhow!("{e}"))?;
        let shipped = Settings::shipped().map_err(anyhow::Error::msg)?;
        let mut folders = WatchedFolders::new(
            config.parent().unwrap_or(Path::new(".")).join("documents"),
            settings
                .scan_entries
                .or(shipped.scan_entries)
                .context("missing shipped document scan budget")?
                .get(),
            settings
                .stable_looks
                .or(shipped.stable_looks)
                .context("missing shipped document stable_looks")?
                .get(),
        );
        let state_dir = state.clone();
        let owners: kyubi_core::KindOwners = Arc::new(kyubi_documents::owners());
        let policy = kyubi_collector::settings::effective(config)?;
        anyhow::ensure!(
            settings.seal_queue.get() <= policy.admission.max_capacity.get(),
            "document seal_queue exceeds the host admission capacity"
        );
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .context("cannot start the document engine")?;
        let wal = documents_log(config, edge)?;
        let batch = BatchPolicy::from(&wal);
        let rebuild = Rebuild {
            wal,
            log_dir,
            policy: policy.storage,
            owners,
            page,
        };
        let (seal, seals) = seal_channel(&settings);
        let (closing, closed) = mpsc::channel::<()>();
        #[cfg(test)]
        let (sealed_tx, sealed) = mpsc::channel::<String>();
        #[cfg(not(test))]
        drop(closed);
        let side = Arc::new(Self {
            searches: Arc::new(tokio::sync::Semaphore::new(searches.get())),
            search_bytes: search_bytes.get(),
            shared: RwLock::new(Shared {
                documents: Documents::new(&settings),
                index: Index::new(&settings).map_err(|e| anyhow!("{e}"))?,
                refused: vec![],
                hints: std::collections::BTreeMap::new(),
                proposed: settings.proposed,
                item_name_parts: settings.item_name_parts,
                findings_shown: settings
                    .findings_shown
                    .map_or(settings.findings, std::num::NonZeroUsize::get),
            }),
            seal: std::sync::Mutex::new(Some(seal)),
            thread: std::sync::Mutex::new(None),
            document_bytes: settings.document_bytes,
            config: config.to_owned(),
            settings: settings.clone(),
            store: store.clone(),
            receipts: state.join("documents-uploads"),
            receipts_max: settings.documents,
            receiving: std::sync::Mutex::new(()),
            gone: std::sync::Mutex::new(std::collections::VecDeque::new()),
            #[cfg(test)]
            closed: std::sync::Mutex::new(Some(closed)),
            #[cfg(test)]
            sealed_tx: std::sync::Mutex::new(sealed_tx),
            #[cfg(test)]
            sealed: std::sync::Mutex::new(Some(sealed)),
            now,
            batch,
            waits: std::sync::Mutex::new(std::collections::BTreeMap::new()),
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
                            side.scan(&mut folders, &state, &settings, &store, now().get());
                        for new in records {
                            let sealed = match rebuild.writer(&mut wal).await {
                                Some(writer) => side.seal_version(writer, &new).await,
                                None => Err("the documents log cannot be opened".to_owned()),
                            };
                            match sealed {
                                Ok(()) => {
                                    if let Ok(mut waits) = side.waits.lock() {
                                        waits.remove(&new.version);
                                    }
                                    if let Ok(mut shared) = side.shared.write() {
                                        shared.index.add(&new.version, &new.passages);
                                    }
                                    #[cfg(test)]
                                    if let Ok(sent) = side.sealed_tx.lock() {
                                        let _ = sent.send(new.version.clone());
                                    }
                                }
                                Err(why) => {
                                    tracing::warn!(
                                        document = %new.name,
                                        "document records could not be sealed: {why}"
                                    );
                                    side.wait(&new, why);
                                    // A failed append may have stopped the writer: the next
                                    // try opens the log again (its recovery runs).
                                    if let Some(writer) = wal.take() {
                                        let _ = writer.close().await;
                                    }
                                }
                            }
                        }
                        drop(side);
                        match seals.recv_timeout(refresh) {
                            Ok((records, done)) => {
                                let sealed = match rebuild.writer(&mut wal).await {
                                    Some(writer) => match seal_all(writer, &records).await {
                                        Ok(()) => true,
                                        Err(why) => {
                                            tracing::warn!(
                                                "a document record could not be sealed: {why}"
                                            );
                                            false
                                        }
                                    },
                                    None => false,
                                };
                                if sealed
                                    && let Some(side) = worker.upgrade()
                                    && let Ok(mut shared) = side.shared.write()
                                {
                                    for record in records {
                                        shared.documents.take(record);
                                    }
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
        folders: &mut WatchedFolders,
        state: &Path,
        settings: &Settings,
        store: &Store,
        at_ms: i64,
    ) -> Vec<NewVersion> {
        let mut found = Vec::new();
        let mut refused = Vec::new();
        let ring = ring(&self.config);
        // What `take` could not keep; merged with the folder's refusals below.
        let mut rejected: Vec<(String, String)> = Vec::new();
        let mut take = |name: String, kind: Kind, bytes: Vec<u8>| {
            let version = kyubi_documents::version(&bytes);
            if self.shared.read().is_ok_and(|s| s.documents.has(&version)) {
                return;
            }
            if let Some(waiting) = self.waiting(&version) {
                rejected.push((name, waiting));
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
                    if let Err(why) = fits(&self.batch, &records) {
                        rejected.push((name, why));
                        return;
                    }
                    if let Err(e) = store.put(ring, &bytes) {
                        rejected.push((name, e.to_string()));
                        return;
                    }
                    found.push(NewVersion {
                        name,
                        version,
                        records,
                        passages: version_passages,
                    });
                }
                Ok(Err(why)) => rejected.push((name, why.0)),
                _ => {}
            }
        };
        for (name, kind, input) in folders.inputs(settings.document_bytes) {
            match input {
                Ok(bytes) => take(name, kind, bytes),
                Err(why) => refused.push((name, why.to_owned())),
            }
        }
        // The ask-setup lane's attachments, taken over by the same digest. Their bytes are kept
        // encrypted in this store and their entries (names) in the uploads folder (audit N03).
        // A plaintext attachment an earlier version left there is moved into the store and its
        // plaintext removed; one whose bytes do not hash to its name is refused and left.
        let uploads = state.join("uploads");
        let entries = folders.upload_batch(&uploads);
        if !entries.is_empty() {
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
            for path in entries {
                let Some(file) = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .map(str::to_ascii_lowercase)
                else {
                    continue;
                };
                let (digest, entry_path) = if is_digest(&file) {
                    // Its metadata may lie outside this batch.
                    let metadata = uploads.join(format!("{file}.json"));
                    plaintext.push((file.clone(), path));
                    (file, metadata)
                } else if let Some(digest) = file.strip_suffix(".json").filter(|d| is_digest(d)) {
                    held.push(digest.to_owned());
                    (digest.to_owned(), path)
                } else {
                    continue;
                };
                if let std::collections::btree_map::Entry::Vacant(entry) = names.entry(digest) {
                    let name = std::num::NonZeroUsize::new(settings.document_bytes)
                        .and_then(|limit| kyubi_fs::read_bounded(&entry_path, limit).ok())
                        .and_then(|bytes| {
                            serde_json::from_slice::<Vec<serde_json::Value>>(&bytes).ok()
                        })
                        .and_then(|e| e.last()?.get("name")?.as_str().map(str::to_owned))
                        .filter(|n| plain_name(n));
                    if let Some(name) = name {
                        entry.insert(name);
                    }
                }
            }
            plaintext.sort();
            for (digest, path) in plaintext {
                let name = names
                    .get(&digest)
                    .cloned()
                    .unwrap_or_else(|| digest.clone());
                match read_watched(&path, settings.document_bytes) {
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
                match store.get_bounded(ring, &digest, settings.document_bytes) {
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
        let receipts = folders.receipts.batch(
            &self.receipts,
            folders.entries_per_refresh,
            settings.receipt_bytes,
        );
        found.extend(self.take_receipts(receipts, store, settings, at_ms, &mut refused));
        if let Ok(mut shared) = self.shared.write() {
            shared.refused = refused;
        }
        found
    }

    /// A document attached to an Ask question, kept or waiting to be sealed: its name and text,
    /// at most `max_bytes`, its bytes checked against its version by the store.
    ///
    /// # Errors
    /// No such version, no data keys, or it is larger or is not text.
    pub(crate) fn attached(
        &self,
        version: &str,
        max_bytes: usize,
    ) -> Result<kyubi_base::role::AskDocument, api::Error> {
        let kept = self.shared.read().map_err(|_| api::Error::Unavailable)?;
        let name = match kept.documents.get(version) {
            Some(kept) => kept.name.clone(),
            None => {
                kyubi_fs::read_bounded(
                    &self.receipts.join(format!("{version}.json")),
                    self.settings.receipt_bytes,
                )
                .ok()
                .and_then(|bytes| serde_json::from_slice::<Receipt>(&bytes).ok())
                .ok_or(api::Error::NotFound)?
                .name
            }
        };
        drop(kept);
        let ring = ring(&self.config).ok_or(api::Error::Refused(api::Reason::NoDataKeys))?;
        let bytes = self
            .store
            .get_bounded(&ring, version, max_bytes)
            .map_err(attach_error)?;
        let endings = self
            .settings
            .attach_media()
            .map_err(|_| api::Error::Unavailable)?;
        // An ending the table does not list is refused, never read as plain text.
        let media_type = kyubi_documents::settings::attach_media_type(&name, &endings)
            .ok_or(api::Error::Refused(api::Reason::UploadTypeNotAllowed))?
            .to_owned();
        Ok(kyubi_base::role::AskDocument {
            name,
            media_type,
            text: String::from_utf8(bytes.to_vec()).map_err(|_| api::Error::InvalidRequest)?,
        })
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
            let _receiving = self.receiving.lock().map_err(|_| api::Error::Unavailable)?;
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
                self.store.put(&ring, content).map_err(|e| match e {
                    kyubi_documents::store::StoreError::Budget => api::Error::Budget,
                    _ => api::Error::Unavailable,
                })?;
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
            shared.hints.insert(version.clone(), from.clone());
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
        receipts: Vec<(Receipt, PathBuf)>,
        store: &Store,
        settings: &Settings,
        at_ms: i64,
        refused: &mut Vec<(String, String)>,
    ) -> Vec<NewVersion> {
        if let Ok(gone) = self.gone.lock() {
            refused.extend(gone.iter().cloned());
        }
        let ring = ring(&self.config);
        let mut found = Vec::new();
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
            // Not sealed last time: shown as waiting, with why, until its wait is over.
            if let Some(waiting) = self.waiting(&receipt.version) {
                refused.push((receipt.name, waiting));
                continue;
            }
            let (Some(ring), Some(kind)) = (ring.as_ref(), Kind::parse(&receipt.kind)) else {
                refused.push((
                    receipt.name,
                    "waiting: this site has no data keys now".to_owned(),
                ));
                continue;
            };
            let bytes = match store.get_bounded(ring, &receipt.version, settings.document_bytes) {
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
                    // One that can never fit the log is refused once, its receipt gone.
                    match fits(&self.batch, &records) {
                        Ok(()) => found.push(NewVersion {
                            name: receipt.name.clone(),
                            version: receipt.version.clone(),
                            records,
                            passages: version_passages,
                        }),
                        Err(why) => done(format!("refused: {why}"), refused),
                    }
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

    /// Why a version waits, while its wait is not over; `None` when it may be tried now.
    fn waiting(&self, version: &str) -> Option<String> {
        let waits = self.waits.lock().ok()?;
        let wait = waits.get(version)?;
        let left = wait
            .next
            .checked_duration_since(std::time::Instant::now())?;
        Some(format!(
            "waiting: not sealed ({}); tried {} times, next in {} s",
            wait.reason,
            wait.failures,
            left.as_secs().saturating_add(1)
        ))
    }

    /// A version that could not be sealed waits: the first wait, doubled at each failure up to
    /// the longest (settings).
    fn wait(&self, new: &NewVersion, reason: String) {
        let (first, longest) = self
            .settings
            .seal_retry()
            .unwrap_or((Duration::from_secs(2), Duration::from_secs(300)));
        let Ok(mut waits) = self.waits.lock() else {
            return;
        };
        let failures = waits
            .get(&new.version)
            .map_or(1, |w| w.failures.saturating_add(1));
        let doubled = first
            .saturating_mul(2_u32.saturating_pow(failures.saturating_sub(1).min(30)))
            .min(longest);
        let next = std::time::Instant::now() + doubled;
        // Bounded: as many as may wait at once (the receipts' limit).
        if waits.len() >= self.receipts_max.max(1) && !waits.contains_key(&new.version) {
            return;
        }
        waits.insert(
            new.version.clone(),
            Wait {
                reason,
                failures,
                next,
            },
        );
    }

    /// Seal one version in batches within the log's limits, in order. Each sealed batch is
    /// taken into the read side at once, which shows the version only once all of its records
    /// are in; a seal cut short (a failed batch, a crash) goes on after the last sealed one.
    async fn seal_version(
        &self,
        wal: &mut WalWriter<Sealing>,
        new: &NewVersion,
    ) -> Result<(), String> {
        let expected = match new.records.first() {
            Some(DocumentRecord::DocumentKept { evidence, .. }) => *evidence,
            _ => None,
        };
        let done = self
            .shared
            .read()
            .ok()
            .and_then(|s| s.documents.sealing(&new.version));
        let start = match (done, expected) {
            (Some((said, taken)), Some(expected))
                if said == expected && (taken as usize) < new.records.len() =>
            {
                1 + taken as usize
            }
            _ => 0,
        };
        let mut batcher = Batcher::new(self.batch);
        let mut cursor = start;
        for record in &new.records[start..] {
            let record = Record::of(record).map_err(|e| format!("a record is not valid: {e}"))?;
            let batch = batcher
                .push(record, tokio::time::Instant::now())
                .map_err(|e| e.to_string())?;
            if let Some(batch) = batch {
                cursor = self.append(wal, batch, &new.records, cursor).await?;
            }
        }
        if !batcher.is_empty() {
            self.append(wal, batcher.take(), &new.records, cursor)
                .await?;
        }
        Ok(())
    }

    /// Append one batch, then take its records (`records[from..]`, as many as the batch) into
    /// the read side; the position after them.
    async fn append(
        &self,
        wal: &mut WalWriter<Sealing>,
        batch: Vec<Record>,
        records: &[DocumentRecord],
        from: usize,
    ) -> Result<usize, String> {
        let count = batch.len();
        wal.append(batch).await.map_err(|e| e.to_string())?;
        // Readers in other processes (the generator, outputs, a copy) read up to the recorded
        // head; a document is acknowledged only once that head covers it.
        wal.record_acked_head().await.map_err(|e| e.to_string())?;
        let to = from.saturating_add(count).min(records.len());
        if let Ok(mut shared) = self.shared.write() {
            for record in &records[from..to] {
                shared.documents.take(record.clone());
            }
        }
        Ok(to)
    }

    /// Close the queue and wait for the engine's thread: it seals what it holds, closes its
    /// log and ends before this returns. Later seals are refused (try later).
    pub(crate) fn stop(&self) {
        // Closing the queue ends the engine's loop; it closes its log, then its thread ends.
        drop(self.seal.lock().ok().and_then(|mut seal| seal.take()));
        let thread = self.thread.lock().ok().and_then(|mut thread| thread.take());
        // The engine's own thread can hold the last reference for a moment: it never joins
        // itself (it is already on its way out).
        if let Some(thread) = thread
            && thread.thread().id() != std::thread::current().id()
        {
            let _ = thread.join();
        }
    }

    /// The event of the engine's log being closed (test only), taken once.
    #[cfg(test)]
    pub(crate) fn closed(&self) -> Option<mpsc::Receiver<()>> {
        self.closed.lock().ok()?.take()
    }

    /// The event of each version being sealed (test only), taken once.
    #[cfg(test)]
    pub(crate) fn seal_events(&self) -> Option<mpsc::Receiver<String>> {
        self.sealed.lock().ok()?.take()
    }

    /// Where a kept version is proposed to be filed, among the model's `targets`.
    fn proposal(shared: &Shared, version: &str, targets: &[(String, String)]) -> Vec<String> {
        shared.documents.get(version).map_or_else(Vec::new, |kept| {
            let from = shared.hints.get(version).map(String::as_str);
            let mut links = kyubi_documents::filing::proposed(
                kept,
                targets,
                from,
                shared.proposed,
                shared.item_name_parts,
            );
            if let Some((target, key)) =
                from.and_then(|key| key.strip_prefix("document:").map(|target| (target, key)))
                && target != version
                && shared.documents.get(target).is_some()
                && !kept.links.iter().any(|link| link == key)
                && shared.proposed > 0
            {
                links.truncate(shared.proposed - 1);
                links.insert(0, key.to_owned());
            }
            links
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
            self.sealed(vec![record])?;
        }
        Ok(())
    }

    /// Seal `records` in one append through the engine's queue and wait until they are in
    /// the log and in the read side.
    fn sealed(&self, records: Vec<DocumentRecord>) -> Result<(), api::Error> {
        let (done, sealed) = mpsc::sync_channel(1);
        self.seal
            .lock()
            .map_err(|_| api::Error::TryLater)?
            .as_ref()
            .ok_or(api::Error::TryLater)?
            .try_send((records, done))
            .map_err(|_| api::Error::TryLater)?;
        if !sealed.recv().unwrap_or(false) {
            return Err(api::Error::AuditUnavailable);
        }
        Ok(())
    }

    /// How many times what the documents say exists changed (cheap: asked before each look).
    pub(crate) fn declared_changes(&self) -> Result<u64, api::Error> {
        let shared = self.shared.read().map_err(|_| api::Error::Unavailable)?;
        Ok(shared.documents.declared_changes())
    }

    /// What the confirmed documents say exists, read at one count of changes.
    pub(crate) fn said(&self) -> Result<Said, api::Error> {
        let shared = self.shared.read().map_err(|_| api::Error::Unavailable)?;
        Ok(Said {
            changes: shared.documents.declared_changes(),
            declared: shared.documents.declared().cloned().collect(),
            matched: shared.documents.matched(),
        })
    }

    /// Bring the declared items in line with the confirmed documents and seal what that
    /// takes, in appends within the log's limits. What is refused is said once, with the
    /// first reason; a name is logged escaped, never as written.
    pub(crate) fn declare(
        &self,
        placing: &dyn kyubi_documents::declared::Placing,
        by: &str,
        at_ms: i64,
    ) -> Result<(), api::Error> {
        let limits = self.settings.declared().map_err(|why| {
            tracing::warn!("the declared items' settings cannot be read: {why}");
            api::Error::Unavailable
        })?;
        let outcome = {
            let shared = self.shared.read().map_err(|_| api::Error::Unavailable)?;
            shared.documents.reconcile(&limits, placing, by, at_ms)
        };
        if let Some(first) = outcome.refused.first() {
            tracing::warn!(
                refused = outcome.refused.len(),
                item = ?first.item,
                "items of confirmed documents are not declared: {}",
                first.why
            );
        }
        let batches = batches(&self.batch, outcome.records).map_err(|why| {
            tracing::warn!("declarations cannot be sealed: {why}");
            api::Error::InvalidRequest
        })?;
        for batch in batches {
            self.sealed(batch)?;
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
        self.sealed(vec![record])
    }

    /// One kept version as the list shows it, with at most `limit` findings.
    fn document_view(
        shared: &Shared,
        k: &kyubi_documents::side::Kept,
        limit: usize,
        targets: &[(String, String)],
    ) -> api::DocumentView {
        api::DocumentView {
            name: k.name.clone(),
            kind: k.kind.as_str().to_owned(),
            version: k.version.clone(),
            versions: u32::try_from(shared.documents.history(&k.name).len()).unwrap_or(u32::MAX),
            pages: k.pages,
            bytes: k.bytes,
            at_ms: k.at_ms,
            links: k.links.clone(),
            proposed: Self::proposal(shared, &k.version, targets),
            findings: k
                .findings
                .iter()
                .take(limit)
                .map(Self::finding_view)
                .collect(),
            not_shown: k.findings.len().saturating_sub(limit) as u64,
            decision: k
                .decision
                .as_ref()
                .map(|(confirmed, by, at_ms)| api::DocumentDecisionView {
                    confirmed: *confirmed,
                    by: by.clone(),
                    at_ms: *at_ms,
                }),
            digest: Self::digest(
                &shared.documents,
                &k.version,
                &Self::proposal(shared, &k.version, targets),
            )
            .unwrap_or(api::Digest(kyubi_core::Hash32::from_bytes([0; 32]))),
        }
    }

    /// One kept version as a file a person reads: the machines it describes (each matched by
    /// `plant` to the plant machine of that name, with that machine's tags) and a page of its
    /// findings, copies folded, matching `search`.
    /// Every statement a kept version holds, for a view that reads the whole document.
    pub(crate) fn findings(
        &self,
        version: &str,
    ) -> Result<Vec<kyubi_documents::Finding>, api::Error> {
        let shared = self.shared.read().map_err(|_| api::Error::Unavailable)?;
        let kept = shared.documents.get(version).ok_or(api::Error::NotFound)?;
        Ok(kept.findings.clone())
    }

    pub(crate) fn file(
        &self,
        version: &str,
        search: Option<&str>,
        after: usize,
        limit: usize,
        targets: &[(String, String)],
        plant: &PlantOf<'_>,
    ) -> Result<api::DocumentFileView, api::Error> {
        use kyubi_documents::program_file as file;
        let shared = self.shared.read().map_err(|_| api::Error::Unavailable)?;
        let k = shared.documents.get(version).ok_or(api::Error::NotFound)?;
        let suffixes = kyubi_documents::plc::Profiles::shipped()
            .map(|p| p.words.copy_suffixes)
            .unwrap_or_default();
        let folded = file::fold(&k.findings, &suffixes);
        let (page, matching, next) = file::page(&folded, search, after, limit);
        // Every name the file says, as the plant would write it: a tag the file names is one of
        // these, or the instance's name with the tag's signal (`DRV_A1.speed`).
        let named: std::collections::HashSet<String> =
            k.findings.iter().map(|f| file::plain(&f.subject)).collect();
        let all = file::machines(&folded);
        let machines = all
            .iter()
            .take(limit)
            .map(|m| {
                let found = plant(m.instance);
                let (machine, tags) = found.map_or((None, Vec::new()), |(n, t)| (Some(n), t));
                let explained: Vec<&PlantTag> = tags
                    .iter()
                    .filter(|t| {
                        named.contains(&file::plain(&t.tag))
                            || named.contains(&file::plain(&format!("{}{}", m.instance, t.signal)))
                    })
                    .collect();
                api::ProgramMachineView {
                    instance: m.instance.to_owned(),
                    fb_type: m.fb_type.to_owned(),
                    place: m.place.to_owned(),
                    line: m.line,
                    machine,
                    tags: explained
                        .iter()
                        .take(limit)
                        .map(|t| t.shown.clone())
                        .collect(),
                    explained: explained.len() as u64,
                    tags_total: tags.len() as u64,
                }
            })
            .collect();
        let mut document = Self::document_view(&shared, k, 0, targets);
        document.not_shown = k.findings.len() as u64;
        let mut drawing_matches = Vec::new();
        let mut more_drawings = 0;
        let mut remaining_ids = limit;
        if k.kind == kyubi_documents::Kind::Dexpi {
            for drawing in shared.documents.paired_drawings(k) {
                if drawing_matches.len() == limit {
                    more_drawings += 1;
                    continue;
                }
                if let Some(matches) = kyubi_documents::filing::drawing_positions(k, drawing) {
                    let unresolved = matches
                        .unresolved
                        .iter()
                        .take(remaining_ids)
                        .map(|f| f.item.clone())
                        .collect::<Vec<_>>();
                    remaining_ids -= unresolved.len();
                    drawing_matches.push(api::DrawingMatchView {
                        version: drawing.version.clone(),
                        resolved: matches.resolved.len() as u64,
                        total: (matches.resolved.len() + matches.unresolved.len()) as u64,
                        unresolved,
                    });
                }
            }
        }
        Ok(api::DocumentFileView {
            drawing_matches,
            more_drawings: (more_drawings != 0).then_some(more_drawings),
            document,
            reader: k
                .findings
                .first()
                .map(|f| f.how.clone())
                .unwrap_or_default(),
            machines,
            machines_not_shown: all.len().saturating_sub(limit) as u64,
            findings: page
                .iter()
                .map(|f| api::FoldedFindingView {
                    finding: Self::finding_view(f.finding),
                    copies: f.copies.iter().map(|c| (*c).to_owned()).collect(),
                })
                .collect(),
            total: k.findings.len() as u64,
            folded: folded.len() as u64,
            matching: matching as u64,
            next: next.map(|n| n as u64),
        })
    }

    fn finding_view(f: &kyubi_documents::Finding) -> api::DocumentFindingView {
        api::DocumentFindingView {
            kind: f.kind.clone(),
            subject: f.subject.clone(),
            value: f.value.clone(),
            page: f.page,
            place: f.place.clone(),
            sure: f.sure.as_str().to_owned(),
            how: f.how.clone(),
            relation: f.relation.clone(),
            meaning: None,
        }
    }

    /// What the kept documents say machines are: each `machine` or `type` finding of the newest
    /// version of each document (subject, what it says, the document, where), at most `limit`.
    pub(crate) fn kinds_said(&self, limit: usize) -> Vec<(String, String, String, String)> {
        let Ok(shared) = self.shared.read() else {
            return Vec::new();
        };
        let look = shared.documents.look();
        let mut names = std::collections::BTreeSet::new();
        look.documents
            .iter()
            .filter(|k| names.insert(k.name.clone()))
            .flat_map(|k| {
                k.findings
                    .iter()
                    .filter(|f| f.kind == "machine" || f.kind == "type")
                    .map(move |f| {
                        (
                            f.subject.clone(),
                            f.value.clone(),
                            k.name.clone(),
                            f.place.clone(),
                        )
                    })
            })
            .take(limit)
            .collect()
    }

    /// Reserve before spawn_blocking; the worker owns the permit even if HTTP is cancelled.
    pub(crate) fn reserve_search(
        &self,
        words: &str,
    ) -> Result<Option<tokio::sync::OwnedSemaphorePermit>, api::Error> {
        if words.len() > self.search_bytes {
            return Err(api::Error::Budget);
        }
        if words.trim().is_empty() {
            return Ok(None);
        }
        self.searches
            .clone()
            .try_acquire_owned()
            .map(Some)
            .map_err(|_| api::Error::TryLater)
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
            .map(|k| Self::document_view(&shared, k, shared.findings_shown, targets))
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
        let wal = self
            .open()
            .await
            .map_err(|e| anyhow!("cannot open the documents log: {e}"))?;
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
            match self.open().await {
                Ok(opened) => *wal = Some(opened),
                Err(e) => tracing::warn!("the documents log cannot be opened: {e}"),
            }
        }
        wal.as_mut()
    }

    /// Open the log's writer, or why not.
    async fn open(&self) -> Result<WalWriter<Sealing>, String> {
        std::fs::create_dir_all(&self.log_dir).map_err(|e| e.to_string())?;
        WalWriter::<Sealing>::open(self.wal.clone())
            .await
            .map_err(|e| e.to_string())
    }
}

/// Whether every record of a version can be sealed within the log's limits: each one valid and
/// small enough for a batch of its own. One that can never be sealed is refused before any of
/// it is written, with why.
fn fits(batch: &BatchPolicy, records: &[DocumentRecord]) -> Result<(), String> {
    for record in records {
        let sealed = Record::of(record).map_err(|e| format!("a record is not valid: {e}"))?;
        let bytes = kyubi_wal::framed_len(&sealed);
        if bytes > batch.max_bytes {
            return Err(format!(
                "one of its records is {bytes} bytes sealed, more than the documents log takes at once ({})",
                batch.max_bytes
            ));
        }
    }
    Ok(())
}

/// `records` in order, cut into appends the log takes: at most its records and bytes each.
fn batches(
    batch: &BatchPolicy,
    records: Vec<DocumentRecord>,
) -> Result<Vec<Vec<DocumentRecord>>, String> {
    fits(batch, &records)?;
    let mut out: Vec<Vec<DocumentRecord>> = Vec::new();
    let mut bytes = 0;
    for record in records {
        let sealed = Record::of(&record).map_err(|e| format!("a record is not valid: {e}"))?;
        let framed = kyubi_wal::framed_len(&sealed);
        match out.last_mut() {
            Some(last) if last.len() < batch.max_records && bytes + framed <= batch.max_bytes => {
                bytes += framed;
                last.push(record);
            }
            _ => {
                bytes = framed;
                out.push(vec![record]);
            }
        }
    }
    Ok(out)
}

/// Seal a few records in one append (a person's decision): its reason when it cannot be.
async fn seal_all(wal: &mut WalWriter<Sealing>, records: &[DocumentRecord]) -> Result<(), String> {
    let records = records
        .iter()
        .map(Record::of)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("a record is not valid: {e}"))?;
    wal.append(records).await.map_err(|e| e.to_string())?;
    // A person's decision and what it declares are rare: recorded at once, so every reader in
    // another process sees them, not after the next nine decisions.
    wal.record_acked_head().await.map_err(|e| e.to_string())
}

#[cfg(test)]
mod attach_tests {
    use super::*;
    use kyubi_documents::store::StoreError;

    #[test]
    fn a_file_keeps_its_own_type_from_its_name_and_an_unlisted_ending_has_none() {
        let table = Settings::shipped().unwrap().attach_media().unwrap();
        let of = |name: &str| kyubi_documents::settings::attach_media_type(name, &table);
        assert_eq!(of("levels.csv"), Some("text/csv"));
        assert_eq!(of("LEVELS.CSV"), Some("text/csv"));
        assert_eq!(of("notes.md"), Some("text/markdown"));
        assert_eq!(of("notes.markdown"), Some("text/markdown"));
        assert_eq!(of("pumps.txt"), Some("text/plain"));
        assert_eq!(of("shift.log"), Some("text/plain"));
        assert_eq!(of("plan.svg"), None);
        assert_eq!(of("plant.xml"), None);
        assert_eq!(of("noending"), None);
    }

    #[test]
    fn a_disk_that_fails_is_told_apart_from_a_file_over_the_limit() {
        let disk = attach_error(StoreError::Disk("the read failed".into()));
        assert_eq!(disk, api::Error::Refused(api::Reason::DocumentStoreDisk));
        assert_eq!(attach_error(StoreError::Budget), api::Error::Budget);
        assert_ne!(disk, api::Error::Budget);
        assert!(
            api::Reason::DocumentStoreDisk.to_string().contains("disk"),
            "plain words name the disk"
        );
        assert_eq!(
            attach_error(StoreError::Missing("v".into())),
            api::Error::NotFound
        );
        assert_eq!(
            attach_error(StoreError::Damaged("v".into())),
            api::Error::Unavailable
        );
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod queue_policy_tests {
    use super::*;
    #[test]
    fn non_default_seal_queue_backpressures_at_the_declared_bound_and_keeps_order() {
        let mut settings = Settings::shipped().unwrap();
        settings.seal_queue = std::num::NonZeroUsize::new(2).unwrap();
        let (send, receive) = seal_channel(&settings);
        let event = |n| {
            let (done, _reply) = mpsc::sync_channel(1);
            (
                vec![DocumentRecord::DocumentDecision {
                    version: "11".repeat(32),
                    confirmed: true,
                    by: "fixture".into(),
                    at_ms: n,
                    findings: 0,
                }],
                done,
            )
        };
        send.try_send(event(1)).unwrap();
        send.try_send(event(2)).unwrap();
        assert!(matches!(
            send.try_send(event(3)),
            Err(mpsc::TrySendError::Full(_))
        ));
        for n in [1, 2] {
            let (records, _) = receive.recv().unwrap();
            assert!(matches!(
                records.as_slice(),
                [DocumentRecord::DocumentDecision { at_ms, .. }] if *at_ms == n
            ));
        }
        send.try_send(event(3)).unwrap();
        drop(receive);
        assert!(matches!(
            send.try_send(event(4)),
            Err(mpsc::TrySendError::Disconnected(_))
        ));
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod batches_tests {
    use super::*;
    #[test]
    fn many_records_are_cut_into_appends_within_the_logs_limits_and_stay_in_order() {
        let records: Vec<_> = (0..8)
            .map(|n| DocumentRecord::DocumentDecision {
                version: "11".repeat(32),
                confirmed: true,
                by: "fixture".into(),
                at_ms: n,
                findings: 0,
            })
            .collect();
        let one = kyubi_wal::framed_len(&Record::of(&records[0]).unwrap());
        let policy = |max_records, max_bytes| BatchPolicy {
            max_records,
            max_bytes,
            max_wait: Duration::ZERO,
        };
        let sizes = |cut: &[Vec<DocumentRecord>]| cut.iter().map(Vec::len).collect::<Vec<_>>();
        let by_count = batches(&policy(3, 100 * one), records.clone()).unwrap();
        assert_eq!(sizes(&by_count), [3, 3, 2]);
        assert_eq!(by_count.concat(), records);
        let by_bytes = batches(&policy(100, 2 * one), records.clone()).unwrap();
        assert_eq!(sizes(&by_bytes), [2, 2, 2, 2]);
        assert_eq!(by_bytes.concat(), records);
        // One that the log can never take is refused before anything is sealed.
        assert!(batches(&policy(100, one - 1), records).is_err());
        assert!(batches(&policy(3, one), Vec::new()).unwrap().is_empty());
    }
}

#[cfg(test)]
#[path = "front_door_document_scan_tests.rs"]
mod scan_tests;
