//! The writer: appends batches durably, rolls segments over, keeps the
//! acknowledged head, and stops on any fatal error (ADR 0003).
//!
//! [`WalWriter<Sealing>`] implements the `LogStore` port and
//! [`WalWriter<Importing>`] the `LogImport` port; both share one write path. File I/O is blocking, so the async methods run it on Tokio's
//! blocking pool. The writer owns the directory lock until it is dropped.
//!
//! # The acknowledged head
//!
//! After a successful append, `ACKED` is rewritten once `acked_every_batches`
//! batches or `acked_interval` have passed since it was last written,
//! whichever comes first, on [`WalWriter::tick`], and on
//! [`WalWriter::close`]. It only ever holds a head whose batch has been
//! synced, so it is never ahead of durable data.
//!
//! The interval is measured with the configured clock. If the clock goes
//! backwards, the interval counts as elapsed: `ACKED` is written early,
//! never late.

use std::marker::PhantomData;
use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use kyubi_core::{
    Alarm, AlarmKind, AlarmSite, BoxStream, Chain, ChainHead, Envelope, Hash32, ImportError,
    ImportReceipt, LogId, LogImport, LogReplay, LogStore, LogStoreError, Record, RecordRef, SeqId,
    TimestampMs, plan_import,
};

use crate::acked::write_acked_head;
use crate::config::WalConfig;
use crate::error::{SegmentError, WalError};
use crate::frame::encode_frame;
use crate::header::SEGMENT_HEADER_LEN;
use crate::manifest::LogMode;
use crate::read::{self, AlarmTarget, ReplayStream};
use crate::reader::WalReader;
use crate::recovery::{IndexEntry, OpenError, Recovered, SegmentInfo, SparseIndex, open};
use crate::segment::{Open, Segment};
use crate::storage::{LockGuard, Storage};

use tokio::sync::watch;

/// Marker for a writer in sealing mode (`LogStore`).
#[derive(Debug)]
pub struct Sealing;

/// Marker for a writer in import mode (`LogImport`).
#[derive(Debug)]
pub struct Importing;

/// A writer mode: which log mode it needs.
pub trait Mode: Send + Sync + 'static {
    /// The log mode a directory must have.
    const MODE: LogMode;
}

impl Mode for Sealing {
    const MODE: LogMode = LogMode::Sealing;
}

impl Mode for Importing {
    const MODE: LogMode = LogMode::Import;
}

/// What readers may see: only state that has been synced.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Published {
    /// Checked logical durable segment bytes; unavailable on arithmetic overflow.
    pub segment_bytes: Option<u64>,
    /// The durable head.
    pub head: Option<ChainHead>,
    /// Every segment, with its durable length; a copy shares the closed ones (audit N09).
    pub segments: crate::frozen::Frozen<SegmentInfo>,
    /// The sparse index over durable envelopes; a copy shares the closed segments' entries.
    pub index: SparseIndex,
    /// The head recorded in `ACKED`: never ahead of `head`.
    pub acked: Option<ChainHead>,
}

/// The blocking half of the writer: every file operation happens here.
struct Core {
    config: WalConfig,
    compressor: Option<crate::compression::Compressor>,
    _lock: Box<dyn LockGuard>,
    chain: Chain,
    open: Option<Segment<Open>>,
    frames_in_open: u64,
    published: watch::Sender<Published>,
    poisoned: Option<String>,
    acked: AckedState,
}

struct AckedState {
    written: Option<ChainHead>,
    batches_since: u32,
    last_write: TimestampMs,
}

impl AckedState {
    fn interval_elapsed(&self, now: TimestampMs, interval: std::time::Duration) -> bool {
        let elapsed = i128::from(now.get()) - i128::from(self.last_write.get());
        elapsed < 0 || elapsed >= interval.as_millis() as i128
    }
}

