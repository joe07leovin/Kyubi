//! Shared write-package mechanism: bounded line frames, the package-side
//! server and the manifest builder. Approval, audit, retry identity and
//! readback stay in the gateway; protocols stay in each package.
pub mod frame;
pub mod package;
pub mod server;
/// Run-time package documents, the same mechanism sources and destinations use.
pub use kyubi_process::data;

/// Run-time document key of a write package's declaration.
pub const DECLARATION: &str = "write.toml";
/// What the package can write: the reviewed run-time document when the
/// installed inventory carries one, else the compiled default; always checked.
pub fn declaration(default: &str) -> Result<kyubi_core::adapter_write::Declaration, String> {
    let declaration: kyubi_core::adapter_write::Declaration = data::toml(DECLARATION, default)?;
    declaration.validate()?;
    Ok(declaration)
}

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
