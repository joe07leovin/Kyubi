//! The reader: serves rows of a log, never beyond its durable head, without
//! the writer's lock (ADR 0003).
//!
//! A reader has one of two sources for the durable head:
//!
//! - **Live** ([`WalWriter::reader`](crate::WalWriter::reader)): in the
//!   writer's process. The writer publishes its state through a watch
//!   channel after each successful sync, so a batch is visible only once it
//!   is durable.
//! - **Detached** ([`WalReader::open_detached`]): any other process. It
//!   verifies the directory once on open, then serves only up to the head in
//!   `ACKED`, re-reading `ACKED` (and picking up new segments) on each call.
//!
//! Every row goes through the verified read path (`read::visit`): CRC,
//! hash through `Envelope::from_parts`, and chain links. Damage returns an
//! error and raises an alarm; a row is never skipped.

use std::fmt;
use std::io;
use std::ops::Range;
use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use kyubi_core::{
    BoxStream, ChainHead, Envelope, Limit, LogId, LogReplay, LogStoreError, ReadError, RowReader,
    SeqId,
};
use tokio::sync::watch;

use crate::acked::{ACKED_LEN, AckedHead};
use crate::config::WalConfig;
use crate::error::WalError;
use crate::file_read::{self, FileReadError};
use crate::header::{SEGMENT_HEADER_LEN, SegmentHeader};
use crate::names::{ACKED_FILE, parse_segment_file_name};
use crate::read::{self, AlarmTarget, ReplayStream};
use crate::recovery::{IndexEntry, OpenError, SegmentInfo, open_read_only};
use crate::storage::Storage;
use crate::writer::Published;

/// Reads one log. Cheap to clone; `Send + Sync`; takes no lock.
#[derive(Clone)]
pub struct WalReader {
    inner: Arc<Inner>,
}

struct Inner {
    config: WalConfig,
    source: Source,
}

enum Source {
    Live(watch::Receiver<Published>),
    Detached(Mutex<Published>),
}

impl fmt::Debug for WalReader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = match self.inner.source {
            Source::Live(_) => "live",
            Source::Detached(_) => "detached",
        };
        f.debug_struct("WalReader")
            .field("log", &self.inner.config.log)
            .field("source", &kind)
            .finish()
    }
}

impl WalReader {
    pub(crate) fn live(config: &WalConfig, published: watch::Receiver<Published>) -> Self {
        Self {
            inner: Arc::new(Inner {
                config: config.clone(),
                source: Source::Live(published),
            }),
        }
    }

    /// Opens `config`'s directory for reading from another process: verifies
    /// it without the lock and without repairing anything, then serves only
    /// up to the head recorded in `ACKED`.
    pub fn open_detached(config: WalConfig) -> Result<Self, OpenError> {
        let recovered = open_read_only(&config)?.recovered;
        Ok(Self::from_detached(config, recovered))
    }

    /// Verify a complete import-mode replica before serving its ACKED range.
    /// Unlike a live detached read, incomplete tails and missing ACKED are errors.
    /// No files are repaired, truncated or quarantined.
    pub fn open_replica(config: WalConfig) -> Result<Self, OpenError> {
        let recovered = crate::recovery::open_replica_read_only(&config)?.recovered;
        Ok(Self::from_detached(config, recovered))
    }

    fn from_detached(config: WalConfig, recovered: crate::Recovered) -> Self {
        let published = Published {
            segment_bytes: recovered
                .segments
                .iter()
                .try_fold(0u64, |total, segment| total.checked_add(segment.len)),
            head: None,
            index: crate::writer::open_index(recovered.index, recovered.segments.len()),
            segments: crate::frozen::Frozen::from_vec(recovered.segments, 1),
            acked: None,
        };
        Self {
            inner: Arc::new(Inner {
                config,
                source: Source::Detached(Mutex::new(published)),
            }),
        }
    }

    /// The log this reader serves.
    pub fn log(&self) -> &LogId {
        &self.inner.config.log
    }

    /// What may be served now: the durable state.
    fn snapshot(&self) -> Result<Published, ReadError> {
        match &self.inner.source {
            Source::Live(rx) => Ok(rx.borrow().clone()),
            Source::Detached(state) => {
                let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
                refresh(&self.inner.config, &mut state)?;
                Ok(state.clone())
            }
        }
    }

    /// Configured directory; consumers must not substitute the system volume.
    pub fn directory(&self) -> &std::path::Path {
        &self.inner.config.dir
    }
    /// Logical synced segment bytes from live published metadata, without disk I/O.
    pub fn live_segment_bytes(&self) -> Option<u64> {
        match &self.inner.source {
            Source::Live(rx) => rx.borrow().segment_bytes,
            Source::Detached(_) => None,
        }
    }

