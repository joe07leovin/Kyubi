//! Test support: a [`Storage`] that injects faults into the real file system.
//!
//! Enabled by the `test-support` feature; never in production builds.

// Test-only module: a poisoned lock in a test should panic loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use std::path::PathBuf;

use kyubi_core::testing::{LogImportFixture, LogStoreFixture, RecordingAlarms};
use kyubi_core::{Alarm, LogId};

use crate::config::WalConfig;
use crate::manifest::LogMode;
use crate::storage::{LockGuard, OsStorage, Storage, StorageFile};
use crate::writer::{Importing, Sealing, WalWriter};

/// A fault to inject. Each fires once, at the next operation of its kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    /// The next write stores only its first `written` bytes, then fails.
    PartialWrite {
        /// Bytes actually written before the failure.
        written: usize,
    },
    /// The next write stores its first `written` bytes, then fails with
    /// `StorageFull` (ENOSPC).
    DiskFull {
        /// Bytes actually written before the failure.
        written: usize,
    },
    /// The next `sync_data` fails (EIO).
    SyncFail,
    /// The next `sync_data` of the file with this name fails (EIO).
    SyncFailFor {
        /// The file's name, e.g. `ACKED.tmp`.
        file: &'static str,
    },
    /// The next `set_len` fails.
    TruncateFail,
    /// The next rename fails.
    RenameFail,
    /// The next directory sync fails.
    DirSyncFail,
    /// The next write stores its first `written` bytes, then the process
    /// stops (see [`hang`]). For crash tests in a child process only.
    HangAfterPartialWrite {
        /// Bytes written before stopping.
        written: usize,
    },
    /// The process stops before renaming a file whose name ends with this.
    HangBeforeRename {
        /// End of the renamed file's name, e.g. `.seg.tmp`.
        from_suffix: &'static str,
    },
    /// The process stops before the next directory sync.
    HangBeforeDirSync,
}

/// Stops this process where it is, for a parent to kill: prints `HANG` on
/// its own line and sleeps forever. Only for crash tests in a child process.
pub fn hang() -> ! {
    use std::io::Write;
    let mut out = std::io::stdout();
    // A leading line break: the test harness may have printed `test name ... ` without one,
    // and the marker must still be a line of its own for the parent.
    let _ = writeln!(
        out,
        "
HANG"
    );
    let _ = out.flush();
    loop {
        std::thread::sleep(Duration::from_secs(3600));
    }
}

/// An operation seen by [`FaultyStorage`], for asserting what was attempted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Op {
    /// `create_new`.
    Create,
    /// `open_rw`.
    Open,
    /// A write of this many bytes.
    Write(usize),
    /// `set_len` to this length.
    SetLen(u64),
    /// `sync_data`.
    Sync,
    /// `rename`.
    Rename,
    /// `remove_file`.
    Remove,
    /// `sync_dir`.
    SyncDir,
    /// `open_read`.
    OpenRead,
    /// `create_dir_all`.
    CreateDir,
    /// `list_dir`.
    List,
    /// `lock_exclusive`.
    Lock,
    /// `filesystem`.
    Filesystem,
}

impl Op {
    /// Whether the operation changes the directory or a file's contents.
    pub fn modifies(&self) -> bool {
        matches!(
            self,
            Op::Create | Op::Write(_) | Op::SetLen(_) | Op::Rename | Op::Remove
        )
    }
}

#[derive(Debug, Default)]
struct Shared {
    faults: Vec<Fault>,
    ops: Vec<Op>,
    filesystem: Option<String>,
    gate: Option<SyncGate>,
    reads: Option<std::collections::BTreeMap<String, usize>>,
}

#[derive(Debug, Default)]
struct GateState {
    paused: bool,
    released: bool,
}

/// Holds the next `sync_data` after its data has been written, until
/// released: the window in which bytes are on disk but not yet durable.
#[derive(Debug, Clone, Default)]
pub struct SyncGate(Arc<(Mutex<GateState>, Condvar)>);

