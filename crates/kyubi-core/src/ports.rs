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
use crate::envelope::Envelope;
use crate::error::{
    ImportError, KokonoeTransportError, LogStoreError, MappingApplyError, ReadError, SinkError,
    SourceError,
};
use crate::event::SourceEvent;
use crate::id::{Limit, SeqId};
use crate::import::ImportReceipt;
use crate::kokonoe_transport::PublishToken;
use crate::log::LogId;
use crate::mapping_history::MappingChange;
use crate::record::{CheckId, Record};
use crate::time::TimestampMs;

/// A boxed, sendable stream, as returned by the ports.
pub type BoxStream<'a, T> = Pin<Box<dyn Stream<Item = T> + Send + 'a>>;

/// A boxed, sendable future, as taken by the ports.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Data in: receives readings from one device or broker over one protocol.
///
/// A source emits lossless neutral readings and gaps. It has no way to
/// acknowledge sealed storage or write to a device. Discovery is a separate port.
#[async_trait]
pub trait Source: Send {
    /// Opens the session with the device or broker.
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
    fn run(
        &mut self,
        shutdown: BoxFuture<'static, ()>,
    ) -> BoxStream<'_, Result<SourceEvent, SourceError>>;
}

#[async_trait]
impl<T: Source + ?Sized> Source for Box<T> {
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
    fn replay(&self, from: SeqId) -> BoxStream<'_, Result<Envelope, LogStoreError>>;

    /// The last stored envelope, or `None` for an empty log.
    fn head(&self) -> Option<ChainHead>;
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
    async fn append(&mut self, records: Vec<Record>) -> Result<Vec<Envelope>, LogStoreError>;
}

/// Import mode: store envelopes another process sealed, after verifying them.
///
/// Used for the cloud's copy of each edge's raw log. The store never seals.
#[async_trait]
pub trait LogImport: LogReplay {
    /// Verifies `envelopes` against this log and stores the new ones durably.
    ///
    /// Applies the rules of [`plan_import`](crate::import::plan_import):
    /// re-sends with matching hashes are no-ops, a different hash at a stored
    /// id is a fork, and everything else must continue the chain. On a fork
    /// the store also raises an [`Alarm`]. Returns only after the new
    /// envelopes are durable. All or nothing: on error, nothing is stored and
    /// the head is unchanged. An empty batch is a no-op.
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
    async fn rows_since(
        &self,
        since: Option<SeqId>,
        limit: Limit,
    ) -> Result<Vec<Envelope>, ReadError>;

    /// The last stored envelope, or `None` for an empty log.
    ///
    /// Returned alongside rows so consumers can store it with their bookmark and
    /// later detect a rewritten or truncated tail.
    async fn head(&self) -> Result<Option<ChainHead>, ReadError>;
}

/// Receives alarms raised by adapters.
///
/// `raise` must never block and never fail: an implementation hands the alarm
/// off through a bounded queue and counts what it has to drop. Collapsing of
/// repeats is done with [`Collapser`](crate::alarm::Collapser).
pub trait AlarmSink: Send + Sync {
    /// Raises `alarm`. Returns immediately.
    fn raise(&self, alarm: Alarm);
}

/// Data out, to an external MQTT broker: Kokonoe's only broker-facing seam
/// (ADR 0014, ADR 0018). The topic tree, payload encoding and offset
/// tracking (later M6 steps) depend only on this port and hold no MQTT
/// type, so a different broker becomes a second adapter, not a rewrite.
///
/// Step 1: `connect` and `disconnect`; an adapter tries each broker in its
/// own configured failover list, over TLS where configured. Step 4 adds
/// QoS 1 `publish`, the `PUBACK`s (`try_next_ack`, `next_ack`) and
/// `session_present`. Step 5 adds the will (`set_will`) and the session
/// of each (re)connect (`try_next_session`). **This shape is final for
/// M6** (README M6 row).
#[async_trait]
pub trait KokonoeTransport: Send {
    /// Connects, trying each broker in the adapter's failover list in
    /// order, moving to the next after the adapter's configured number of
    /// consecutive failures. Fails only once every broker has failed.
    async fn connect(&mut self) -> Result<(), KokonoeTransportError>;

