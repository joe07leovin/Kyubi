//! The command handlers: what the command line runs over the engine and its libraries.
pub mod adapter_settings;
pub mod keys;
/// `kyubi kokonoe bookmark` and `resend`.
pub mod kokonoe;
pub mod log_view;
pub mod mapping_export;
pub mod mapping_import;
pub(crate) mod mapping_review;
pub(crate) mod names;
pub mod ontology_proposals;
pub mod settings;
pub(crate) mod workspace;
/// The workspace screen and its book export and import.
pub(crate) mod workspace_ui;