impl SyncGate {
    /// Blocks until a sync is being held. Panics after 10 s.
    pub fn wait_until_paused(&self) {
        let (lock, cvar) = &*self.0;
        let state = lock.lock().unwrap();
        let (state, timeout) = cvar
            .wait_timeout_while(state, Duration::from_secs(10), |s| !s.paused)
            .unwrap();
        assert!(!timeout.timed_out() && state.paused, "no sync was held");
    }

    /// Lets the held sync proceed.
    pub fn release(&self) {
        let (lock, cvar) = &*self.0;
        lock.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .released = true;
        cvar.notify_all();
    }

    /// Releases the gate when dropped, including while a failing test
    /// unwinds, so a held writer never outlives the test.
    pub fn release_on_drop(&self) -> ReleaseOnDrop {
        ReleaseOnDrop(self.clone())
    }

    /// Holds until released, or 30 s at most so a test can never hang.
    fn hold(&self) {
        let (lock, cvar) = &*self.0;
        let mut state = lock.lock().unwrap();
        state.paused = true;
        cvar.notify_all();
        let _released = cvar
            .wait_timeout_while(state, Duration::from_secs(30), |s| !s.released)
            .unwrap();
    }
}

impl Shared {
    fn take(&mut self, matches: impl Fn(&Fault) -> bool) -> Option<Fault> {
        let i = self.faults.iter().position(matches)?;
        Some(self.faults.remove(i))
    }
}

/// The real file system, with faults injected on demand. Clones share state.
#[derive(Debug, Clone, Default)]
pub struct FaultyStorage {
    shared: Arc<Mutex<Shared>>,
}

impl FaultyStorage {
    /// A storage with no faults armed.
    pub fn new() -> Self {
        Self::default()
    }

    /// Arms `fault` for the next operation of its kind.
    pub fn inject(&self, fault: Fault) {
        self.shared.lock().unwrap().faults.push(fault);
    }

    /// Every operation attempted so far, in order.
    pub fn ops(&self) -> Vec<Op> {
        self.shared.lock().unwrap().ops.clone()
    }

    /// Start a fresh per-file maximum positional-read observation (test support only).
    pub fn track_reads(&self) {
        self.shared.lock().unwrap().reads = Some(Default::default());
    }
    /// Largest actual read request for this filename since tracking started.
    pub fn largest_read_for(&self, name: &str) -> Option<usize> {
        self.shared
            .lock()
            .unwrap()
            .reads
            .as_ref()
            .and_then(|reads| reads.get(name))
            .copied()
    }

    /// Holds the next `sync_data` until the returned gate is released.
    /// Pair it with [`SyncGate::release_on_drop`].
    pub fn pause_next_sync(&self) -> SyncGate {
        let gate = SyncGate::default();
        self.shared.lock().unwrap().gate = Some(gate.clone());
        gate
    }

    /// Reports `name` as the file system type instead of probing.
    pub fn set_filesystem(&self, name: impl Into<String>) {
        self.shared.lock().unwrap().filesystem = Some(name.into());
    }

    /// Forgets the operations recorded so far.
    pub fn clear_ops(&self) {
        self.shared.lock().unwrap().ops.clear();
    }

    fn record(&self, op: Op) {
        self.shared.lock().unwrap().ops.push(op);
    }

    fn take(&self, matches: impl Fn(&Fault) -> bool) -> Option<Fault> {
        self.shared.lock().unwrap().take(matches)
    }

    fn wrap(&self, file: Box<dyn StorageFile>, path: &Path) -> Box<dyn StorageFile> {
        Box::new(FaultyFile {
            inner: file,
            storage: self.clone(),
            name: path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
        })
    }
}

fn injected(kind: io::ErrorKind, what: &str) -> io::Error {
    io::Error::new(kind, format!("injected fault: {what}"))
}

impl Storage for FaultyStorage {
    fn create_new(&self, path: &Path) -> io::Result<Box<dyn StorageFile>> {
        self.record(Op::Create);
        Ok(self.wrap(OsStorage.create_new(path)?, path))
    }