    /// The durable head (id and hash): the last record a read may return.
    /// For a detached reader, the head in `ACKED`.
    pub fn durable_head(&self) -> Result<Option<ChainHead>, ReadError> {
        Ok(self.snapshot()?.head)
    }

    /// The head recorded in `ACKED`, which survives any recovery. Never
    /// ahead of the durable head; may lag it by the unprotected window.
    pub fn acked_head(&self) -> Result<Option<ChainHead>, ReadError> {
        Ok(self.snapshot()?.acked)
    }

    /// Sequence ranges of immutable segments visible to this reader.
    ///
    /// The start is inclusive and the end is the next segment's first
    /// sequence. Wait for the successor to be visible at the durable head
    /// before handing out a range. The current segment is never eligible.
    pub fn sealed_ranges(&self) -> Result<Vec<Range<SeqId>>, ReadError> {
        let snapshot = self.snapshot()?;
        let Some(head) = snapshot.head else {
            return Ok(Vec::new());
        };
        if snapshot.segments.is_empty() {
            return Ok(Vec::new());
        }
        let successors = snapshot.segments.iter().skip(1);
        Ok(snapshot
            .segments
            .iter()
            .zip(successors)
            .take_while(|(_, next)| next.first_id <= head.id())
            .map(|(segment, next)| segment.first_id..next.first_id)
            .collect())
    }

    /// Up to `limit` rows with ids strictly after `since` (from the first
    /// row for `None`), in order, never beyond the durable head. Blocking.
    pub fn rows_since_blocking(
        &self,
        since: Option<SeqId>,
        limit: Limit,
    ) -> Result<Vec<Envelope>, ReadError> {
        let limit = limit.get() as usize;
        let mut rows = Vec::new();
        self.visit_since_blocking(since, |envelope| {
            rows.push(envelope);
            rows.len() < limit
        })?;
        Ok(rows)
    }

    /// Visits verified rows after `since` from one durable snapshot, in order.
    /// Return false to stop. The reader does not accumulate the visited rows.
    pub fn visit_since_blocking(
        &self,
        since: Option<SeqId>,
        mut visit: impl FnMut(Envelope) -> bool,
    ) -> Result<(), ReadError> {
        let snapshot = self.snapshot()?;
        let from = match since {
            None => SeqId::FIRST,
            Some(since) => match since.next() {
                Ok(next) => next,
                Err(_) => return Ok(()),
            },
        };
        let config = &self.inner.config;
        // Opened after the chain is verified; a record that does not open stops the read.
        let mut refused = None;
        let mut opening = |envelope: Envelope| match &config.cipher {
            None => visit(envelope),
            Some(cipher) => match cipher
                .decrypt(&config.log, envelope.record())
                .and_then(|record| crate::compression::opened_record(&record))
            {
                Ok(record) => visit(envelope.opened(record)),
                Err(reason) => {
                    refused = Some(reason);
                    false
                }
            },
        };
        let visited = read::visit_with_policy(
            config.storage.as_ref(),
            &snapshot,
            from,
            &mut opening,
            config.read_policy,
            &config.owners,
        );
        if let Some(reason) = refused {
            return Err(ReadError::Storage(Box::new(WalError::Cipher(reason))));
        }
        match visited {
            Ok(()) => Ok(()),
            Err(failure) => {
                read::raise(&failure, &config.log, config.alarms.as_ref(), &config.clock);
                Err(failure.into_read_error())
            }
        }
    }
}

/// Brings a detached reader's state up to the current `ACKED`: its head,
/// segments created since, and the current length of known segments.
fn refresh(config: &WalConfig, state: &mut Published) -> Result<(), ReadError> {
    let storage = config.storage.as_ref();
    let acked = read_acked(storage, config)?;
    let Some(acked) = acked else {
        state.head = None;
        state.acked = None;
        return Ok(());
    };
    let head = acked.head();
    let known_last = state.segments.last().map(|s| s.first_id);
    let names = storage
        .list_dir(&config.dir)
        .map_err(|e| io_error(&config.dir, e))?;
    let mut new: Vec<SeqId> = names
        .iter()
        .filter_map(|n| parse_segment_file_name(n))
        .filter(|id| known_last.is_none_or(|last| *id > last))
        .collect();
    new.sort();
    // The last known segment may have grown since.
    if let Some(last) = state.segments.last_mut() {
        last.len = file_size(storage, &last.path)?;
    }
    for first_id in new {
        let path = config.dir.join(crate::names::segment_file_name(first_id));
        let file = storage.open_read(&path).map_err(|e| io_error(&path, e))?;
        let mut bytes = [0u8; SEGMENT_HEADER_LEN];
        file.read_exact_at(&mut bytes, 0)
            .map_err(|e| io_error(&path, e))?;
        // Checked again by the read path; here only to index the segment.
        SegmentHeader::decode(&bytes).map_err(|e| {
            ReadError::Storage(Box::new(WalError::Damaged {
                segment: first_id,
                offset: 0,
                reason: e.to_string(),
            }))
        })?;
        let index = state.segments.len();
        // The segment before this one is closed: frozen with its index entries.
        state.index.freeze_before(index);
        state.segments.push(SegmentInfo {
            first_id,
            path: path.clone(),
            len: file_size(storage, &path)?,
            last_id: None,
        });
        state.index.push(IndexEntry {
            id: first_id,
            segment: index,
            offset: SEGMENT_HEADER_LEN as u64,
        });
        state.segments.freeze_all_but(1);
    }
    state.head = Some(head);
    state.acked = Some(head);
    Ok(())
}

