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
/// Reused native driver, exposing SELECT cells without schema assumptions.
#[async_trait]
pub trait PollDatabase: Send {
    /// Execute the reviewed read-only query and return nullable text cells in projection order.
    async fn select(&mut self, query: &str) -> Result<Vec<Vec<Option<String>>>, Error>;
}
