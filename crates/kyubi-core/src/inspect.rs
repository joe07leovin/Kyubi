//! Bounded, read-only evidence browsing. Storage decoding remains in the existing WAL adapter.
use crate::{Hash32, LogId, LogKind, RecordRef, RecordType, SeqId, TimestampMs};
/// Compatibility default for summaries per page; explicit policy may choose another budget.
pub const PAGE_LIMIT: usize = crate::configuration::DEFAULT_INSPECTION_PAGE_RECORDS;
/// Compatibility default for records scanned; explicit policy may choose another budget.
pub const SCAN_LIMIT: usize = crate::configuration::DEFAULT_INSPECTION_SCAN_RECORDS;
/// Stable observed connection and resource identity.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct BusinessGroup {
    /// Dataset namespace.
    pub scope: String,
    /// Connector instance within the dataset.
    pub instance: String,
    /// Exact adapter-defined entity kind.
    pub entity: String,
}

/// Adapter-projected display fields for a sealed business observation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BusinessPreview {
    /// Grouping identity, independent of display labels.
    pub group: BusinessGroup,
    /// Vendor object identity within the group.
    pub external_id: String,
    /// Resource label, or the original entity kind as a fallback.
    pub resource: String,
    /// Vendor display identifier, or external ID as a fallback.
    pub label: String,
    /// Vendor-reported record status, when the adapter exposes one.
    pub status: Option<String>,
    /// Whether the latest sealed observation explicitly deleted the record.
    pub deleted: bool,
}