    /// Registers the will: `payload` published retained at QoS 1 to
    /// `topic` by the broker on an ungraceful drop (ADR 0018, Birth).
    /// Takes effect from the next `connect`.
    fn set_will(&mut self, topic: &str, payload: Vec<u8>);

    /// An unconsumed (re)connect observation, if any. Never blocks.
    /// Bounded adapters may coalesce observations, but must report that a
    /// reconnect occurred and preserve any `false` until consumed. `false`
    /// requires rebirth of the compacted view. This is a resynchronization
    /// obligation, not a connection counter; observers measure link transitions.
    fn try_next_session(&mut self) -> Option<bool>;

    /// Closes the connection gracefully. A no-op if not connected.
    async fn disconnect(&mut self) -> Result<(), KokonoeTransportError>;

    /// Publishes `payload` to `topic` at QoS 1 (ADR 0018, Delivery) and
    /// returns its token. The adapter resends unacknowledged publishes
    /// after a reconnect; the token is acknowledged once, on `PUBACK`.
    async fn publish(
        &mut self,
        topic: &str,
        payload: Vec<u8>,
        retain: bool,
    ) -> Result<PublishToken, KokonoeTransportError>;

    /// The next acknowledged token, if one is waiting. Never blocks.
    fn try_next_ack(&mut self) -> Option<PublishToken>;

    /// Waits for the next acknowledged token. `None` once the transport
    /// is disconnected. May wait indefinitely while the broker is down:
    /// callers bound it with their own timeout.
    async fn next_ack(&mut self) -> Option<PublishToken>;

    /// Whether the broker resumed the session on the last connect; `None`
    /// before the first connect.
    fn session_present(&self) -> Option<bool>;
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
    fn apply(
        &self,
        draft: &[u8],
        open_digest: &str,
        change: MappingChange,
    ) -> Result<usize, MappingApplyError>;
}

/// Serialises draft rows to CSV bytes (ADR 0019).
///
/// Defined as a port so `kyubi-tui` never imports `kyubi-mapping-csv`.
/// The TUI calls this to get bytes for both the file write (atomic rename) and the applier.
pub trait DraftSave: Send {
    /// Materialize and serialize a session once using the existing CSV writer.
    /// The result binds current statuses, saved/stored bytes, diff and approvals.
    fn serialize(
        &self,
        session: &crate::mapping_review::ReviewSession,
    ) -> Result<crate::mapping_review::SerializedReview, String>;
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

/// Composition boundary for the connection-first workspace. Network discovery
/// runs outside the TUI thread; poll never blocks and cancellation is immediate.
pub trait WorkspaceIo: Send {
    /// Begin loading desired numeric settings without blocking rendering.
    fn start_settings(
        &mut self,
        _edit: Option<crate::configuration::SettingsEdit>,
    ) -> Result<(), String> {
        Err("Settings unavailable".into())
    }
    /// Poll a configuration read or explicitly approved save.
    fn poll_settings(&mut self) -> Option<Result<crate::configuration::SettingsView, String>> {
        None
    }

