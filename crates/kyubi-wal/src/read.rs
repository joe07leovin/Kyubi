//! The one read path: every envelope served or replayed is read here,
//! verified, and never skipped (ADR 0003).
//!
//! Reads are bounded by a [`Published`] snapshot: its head and each segment's
//! durable length. Every frame goes through `read_frame` (magic, version,
//! length, CRC, then `Envelope::decode`, which checks the hash through
//! `Envelope::from_parts`). Consecutive envelopes must be linked, including
//! across segments through each segment header, and the envelope at the head
//! must have the head's hash. Any failure stops the read with a
//! [`ReadFailure`]; [`raise`] turns it into an alarm.

use std::io;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use futures_core::Stream;
use kyubi_core::{
    Alarm, AlarmKind, AlarmSink, AlarmSite, ChainError, ChainFault, DecodeError, Envelope, Hash32,
    LogId, LogStoreError, ReadError, RecordRef, SeqId,
};

use crate::config::Clock;
use crate::error::WalError;
use crate::file_read::{FileReadError, FrameCursor};
use crate::format::FormatError;
use crate::frame::FrameRead;
use crate::header::{SEGMENT_HEADER_LEN, SegmentHeader};
use crate::storage::Storage;
use crate::writer::Published;

/// Why a read stopped.
#[derive(Debug)]
pub(crate) enum ReadFailure {
    /// The file could not be read.
    Io { path: PathBuf, source: io::Error },
    /// A frame or segment header in the durable range is damaged.
    Damaged {
        segment: SeqId,
        offset: u64,
        error: FormatError,
    },
    /// Valid envelopes that do not form the expected chain, or the envelope
    /// at the head does not have the head's hash.
    Chain { segment: SeqId, error: ChainError },
}

impl ReadFailure {
    /// As a `RowReader` error. A failed hash check is `Corrupt`.
    pub(crate) fn into_read_error(self) -> ReadError {
        match self {
            ReadFailure::Damaged {
                error: FormatError::Envelope(DecodeError::Hash(e)),
                ..
            } => ReadError::Corrupt(e),
            other => ReadError::Storage(Box::new(other.into_wal_error())),
        }
    }

    /// As a `LogReplay` error.
    pub(crate) fn into_log_store_error(self) -> LogStoreError {
        match self {
            ReadFailure::Damaged {
                error: FormatError::Envelope(DecodeError::Hash(e)),
                ..
            } => LogStoreError::Corrupt(e),
            ReadFailure::Chain { error, .. } => LogStoreError::Chain(error),
            other => LogStoreError::Storage(Box::new(other.into_wal_error())),
        }
    }

    fn into_wal_error(self) -> WalError {
        match self {
            ReadFailure::Io { path, source } => WalError::Read { path, source },
            ReadFailure::Damaged {
                segment,
                offset,
                error,
            } => WalError::Damaged {
                segment,
                offset,
                reason: error.to_string(),
            },
            ReadFailure::Chain { segment, error } => WalError::Damaged {
                segment,
                offset: 0,
                reason: error.to_string(),
            },
        }
    }
}

/// Raises the alarm for a failed read: `Corruption` for damaged bytes,
/// `ChainBroken` for valid envelopes that do not chain. I/O errors raise none.
pub(crate) fn raise(failure: &ReadFailure, log: &LogId, alarms: &dyn AlarmSink, clock: &Clock) {
    let (kind, site) = match failure {
        ReadFailure::Io { .. } => return,
        ReadFailure::Damaged {
            segment,
            offset,
            error,
        } => (
            AlarmKind::Corruption {
                reason: format!("damaged frame in the durable range: {error}"),
            },
            AlarmSite::Bytes {
                log: log.clone(),
                segment: *segment,
                offset: *offset,
            },
        ),
        ReadFailure::Chain { error, .. } => (
            AlarmKind::ChainBroken {
                fault: error.fault.clone(),
            },
            AlarmSite::Record(RecordRef {
                log: log.clone(),
                seq: error.id,
            }),
        ),
    };
    tracing::error!(log = %log, ?failure, "WAL read stopped at damaged data; nothing was skipped");
    alarms.raise(Alarm {
        kind,
        location: site,
        raised_at: clock(),
    });
}