fn read_acked(storage: &dyn Storage, config: &WalConfig) -> Result<Option<AckedHead>, ReadError> {
    let path = config.dir.join(ACKED_FILE);
    let bytes = match file_read::metadata(storage, &path, ACKED_LEN, "acknowledged head") {
        Ok(bytes) => bytes,
        Err(FileReadError::Io(error)) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(None);
        }
        Err(FileReadError::Io(error)) => return Err(io_error(&path, error)),
        Err(FileReadError::Format { error, .. }) => {
            return Err(ReadError::Storage(Box::new(WalError::Damaged {
                segment: SeqId::FIRST,
                offset: 0,
                reason: format!("unreadable ACKED: {error}"),
            })));
        }
    };
    let acked = AckedHead::decode(&bytes).map_err(|e| {
        ReadError::Storage(Box::new(WalError::Damaged {
            segment: SeqId::FIRST,
            offset: 0,
            reason: format!("unreadable ACKED: {e}"),
        }))
    })?;
    if acked.log_fingerprint != config.log.genesis() {
        return Err(ReadError::Storage(Box::new(WalError::Damaged {
            segment: SeqId::FIRST,
            offset: 0,
            reason: "ACKED belongs to another log".into(),
        })));
    }
    Ok(Some(acked))
}

fn file_size(storage: &dyn Storage, path: &std::path::Path) -> Result<u64, ReadError> {
    storage
        .open_read(path)
        .and_then(|f| f.size())
        .map_err(|e| io_error(path, e))
}

fn io_error(path: &std::path::Path, source: io::Error) -> ReadError {
    ReadError::Storage(Box::new(WalError::Read {
        path: path.to_path_buf(),
        source,
    }))
}

#[async_trait]
impl RowReader for WalReader {
    async fn rows_since(
        &self,
        since: Option<SeqId>,
        limit: Limit,
    ) -> Result<Vec<Envelope>, ReadError> {
        let reader = self.clone();
        tokio::task::spawn_blocking(move || reader.rows_since_blocking(since, limit))
            .await
            .map_err(|e| ReadError::Storage(Box::new(WalError::Worker(e.to_string()))))?
    }

    /// The durable head, for the "head with every response" rule (M4).
    async fn head(&self) -> Result<Option<ChainHead>, ReadError> {
        let reader = self.clone();
        tokio::task::spawn_blocking(move || reader.durable_head())
            .await
            .map_err(|e| ReadError::Storage(Box::new(WalError::Worker(e.to_string()))))?
    }
}

impl LogReplay for WalReader {
    fn log(&self) -> &LogId {
        &self.inner.config.log
    }

    fn replay(&self, from: SeqId) -> BoxStream<'_, Result<Envelope, LogStoreError>> {
        let config = &self.inner.config;
        // A detached snapshot needs I/O to refresh; on failure, replay nothing
        // but the error.
        let snapshot = match self.snapshot() {
            Ok(snapshot) => snapshot,
            Err(e) => {
                let item = Err(LogStoreError::Storage(Box::new(e)));
                return Box::pin(crate::read::Once(Some(item)));
            }
        };
        Box::pin(ReplayStream::new(
            config.storage.clone(),
            snapshot,
            from,
            AlarmTarget {
                log: config.log.clone(),
                alarms: config.alarms.clone(),
                clock: config.clock.clone(),
                policy: config.read_policy,
                owners: config.owners.clone(),
                cipher: config.cipher.clone(),
            },
        ))
    }

    fn head(&self) -> Option<ChainHead> {
        self.durable_head().ok().flatten()
    }
    fn checked_head(&self) -> Result<Option<ChainHead>, kyubi_core::LogStoreError> {
        self.durable_head()
            .map_err(|error| kyubi_core::LogStoreError::Storage(Box::new(error)))
    }
}

impl kyubi_core::LogReplaySource for WalReader {
    fn reader(&self) -> Box<dyn kyubi_core::LogReplay> {
        Box::new(self.clone())
    }
}
