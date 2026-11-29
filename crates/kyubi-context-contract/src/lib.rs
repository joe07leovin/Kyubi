#![deny(
    missing_debug_implementations,
    clippy::allow_attributes_without_reason,
    clippy::missing_errors_doc,
    clippy::missing_panics_doc
)]
//! Confirmed context and the records that carry it: context snapshots, mapping changes and
//! entrance access decisions. Owns these record kinds (`config/kinds.toml`): only this crate
//! encodes and decodes them.

/// Entrance decisions sealed in the access log.
pub mod access_audit;
pub mod context;
/// Mapping changes and the port that applies a reviewed mapping.
pub mod context_audit;
/// Confirmed temporal context evidence and projections.
pub mod context_rows;
/// Evidence for the context hub and its decisions.
pub mod evidence;
/// Approved changes to directed model links.
pub mod model_edition;
/// Sources a renderer may consult for the label of a permanent concept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LabelSource {
    /// Accepted wording in the output's requested language.
    Output,
    /// Accepted wording in the site's configured language.
    Site,
    /// Wording from the selected dictionary's base file.
    Dictionary,
    /// Permanent concept alias.
    Alias,
}
/// Whether a character can hide or reorder a concept label on screen.
/// Includes all Unicode Bidi_Control code points.
pub fn wording_control(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// Human-facing wording and the fallback step that supplied it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RenderedLabel {
    /// Wording shown to the reader.
    pub text: String,
    /// Why this wording was selected.
    pub source: LabelSource,
}
#[cfg(feature = "test-support")]
pub mod testing;

/// The owners of this crate's kinds, for a reader built by the composition root.
pub fn owners() -> Vec<Box<dyn kyubi_core::KindOwner>> {
    vec![
        kyubi_core::kinds::owner::<context_rows::Snapshot>(),
        kyubi_core::kinds::owner::<model_edition::ModelEdition>(),
        kyubi_core::kinds::owner::<context_audit::MappingChange>(),
        kyubi_core::kinds::owner::<access_audit::AccessAudit>(),
        kyubi_core::kinds::owner::<evidence::Evidence>(),
        kyubi_core::kinds::owner::<evidence::Decision>(),
    ]
}