impl Core {
    fn new(
        config: WalConfig,
        lock: Box<dyn LockGuard>,
        recovered: Recovered,
    ) -> Result<Self, WalError> {
        let chain = match recovered.head {
            Some(head) => Chain::resume(config.log.clone(), head),
            None => Chain::new(config.log.clone()),
        };
        let (open, frames_in_open) = match recovered.segments.last() {
            Some(last) => {
                let frames = last
                    .last_id
                    .map_or(0, |id| id.get() - last.first_id.get() + 1);
                (
                    Some(Segment::reopen(&config.storage, &last.path, last.len)?),
                    frames,
                )
            }
            None => (None, 0),
        };
        let compressor = config
            .compression_level
            .map(crate::compression::Compressor::new)
            .transpose()
            .map_err(WalError::Compression)?;
        let now = (config.clock)();
        let acked = recovered.acked;
        let segment_count = recovered.segments.len();
        let published = Published {
            segment_bytes: recovered
                .segments
                .iter()
                .try_fold(0u64, |total, segment| total.checked_add(segment.len)),
            head: recovered.head,
            segments: crate::frozen::Frozen::from_vec(recovered.segments, 1),
            index: open_index(recovered.index, segment_count),
            acked,
        };
        Ok(Self {
            config,
            _lock: lock,
            compressor,
            chain,
            open,
            frames_in_open,
            published: watch::Sender::new(published),
            poisoned: None,
            acked: AckedState {
                written: acked,
                batches_since: 0,
                last_write: now,
            },
        })
    }

    fn storage(&self) -> &Arc<dyn Storage> {
        &self.config.storage
    }

    fn append(&mut self, records: Vec<Record>) -> Result<Vec<Envelope>, LogStoreError> {
        if let Some(reason) = &self.poisoned {
            return Err(storage(WalError::Poisoned {
                reason: reason.clone(),
            }));
        }
        if records.is_empty() {
            return Ok(Vec::new());
        }
        // Storage wrappers supplied by an embedding caller are opened before admission
        // and byte budgeting too; a wrapper cannot hide a malformed or oversized input.
        let records = records
            .into_iter()
            .map(|record| {
                if <crate::compression::Compressed as kyubi_core::RecordKind>::is(&record.kind()) {
                    crate::compression::opened_record(&record)
                        .map_err(|e| storage(WalError::Compression(e)))
                } else {
                    Ok(record)
                }
            })
            .collect::<Result<Vec<_>, _>>()?;
        // Refused before sizing, compression or encryption encodes it, not only at the seal.
        for record in &records {
            record.check()?;
        }
        let max_records = self.config.max_batch_records;
        if records.len() > max_records {
            return Err(storage(WalError::TooManyRecords {
                records: records.len(),
                max: max_records,
            }));
        }

        let bytes = records
            .iter()
            .map(crate::batcher::framed_len)
            .try_fold(0usize, |sum, n| sum.checked_add(n))
            .unwrap_or(usize::MAX);
        if bytes > self.config.max_batch_bytes {
            return Err(storage(WalError::TooManyBytes {
                bytes,
                max: self.config.max_batch_bytes,
            }));
        }
        // Seal on a copy of the chain; it is committed only once durable.
        let mut chain = self.chain.clone();
        let mut envelopes = Vec::with_capacity(records.len());
        for record in records {
            // Admission is checked on the original kind before a storage wrapper can hide it.
            kyubi_core::kinds::belongs(&record.kind(), self.config.log.kind)?;
            kyubi_observation_contract::validate(&record)
                .map_err(|e| storage(WalError::InvalidRecord(e.to_string())))?;
            let compressed = match &mut self.compressor {
                Some(compressor) => compressor
                    .record(&record, self.config.log.kind)
                    .map_err(|e| storage(WalError::Compression(e)))?,
                None => None,
            };
            let (record, plain) = match compressed {
                Some(packed) => (packed, Some(record)),
                None => (record, None),
            };
            // Compress, then encrypt, then seal: the seal still covers the exact stored bytes.
            let record = match &self.config.cipher {
                Some(cipher) => cipher
                    .encrypt(&self.config.log, &record)
                    .map_err(|e| storage(WalError::Cipher(e)))?,
                None => record,
            };
            let envelope = chain.append_at_site(record, self.config.site.as_ref())?;
            envelopes.push(match plain {
                Some(plain) if self.config.cipher.is_none() => envelope.opened(plain),
                _ => envelope,
            });
        }
        self.write_envelopes(&envelopes).map_err(storage)?;
        self.chain = chain;

        self.acked.batches_since += 1;
        if self.acked.batches_since >= self.config.acked_every_batches
            || self
                .acked
                .interval_elapsed((self.config.clock)(), self.config.acked_interval)
        {
            // A failure is logged inside; the batch itself is durable.
            let _ = self.write_acked();
        }
        Ok(envelopes)
    }

