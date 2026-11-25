//! Opening a WAL directory: checks, full verification, repair (ADR 0003).
//!
//! The writer's open runs in this order, and stops at the first failure:
//!
//! 1. **Storage check.** The file system must be trusted with durability,
//!    unless `allow_unsafe_storage` is set.
//! 2. **Lock.** The exclusive lock is taken before anything is written,
//!    deleted or truncated. A second writer is refused.
//! 3. **Manifest.** Created for a new log; otherwise it must name the
//!    configured log and mode.
//! 4. **Scan.** Every segment header, every frame and the whole chain are
//!    verified, read-only; a later open in the same process verifies only what
//!    came after what it already verified (`verified`, audit N11). A torn tail is accepted only at the end of the last
//!    segment, and only up to `max_batch_bytes`; any other damage is fatal.
//! 5. **Acknowledged head.** The recovered log must contain the acknowledged
//!    head stored outside the log, with the same hash.
//! 6. **Repair.** Only now: temporary files are deleted, and a torn tail is
//!    copied to quarantine, then truncated.
//!
//! Damage raises a critical alarm (a quarantined torn tail, a warning one)
//! and is logged. The reader's open ([`open_read_only`]) takes no lock and
//! repairs nothing.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use kyubi_core::{
    Alarm, AlarmKind, AlarmSite, ChainError, ChainFault, ChainHead, Hash32, LogId, RecordRef, SeqId,
};

use crate::acked::{ACKED_LEN, AckedHead};
use crate::config::WalConfig;
use crate::error::SegmentError;
use crate::file_read::{self, FileReadError, FrameCursor};
use crate::format::FormatError;
use crate::frame::FrameRead;
use crate::fs_kind::is_trusted;
use crate::header::{SEGMENT_HEADER_LEN, SegmentHeader};
use crate::manifest::{LogMode, Manifest};
use crate::names::{
    ACKED_FILE, ACKED_TEMP_FILE, LOCK_FILE, MANIFEST_FILE, MANIFEST_TEMP_FILE, QUARANTINE_DIR,
    parse_segment_file_name, parse_temp_segment_file_name, quarantine_file_name,
};
use crate::storage::{LockGuard, Storage};

/// What is wrong with damaged WAL files. Formatted into the alarm's reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CorruptionKind {
    /// Segments exist but the manifest does not.
    MissingManifest,
    /// The manifest cannot be read.
    Manifest(FormatError),
    /// The acknowledged-head file cannot be read.
    AckedHead(FormatError),
    /// The acknowledged-head file belongs to another log.
    ForeignAckedHead,
    /// A segment header cannot be read.
    SegmentHeader(FormatError),
    /// A segment belongs to another log.
    ForeignSegment,
    /// A segment's file name and header disagree on its first id.
    NameMismatch {
        /// First id in the file name.
        named: SeqId,
        /// First id in the header.
        header: SeqId,
    },
    /// A segment does not start where the previous one ended: one is missing.
    SegmentGap {
        /// The id the segment should start at.
        expected: SeqId,
        /// The id it starts at.
        found: SeqId,
    },
    /// A segment header links to a different hash than the chain before it.
    SegmentLink {
        /// The hash the chain ended with.
        expected: Hash32,
        /// The `prev_hash` in the header.
        found: Hash32,
    },
    /// A damaged frame where a torn write is impossible: in a sealed segment,
    /// or a frame that passed its CRC but is not a valid envelope.
    Frame(FormatError),
    /// Legacy diagnostic retained for API compatibility. Current allowance
    /// refusals use OpenError::RecoveryBudget; a smaller budget cannot prove damage.
    TornTailTooLarge {
        /// Unreadable bytes.
        bytes: u64,
        /// Largest torn tail accepted (`max_batch_bytes`).
        max: u64,
    },
}

impl fmt::Display for CorruptionKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingManifest => f.write_str("segments exist but MANIFEST is missing"),
            Self::Manifest(e) => write!(f, "unreadable MANIFEST: {e}"),
            Self::AckedHead(e) => write!(f, "unreadable ACKED: {e}"),
            Self::ForeignAckedHead => f.write_str("ACKED belongs to another log"),
            Self::SegmentHeader(e) => write!(f, "unreadable segment header: {e}"),
            Self::ForeignSegment => f.write_str("segment belongs to another log"),
            Self::NameMismatch { named, header } => {
                write!(
                    f,
                    "segment named for id {named} but its header says {header}"
                )
            }
            Self::SegmentGap { expected, found } => {
                write!(
                    f,
                    "segment starts at {found}, expected {expected}: a segment is missing"
                )
            }
            Self::SegmentLink { expected, found } => write!(
                f,
                "segment header links to {found}, but the chain ended with {expected}"
            ),
            Self::Frame(e) => write!(f, "damaged frame: {e}"),
            Self::TornTailTooLarge { bytes, max } => write!(
                f,
                "{bytes} unreadable bytes at the end of the last segment, more than one batch ({max}): not a torn write"
            ),
        }
    }
}