/// Compact immutable evidence; never a mutable mapping row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Evidence {
    /// Exact original log and sequence.
    pub reference: RecordRef,
    /// Stored envelope hash, verified by the existing decoder.
    pub hash: Hash32,
    /// Previous envelope hash; not a full-chain verification claim.
    pub previous: Hash32,
    /// Original canonical record kind.
    pub kind: RecordType,
    /// Local recorded time, where the record defines one.
    pub at: Option<TimestampMs>,
    /// Original device identity, not a current mapping overlay.
    pub device: Option<String>,
    /// Original channel identity if present.
    pub channel: Option<String>,
    /// Command correlation identity if present.
    pub command: Option<String>,
    /// Typed business metadata for the generic Business browser.
    pub business: Option<BusinessPreview>,
    /// Bounded human-readable summary.
    pub summary: String,
    /// Bounded original structured fields; payload previews are explicitly labelled.
    pub details: Vec<(String, String)>,
    /// Original typed references for cross-log navigation.
    pub links: Vec<RecordRef>,
}
/// A bounded page request; `after` is exclusive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageRequest {
    /// Raw, Mapping or Write chain; never combined into one ordering.
    pub kind: LogKind,
    /// Optional exact chain identity when following a reference; foreign edges must not resolve locally.
    pub expected: Option<LogId>,
    /// Exclusive cursor, None starts at the first record.
    pub after: Option<SeqId>,
    /// Filter expression bounded by the reader/controller captured inspection policy.
    pub query: String,
}
/// Result observed at one sampled head.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    /// Actual chain read.
    pub log: LogId,
    /// Compact summaries bounded by the captured page budget.
    pub records: Vec<Evidence>,
    /// Sampled acknowledged/durable head, not a projected message position.
    pub head: Option<SeqId>,
    /// Exclusive cursor for the next page, including nonmatching records scanned.
    pub through: Option<SeqId>,
    /// More records existed at this sampled head.
    pub more: bool,
}
/// Missing logs/refs are distinct from a decode/storage read failure.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InspectError {
    /// No such log/record is currently available; does not assert corruption.
    #[error("Unavailable: {0}")]
    Unavailable(String),
    /// Existing decoder/storage refused the read; no repair is attempted.
    #[error("Read failed: {0}")]
    ReadFailed(String),
    /// Invalid bounded query or unsupported chain.
    #[error("Invalid request: {0}")]
    InvalidRequest(String),
}
/// Synchronous read port owned by the UI's background worker, never its render thread.
pub trait EvidenceRead: Send {
    /// Return one page bounded by the reader's captured page and scan budgets.
    ///
    /// # Errors
    /// The request is invalid or the underlying evidence cannot be read.
    fn page(&mut self, request: &PageRequest) -> Result<Page, InspectError>;
    /// Observe only the existing acknowledged head; never changes selected rows.
    ///
    /// # Errors
    /// The underlying evidence head cannot be read.
    fn head(&mut self, kind: LogKind) -> Result<Option<SeqId>, InspectError>;
}
/// Validated AND-filter over bounded metadata. Time values are local epoch milliseconds.
#[derive(Debug, Clone)]
pub struct Filter(Vec<(String, String)>);
impl Filter {
    /// Supports device:, channel:, command:, kind:, entity:, after:, before:, plus plain text.
    ///
    /// # Errors
    /// A filter clause is malformed or exceeds the default filter budgets.
    pub fn parse(text: &str) -> Result<Self, InspectError> {
        Self::parse_with_policy(text, crate::configuration::InspectionPolicy::default())
    }
    /// Parse using the captured operator policy; query text never changes evidence identity.
    ///
    /// # Errors
    /// A filter clause is malformed or exceeds the supplied byte or clause budgets.
    pub fn parse_with_policy(
        text: &str,
        policy: crate::configuration::InspectionPolicy,
    ) -> Result<Self, InspectError> {
        if text.len() > policy.query_max_bytes.get() || text.chars().any(char::is_control) {
            return Err(InspectError::InvalidRequest(format!(
                "filter exceeds {} bytes or contains controls",
                policy.query_max_bytes
            )));
        }
        let mut terms = Vec::new();
        for term in text.split_whitespace() {
            let (key, value) = term
                .split_once(':')
                .filter(|(k, _)| {
                    matches!(
                        *k,
                        "device" | "channel" | "command" | "kind" | "entity" | "after" | "before"
                    )
                })
                .unwrap_or(("", term));
            if value.is_empty()
                || (matches!(key, "after" | "before") && value.parse::<i64>().is_err())
            {
                return Err(InspectError::InvalidRequest(format!(
                    "invalid {key} filter"
                )));
            }
            terms.push((key.into(), value.to_lowercase()));
        }
        Ok(Self(terms))
    }
    /// Filter original evidence only; no live mapping names are invented.
    pub fn matches(&self, e: &Evidence) -> bool {
        self.0.iter().all(|(key, value)| match key.as_str() {
            "after" => {
                e.at.is_some_and(|at| value.parse::<i64>().is_ok_and(|v| at.get() >= v))
            }
            "before" => {
                e.at.is_some_and(|at| value.parse::<i64>().is_ok_and(|v| at.get() <= v))
            }
            "device" => e
                .device
                .as_ref()
                .is_some_and(|s| s.to_lowercase().contains(value)),
            "channel" => e
                .channel
                .as_ref()
                .is_some_and(|s| s.to_lowercase().contains(value)),
            "command" => e
                .command
                .as_ref()
                .is_some_and(|s| s.to_lowercase().contains(value)),
            "entity" => {
                e.kind == RecordType::BusinessObservation
                    && e.details
                        .iter()
                        .any(|(key, kind)| key == "Entity kind" && kind.eq_ignore_ascii_case(value))
            }
            "kind" => format!("{:?}", e.kind).to_lowercase().contains(value),
            _ => format!(
                "{} {:?} {:?} {:?} {:?}",
                e.summary, e.device, e.channel, e.command, e.details
            )
            .to_lowercase()
            .contains(value),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn invalid_filters_are_explicit_not_empty_results() {
        assert!(Filter::parse("after:not-a-time").is_err());
        assert!(Filter::parse("device:").is_err());
        assert!(Filter::parse(&"a".repeat(257)).is_err());
        assert!(Filter::parse("command:one\nkind:raw").is_err());
        assert!(
            Filter::parse("device:PLC channel:abcd command:demo kind:command before:100 after:0")
                .is_ok()
        );
    }
}
