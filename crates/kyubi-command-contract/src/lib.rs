#![deny(
    missing_debug_implementations,
    clippy::allow_attributes_without_reason,
    clippy::missing_errors_doc,
    clippy::missing_panics_doc
)]
//! Command requests, reviews and execution records. Owns their record kinds
//! (`config/kinds.toml`): only this crate encodes and decodes them.

pub mod command;
pub mod command_execution;
/// The canonical facts and digest a person's key signs for a write request.
pub mod request_digest;
#[cfg(feature = "test-support")]
pub mod testing;
/// What a write driver is given and answers: the adapter-facing write contract.
pub mod write;

/// The owners of this crate's kinds, for a reader built by the composition root.
pub fn owners() -> Vec<Box<dyn kyubi_core::KindOwner>> {
    vec![
        kyubi_core::kinds::owner::<command::CommandAudit>(),
        kyubi_core::kinds::owner::<command_execution::CommandExecutionRecord>(),
    ]
}