/// Why a WAL directory could not be opened.
#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    /// Replica publishing must never fall back to a partial or unacknowledged log.
    #[error("replica {} cannot start: {reason}", dir.display())]
    IncompleteReplica {
        /// Replica directory; nothing was repaired.
        dir: PathBuf,
        /// Why a complete acknowledged import could not be opened.
        reason: &'static str,
    },
    /// Recovery needs a larger reviewed allowance; this does not establish corruption.
    #[error("WAL {} recovery tail needs {bytes} bytes, above configured batch allowance {max}; nothing was changed; review the prior writer budget and reopen with a sufficient allowance",dir.display())]
    RecoveryBudget {
        /// WAL directory; all original bytes are retained.
        dir: PathBuf,
        /// Incomplete/unreadable bytes at the last tail.
        bytes: u64,
        /// Current configured batch allowance.
        max: u64,
    },
    /// Another writer holds the lock.
    #[error("WAL {} is locked by another writer", dir.display())]
    Locked {
        /// The WAL directory.
        dir: PathBuf,
    },
    /// The directory is on a file system not trusted with durability.
    #[error(
        "WAL {} is on {filesystem}, which is not trusted with durability; set allow_unsafe_storage to open anyway",
        dir.display()
    )]
    UnsafeStorage {
        /// The WAL directory.
        dir: PathBuf,
        /// The file system type found.
        filesystem: String,
    },
    /// The directory holds another log, or the same log in the other mode.
    #[error("WAL {} holds {} ({:?}), not {} ({:?})", dir.display(), found.log, found.mode, expected.log, expected.mode)]
    ManifestMismatch {
        /// The WAL directory.
        dir: PathBuf,
        /// The configured log and mode.
        expected: Box<Manifest>,
        /// The log and mode in the manifest.
        found: Box<Manifest>,
    },
    /// A read-only open found no WAL to read.
    #[error("{} is not an initialized WAL", dir.display())]
    NotInitialized {
        /// The directory.
        dir: PathBuf,
    },
    /// Files are damaged beyond what recovery may repair. An alarm was raised.
    #[error("corrupt WAL {} at {}: {kind}", dir.display(), site(*segment, *offset))]
    Corrupt {
        /// The WAL directory.
        dir: PathBuf,
        /// The segment (by first id), if the damage is in one.
        segment: Option<SeqId>,
        /// Byte offset within the segment.
        offset: u64,
        /// What is wrong.
        kind: Box<CorruptionKind>,
    },
    /// The stored envelopes do not form a valid chain. An alarm was raised.
    #[error("broken chain in WAL {}", dir.display())]
    Chain {
        /// The WAL directory.
        dir: PathBuf,
        /// Where the chain breaks; `index` counts envelopes from the log's start.
        #[source]
        error: Box<ChainError>,
    },
    /// Recovery would lose the acknowledged head stored outside the log.
    /// Nothing was repaired. An alarm was raised.
    #[error(
        "WAL {} has lost acknowledged data: acknowledged {acknowledged}, recovered head {recovered:?}",
        dir.display()
    )]
    AcknowledgedDataLost {
        /// The WAL directory.
        dir: PathBuf,
        /// The acknowledged id.
        acknowledged: SeqId,
        /// The head recovery could establish.
        recovered: Option<SeqId>,
    },
    /// A file operation failed.
    #[error("{op} {}: {source}", path.display())]
    Io {
        /// What failed.
        op: &'static str,
        /// The file or directory.
        path: PathBuf,
        /// The cause.
        #[source]
        source: io::Error,
    },
    /// Writing during recovery (manifest, quarantine, truncation) failed.
    #[error("recovery write failed")]
    Repair(#[from] SegmentError),
}

fn site(segment: Option<SeqId>, offset: u64) -> String {
    match segment {
        Some(s) => format!("segment {s} offset {offset}"),
        None => "directory".into(),
    }
}

/// One segment as found on open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SegmentInfo {
    /// Its first id (also its name).
    pub first_id: SeqId,
    /// Its path.
    pub path: PathBuf,
    /// Its valid length in bytes, header included, after any repair.
    pub len: u64,
    /// The last id it holds, if any.
    pub last_id: Option<SeqId>,
}

/// One entry of the sparse index: where an envelope starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IndexEntry {
    /// The envelope's id.
    pub id: SeqId,
    /// Position of its segment in [`Recovered::segments`].
    pub segment: usize,
    /// Byte offset of its frame within the segment.
    pub offset: u64,
}

/// Where envelopes start, for the first frame of every segment and then
/// every `index_stride` frames. Readers seek to the nearest entry and scan.
/// A reader's copy shares the entries of closed segments (audit N09): copying it does not
/// grow with the retained history.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SparseIndex {
    entries: crate::frozen::Frozen<IndexEntry>,
}

impl SparseIndex {
    pub(crate) fn push(&mut self, entry: IndexEntry) {
        self.entries.push(entry);
    }

    /// Freeze the entries of every segment before `segment` (those segments are closed).
    pub(crate) fn freeze_before(&mut self, segment: usize) {
        let (_, tail) = self.entries.parts();
        let open = tail.iter().filter(|e| e.segment >= segment).count();
        self.entries.freeze_all_but(open);
    }