    /// Verifies `envelopes` against this log and stores the new ones.
    /// Returns a receipt only once the new head is recorded in `ACKED`.
    fn import(&mut self, envelopes: Vec<Envelope>) -> Result<ImportReceipt, ImportError> {
        if let Some(reason) = &self.poisoned {
            return Err(import_storage(WalError::Poisoned {
                reason: reason.clone(),
            }));
        }
        if envelopes.len() > self.config.max_batch_records {
            return Err(import_storage(WalError::TooManyRecords {
                records: envelopes.len(),
                max: self.config.max_batch_records,
            }));
        }
        let head = self.chain.head();
        let stored = self.stored_hashes(head, &envelopes)?;
        let plan = plan_import(&self.config.log, head, &envelopes, |id| {
            stored
                .iter()
                .find(|(stored_id, _)| *stored_id == id)
                .map(|(_, hash)| *hash)
                .ok_or_else(|| {
                    import_storage(WalError::Worker(format!("stored hash for {id} not read")))
                })
        });
        let plan = match plan {
            Ok(plan) => plan,
            Err(ImportError::Fork {
                log,
                id,
                stored,
                received,
            }) => {
                tracing::error!(
                    dir = %self.config.dir.display(), log = %log, id = %id,
                    stored = %stored, received = %received,
                    "fork: an imported envelope has the id of a stored one but a different hash; batch rejected"
                );
                self.config.alarms.raise(Alarm {
                    kind: AlarmKind::Fork { stored, received },
                    location: AlarmSite::Record(RecordRef {
                        log: log.clone(),
                        seq: id,
                    }),
                    raised_at: (self.config.clock)(),
                });
                return Err(ImportError::Fork {
                    log,
                    id,
                    stored,
                    received,
                });
            }
            Err(e) => {
                tracing::warn!(dir = %self.config.dir.display(), error = %e, "import batch rejected");
                return Err(e);
            }
        };

        let new = &envelopes[plan.already_present..];
        if let Some(last) = new.last() {
            self.write_envelopes(new).map_err(import_storage)?;
            self.chain = Chain::resume(self.config.log.clone(), ChainHead::of(last));
        }
        // The receipt reports the head outside the WAL: record it first.
        self.write_acked().map_err(import_storage)?;
        Ok(plan.receipt(envelopes.len()))
    }

    /// Hashes stored at the ids of `envelopes` at or below `head`, read from
    /// disk. Read only when those ids are consecutive; otherwise
    /// `plan_import` rejects the batch before asking.
    fn stored_hashes(
        &self,
        head: Option<ChainHead>,
        envelopes: &[Envelope],
    ) -> Result<Vec<(SeqId, Hash32)>, ImportError> {
        let Some(head) = head else {
            return Ok(Vec::new());
        };
        let overlap: Vec<SeqId> = envelopes
            .iter()
            .map(Envelope::id)
            .filter(|id| *id <= head.id())
            .collect();
        let (Some(&lo), Some(&hi)) = (overlap.first(), overlap.last()) else {
            return Ok(Vec::new());
        };
        if hi < lo || hi.get() - lo.get() + 1 != overlap.len() as u64 {
            return Ok(Vec::new());
        }
        let snapshot = self.published.borrow().clone();
        let mut out = Vec::with_capacity(overlap.len());
        let result = read::visit_with_policy(
            self.storage().as_ref(),
            &snapshot,
            lo,
            &mut |envelope| {
                let id = envelope.id();
                out.push((id, *envelope.hash()));
                id < hi
            },
            self.config.read_policy,
            &self.config.owners,
        );
        match result {
            Ok(()) => Ok(out),
            Err(failure) => {
                read::raise(
                    &failure,
                    &self.config.log,
                    self.config.alarms.as_ref(),
                    &self.config.clock,
                );
                Err(match failure.into_read_error() {
                    kyubi_core::ReadError::Corrupt(e) => ImportError::Corrupt(e),
                    other => ImportError::Storage(Box::new(other)),
                })
            }
        }
    }

