//! Native SQL row polling port; generic source lifecycle lives in kyubi-poll-source.
use crate::Error;
use async_trait::async_trait;
/// An immutable source row under a positive, increasing database key.
pub struct PollRow {
    /// Positive source primary key, never a local queue position.
    pub key: u64,
    /// Source-owned JSON text, retained verbatim in the reading payload.
    pub value: String,
    /// Optional source-owned Unix milliseconds.
    pub source_time_ms: Option<i64>,
}
/// Reused native driver; the source calls only connect, version discovery and SELECT.
#[async_trait]
pub trait PollDatabase: Send {
    /// Ordered immutable rows strictly after the stored key, under an explicit page limit.
    async fn poll(&mut self, after: u64, limit: usize) -> Result<Vec<PollRow>, Error>;
}
