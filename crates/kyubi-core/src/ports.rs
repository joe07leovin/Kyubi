//! The ports (ADR 0001, ADR 0004). Adapters in other crates implement them;
//! the composition root wires them together.
//!
//! All ports are object-safe so the composition root can hold them as trait objects.
//! None of them names a runtime: streams are `futures_core::Stream`, futures
//! are `std` futures, and async methods use `async_trait` so they stay usable
//! as `dyn` traits.

use std::future::Future;
use std::pin::Pin;

use async_trait::async_trait;
use futures_core::Stream;

use crate::alarm::Alarm;
use crate::chain::ChainHead;
use crate::context_audit::MappingChange;
use crate::envelope::Envelope;
use crate::error::{
    ImportError, LogStoreError, MappingApplyError, ReadError, SinkError, SourceError,
};
use crate::event::SourceEvent;
use crate::id::{Limit, SeqId};
use crate::import::ImportReceipt;
use crate::log::LogId;
use crate::record::{CheckId, Record};
use crate::time::TimestampMs;

/// A named section of a declaration that the shared contract stores but never reads. The crate
/// that reads a section registers it by implementing this trait; the declaration carries it as
/// data under `NAME`, and only this type decodes and checks it.
pub trait DeclarationSection: serde::Serialize + serde::de::DeserializeOwned {
    /// Key of the section in the declaration.
    const NAME: &'static str;
    /// Refuse an unusable section, with the reason.
    ///
    /// # Errors
    /// The section cannot be used.
    fn check(&self) -> Result<(), String>;
}

/// A boxed, sendable stream, as returned by the ports.
pub type BoxStream<'a, T> = Pin<Box<dyn Stream<Item = T> + Send + 'a>>;

/// A boxed, sendable future, as taken by the ports.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Data in: receives readings from one device or broker over one protocol.
///
/// A source emits lossless neutral readings and gaps. It has no way to
/// write to a device. Replayable batches have a separate durable-receipt port;
/// discovery is a separate port.
#[async_trait]
pub trait Source: Send {
    /// Optional durable receipt port, captured before borrowing the event stream.
    fn seal_observer(&self) -> Option<std::sync::Arc<dyn crate::source_position::SealObserver>> {
        None
    }
    /// Opens the session with the device or broker.
    ///
    /// # Errors
    /// The adapter cannot establish the source session.
    async fn connect(&mut self) -> Result<(), SourceError>;

    /// Streams readings and gaps as they happen, after [`Source::connect`]
    /// (ADR 0007).
    ///
    /// The stream is pulled, so a slow consumer slows the source instead of
    /// buffering without bound. A lost connection is not the end: the
    /// source reconnects on its own and reports the span as a gap. An
    /// `Err` item is a failure that needs a human; the stream ends after it
    /// only if the source cannot go on at all.
    ///
    /// When `shutdown` completes, the source stops taking new data from
    /// the device, closes its session, yields every event it has already
    /// received, and ends the stream. Nothing received is dropped.
    ///
    /// # Errors
    /// The stream reports an unrecoverable source failure as an error item.
    fn run(
        &mut self,
        shutdown: BoxFuture<'static, ()>,
    ) -> BoxStream<'_, Result<SourceEvent, SourceError>>;
}

#[async_trait]
impl<T: Source + ?Sized> Source for Box<T> {
    fn seal_observer(&self) -> Option<std::sync::Arc<dyn crate::source_position::SealObserver>> {
        (**self).seal_observer()
    }
    async fn connect(&mut self) -> Result<(), SourceError> {
        (**self).connect().await
    }
    fn run(
        &mut self,
        shutdown: BoxFuture<'static, ()>,
    ) -> BoxStream<'_, Result<SourceEvent, SourceError>> {
        (**self).run(shutdown)
    }
}

/// The read side shared by both kinds of log store: replay and head.
///
/// Forwarders and check runners depend only on this, so they work with a
/// sealing log and an import log alike.
pub trait LogReplay: Send {
    /// The log this store holds.
    fn log(&self) -> &LogId;

    /// Streams stored envelopes in id order, starting at `from`.
    ///
    /// Yields nothing if `from` is past the head.
    ///
    /// # Errors
    /// The stream reports a storage or evidence decoding failure as an error item.
    fn replay(&self, from: SeqId) -> BoxStream<'_, Result<Envelope, LogStoreError>>;

    /// The last stored envelope, or `None` for an empty log.
    fn head(&self) -> Option<ChainHead>;