    /// The last entry at or before `id`, if any.
    pub fn locate(&self, id: SeqId) -> Option<IndexEntry> {
        let (sealed, tail) = self.entries.parts();
        let n = tail.partition_point(|e| e.id <= id);
        if let Some(i) = n.checked_sub(1) {
            return Some(tail[i]);
        }
        let n = sealed.partition_point(|e| e.id <= id);
        n.checked_sub(1).map(|i| sealed[i])
    }

    /// All entries, in id order.
    pub fn entries(&self) -> Vec<IndexEntry> {
        self.entries.iter().copied().collect()
    }

    /// The entries of closed segments are shared with `other`.
    pub fn shares_with(&self, other: &Self) -> bool {
        self.entries.shares_with(&other.entries)
    }

    /// How many entries a copy copies (the open segment's).
    pub fn own_len(&self) -> usize {
        self.entries.own_len()
    }
}

/// The verified state of a WAL directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recovered {
    /// The last valid envelope.
    pub head: Option<ChainHead>,
    /// Every segment, in id order.
    pub segments: Vec<SegmentInfo>,
    /// The sparse index.
    pub index: SparseIndex,
    /// Envelopes verified.
    pub records: u64,
    /// The acknowledged head from `ACKED`, verified against the log.
    pub acked: Option<ChainHead>,
}

/// A torn tail moved to quarantine on open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Quarantined {
    /// The quarantine file.
    pub file: PathBuf,
    /// The segment it was cut from.
    pub segment: SeqId,
    /// Where in the segment it started.
    pub offset: u64,
    /// Its length.
    pub bytes: u64,
}

/// What an open found and did. Also written to the startup log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenReport {
    /// The WAL directory.
    pub dir: PathBuf,
    /// The file system type.
    pub filesystem: String,
    /// Whether that file system is trusted with durability.
    pub trusted_storage: bool,
    /// The log.
    pub log: LogId,
    /// Sealing or import.
    pub mode: LogMode,
    /// Time taken to open, verification included.
    pub duration: Duration,
    /// Envelopes verified.
    pub records: u64,
    /// Segments found.
    pub segments: usize,
    /// The recovered head.
    pub head: Option<ChainHead>,
    /// A torn tail moved to quarantine, if any.
    pub quarantined: Option<Quarantined>,
    /// Leftover temporary files deleted.
    pub temp_files_removed: usize,
    /// Envelopes this open verified: all of them, or those after what this process had already
    /// verified of the log (audit N11).
    pub verified: u64,
}

/// A WAL directory opened for writing: locked, verified and repaired.
pub struct OpenedWal {
    config: WalConfig,
    _lock: Box<dyn LockGuard>,
    recovered: Recovered,
    report: OpenReport,
}

impl OpenedWal {
    /// The configuration it was opened with.
    pub fn config(&self) -> &WalConfig {
        &self.config
    }

    /// The verified state.
    pub fn recovered(&self) -> &Recovered {
        &self.recovered
    }

    /// What the open found and did.
    pub fn report(&self) -> &OpenReport {
        &self.report
    }

    pub(crate) fn into_parts(self) -> (WalConfig, Box<dyn LockGuard>, Recovered) {
        (self.config, self._lock, self.recovered)
    }
}

/// A WAL directory opened for reading: verified, not locked, not repaired.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadOnlyWal {
    /// The verified state; a torn tail being written is left out.
    pub recovered: Recovered,
}