/// Reads frames of one segment between `offset` and `end`, a chunk at a time.
struct SegmentReader {
    cursor: FrameCursor,
    path: PathBuf,
    segment: SeqId,
}
impl SegmentReader {
    fn next(&mut self) -> Result<Option<(u64, Envelope)>, ReadFailure> {
        match self.cursor.next_frame() {
            Ok(None) => Ok(None),
            Ok(Some((at, FrameRead::Complete { envelope, .. }))) => Ok(Some((at, envelope))),
            Ok(Some((at, FrameRead::Incomplete { needed, available }))) => {
                Err(ReadFailure::Damaged {
                    segment: self.segment,
                    offset: at,
                    error: FormatError::Truncated {
                        what: "frame",
                        needed,
                        available,
                    },
                })
            }
            Err(FileReadError::Io(source)) => Err(ReadFailure::Io {
                path: self.path.clone(),
                source,
            }),
            Err(FileReadError::Format { offset, error }) => Err(ReadFailure::Damaged {
                segment: self.segment,
                offset,
                error,
            }),
        }
    }
}

/// Visits the envelopes with ids from `from` up to `snapshot.head`, in
/// order, until `visit` returns `false`. See the module docs for checks.
pub(crate) fn visit_with_policy(
    storage: &dyn Storage,
    snapshot: &Published,
    from: SeqId,
    visit: &mut dyn FnMut(Envelope) -> bool,
    policy: kyubi_adapter_contract::configuration::StoragePolicy,
    owners: &kyubi_core::KindOwners,
) -> Result<(), ReadFailure> {
    let Some(head) = snapshot.head else {
        return Ok(());
    };
    if from > head.id() || snapshot.segments.is_empty() {
        return Ok(());
    }
    let start = snapshot.index.locate(from);
    let (mut segment_index, mut offset) =
        start.map_or((0, SEGMENT_HEADER_LEN as u64), |e| (e.segment, e.offset));
    // The id and link the next envelope must have, once known.
    let mut expected: Option<SeqId> = start.map(|e| e.id);
    let mut prev: Option<Hash32> = None;

    while let Some(info) = snapshot.segments.get(segment_index) {
        let io = |source| ReadFailure::Io {
            path: info.path.clone(),
            source,
        };
        let file = storage.open_read(&info.path).map_err(io)?;
        if offset == SEGMENT_HEADER_LEN as u64 {
            let mut bytes = [0u8; SEGMENT_HEADER_LEN];
            file.read_exact_at(&mut bytes, 0).map_err(io)?;
            let header = SegmentHeader::decode(&bytes).map_err(|error| ReadFailure::Damaged {
                segment: info.first_id,
                offset: 0,
                error,
            })?;
            if let Some(expected) = expected
                && header.first_id != expected
            {
                return Err(chain(
                    info.first_id,
                    header.first_id,
                    ChainFault::UnexpectedId {
                        expected,
                        found: header.first_id,
                    },
                ));
            }
            if let Some(prev) = prev
                && header.prev_hash != prev
            {
                return Err(chain(
                    info.first_id,
                    header.first_id,
                    ChainFault::BrokenLink {
                        expected: prev,
                        found: header.prev_hash,
                    },
                ));
            }
            prev = Some(header.prev_hash);
            expected = Some(header.first_id);
        }
        let mut reader = SegmentReader {
            cursor: FrameCursor::new(
                file,
                offset,
                info.len,
                policy.reader_chunk_bytes.get(),
                owners.clone(),
            ),
            path: info.path.clone(),
            segment: info.first_id,
        };
        while let Some((_, envelope)) = reader.next()? {
            if let Some(expected) = expected
                && envelope.id() != expected
            {
                return Err(chain(
                    info.first_id,
                    envelope.id(),
                    ChainFault::UnexpectedId {
                        expected,
                        found: envelope.id(),
                    },
                ));
            }
            if let Some(prev) = prev
                && *envelope.prev_hash() != prev
            {
                return Err(chain(
                    info.first_id,
                    envelope.id(),
                    ChainFault::BrokenLink {
                        expected: prev,
                        found: *envelope.prev_hash(),
                    },
                ));
            }
            let at_head = envelope.id() == head.id();
            if at_head && envelope.hash() != head.hash() {
                return Err(chain(
                    info.first_id,
                    envelope.id(),
                    ChainFault::BrokenLink {
                        expected: *head.hash(),
                        found: *envelope.hash(),
                    },
                ));
            }
            prev = Some(*envelope.hash());
            expected = envelope.id().next().ok();
            if envelope.id() >= from && !visit(envelope) {
                return Ok(());
            }
            if at_head {
                return Ok(());
            }
        }
        segment_index += 1;
        offset = SEGMENT_HEADER_LEN as u64;
    }
    // The snapshot's head was not reached: its segments end too early.
    Err(ReadFailure::Damaged {
        segment: snapshot
            .segments
            .last()
            .map_or(SeqId::FIRST, |s| s.first_id),
        offset: snapshot.segments.last().map_or(0, |s| s.len),
        error: FormatError::Truncated {
            what: "segment",
            needed: 1,
            available: 0,
        },
    })
}

