#![deny(
    missing_debug_implementations,
    clippy::allow_attributes_without_reason,
    clippy::missing_errors_doc,
    clippy::missing_panics_doc
)]
//! Frozen rules evidence, values and identities. Owns the rules record kinds
//! (`config/kinds.toml`): only this crate encodes, decodes and checks them; the core seals
//! their bytes and keeps them in the logs the table names.

pub mod rules;

/// The owners of this crate's kinds, for a reader built by the composition root.
pub fn owners() -> Vec<Box<dyn kyubi_core::KindOwner>> {
    vec![kyubi_core::kinds::owner::<rules::RulesRecord>()]
}