/// Opens `config`'s directory for writing. See the module docs for the order.
pub fn open(config: WalConfig) -> Result<OpenedWal, OpenError> {
    let started = Instant::now();
    let dir = config.dir.clone();
    let storage = config.storage.clone();
    let io = |op: &'static str, path: &Path| {
        let path = path.to_path_buf();
        move |source| OpenError::Io { op, path, source }
    };

    // 1. Storage check.
    storage
        .create_dir_all(&dir)
        .map_err(io("create directory", &dir))?;
    let filesystem = storage
        .filesystem(&dir)
        .map_err(io("probe file system", &dir))?;
    let trusted_storage = is_trusted(&filesystem);
    if !trusted_storage {
        if !config.allow_unsafe_storage {
            tracing::error!(dir = %dir.display(), %filesystem, "refusing to open WAL on untrusted storage");
            return Err(OpenError::UnsafeStorage { dir, filesystem });
        }
        tracing::warn!(
            dir = %dir.display(), %filesystem,
            "opening WAL on storage not trusted with durability (allow_unsafe_storage)"
        );
    }

    // 2. Lock, before anything is written, deleted or truncated.
    let lock_path = dir.join(LOCK_FILE);
    let lock = match storage.lock_exclusive(&lock_path) {
        Ok(lock) => lock,
        Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
            return Err(OpenError::Locked { dir });
        }
        Err(e) => return Err(io("lock", &lock_path)(e)),
    };

    // 3. Manifest.
    let names = storage.list_dir(&dir).map_err(io("list", &dir))?;
    let mut segment_names = segments_in(&names);
    let has = |name: &str| names.iter().any(|n| n == name);
    let expected = Manifest {
        log: config.log.clone(),
        mode: config.mode,
    };
    if has(MANIFEST_FILE) {
        check_manifest(&config, &expected)?;
    } else if !segment_names.is_empty() {
        return Err(corrupt(&config, None, 0, CorruptionKind::MissingManifest));
    } else {
        write_new_file(
            &storage,
            &dir,
            MANIFEST_TEMP_FILE,
            MANIFEST_FILE,
            &expected.encode(),
        )?;
    }

    // 4. Scan, read-only.
    let acked = if has(ACKED_FILE) {
        Some(read_acked(&config)?)
    } else {
        None
    };
    segment_names.sort();
    let scan = scan(&config, &segment_names, acked.map(|a| a.id)).map_err(|d| d.raise(&config))?;

    // 5. The acknowledged head must survive recovery, before any repair.
    if let Some(acked) = acked
        && scan.acked_hash != Some(acked.hash)
    {
        let recovered = scan.recovered.head.map(|h| h.id());
        raise(
            &config,
            AlarmKind::AcknowledgedDataLost {
                acknowledged: acked.id,
                recovered,
            },
            AlarmSite::Record(RecordRef {
                log: config.log.clone(),
                seq: acked.id,
            }),
        );
        tracing::error!(
            dir = %dir.display(), acknowledged = %acked.id, ?recovered,
            "WAL would lose acknowledged data; refusing to open"
        );
        return Err(OpenError::AcknowledgedDataLost {
            dir,
            acknowledged: acked.id,
            recovered,
        });
    }

    let mut scan = scan;
    scan.recovered.acked = acked.map(|a| a.head());

    // 6. Repair.
    let temps: Vec<&String> = names
        .iter()
        .filter(|n| {
            parse_temp_segment_file_name(n).is_some()
                || *n == MANIFEST_TEMP_FILE
                || *n == ACKED_TEMP_FILE
        })
        .collect();
    for name in &temps {
        let path = dir.join(name);
        storage.remove_file(&path).map_err(io("remove", &path))?;
    }
    if !temps.is_empty() {
        storage
            .sync_dir(&dir)
            .map_err(|source| SegmentError::Fatal {
                op: crate::error::IoOp::SyncDir,
                path: dir.clone(),
                source,
            })?;
    }
    let verified = scan.verified;
    let mut recovered = scan.recovered;
    let quarantined = match scan.torn {
        Some(torn) => Some(quarantine(&config, &mut recovered, torn)?),
        None => None,
    };

    let report = OpenReport {
        dir: dir.clone(),
        filesystem,
        trusted_storage,
        log: config.log.clone(),
        mode: config.mode,
        duration: started.elapsed(),
        records: recovered.records,
        segments: recovered.segments.len(),
        head: recovered.head,
        quarantined,
        temp_files_removed: temps.len(),
        verified,
    };
    tracing::info!(
        dir = %report.dir.display(),
        filesystem = %report.filesystem,
        trusted_storage = report.trusted_storage,
        log = %report.log,
        mode = ?report.mode,
        duration_ms = report.duration.as_millis() as u64,
        records = report.records,
        segments = report.segments,
        head = report.head.map(|h| h.id().get()),
        "WAL opened"
    );
    Ok(OpenedWal {
        config,
        _lock: lock,
        recovered,
        report,
    })
}

/// Opens `config`'s directory for reading, alongside a writer: takes no lock,
/// repairs nothing, and leaves out a torn tail the writer may still be writing.
/// Damage is reported as an error; alarms are left to the writer.
pub fn open_read_only(config: &WalConfig) -> Result<ReadOnlyWal, OpenError> {
    read_only(config, false)
}

pub(crate) fn open_replica_read_only(config: &WalConfig) -> Result<ReadOnlyWal, OpenError> {
    if config.mode != LogMode::Import {
        return Err(OpenError::IncompleteReplica {
            dir: config.dir.clone(),
            reason: "import mode required",
        });
    }
    read_only(config, true)
}

fn read_only(config: &WalConfig, replica: bool) -> Result<ReadOnlyWal, OpenError> {
    let dir = &config.dir;
    let names = match config.storage.list_dir(dir) {
        Ok(names) => names,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Err(OpenError::NotInitialized { dir: dir.clone() });
        }
        Err(source) => {
            return Err(OpenError::Io {
                op: "list",
                path: dir.clone(),
                source,
            });
        }
    };
    if !names.iter().any(|n| n == MANIFEST_FILE) {
        return Err(OpenError::NotInitialized { dir: dir.clone() });
    }
    check_manifest(
        config,
        &Manifest {
            log: config.log.clone(),
            mode: config.mode,
        },
    )?;
    let mut segment_names = segments_in(&names);
    segment_names.sort();
    let acked = if names.iter().any(|n| n == ACKED_FILE) {
        Some(read_acked(config)?)
    } else {
        None
    };
    let scan =
        scan(config, &segment_names, acked.map(|a| a.id)).map_err(|d| d.into_error(config))?;
    if let Some(acked) = acked
        && scan.acked_hash != Some(acked.hash)
    {
        return Err(OpenError::AcknowledgedDataLost {
            dir: dir.clone(),
            acknowledged: acked.id,
            recovered: scan.recovered.head.map(|h| h.id()),
        });
    }
    if replica && (acked.is_none() || scan.torn.is_some()) {
        return Err(OpenError::IncompleteReplica {
            dir: config.dir.clone(),
            reason: "ACKED and complete verified segments required; no partial fallback",
        });
    }
    let mut recovered = scan.recovered;
    recovered.acked = acked.map(|a| a.head());
    Ok(ReadOnlyWal { recovered })
}

