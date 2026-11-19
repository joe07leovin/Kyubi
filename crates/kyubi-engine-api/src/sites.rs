//! The same bounded site observation for a plant and a central verified copy.
use crate::{LogName, Name};
use serde::{Deserialize, Serialize};
/// Observed site status; absence means no corresponding evidence has arrived.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Site {
    /// Enrolled site, or the box's own site before enrolment.
    pub site: Name,
    /// Original immutable box chain.
    pub log: LogName,
    /// Last durable sequence and seal hash.
    pub head: Option<Head>,
    /// Last authenticated link contact, Unix milliseconds.
    pub last_contact: Option<i64>,
    /// Last copied reading's receipt time at its source, Unix milliseconds.
    pub last_record_time: Option<i64>,
    /// Age of the newest copied reading; includes periods when a source produces no new data.
    pub delay_ms: Option<u64>,
    /// Saturating count of refused batches for this box.
    pub refusals: u64,
    /// Fixed, credential-free last refusal category.
    pub last_refusal: Option<String>,
    /// Whether this box's certificate has been revoked.
    pub revoked: bool,
}
/// Durable copied head, suitable for comparison with an independently verified source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Head {
    /// Last contiguous sequence.
    pub sequence: u64,
    /// Exact seal hash.
    pub hash: String,
}