    /// Installed setup registrations; no vendor dispatch is owned by the UI.
    fn setup_adapters(&self) -> Result<Vec<crate::connection_setup::SetupAdapter>, String> {
        Ok(Vec::new())
    }
    /// Registered component policy owners; this does not advertise installed ingress packages.
    fn component_settings(&self) -> Result<Vec<crate::connection_setup::SetupAdapter>, String> {
        Ok(Vec::new())
    }
    /// Open the captured current policy through its declared owner.
    fn edit_component_settings(
        &mut self,
        _owner: &str,
    ) -> Result<crate::connection_setup::SettingsEditor, String> {
        Err("Component settings are unavailable in this workspace".into())
    }
    /// Take a preloaded, inactive settings-file candidate once. No test/approval is implied.
    fn take_setup_draft(&mut self) -> Option<crate::connection_setup::SetupDraft> {
        None
    }
    /// Start a new setup session, clearing any prior existing-connection target.
    fn reset_setup(&mut self) -> Result<(), String> {
        Ok(())
    }
    /// Existing connection settings and immutable field IDs, supplied by its owner.
    /// The host must enforce those immutable values independently of presentation.
    fn edit_connection_settings(
        &mut self,
        _connection: &crate::DeviceId,
    ) -> Result<(crate::connection_setup::SetupDraft, Vec<String>), String> {
        Err("Settings editing is unavailable for this connection".into())
    }
    /// Open settings for a stable source identity. Unsupported owners fail visibly.
    fn edit_source_settings(
        &mut self,
        _source: &crate::mapping_workspace::SignalKey,
    ) -> Result<crate::connection_setup::SettingsEditor, String> {
        Err("Source settings are unavailable for this adapter".into())
    }
    /// Begin a bounded, read-only test of these exact settings.
    fn start_setup_test(
        &mut self,
        _draft: &crate::connection_setup::SetupDraft,
    ) -> Result<(), String> {
        Err("Adapter setup test unavailable".into())
    }
    /// Nonblocking test completion with structured, redacted details.
    fn poll_setup_test(&mut self) -> Option<Result<crate::connection_setup::SetupReport, String>> {
        None
    }
    /// Review only successfully tested settings, binding the current workspace.
    fn review_setup_action(
        &self,
        _draft: &crate::connection_setup::SetupDraft,
        _action: &str,
    ) -> Result<crate::connection_setup::SetupReview, String> {
        Err("Adapter preparation unavailable".into())
    }
    /// Execute only the exact explicitly reviewed local setup action.
    fn start_setup_action(
        &mut self,
        _draft: &crate::connection_setup::SetupDraft,
        _action: &str,
        _digest: &str,
    ) -> Result<(), String> {
        Err("Adapter preparation unavailable".into())
    }
    /// Poll local preparation independently of read-only connection testing.
    fn poll_setup_action(
        &mut self,
    ) -> Option<Result<crate::connection_setup::SetupReport, String>> {
        None
    }
    /// An explicitly approved local mutation must settle before normal UI quit.
    fn setup_action_busy(&self) -> bool {
        false
    }
    /// Review only successfully tested settings, binding the current workspace.
    fn review_setup(
        &mut self,
        _draft: &crate::connection_setup::SetupDraft,
    ) -> Result<crate::connection_setup::SetupReview, String> {
        Err("Adapter setup review unavailable".into())
    }
    /// Confirm the exact reviewed settings; host rechecks revision and policy.
    fn confirm_setup(
        &mut self,
        _draft: &crate::connection_setup::SetupDraft,
        _digest: &str,
    ) -> Result<String, String> {
        Err("Adapter setup confirmation unavailable".into())
    }
    /// Configured storage paths, available without a filesystem probe.
    fn storage_paths(&self) -> Option<WorkspaceStoragePaths> {
        None
    }
    /// Start a read-only check of the configured WAL filesystem.
    fn start_storage_check(&mut self) -> Result<(), String> {
        Err("Storage check unavailable".into())
    }
    /// Poll without blocking the terminal.
    fn poll_storage_check(&mut self) -> Option<Result<String, String>> {
        None
    }
    /// Start a read-only preview for a proposed source connection.
    fn start_connection_preview(&mut self, _draft: &ConnectionPreviewDraft) -> Result<(), String> {
        Err("Connection preview unavailable".into())
    }
    /// Poll the preview worker without blocking the terminal.
    fn poll_connection_preview(&mut self) -> Option<Result<String, String>> {
        None
    }
    /// Start the workspace's configured read-only business preview.
    fn start_business_preview(&mut self) -> Result<(), String> {
        Err("Business preview unavailable".into())
    }
    /// Poll the business adapter worker without blocking.
    fn poll_business_preview(&mut self) -> Option<Result<String, String>> {
        None
    }
    /// Describe the exact previously previewed delivery configuration.
    fn review_business_delivery(&self) -> Result<String, String> {
        Err("Business delivery is unavailable".into())
    }
    /// Start a single explicitly confirmed read-only traversal.
    fn start_business_delivery(&mut self) -> Result<(), String> {
        Err("Business delivery is unavailable".into())
    }
    /// Poll delivery without blocking the terminal.
    fn poll_business_delivery(&mut self) -> Option<Result<String, String>> {
        None
    }
    /// Save the exact successfully tested connection as a separate proposal.
    fn save_connection_proposal(
        &mut self,
        _draft: &ConnectionPreviewDraft,
    ) -> Result<String, String> {
        Err("Connection proposal saving unavailable".into())
    }
    /// Review the saved proposal against the current workspace.
    fn review_first_connection(
        &self,
        _draft: &ConnectionPreviewDraft,
    ) -> Result<ConnectionReview, String> {
        Err("Connection review unavailable".into())
    }
    /// Confirm the exact reviewed first connection.
    fn confirm_first_connection(
        &mut self,
        _draft: &ConnectionPreviewDraft,
        _digest: &str,
    ) -> Result<String, String> {
        Err("Connection confirmation unavailable".into())
    }
    /// Configured connections; adding/editing credentials remains in config.
    fn connections(&self) -> Vec<crate::mapping_workspace::WorkspaceConnection>;
    /// Resume a retained draft without rebasing its captured bases.
    fn resume(&mut self) -> Result<Option<crate::mapping_workspace::WorkspaceLoad>, String>;
    /// Begin one bounded discovery worker; refresh preserves pending edits.
    fn browse(
        &mut self,
        device: &crate::DeviceId,
        draft: Option<crate::mapping_workspace::MappingWorkspace>,
    ) -> Result<(), String>;
    /// Nonblocking completion, at most one bounded result per discovery.
    fn poll(&mut self) -> Option<Result<crate::mapping_workspace::WorkspaceLoad, String>>;
    /// Cancel current discovery; late completions must be discarded.
    fn cancel(&mut self);
    /// Read the applied model or ontology without changing the workspace.
    fn reference(&self, _kind: WorkspaceReferenceKind) -> Result<WorkspaceReference, String> {
        Err("workspace reference is unavailable".into())
    }
    /// Saved reviewed equipment patterns available in this workspace.
    fn templates(&self) -> Result<Vec<String>, String> {
        Ok(Vec::new())
    }
    /// Capture only reviewed Yes roles; this persists a pattern, not a mapping.
    fn capture_template(
        &mut self,
        _draft: &crate::mapping_workspace::MappingWorkspace,
        _source: &crate::mapping_workspace::SignalKey,
        _name: &str,
    ) -> Result<(), String> {
        Err("equipment templates are unavailable".into())
    }
    /// Build an inspectable target proposal without approving or collecting it.
    fn propose_template(
        &self,
        _draft: &crate::mapping_workspace::MappingWorkspace,
        _target: &crate::mapping_workspace::SignalKey,
        _name: &str,
    ) -> Result<crate::mapping_template::TemplateProposal, String> {
        Err("equipment templates are unavailable".into())
    }
    /// Atomically save the retained draft, checking external modifications.
    fn save(&mut self, draft: &crate::mapping_workspace::MappingWorkspace) -> Result<(), String>;
    /// Validate and preview the whole workspace, including hidden rows.
    fn preview(&self, draft: &crate::mapping_workspace::MappingWorkspace)
    -> Result<String, String>;
    /// Apply via the existing combined revision transaction; require restart.
    fn apply(
        &mut self,
        draft: &crate::mapping_workspace::MappingWorkspace,
    ) -> Result<crate::mapping_workspace::WorkspaceLoad, String>;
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
        assert_send::<dyn KokonoeTransport>();
        assert_send::<dyn Sink>();
        assert_send::<dyn MappingApply>();
        assert_send::<dyn DraftSave>();
        assert_send::<BoxStream<'static, Envelope>>();
        assert_send::<BoxFuture<'static, ()>>();
    }
}