fn segments_in(names: &[String]) -> Vec<(SeqId, String)> {
    names
        .iter()
        .filter_map(|n| parse_segment_file_name(n).map(|id| (id, n.clone())))
        .collect()
}

fn check_manifest(config: &WalConfig, expected: &Manifest) -> Result<(), OpenError> {
    let path = config.dir.join(MANIFEST_FILE);
    let bytes = file_read::metadata(
        config.storage.as_ref(),
        &path,
        crate::manifest::MAX_MANIFEST_LEN,
        "manifest",
    )
    .map_err(|error| match error {
        FileReadError::Io(source) => OpenError::Io {
            op: "read",
            path: path.clone(),
            source,
        },
        FileReadError::Format { error, .. } => {
            corrupt(config, None, 0, CorruptionKind::Manifest(error))
        }
    })?;
    let found = Manifest::decode(&bytes)
        .map_err(|e| corrupt(config, None, 0, CorruptionKind::Manifest(e)))?;
    if &found != expected {
        tracing::error!(dir = %config.dir.display(), ?found, ?expected, "WAL manifest does not match the configuration");
        return Err(OpenError::ManifestMismatch {
            dir: config.dir.clone(),
            expected: Box::new(expected.clone()),
            found: Box::new(found),
        });
    }
    Ok(())
}

fn read_acked(config: &WalConfig) -> Result<AckedHead, OpenError> {
    let path = config.dir.join(ACKED_FILE);
    let bytes = file_read::metadata(
        config.storage.as_ref(),
        &path,
        ACKED_LEN,
        "acknowledged head",
    )
    .map_err(|error| match error {
        FileReadError::Io(source) => OpenError::Io {
            op: "read",
            path: path.clone(),
            source,
        },
        FileReadError::Format { error, .. } => {
            corrupt(config, None, 0, CorruptionKind::AckedHead(error))
        }
    })?;
    let acked = AckedHead::decode(&bytes)
        .map_err(|e| corrupt(config, None, 0, CorruptionKind::AckedHead(e)))?;
    if acked.log_fingerprint != config.log.genesis() {
        return Err(corrupt(config, None, 0, CorruptionKind::ForeignAckedHead));
    }
    Ok(acked)
}

/// Writes a new file atomically: temporary name, sync, rename, directory sync.
fn write_new_file(
    storage: &std::sync::Arc<dyn Storage>,
    dir: &Path,
    temp: &str,
    name: &str,
    bytes: &[u8],
) -> Result<(), OpenError> {
    use crate::error::IoOp;
    let temp = dir.join(temp);
    let path = dir.join(name);
    let _ = storage.remove_file(&temp);
    let io = |op, path: &Path| {
        let path = path.to_path_buf();
        move |source| SegmentError::Io { op, path, source }
    };
    let fatal = |op, path: &Path| {
        let path = path.to_path_buf();
        move |source| SegmentError::Fatal { op, path, source }
    };
    let mut file = storage.create_new(&temp).map_err(io(IoOp::Create, &temp))?;
    file.write_all_at(bytes, 0)
        .map_err(io(IoOp::Write, &temp))?;
    file.sync_data().map_err(fatal(IoOp::SyncFile, &temp))?;
    storage
        .rename(&temp, &path)
        .map_err(io(IoOp::Rename, &temp))?;
    storage.sync_dir(dir).map_err(fatal(IoOp::SyncDir, dir))?;
    Ok(())
}

struct Torn {
    segment_index: usize,
    offset: u64,
    bytes: Vec<u8>,
}

struct Scan {
    recovered: Recovered,
    torn: Option<Torn>,
    /// Envelopes this scan verified itself.
    verified: u64,
    /// The hash stored at the acknowledged id, if that id was found.
    acked_hash: Option<Hash32>,
}

/// Damage found by a scan; the writer raises an alarm for it.
enum Damage {
    Corrupt {
        segment: Option<SeqId>,
        offset: u64,
        kind: CorruptionKind,
    },
    Chain(ChainError),
    Io(Box<OpenError>),
}

impl Damage {
    fn into_error(self, config: &WalConfig) -> OpenError {
        match self {
            Damage::Corrupt {
                segment,
                offset,
                kind,
            } => OpenError::Corrupt {
                dir: config.dir.clone(),
                segment,
                offset,
                kind: Box::new(kind),
            },
            Damage::Chain(error) => OpenError::Chain {
                dir: config.dir.clone(),
                error: Box::new(error),
            },
            Damage::Io(e) => *e,
        }
    }