    fn open_rw(&self, path: &Path) -> io::Result<Box<dyn StorageFile>> {
        self.record(Op::Open);
        Ok(self.wrap(OsStorage.open_rw(path)?, path))
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.record(Op::Rename);
        let name = from
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if self
            .take(|f| matches!(f, Fault::HangBeforeRename { from_suffix } if name.ends_with(from_suffix)))
            .is_some()
        {
            hang();
        }
        if self.take(|f| *f == Fault::RenameFail).is_some() {
            return Err(injected(io::ErrorKind::Other, "rename"));
        }
        OsStorage.rename(from, to)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        self.record(Op::Remove);
        OsStorage.remove_file(path)
    }

    fn sync_dir(&self, dir: &Path) -> io::Result<()> {
        self.record(Op::SyncDir);
        if self.take(|f| *f == Fault::HangBeforeDirSync).is_some() {
            hang();
        }
        if self.take(|f| *f == Fault::DirSyncFail).is_some() {
            return Err(injected(io::ErrorKind::Other, "directory sync (EIO)"));
        }
        OsStorage.sync_dir(dir)
    }

    fn open_read(&self, path: &Path) -> io::Result<Box<dyn StorageFile>> {
        self.record(Op::OpenRead);
        Ok(self.wrap(OsStorage.open_read(path)?, path))
    }

    fn create_dir_all(&self, dir: &Path) -> io::Result<()> {
        self.record(Op::CreateDir);
        OsStorage.create_dir_all(dir)
    }

    fn list_dir(&self, dir: &Path) -> io::Result<Vec<String>> {
        self.record(Op::List);
        OsStorage.list_dir(dir)
    }

    fn lock_exclusive(&self, path: &Path) -> io::Result<Box<dyn LockGuard>> {
        self.record(Op::Lock);
        OsStorage.lock_exclusive(path)
    }

    fn filesystem(&self, dir: &Path) -> io::Result<String> {
        self.record(Op::Filesystem);
        let fake = self.shared.lock().unwrap().filesystem.clone();
        match fake {
            Some(name) => Ok(name),
            None => OsStorage.filesystem(dir),
        }
    }
}

struct FaultyFile {
    inner: Box<dyn StorageFile>,
    storage: FaultyStorage,
    name: String,
}

impl StorageFile for FaultyFile {
    fn write_all_at(&mut self, buf: &[u8], offset: u64) -> io::Result<()> {
        self.storage.record(Op::Write(buf.len()));
        let fault = self.storage.take(|f| {
            matches!(
                f,
                Fault::PartialWrite { .. }
                    | Fault::DiskFull { .. }
                    | Fault::HangAfterPartialWrite { .. }
            )
        });
        if let Some(Fault::HangAfterPartialWrite { written }) = fault {
            self.inner
                .write_all_at(&buf[..written.min(buf.len())], offset)?;
            hang();
        }
        let (written, error) = match fault {
            Some(Fault::PartialWrite { written }) => {
                (written, injected(io::ErrorKind::Other, "partial write"))
            }
            Some(Fault::DiskFull { written }) => (
                written,
                injected(io::ErrorKind::StorageFull, "disk full (ENOSPC)"),
            ),
            _ => return self.inner.write_all_at(buf, offset),
        };
        self.inner
            .write_all_at(&buf[..written.min(buf.len())], offset)?;
        Err(error)
    }

    fn read_exact_at(&self, buf: &mut [u8], offset: u64) -> io::Result<()> {
        if let Some(reads) = &mut self.storage.shared.lock().unwrap().reads {
            let largest = reads.entry(self.name.clone()).or_default();
            *largest = (*largest).max(buf.len());
        }
        self.inner.read_exact_at(buf, offset)
    }

    fn set_len(&mut self, len: u64) -> io::Result<()> {
        self.storage.record(Op::SetLen(len));
        if self.storage.take(|f| *f == Fault::TruncateFail).is_some() {
            return Err(injected(io::ErrorKind::Other, "truncate"));
        }
        self.inner.set_len(len)
    }