    /// Frames `envelopes`, rolls over if they would not fit, writes them with
    /// one write and one sync, then publishes them. All or nothing.
    fn write_envelopes(&mut self, envelopes: &[Envelope]) -> Result<(), WalError> {
        let mut frames = Vec::new();
        let mut offsets = Vec::with_capacity(envelopes.len());
        for envelope in envelopes {
            offsets.push(frames.len() as u64);
            encode_frame(envelope, &mut frames)?;
        }
        if frames.len() > self.config.max_batch_bytes {
            return Err(WalError::TooManyBytes {
                bytes: frames.len(),
                max: self.config.max_batch_bytes,
            });
        }
        let (Some(first), Some(last)) = (envelopes.first(), envelopes.last()) else {
            return Ok(());
        };

        // A batch never spans segments: roll over first if it would not fit.
        let needs_new = match &self.open {
            None => true,
            Some(open) => {
                !open.is_empty() && open.len() + frames.len() as u64 > self.config.max_segment_bytes
            }
        };
        if needs_new {
            let created = Segment::create(
                self.storage(),
                &self.config.dir,
                &self.config.log,
                first.id(),
                *first.prev_hash(),
            );
            let segment = created.map_err(|e| self.fail(e))?;
            let info = SegmentInfo {
                first_id: first.id(),
                path: segment.path().to_path_buf(),
                len: segment.len(),
                last_id: None,
            };
            self.published.send_modify(|p| {
                p.segment_bytes = p
                    .segment_bytes
                    .and_then(|total| total.checked_add(info.len));
                p.segments.push(info);
                // The previous segment and its index entries are closed: frozen, shared by
                // every reader's copy from now on.
                let open = p.segments.len() - 1;
                p.segments.freeze_all_but(1);
                p.index.freeze_before(open);
            });
            // The previous segment is sealed: it takes no more appends.
            if let Some(previous) = self.open.replace(segment) {
                drop(previous.seal());
            }
            self.frames_in_open = 0;
        }

        let open = self
            .open
            .as_mut()
            .ok_or_else(|| WalError::Worker("no open segment after rollover".into()))?;
        let base = open.len();
        if let Err(e) = open.append(&frames) {
            return Err(self.fail(e));
        }

        // Durable: publish to readers, in one step.
        let stride = self.config.index_stride as u64;
        let mut frames_in_open = self.frames_in_open;
        self.published.send_modify(|published| {
            let segment_index = published.segments.len() - 1;
            for (envelope, offset) in envelopes.iter().zip(&offsets) {
                if frames_in_open.is_multiple_of(stride) {
                    published.index.push(IndexEntry {
                        id: envelope.id(),
                        segment: segment_index,
                        offset: base + offset,
                    });
                }
                frames_in_open += 1;
            }
            if let Some(segment) = published.segments.last_mut() {
                let next_len = base + frames.len() as u64;
                published.segment_bytes = published
                    .segment_bytes
                    .and_then(|total| total.checked_sub(segment.len)?.checked_add(next_len));
                segment.len = next_len;
                segment.last_id = Some(last.id());
            }
            published.head = Some(ChainHead::of(last));
        });
        self.frames_in_open = frames_in_open;
        Ok(())
    }

    /// Classifies a failed file operation: fatal errors poison the WAL and
    /// raise a critical alarm; the rest are returned as they are.
    fn fail(&mut self, e: SegmentError) -> WalError {
        if e.is_fatal() && self.poisoned.is_none() {
            let reason = e.to_string();
            let (segment, offset) = self
                .open
                .as_ref()
                .map_or((SeqId::FIRST, SEGMENT_HEADER_LEN as u64), |s| {
                    (s.header().first_id, s.len())
                });
            tracing::error!(
                dir = %self.config.dir.display(), %reason,
                "WAL stopped accepting writes after a fatal storage error; reopen to recover"
            );
            self.config.alarms.raise(Alarm {
                kind: AlarmKind::DurabilityLost {
                    reason: reason.clone(),
                },
                location: AlarmSite::Bytes {
                    log: self.config.log.clone(),
                    segment,
                    offset,
                },
                raised_at: (self.config.clock)(),
            });
            self.poisoned = Some(reason);
        }
        WalError::Segment(e)
    }