    fn raise(self, config: &WalConfig) -> OpenError {
        match &self {
            Damage::Corrupt {
                segment,
                offset,
                kind,
            } => {
                raise_corruption(config, *segment, *offset, kind);
            }
            Damage::Chain(error) => {
                tracing::error!(dir = %config.dir.display(), %error, ?error, "WAL chain is broken");
                raise(
                    config,
                    AlarmKind::ChainBroken {
                        fault: error.fault.clone(),
                    },
                    AlarmSite::Record(RecordRef {
                        log: config.log.clone(),
                        seq: error.id,
                    }),
                );
            }
            Damage::Io(_) => {}
        }
        self.into_error(config)
    }
}

fn raise(config: &WalConfig, kind: AlarmKind, location: AlarmSite) {
    config.alarms.raise(Alarm {
        kind,
        location,
        raised_at: (config.clock)(),
    });
}

fn raise_corruption(
    config: &WalConfig,
    segment: Option<SeqId>,
    offset: u64,
    kind: &CorruptionKind,
) {
    tracing::error!(dir = %config.dir.display(), segment = ?segment.map(SeqId::get), offset, reason = %kind, "WAL is corrupt");
    raise(
        config,
        AlarmKind::Corruption {
            reason: kind.to_string(),
        },
        AlarmSite::Bytes {
            log: config.log.clone(),
            segment: segment.unwrap_or(SeqId::FIRST),
            offset,
        },
    );
}

/// Builds a corruption error for damage outside the segments, raising its alarm.
fn corrupt(
    config: &WalConfig,
    segment: Option<SeqId>,
    offset: u64,
    kind: CorruptionKind,
) -> OpenError {
    Damage::Corrupt {
        segment,
        offset,
        kind,
    }
    .raise(config)
}

