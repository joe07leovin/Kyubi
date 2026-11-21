//! Typed errors for the domain types.

use crate::id::{Hash32, SeqId};
use crate::log::LogId;

/// A value rejected when constructing a domain newtype.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ValueError {
    /// The crate that owns a kind refused a value of it; the reason is the owner's, in words.
    #[error("{kind} refused by its owner: {reason}")]
    RefusedByOwner {
        /// The kind, by name.
        kind: String,
        /// The owner's reason.
        reason: String,
    },
    /// A kind sealed in a log the kinds table does not name for it, or a log that takes only
    /// listed kinds given one it does not list.
    #[error("{kind} records do not belong in the {log} log")]
    KindNotInLog {
        /// The kind, by name or code.
        kind: String,
        /// The log kind.
        log: &'static str,
    },
    /// Confirmed context has malformed references, intervals or representation.
    #[error("invalid confirmed context snapshot")]
    InvalidContextSnapshot,
    /// Source declaration uses an unknown representation or malformed namespace.
    #[error("invalid installed source declaration")]
    InvalidAdapterSource,
    /// Invalid canonical business observation.
    #[error("invalid business observation")]
    InvalidBusiness,
    /// Runtime configuration audit violates its bounded contract.
    #[error("invalid runtime configuration audit")]
    InvalidRuntimeConfig,
    /// A command field or policy violates its bounded contract.
    #[error("invalid command: {reason}")]
    InvalidCommand {
        /// A fixed diagnostic, without credentials or raw transport data.
        reason: &'static str,
    },
    /// Sequence ids start at 1; 0 is never a valid id.
    #[error("sequence id must be at least 1")]
    ZeroSeqId,
    /// A recovery that records values must record at least one.
    #[error("recovered count must be at least 1")]
    ZeroRecoveredCount,
    /// A recovery that records conflicts must record at least one.
    #[error("conflict count must be at least 1")]
    ZeroConflictCount,
    /// The next sequence id would not fit in a `u64`.
    #[error("sequence id overflow")]
    SeqOverflow,
    /// A row limit outside `1..=max`.
    #[error("limit {value} is outside 1..={max}")]
    LimitOutOfRange {
        /// The rejected value.
        value: u32,
        /// The largest accepted value.
        max: u32,
    },
    /// An identifier that must not be empty was empty.
    #[error("{kind} must not be empty")]
    EmptyText {
        /// Which identifier was empty.
        kind: &'static str,
    },
    /// A string that is not 64 hexadecimal digits.
    #[error("hash must be 64 hexadecimal digits")]
    InvalidHashHex,
    /// An edge id outside the format: `[a-z0-9-]`, 1 to 64 characters, no leading or trailing `-`.
    #[error(
        "invalid edge id {value:?}: use [a-z0-9-], 1 to 64 characters, no leading or trailing '-'"
    )]
    InvalidEdgeId {
        /// The rejected value.
        value: String,
    },
    /// A source message id outside the format: 1 to 64 printable ASCII characters.
    #[error("invalid source message id {value:?}: use 1 to 64 printable ASCII characters")]
    InvalidSourceMessageId {
        /// The rejected value.
        value: String,
    },
    /// A log id that is not `<edge>/raw` or `<edge>/derived`.
    #[error("invalid log id {value:?}: expected <edge>/raw or <edge>/derived")]
    InvalidLogId {
        /// The rejected value.
        value: String,
    },
    /// A canonical identifier segment outside the format: lowercase `[a-z0-9-]`, 1 to 64 bytes, no leading or trailing `-`.
    #[error("invalid segment {value:?}: use lowercase letters, digits and dashes, e.g. \"tk-201\"")]
    InvalidSegment {
        /// The rejected value.
        value: String,
    },
    /// An engineering range with an end that is not finite, or `min` above `max`.
    #[error("invalid range: min {min} and max {max} must be finite with min <= max")]
    InvalidRange {
        /// The rejected lower end, as given.
        min: String,
        /// The rejected upper end, as given.
        max: String,
    },
    /// A unit of measure that is empty or longer than 32 characters.
    #[error("invalid unit of measure {value:?}: use 1 to 32 characters")]
    InvalidUnitOfMeasure {
        /// The rejected value.
        value: String,
    },
}

/// The first point at which a sequence of envelopes stops forming a valid chain.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("chain broken at index {index} (envelope {id}): {fault}")]
pub struct ChainError {
    /// Zero-based position of the failing envelope in the verified sequence.
    pub index: usize,
    /// Id carried by the failing envelope.
    pub id: SeqId,
    /// What is wrong with it.
    pub fault: ChainFault,
}