fn chain(segment: SeqId, id: SeqId, fault: ChainFault) -> ReadFailure {
    ReadFailure::Chain {
        segment,
        error: ChainError {
            index: 0,
            id,
            fault,
        },
    }
}

/// Where a replay reports damage.
pub(crate) struct AlarmTarget {
    pub(crate) log: LogId,
    pub(crate) alarms: Arc<dyn AlarmSink>,
    pub(crate) clock: Clock,
    pub(crate) policy: kyubi_adapter_contract::configuration::StoragePolicy,
    pub(crate) owners: kyubi_core::KindOwners,
    /// Encryption at rest: replayed records are opened with it.
    pub(crate) cipher: Option<Arc<dyn crate::config::RecordCipher>>,
}

/// Streams envelopes `from..=head` of a snapshot, read on the blocking pool
/// and handed over through a bounded channel.
pub(crate) struct ReplayStream {
    pending: Option<(Arc<dyn Storage>, Published, SeqId, AlarmTarget)>,
    rx: Option<tokio::sync::mpsc::Receiver<Result<Envelope, LogStoreError>>>,
}

impl ReplayStream {
    pub(crate) fn new(
        storage: Arc<dyn Storage>,
        snapshot: Published,
        from: SeqId,
        target: AlarmTarget,
    ) -> Self {
        Self {
            pending: Some((storage, snapshot, from, target)),
            rx: None,
        }
    }
}

impl Stream for ReplayStream {
    type Item = Result<Envelope, LogStoreError>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        if let Some((storage, snapshot, from, target)) = self.pending.take() {
            let (tx, rx) = tokio::sync::mpsc::channel(target.policy.replay_queue.get());
            tokio::task::spawn_blocking(move || {
                let result = visit_with_policy(
                    storage.as_ref(),
                    &snapshot,
                    from,
                    &mut |envelope: Envelope| {
                        let item = match &target.cipher {
                            None => Ok(envelope),
                            Some(cipher) => cipher
                                .decrypt(&target.log, envelope.record())
                                .and_then(|record| crate::compression::opened_record(&record))
                                .map(|record| envelope.opened(record))
                                .map_err(|reason| {
                                    LogStoreError::Storage(Box::new(crate::WalError::Cipher(
                                        reason,
                                    )))
                                }),
                        };
                        let opened = item.is_ok();
                        tx.blocking_send(item).is_ok() && opened
                    },
                    target.policy,
                    &target.owners,
                );
                if let Err(failure) = result {
                    raise(&failure, &target.log, target.alarms.as_ref(), &target.clock);
                    let _ = tx.blocking_send(Err(failure.into_log_store_error()));
                }
            });
            self.rx = Some(rx);
        }
        match self.rx.as_mut() {
            Some(rx) => rx.poll_recv(cx),
            None => Poll::Ready(None),
        }
    }
}

/// A stream of at most one item.
pub(crate) struct Once<T>(pub(crate) Option<T>);

impl<T: Unpin> Stream for Once<T> {
    type Item = T;

    fn poll_next(mut self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Option<T>> {
        Poll::Ready(self.0.take())
    }
}