/// Verifies every segment, read-only.
fn scan(
    config: &WalConfig,
    segments: &[(SeqId, String)],
    acked_id: Option<SeqId>,
) -> Result<Scan, Damage> {
    let log = &config.log;
    let mut next_id = Some(SeqId::FIRST);
    let mut prev_hash = log.genesis();
    let mut head: Option<ChainHead> = None;
    let mut records: u64 = 0;
    let mut infos = Vec::with_capacity(segments.len());
    let mut index = SparseIndex::default();
    let mut torn = None;
    let mut acked_hash = None;
    let stride = config.index_stride as u64;
    // What this process already verified of this log: go on after it (audit N11).
    let resumed = crate::verified::start(config, segments, acked_id);
    if let Some(prefix) = &resumed {
        next_id = prefix.head.id().next().ok();
        prev_hash = *prefix.head.hash();
        head = Some(prefix.head);
        records = prefix.records;
        infos = prefix.segments[..prefix.segments.len() - 1].to_vec();
        index = prefix.index.clone();
        acked_hash = prefix
            .acked
            .filter(|(id, _)| Some(*id) == acked_id)
            .map(|(_, hash)| hash);
    }
    let resume_at = resumed.as_ref().map(|p| p.segments.len() - 1);
    let mut last_frames = 0;

    for (segment_index, (named, name)) in segments.iter().enumerate() {
        if resume_at.is_some_and(|at| segment_index < at) {
            continue;
        }
        let resuming = resumed
            .as_ref()
            .filter(|_| resume_at == Some(segment_index))
            .and_then(|p| p.segments.last());
        let is_last = segment_index + 1 == segments.len();
        let path = config.dir.join(name);
        let corrupt = |offset: u64, kind| Damage::Corrupt {
            segment: Some(*named),
            offset,
            kind,
        };
        let io = |source| {
            Damage::Io(Box::new(OpenError::Io {
                op: "read",
                path: path.clone(),
                source,
            }))
        };
        let file = config.storage.open_read(&path).map_err(io)?;
        let size = file.size().map_err(io)?;
        // A segment taken up part way was checked when it was verified.
        if resuming.is_none() {
            let buf = file_read::read_range(
                file.as_ref(),
                0,
                size.min(SEGMENT_HEADER_LEN as u64) as usize,
            )
            .map_err(io)?;
            let header = SegmentHeader::decode(&buf)
                .map_err(|e| corrupt(0, CorruptionKind::SegmentHeader(e)))?;
            if !header.belongs_to(log) {
                return Err(corrupt(0, CorruptionKind::ForeignSegment));
            }
            if header.first_id != *named {
                return Err(corrupt(
                    0,
                    CorruptionKind::NameMismatch {
                        named: *named,
                        header: header.first_id,
                    },
                ));
            }
            let expected_first = next_id.ok_or_else(|| {
                Damage::Chain(ChainError {
                    index: records as usize,
                    id: header.first_id,
                    fault: ChainFault::SeqOverflow {
                        last: head.map_or(SeqId::FIRST, |h| h.id()),
                    },
                })
            })?;
            if header.first_id != expected_first {
                return Err(corrupt(
                    0,
                    CorruptionKind::SegmentGap {
                        expected: expected_first,
                        found: header.first_id,
                    },
                ));
            }
            if header.prev_hash != prev_hash {
                return Err(corrupt(
                    0,
                    CorruptionKind::SegmentLink {
                        expected: prev_hash,
                        found: header.prev_hash,
                    },
                ));
            }

            drop(buf);
        }
        let begin = resuming.map_or(SEGMENT_HEADER_LEN as u64, |kept| kept.len);
        let mut cursor = FrameCursor::new(
            file,
            begin,
            size,
            config.read_policy.reader_chunk_bytes.get(),
            config.owners.clone(),
        );
        let mut offset = begin;
        let mut last_id = resuming.and_then(|kept| kept.last_id);
        let mut frames_in_segment: u64 = resumed
            .as_ref()
            .filter(|_| resuming.is_some())
            .map_or(0, |p| p.frames_in_last);
        loop {
            let mut cut = None;
            let frame = match cursor.next_frame() {
                Ok(None) => break,
                Ok(Some((at, frame))) => {
                    debug_assert_eq!(at, offset);
                    Ok(frame)
                }
                Err(FileReadError::Io(source)) => return Err(io(source)),
                Err(FileReadError::Format { offset: at, error }) => {
                    debug_assert_eq!(at, offset);
                    Err(error)
                }
            };
            let damaged = match frame {
                Ok(FrameRead::Complete { envelope, len }) => {
                    let fail = |fault| {
                        Damage::Chain(ChainError {
                            index: records as usize,
                            id: envelope.id(),
                            fault,
                        })
                    };
                    let expected = next_id.ok_or_else(|| {
                        fail(ChainFault::SeqOverflow {
                            last: head.map_or(SeqId::FIRST, |h| h.id()),
                        })
                    })?;
                    if envelope.id() != expected {
                        return Err(fail(ChainFault::UnexpectedId {
                            expected,
                            found: envelope.id(),
                        }));
                    }
                    if *envelope.prev_hash() != prev_hash {
                        return Err(fail(ChainFault::BrokenLink {
                            expected: prev_hash,
                            found: *envelope.prev_hash(),
                        }));
                    }
                    if frames_in_segment.is_multiple_of(stride) {
                        index.entries.push(IndexEntry {
                            id: envelope.id(),
                            segment: segment_index,
                            offset,
                        });
                    }
                    if Some(envelope.id()) == acked_id {
                        acked_hash = Some(*envelope.hash());
                    }
                    let reached = ChainHead::of(&envelope);
                    prev_hash = *reached.hash();
                    next_id = reached.id().next().ok();
                    head = Some(reached);
                    last_id = Some(reached.id());
                    records += 1;
                    frames_in_segment += 1;
                    offset += len as u64;
                    continue;
                }
                Ok(FrameRead::Incomplete { .. }) => None,
                Err(e @ FormatError::Envelope(_)) => Some(e),
                Err(e) if is_last => {
                    cut = Some(e);
                    None
                }
                Err(e) => Some(e),
            };
            if let Some(e) = damaged {
                return Err(corrupt(offset, CorruptionKind::Frame(e)));
            }
            if !is_last {
                // A sealed segment ends exactly at a frame boundary.
                return Err(corrupt(
                    offset,
                    CorruptionKind::Frame(FormatError::Truncated {
                        what: "frame",
                        needed: crate::frame::FRAME_HEADER_LEN,
                        available: usize::try_from(size - offset).unwrap_or(usize::MAX),
                    }),
                ));
            }
            let bytes = size - offset;
            let max = config.max_batch_bytes as u64;
            if bytes > max {
                // The previous writer may have used a larger batch allowance.
                // Refuse without repair or a false corruption alarm.
                tracing::warn!(
                    bytes,
                    max,
                    "WAL recovery allowance exceeded; original files retained"
                );
                return Err(Damage::Io(Box::new(OpenError::RecoveryBudget {
                    dir: config.dir.clone(),
                    bytes,
                    max,
                })));
            }
            let tail = cursor.read_range(offset, bytes as usize).map_err(io)?;
            if let Some(at) = next_id.and_then(|expected| later_whole_frame(&tail, expected)) {
                // Later batches were synced after this frame: damage, not a torn write.
                return Err(corrupt(
                    offset,
                    CorruptionKind::Frame(cut.unwrap_or(FormatError::Truncated {
                        what: "frame",
                        needed: crate::frame::FRAME_HEADER_LEN,
                        available: at,
                    })),
                ));
            }
            torn = Some(Torn {
                segment_index,
                offset,
                bytes: tail,
            });
            break;
        }
        infos.push(SegmentInfo {
            first_id: *named,
            path,
            len: offset,
            last_id,
        });
        last_frames = frames_in_segment;
    }
    if let Some(head) = head {
        crate::verified::keep(
            config,
            crate::verified::Prefix {
                segments: infos.clone(),
                index: index.clone(),
                head,
                records,
                frames_in_last: last_frames,
                acked: acked_id.zip(acked_hash),
            },
        );
    }

    Ok(Scan {
        recovered: Recovered {
            head,
            segments: infos,
            index,
            records,
            acked: None,
        },
        torn,
        acked_hash,
        verified: records - resumed.as_ref().map_or(0, |p| p.records),
    })
}