/// Why an envelope does not continue the chain.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ChainFault {
    /// The id is not the successor of the previous one: a gap, a duplicate, or reordering.
    #[error("{}: expected id {expected}, found {found}", unexpected_id_kind(*expected, *found))]
    UnexpectedId {
        /// Id that should come next.
        expected: SeqId,
        /// Id actually found.
        found: SeqId,
    },
    /// `prev_hash` does not match the previous envelope's hash
    /// (or the log's [`LogId::genesis`](crate::LogId::genesis) for its first envelope).
    #[error("expected prev_hash {expected}, found {found}")]
    BrokenLink {
        /// Hash the link should point to.
        expected: Hash32,
        /// `prev_hash` actually found.
        found: Hash32,
    },
    /// The previous id was `u64::MAX`, so nothing can follow it.
    #[error("no id can follow {last}")]
    SeqOverflow {
        /// The last valid id.
        last: SeqId,
    },
}

/// A later id means envelopes are missing; an earlier one means one was repeated or moved.
fn unexpected_id_kind(expected: SeqId, found: SeqId) -> &'static str {
    if found > expected {
        "gap"
    } else {
        "duplicate or reorder"
    }
}

/// An envelope that failed verification.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EnvelopeError {
    /// The stored hash does not match the hash recomputed from the contents.
    #[error("envelope {id}: stored hash {stored} does not match computed hash {computed}")]
    HashMismatch {
        /// Id of the envelope that failed.
        id: SeqId,
        /// Hash read from storage.
        stored: Hash32,
        /// Hash computed from the envelope's contents.
        computed: Hash32,
    },
}