    /// Writes the durable head to `ACKED`, if it changed since the last
    /// write. `Ok` means `ACKED` now holds the head (or there is none).
    fn write_acked(&mut self) -> Result<(), WalError> {
        if let Some(reason) = &self.poisoned {
            return Err(WalError::Poisoned {
                reason: reason.clone(),
            });
        }
        let Some(head) = self.chain.head() else {
            return Ok(());
        };
        if self.acked.written == Some(head) {
            return Ok(());
        }
        let result = write_acked_head(self.storage(), &self.config.dir, &self.config.log, head);
        match result {
            Ok(()) => {
                self.acked = AckedState {
                    written: Some(head),
                    batches_since: 0,
                    last_write: (self.config.clock)(),
                };
                self.published.send_modify(|p| p.acked = Some(head));
                Ok(())
            }
            Err(e) if e.is_fatal() => Err(self.fail(e)),
            Err(e) => {
                tracing::warn!(
                    dir = %self.config.dir.display(), error = %e,
                    "could not update ACKED; will retry"
                );
                Err(WalError::Segment(e))
            }
        }
    }

    fn tick(&mut self) {
        let _ = self.tick_checked();
    }

    fn tick_checked(&mut self) -> Result<bool, WalError> {
        if self.acked.batches_since > 0
            && self
                .acked
                .interval_elapsed((self.config.clock)(), self.config.acked_interval)
        {
            self.write_acked()?;
            return Ok(true);
        }
        Ok(false)
    }
}

fn storage(e: WalError) -> LogStoreError {
    LogStoreError::Storage(Box::new(e))
}

fn import_storage(e: WalError) -> ImportError {
    ImportError::Storage(Box::new(e))
}

/// The WAL's writer for one log, in mode `M`.
pub struct WalWriter<M> {
    // Dropped first: the keeper is joined before the core (and its lock) goes.
    _keeper: Option<Keeper>,
    core: Arc<Mutex<Core>>,
    published: watch::Receiver<Published>,
    config: WalConfig,
    _mode: PhantomData<M>,
}