    fn sync_data(&mut self) -> io::Result<()> {
        self.storage.record(Op::Sync);
        let name = self.name.as_str();
        let hit = self.storage.take(|f| match f {
            Fault::SyncFail => true,
            Fault::SyncFailFor { file } => *file == name,
            _ => false,
        });
        let gate = self.storage.shared.lock().unwrap().gate.take();
        if let Some(gate) = gate {
            gate.hold();
        }
        if hit.is_some() {
            return Err(injected(io::ErrorKind::Other, "sync (EIO)"));
        }
        self.inner.sync_data()
    }

    fn size(&self) -> io::Result<u64> {
        self.inner.size()
    }
}

/// Runs `kyubi-core`'s `LogStore` contract against [`WalWriter<Sealing>`]:
/// each store is a fresh WAL directory under `base`, on [`FaultyStorage`].
pub struct WalSealingFixture {
    base: PathBuf,
    next: u32,
    faults: FaultyStorage,
    alarms: RecordingAlarms,
}

impl WalSealingFixture {
    /// A fixture creating WAL directories under `base`.
    pub fn new(base: impl Into<PathBuf>) -> Self {
        let faults = FaultyStorage::new();
        faults.set_filesystem("ext4");
        Self {
            base: base.into(),
            next: 0,
            faults,
            alarms: RecordingAlarms::new(),
        }
    }

    /// Alarms raised by every store this fixture created.
    pub fn alarms(&self) -> &RecordingAlarms {
        &self.alarms
    }
}

impl LogStoreFixture for WalSealingFixture {
    type Store = WalWriter<Sealing>;

    fn empty(&mut self, log: LogId) -> WalWriter<Sealing> {
        self.next += 1;
        let config = WalConfig::builder(
            self.base.join(self.next.to_string()),
            log,
            LogMode::Sealing,
            Arc::new(self.alarms.clone()),
        )
        .storage(Arc::new(self.faults.clone()))
        .plaintext("test fixture")
        .build()
        .unwrap();
        WalWriter::open_blocking(config).unwrap()
    }

    /// The WAL writes a batch with one write, so a failure "after n records"
    /// is a partial write of that batch.
    fn fail_next_append_after(&mut self, _store: &mut WalWriter<Sealing>, records: usize) {
        self.faults.inject(Fault::PartialWrite {
            written: 40 * records,
        });
    }
}

/// Runs `kyubi-core`'s `LogImport` contract against [`WalWriter<Importing>`]:
/// each store is a fresh WAL directory under `base`, on [`FaultyStorage`].
pub struct WalImportFixture {
    base: PathBuf,
    next: u32,
    faults: FaultyStorage,
    alarms: RecordingAlarms,
}

impl WalImportFixture {
    /// A fixture creating WAL directories under `base`.
    pub fn new(base: impl Into<PathBuf>) -> Self {
        let faults = FaultyStorage::new();
        faults.set_filesystem("ext4");
        Self {
            base: base.into(),
            next: 0,
            faults,
            alarms: RecordingAlarms::new(),
        }
    }
}

impl LogImportFixture for WalImportFixture {
    type Store = WalWriter<Importing>;

    fn empty(&mut self, log: LogId) -> WalWriter<Importing> {
        self.next += 1;
        let config = WalConfig::builder(
            self.base.join(self.next.to_string()),
            log,
            LogMode::Import,
            Arc::new(self.alarms.clone()),
        )
        .storage(Arc::new(self.faults.clone()))
        .plaintext("test fixture")
        .build()
        .unwrap();
        WalWriter::open_blocking(config).unwrap()
    }

    /// The new envelopes of a batch are written with one write, so a failure
    /// "after n envelopes" is a partial write of that batch.
    fn fail_next_import_after(&mut self, _store: &mut WalWriter<Importing>, envelopes: usize) {
        self.faults.inject(Fault::PartialWrite {
            written: 40 * envelopes,
        });
    }

    fn alarms(&self) -> Vec<Alarm> {
        self.alarms.alarms()
    }
}

/// Releases a [`SyncGate`] when dropped.
#[derive(Debug)]
pub struct ReleaseOnDrop(SyncGate);

impl Drop for ReleaseOnDrop {
    fn drop(&mut self) {
        self.0.release();
    }
}