    /// The head, where a failed read is an error and never "empty". Stores whose head
    /// cannot fail to read keep the default.
    ///
    /// # Errors
    /// The head cannot be read from storage.
    fn checked_head(&self) -> Result<Option<ChainHead>, LogStoreError> {
        Ok(self.head())
    }
}

/// Supplies independent read handles to concurrent consumers of one log.
/// Storage ownership and handle sharing remain in the storage adapter.
pub trait LogReplaySource: Send + Sync {
    /// A reader with the same verified visibility as this source.
    fn reader(&self) -> Box<dyn LogReplay>;
}

impl<T: LogReplay + ?Sized> LogReplay for Box<T> {
    fn log(&self) -> &LogId {
        (**self).log()
    }
    fn replay(&self, from: SeqId) -> BoxStream<'_, Result<Envelope, LogStoreError>> {
        (**self).replay(from)
    }
    fn head(&self) -> Option<ChainHead> {
        (**self).head()
    }
    fn checked_head(&self) -> Result<Option<ChainHead>, LogStoreError> {
        (**self).checked_head()
    }
}

/// Sealing mode: append records and let the store chain them.
///
/// Used for logs this process seals: an edge's raw log, a cloud derived log.
#[async_trait]
pub trait LogStore: LogReplay {
    /// Seals `records` in order and stores them durably.
    ///
    /// Returns only after the whole batch is durable. All or nothing: on error,
    /// no record of the batch is stored and the head is unchanged. An empty
    /// batch is a no-op and returns an empty vector.
    ///
    /// # Errors
    /// The records cannot be sealed or durably stored; the batch is not committed.
    async fn append(&mut self, records: Vec<Record>) -> Result<Vec<Envelope>, LogStoreError>;
}

/// Import mode: store envelopes another process sealed, after verifying them.
///
/// Used for the cloud's copy of each edge's raw log. The store never seals.
#[async_trait]
pub trait LogImport: LogReplay {
    /// Verifies `envelopes` against this log and stores the new ones durably.
    ///
    /// Applies the rules of [`plan_import`](crate::plan_import):
    /// re-sends with matching hashes are no-ops, a different hash at a stored
    /// id is a fork, and everything else must continue the chain. On a fork
    /// the store also raises an [`Alarm`]. Returns only after the new
    /// envelopes are durable. All or nothing: on error, nothing is stored and
    /// the head is unchanged. An empty batch is a no-op.
    ///
    /// # Errors
    /// The batch forks or fails chain verification, or storage cannot commit it.
    async fn import(&mut self, envelopes: Vec<Envelope>) -> Result<ImportReceipt, ImportError>;
}

/// Validates records: one strategy per kind of check (range, stuck, silence, ...).
///
/// Checks are pure and synchronous. They see only what they are given, have no
/// access to the log or any I/O, and return new records for the caller to append.
pub trait Check: Send {
    /// Name written into every `CheckResult` this check produces.
    fn id(&self) -> &CheckId;

    /// Examines a stored envelope and returns any records to append.
    fn on_record(&mut self, envelope: &Envelope) -> Vec<Record>;

    /// Called periodically so time-based checks (silence) can fire without new data.
    fn on_tick(&mut self, now: TimestampMs) -> Vec<Record> {
        let _ = now;
        Vec::new()
    }
}

/// Data out: read-only access to stored rows.
#[async_trait]
pub trait RowReader: Send + Sync {
    /// Returns up to `limit` envelopes with ids greater than `since`, in id order.
    /// `None` starts at the first envelope.
    ///
    /// Ordering (ADR 0015, "As built: read ordering"): id order is the order records were
    /// sealed, and nothing else. It is neither source-time (`t_origin`) nor receive-time
    /// (`t_wall`) order. A value recovered by backfill is sealed after live values that came
    /// later in source time; it carries `late = Some(LateDelivery::Backfill { .. })` and its
    /// source time in `t_origin`. A consumer that needs source-time order sorts by `t_origin`
    /// itself.
    ///
    /// # Errors
    /// The stored rows cannot be read or decoded.
    async fn rows_since(
        &self,
        since: Option<SeqId>,
        limit: Limit,
    ) -> Result<Vec<Envelope>, ReadError>;

    /// The last stored envelope, or `None` for an empty log.
    ///
    /// Returned alongside rows so consumers can store it with their bookmark and
    /// later detect a rewritten or truncated tail.
    ///
    /// # Errors
    /// The verified stored head cannot be read.
    async fn head(&self) -> Result<Option<ChainHead>, ReadError>;
}

