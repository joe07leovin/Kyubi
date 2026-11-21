#![deny(
    missing_debug_implementations,
    clippy::allow_attributes_without_reason,
    clippy::missing_errors_doc,
    clippy::missing_panics_doc
)]
//! Business records and actions. Owns its record kinds (`config/kinds.toml`): only this crate
//! encodes and decodes them; the core seals and verifies their bytes.

pub mod business;
pub mod business_action;
pub mod business_action_audit;
pub mod business_execution;
pub mod business_presentation;

/// The owners of this crate's kinds, for a reader built by the composition root.
pub fn owners() -> Vec<Box<dyn kyubi_core::KindOwner>> {
    vec![
        kyubi_core::kinds::owner::<business::BusinessObservation>(),
        kyubi_core::kinds::owner::<business_action_audit::BusinessActionAudit>(),
        kyubi_core::kinds::owner::<business_execution::BusinessExecutionRecord>(),
    ]
}