/// Stored bytes that are not a valid envelope.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DecodeError {
    /// The input ends before a field does.
    #[error("truncated at byte {offset}: needed {needed}, {remaining} left")]
    Truncated {
        /// Where the field starts.
        offset: usize,
        /// Bytes the field needs.
        needed: usize,
        /// Bytes left in the input.
        remaining: usize,
    },
    /// Bytes are left over after a complete envelope.
    #[error("{count} trailing bytes after the envelope")]
    TrailingBytes {
        /// How many bytes are left over.
        count: usize,
    },
    /// An enum code that no variant has.
    #[error("unknown {field} code {code}")]
    UnknownCode {
        /// Which field held the code.
        field: &'static str,
        /// The unknown code.
        code: u8,
    },
    /// An option tag other than 0 or 1.
    #[error("invalid option tag {tag} at byte {offset}")]
    InvalidOptionTag {
        /// Where the tag is.
        offset: usize,
        /// The tag found.
        tag: u8,
    },
    /// Text that is not UTF-8.
    #[error("invalid UTF-8 text at byte {offset}")]
    InvalidUtf8 {
        /// Where the text's length prefix starts.
        offset: usize,
    },
    /// A field decoded but is not a valid domain value (an id of 0, an empty name).
    #[error("invalid value")]
    InvalidValue(#[from] ValueError),
    /// The envelope decoded but its stored hash does not match its contents.
    #[error("hash check failed")]
    Hash(#[from] EnvelopeError),
    /// A field states a length over its limit; refused before it is read.
    #[error("{field} longer than its limit of {limit} bytes")]
    Oversized {
        /// Which field.
        field: &'static str,
        /// The limit, from settings.
        limit: usize,
    },
}

/// Cause reported by an adapter, kept opaque so core stays free of adapter types.
pub type AdapterError = Box<dyn std::error::Error + Send + Sync + 'static>;

/// Failure of a [`Source`](crate::Source).
#[derive(Debug, thiserror::Error)]
pub enum SourceError {
    /// Far-side data was malformed; retry on the host's long wait.
    #[error("malformed source data")]
    MalformedData(#[source] AdapterError),
    /// The owned child exited or its pipe closed; restart admission is bounded.
    #[error("source process crashed")]
    ProcessCrashed(#[source] AdapterError),
    /// Credential-redacted, single-line compatibility refusal from a reviewed host.
    /// Terminal: a retry cannot change the package's supported version range.
    #[error("{0}")]
    IncompatibleVersion(String),
    /// The package does not offer the requested read capability.
    #[error("source capability is unsupported")]
    Unsupported,
    /// Could not establish or re-establish the session with the device or broker.
    ///
    /// Not terminal: the source keeps trying and records gaps meanwhile.
    #[error("connect failed")]
    Connect(#[source] AdapterError),
    /// The client's own certificate has expired: no session is opened until
    /// it is replaced.
    ///
    /// Not terminal on its own: an operator can replace the certificate and the
    /// source picks it up without a restart.
    #[error("client certificate expired")]
    ClientCertificateExpired(#[source] AdapterError),
    /// Configuration on this side that a human must fix before the source can
    /// run at all: a missing client certificate, an unreadable password file,
    /// a bad security setup. Terminal — retrying cannot help.
    #[error("source configuration error")]
    Configuration(#[source] AdapterError),
    /// Could not list the device's channels.
    #[error("browse failed")]
    Browse(#[source] AdapterError),
    /// The session failed while receiving readings.
    ///
    /// Not terminal: the source reconnects on its own and records a gap.
    #[error("receive failed")]
    Receive(#[source] AdapterError),
}

impl SourceError {
    /// Whether this failure is terminal: the source cannot run until a human
    /// changes the configuration, so retrying is pointless. The caller stops
    /// this source and fails loudly, rather than looping or exiting as if all
    /// were well. Every other failure is transient or operator-recoverable
    /// while the source keeps trying.
    pub fn is_terminal(&self) -> bool {
        matches!(
            self,
            Self::Configuration(_) | Self::Unsupported | Self::IncompatibleVersion(_)
        )
    }
}

/// Failure of a [`LogStore`](crate::LogStore).
#[derive(Debug, thiserror::Error)]
pub enum LogStoreError {
    /// The underlying storage failed. For `append`, nothing from the batch was stored.
    #[error("log storage failed")]
    Storage(#[source] AdapterError),
    /// No further sequence id is available.
    #[error("log is full")]
    Sequence(#[from] ValueError),
    /// A stored envelope does not match its hash.
    #[error("log is corrupt")]
    Corrupt(#[from] EnvelopeError),
    /// Stored envelopes do not form a valid chain.
    #[error("log chain is broken")]
    Chain(#[from] ChainError),
}

/// Failure of a [`LogImport`](crate::LogImport). On any error, nothing
/// from the batch was stored and the head is unchanged.
#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    /// The batch does not continue the log's chain: a gap, ids out of order,
    /// a broken link, or a chain sealed for another log.
    #[error("batch does not chain")]
    Chain(#[source] ChainError),
    /// An envelope has the id of a stored one but a different hash.
    /// A security event: the store also raises an alarm.
    #[error("fork in {log} at {id}: stored {stored}, received {received}")]
    Fork {
        /// The log being imported into.
        log: LogId,
        /// The id present in both.
        id: SeqId,
        /// Hash already stored at that id.
        stored: Hash32,
        /// Hash received for that id.
        received: Hash32,
    },
    /// The underlying storage failed.
    #[error("log storage failed")]
    Storage(#[source] AdapterError),
    /// A stored envelope read for comparison does not match its hash.
    #[error("log is corrupt")]
    Corrupt(#[from] EnvelopeError),
}

/// Failure of a [`RowReader`](crate::RowReader).
#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    /// The underlying storage failed.
    #[error("row storage failed")]
    Storage(#[source] AdapterError),
    /// A stored envelope does not match its hash.
    #[error("row data is corrupt")]
    Corrupt(#[from] EnvelopeError),
}

/// Failure of a [`Sink`](crate::Sink) that it cannot recover from.
#[derive(Debug, thiserror::Error)]
pub enum SinkError {
    /// Destination did not confirm an orderly delivery or shutdown.
    #[error("destination confirmation failed")]
    Delivery(#[source] AdapterError),
    /// The Sink's own position store failed beyond retrying.
    #[error("sink position store failed")]
    Position(#[source] AdapterError),
}

/// Error from [`MappingApply::apply`](crate::MappingApply::apply).
#[derive(Debug, thiserror::Error)]
pub enum MappingApplyError {
    /// The stored mapping differs from the exported base; re-export and start again.
    #[error(
        "stale mapping base (stored digest: {stored}, expected: {expected}); re-export to a new file with `mapping export --out <file>` and review again. Tags that would be lost:\n{lost}"
    )]
    StaleBase {
        /// The digest currently in the stored mapping.
        stored: String,
        /// The digest captured by the export (or an acknowledged legacy review).
        expected: String,
        /// Mapped tags absent from the proposed mapping, or an explicit empty list.
        lost: String,
    },
    /// A mapping validation error.
    #[error("{0}")]
    Validation(String),
    /// An I/O or other error.
    #[error("{0}")]
    Other(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configuration_and_version_refusals_are_terminal() {
        let other: AdapterError = "x".into();
        assert!(SourceError::Configuration("missing cert".into()).is_terminal());
        assert!(SourceError::IncompatibleVersion("unsupported peer version".into()).is_terminal());
        assert!(!SourceError::Connect("x".into()).is_terminal());
        assert!(!SourceError::ClientCertificateExpired("x".into()).is_terminal());
        assert!(!SourceError::Browse("x".into()).is_terminal());
        assert!(!SourceError::Receive(other).is_terminal());
    }

    fn unexpected(expected: u64, found: u64) -> String {
        ChainFault::UnexpectedId {
            expected: SeqId::new(expected).unwrap(),
            found: SeqId::new(found).unwrap(),
        }
        .to_string()
    }

    #[test]
    fn later_id_is_reported_as_gap() {
        assert_eq!(unexpected(3, 5), "gap: expected id 3, found 5");
    }

    #[test]
    fn earlier_id_is_reported_as_duplicate_or_reorder() {
        assert_eq!(
            unexpected(3, 2),
            "duplicate or reorder: expected id 3, found 2"
        );
    }
}