/// Receives alarms raised by adapters.
///
/// `raise` must never block and never fail: an implementation hands the alarm
/// off through a bounded queue and counts what it has to drop. Collapsing of
/// repeats is done with [`Collapser`](crate::Collapser).
pub trait AlarmSink: Send + Sync {
    /// Raises `alarm`. Returns immediately.
    fn raise(&self, alarm: Alarm);
}

/// Data out: takes sealed records out of the log to another system
/// (ADR 0011). Defined with the first Sink, Kokonoe (M6 step 4).
///
/// A Sink reads through [`LogReplay`] only and keeps its own position
/// outside the log; it never writes the log, so a failing Sink cannot slow
/// or block ingest.
#[async_trait]
pub trait Sink: Send {
    /// The highest `seq` whose whole prefix the Sink has delivered.
    fn position(&self) -> Option<SeqId>;

    /// Delivers records from `log` after the position, following the head,
    /// until `shutdown` completes.
    ///
    /// # Errors
    /// The destination or log fails and delivery cannot continue.
    async fn run(
        &mut self,
        log: &mut dyn LogReplay,
        shutdown: BoxFuture<'static, ()>,
    ) -> Result<(), SinkError>;
}

/// Applies a reviewed draft to the stored mapping (ADR 0019). The TUI's only write path.
///
/// The implementation validates the draft and passes its expected base to the
/// shared commit transaction, which locks, checks and stores it atomically.
pub trait MappingApply: Send {
    /// Apply the draft (CSV bytes) to the stored mapping. `open_digest` is the digest of the
    /// exported mapping base (hex string, or `"none"` for no prior mapping).
    /// `change` describes who, when, from which file, and how many rows changed.
    ///
    /// # Errors
    /// The mapping cannot be validated or durably applied.
    fn apply(
        &self,
        draft: &[u8],
        open_digest: &str,
        change: MappingChange,
    ) -> Result<usize, MappingApplyError>;
}

/// Read-only reference available from Configure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkspaceReferenceKind {
    /// Applied plant model.
    Model,
    /// Configured ontology and effective rules.
    Ontology,
}

/// One selectable entry in a workspace reference.
#[derive(Debug, Clone)]
pub struct WorkspaceReferenceEntry {
    /// Equipment path or ontology term.
    pub label: String,
    /// Machine class to open from a model entry.
    pub class: Option<String>,
    /// Read-only detail lines for this entry.
    pub details: Vec<String>,
}

/// Data for a Configure reference panel.
#[derive(Debug, Clone)]
pub struct WorkspaceReference {
    /// Source identity or model summary.
    pub summary: String,
    /// Entries in display order.
    pub entries: Vec<WorkspaceReferenceEntry>,
}

/// Effective workspace storage locations. Path configuration alone does not
/// establish volume identity, available capacity, or encryption.
#[derive(Debug, Clone)]
pub struct WorkspaceStoragePaths {
    /// Workspace configuration file.
    pub config: std::path::PathBuf,
    /// Runtime state and mapping directory.
    pub state: std::path::PathBuf,
    /// Raw evidence log directory.
    pub wal: std::path::PathBuf,
}

/// Inputs for a proposed connection. The trust directory is a reference to
/// existing certificate material and does not carry credentials.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct ConnectionPreviewDraft {
    /// Proposed connection identifier.
    pub id: String,
    /// Source endpoint.
    pub endpoint: String,
    /// Path to the adapter's certificate trust material.
    pub trust_directory: String,
    /// Adapter-owned options, interpreted only by the registered implementation.
    pub adapter_settings: std::collections::BTreeMap<String, String>,
}
impl std::fmt::Debug for ConnectionPreviewDraft {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConnectionPreviewDraft")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

/// A review of the proposed configuration before it is written.
#[derive(Debug, Clone)]
pub struct ConnectionReview {
    /// Digest binding the proposal to the workspace being reviewed.
    pub digest: String,
    /// Operator-facing description of the proposed connection.
    pub summary: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_send<T: Send + ?Sized>() {}
    fn assert_sync<T: Sync + ?Sized>() {}

    #[test]
    fn ports_are_object_safe_and_thread_safe() {
        assert_send::<dyn Source>();
        assert_send::<dyn LogReplay>();
        assert_send::<dyn LogStore>();
        assert_send::<dyn LogImport>();
        assert_send::<dyn AlarmSink>();
        assert_sync::<dyn AlarmSink>();
        assert_send::<dyn Check>();
        assert_send::<dyn RowReader>();
        assert_sync::<dyn RowReader>();
        assert_send::<dyn Sink>();
        assert_send::<dyn MappingApply>();
        assert_send::<BoxStream<'static, Envelope>>();
        assert_send::<BoxFuture<'static, ()>>();
    }
}