/// Keeps `ACKED` within `acked_interval` of the last append when appends stop, for every
/// writer: a reader in another process reads up to `ACKED`, so a quiet log (a person's
/// decision, a rule, a mapping) is seen without each caller remembering to tick.
struct Keeper {
    stop: Option<std::sync::mpsc::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Keeper {
    fn start(core: &Arc<Mutex<Core>>, every: std::time::Duration) -> Option<Self> {
        if every.is_zero() {
            return None;
        }
        let core = Arc::downgrade(core);
        let (stop, stopped) = std::sync::mpsc::channel::<()>();
        let thread = std::thread::Builder::new()
            .name("wal-acked".into())
            .spawn(move || {
                // Woken every interval; the sender dropping (the writer closing) ends it.
                while let Err(std::sync::mpsc::RecvTimeoutError::Timeout) =
                    stopped.recv_timeout(every)
                {
                    let Some(core) = core.upgrade() else { return };
                    let mut core = lock(&core);
                    if core.poisoned.is_some() {
                        return;
                    }
                    core.tick();
                }
            })
            .ok()?;
        Some(Self {
            stop: Some(stop),
            thread: Some(thread),
        })
    }
}

impl Drop for Keeper {
    /// Stopped and joined before the writer's lock is released, so a reopen right after a
    /// close never meets a keeper still holding the log.
    fn drop(&mut self) {
        self.stop.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl<M: Mode> WalWriter<M> {
    /// Opens `config`'s directory (see [`open`]) and
    /// returns its writer, on the blocking pool. The configured mode must be `M`'s.
    pub async fn open(config: WalConfig) -> Result<Self, WalError> {
        tokio::task::spawn_blocking(move || Self::open_blocking(config))
            .await
            .map_err(|e| WalError::Worker(e.to_string()))?
    }

    /// Like [`open`](Self::open), blocking the calling thread.
    pub fn open_blocking(config: WalConfig) -> Result<Self, WalError> {
        if config.mode != M::MODE {
            return Err(WalError::WrongMode {
                expected: M::MODE,
                found: config.mode,
            });
        }
        let opened = open(config).map_err(|e: OpenError| WalError::Open(Box::new(e)))?;
        let (config, lock, recovered) = opened.into_parts();
        let core = Core::new(config.clone(), lock, recovered)?;
        let published = core.published.subscribe();
        let core = Arc::new(Mutex::new(core));
        let keeper = Keeper::start(&core, config.acked_interval);
        Ok(Self {
            published,
            core,
            config,
            _keeper: keeper,
            _mode: PhantomData,
        })
    }
}

impl<M> WalWriter<M> {
    /// What readers may see: only synced state.
    pub fn published(&self) -> Published {
        self.published.borrow().clone()
    }

    /// A reader of this log, sharing the writer's durable head: it never
    /// serves a record before its batch is synced. Cheap to clone.
    pub fn reader(&self) -> WalReader {
        WalReader::live(&self.config, self.published.clone())
    }

    /// Whether a fatal error has stopped the WAL from accepting writes.
    pub fn is_poisoned(&self) -> bool {
        lock(&self.core).poisoned.is_some()
    }

    /// Writes `ACKED` if `acked_interval` has passed with unrecorded batches.
    /// Call it periodically, so the window stays bounded when appends stop.
    pub async fn tick(&self) {
        let core = self.core.clone();
        let _ = tokio::task::spawn_blocking(move || lock(&core).tick()).await;
    }

    /// The same policy-timed checkpoint, retaining its outcome for current supervision.
    /// `true` means a pending checkpoint was recorded; `false` means none was due.
    /// A no-op cannot establish recovery from an earlier checkpoint failure.
    ///
    /// # Errors
    /// The due checkpoint failed, or the owned blocking worker could not complete.
    pub async fn tick_checked(&self) -> Result<bool, WalError> {
        let core = self.core.clone();
        tokio::task::spawn_blocking(move || lock(&core).tick_checked())
            .await
            .map_err(|e| WalError::Worker(e.to_string()))?
    }

    /// Records the current head in `ACKED` now, for example before reporting
    /// the head outside the WAL. A no-op if it is already recorded.
    ///
    /// Returns the error if the `ACKED` write, sync, rename or directory sync
    /// fails, so a caller can fail loudly instead of exiting as though every
    /// acknowledged record were durable. A fatal failure also poisons the WAL
    /// and raises a `DurabilityLost` alarm.
    pub async fn record_acked_head(&self) -> Result<(), WalError> {
        let core = self.core.clone();
        tokio::task::spawn_blocking(move || lock(&core).write_acked())
            .await
            .map_err(|e| WalError::Worker(e.to_string()))?
    }

    /// Clean shutdown: records the head in `ACKED` (the final checkpoint),
    /// then releases the lock. An error means the acknowledged head may be
    /// behind the durable data; the caller should report it (a non-zero exit),
    /// not finish silently.
    pub async fn close(self) -> Result<(), WalError> {
        self.record_acked_head().await
    }
}

fn lock(core: &Mutex<Core>) -> std::sync::MutexGuard<'_, Core> {
    core.lock().unwrap_or_else(PoisonError::into_inner)
}

impl<M: Mode> LogReplay for WalWriter<M> {
    fn log(&self) -> &LogId {
        &self.config.log
    }

    fn replay(&self, from: SeqId) -> BoxStream<'_, Result<Envelope, LogStoreError>> {
        Box::pin(ReplayStream::new(
            self.config.storage.clone(),
            self.published(),
            from,
            AlarmTarget {
                log: self.config.log.clone(),
                alarms: self.config.alarms.clone(),
                clock: self.config.clock.clone(),
                policy: self.config.read_policy,
                owners: self.config.owners.clone(),
                cipher: self.config.cipher.clone(),
            },
        ))
    }

    fn head(&self) -> Option<ChainHead> {
        self.published.borrow().head
    }
}

#[async_trait]
impl LogStore for WalWriter<Sealing> {
    async fn append(&mut self, records: Vec<Record>) -> Result<Vec<Envelope>, LogStoreError> {
        let core = self.core.clone();
        tokio::task::spawn_blocking(move || lock(&core).append(records))
            .await
            .map_err(|e| storage(WalError::Worker(e.to_string())))?
    }
}

#[async_trait]
impl LogImport for WalWriter<Importing> {
    async fn import(&mut self, envelopes: Vec<Envelope>) -> Result<ImportReceipt, ImportError> {
        let core = self.core.clone();
        tokio::task::spawn_blocking(move || lock(&core).import(envelopes))
            .await
            .map_err(|e| import_storage(WalError::Worker(e.to_string())))?
    }
}

/// The recovered index with the closed segments' entries frozen (all but the last segment's).
pub(crate) fn open_index(mut index: SparseIndex, segments: usize) -> SparseIndex {
    index.freeze_before(segments.saturating_sub(1));
    index
}