/// Where in `tail` (past its first byte) a whole frame starts that holds a record after
/// `expected`. A torn write leaves no such frame behind the bad one; finding one means the
/// bad frame was damaged after later records were sealed.
fn later_whole_frame(tail: &[u8], expected: SeqId) -> Option<usize> {
    (1..tail.len())
        .filter(|&at| tail[at..].starts_with(&crate::frame::FRAME_MAGIC))
        .find(|&at| {
            matches!(
                crate::frame::read_frame(&tail[at..]),
                Ok(FrameRead::Complete { envelope, .. }) if envelope.id() > expected
            )
        })
}

/// Copies a torn tail to quarantine, syncs it, then truncates the segment.
fn quarantine(
    config: &WalConfig,
    recovered: &mut Recovered,
    torn: Torn,
) -> Result<Quarantined, OpenError> {
    use crate::error::IoOp;
    let storage = &config.storage;
    let segment = &recovered.segments[torn.segment_index];
    let qdir = config.dir.join(QUARANTINE_DIR);
    let now = (config.clock)();
    let file = qdir.join(quarantine_file_name(now, segment.first_id));
    let io = |op, path: &Path| {
        let path = path.to_path_buf();
        move |source| SegmentError::Io { op, path, source }
    };
    let fatal = |op, path: &Path| {
        let path = path.to_path_buf();
        move |source| SegmentError::Fatal { op, path, source }
    };

    storage
        .create_dir_all(&qdir)
        .map_err(io(IoOp::Create, &qdir))?;
    storage
        .sync_dir(&config.dir)
        .map_err(fatal(IoOp::SyncDir, &config.dir))?;
    #[cfg(windows)]
    let staged = file.with_extension("torn.tmp");
    #[cfg(not(windows))]
    let staged = file.clone();
    // A crash while copying can leave an unpublished Windows staging file.
    // The original torn tail still exists, so only that staging copy is disposable.
    #[cfg(windows)]
    let _ = storage.remove_file(&staged);
    let mut out = storage
        .create_new(&staged)
        .map_err(io(IoOp::Create, &staged))?;
    out.write_all_at(&torn.bytes, 0)
        .map_err(io(IoOp::Write, &file))?;
    out.sync_data().map_err(fatal(IoOp::SyncFile, &file))?;
    #[cfg(windows)]
    {
        drop(out);
        storage
            .rename(&staged, &file)
            .map_err(fatal(IoOp::Rename, &file))?;
    }
    storage
        .sync_dir(&qdir)
        .map_err(fatal(IoOp::SyncDir, &qdir))?;

    // Only once the copy is durable is the segment truncated.
    let mut seg = storage
        .open_rw(&segment.path)
        .map_err(io(IoOp::Create, &segment.path))?;
    seg.set_len(torn.offset)
        .map_err(fatal(IoOp::Truncate, &segment.path))?;
    seg.sync_data()
        .map_err(fatal(IoOp::SyncFile, &segment.path))?;

    let q = Quarantined {
        file,
        segment: segment.first_id,
        offset: torn.offset,
        bytes: torn.bytes.len() as u64,
    };
    tracing::warn!(
        dir = %config.dir.display(), segment = %q.segment, offset = q.offset, bytes = q.bytes,
        file = %q.file.display(), "torn tail moved to quarantine and truncated"
    );
    raise(
        config,
        AlarmKind::TornTailQuarantined {
            bytes: q.bytes,
            file: q.file.display().to_string(),
        },
        AlarmSite::Bytes {
            log: config.log.clone(),
            segment: q.segment,
            offset: q.offset,
        },
    );
    recovered.segments[torn.segment_index].len = torn.offset;
    Ok(q)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: u64, segment: usize, offset: u64) -> IndexEntry {
        IndexEntry {
            id: SeqId::new(id).unwrap(),
            segment,
            offset,
        }
    }

    #[test]
    fn index_locates_the_nearest_entry_at_or_before() {
        let index = SparseIndex {
            entries: crate::frozen::Frozen::from_vec(
                vec![entry(1, 0, 81), entry(5, 0, 500), entry(9, 1, 81)],
                1,
            ),
        };
        let at = |n| index.locate(SeqId::new(n).unwrap());
        assert_eq!(at(1), Some(entry(1, 0, 81)));
        assert_eq!(at(4), Some(entry(1, 0, 81)));
        assert_eq!(at(5), Some(entry(5, 0, 500)));
        assert_eq!(at(100), Some(entry(9, 1, 81)));
        assert_eq!(SparseIndex::default().locate(SeqId::FIRST), None);
    }

    #[test]
    fn corruption_reasons_read_well() {
        let kind = CorruptionKind::TornTailTooLarge { bytes: 10, max: 5 };
        assert!(kind.to_string().contains("not a torn write"));
        let gap = CorruptionKind::SegmentGap {
            expected: SeqId::new(5).unwrap(),
            found: SeqId::new(9).unwrap(),
        };
        assert!(gap.to_string().contains("a segment is missing"));
    }
}
