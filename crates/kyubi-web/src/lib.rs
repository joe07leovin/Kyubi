//! Local authenticated management adapter. Domain policy stays behind injected ports.
pub mod graph;
pub mod policy;
mod server;
pub mod workspace;

pub use server::{Launch, PairingHandoff, serve};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Version-one local management operation. Values are bounded by captured policy.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    /// Named operation, never an arbitrary method or URL.
    pub operation: String,
    /// Exact revision-bound operation arguments.
    #[serde(default)]
    pub arguments: Value,
}

/// Presentation application adapter, called on a single bounded worker.
/// Implementations delegate authoritative operations to the existing application ports.
pub trait Application: Send + 'static {
    /// Perform one admitted operation; no concurrent access to mutable draft state.
    fn handle(&mut self, request: Request) -> Result<Value, String>;
}
