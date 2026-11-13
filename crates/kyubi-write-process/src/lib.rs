//! Shared write-package mechanism: bounded line frames, the package-side
//! server and the manifest builder. Approval, audit, retry identity and
//! readback stay in the gateway; protocols stay in each package.
pub mod frame;
pub mod package;
pub mod server;

/// Package exchange failure; never carries settings or values.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Pipe closed or unreadable.
    #[error("write package connection closed")]
    Io,
    /// Invalid, uncorrelated or oversized exchange.
    #[error("write contract rejected")]
    Protocol,
}
