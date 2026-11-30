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
/// Whether a character can hide or reorder a concept label on screen: every control (Cc) and
/// every format character (Cf, by the Unicode data), which holds every Bidi_Control code point,
/// zero-width joiners and spaces, the soft hyphen and invisible operators.
pub fn wording_control(c: char) -> bool {
    use icu_properties::{CodePointMapData, props::GeneralCategory};
    c.is_control() || CodePointMapData::<GeneralCategory>::new().get(c) == GeneralCategory::Format
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_format_character_is_refused_and_letters_are_not() {
        for c in [
            '\u{061c}',
            '\u{200b}',
            '\u{200d}',
            '\u{200e}',
            '\u{202e}',
            '\u{2066}',
            '\u{00ad}',
            '\u{2062}',
            '\u{feff}',
            '\u{e0001}',
            '\u{0007}',
        ] {
            assert!(super::wording_control(c), "{:04x}", u32::from(c));
        }
        for c in ['a', 'ü', 'ポ', '水', ' ', '-'] {
            assert!(!super::wording_control(c), "{c}");
        }
    }
}

/// Human-facing wording and the fallback step that supplied it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RenderedLabel {
    /// Wording shown to the reader.
    pub text: String,
    /// Why this wording was selected.
    pub source: LabelSource,
}
/// A meaning as an output keeps it: the permanent number readings store, and apart from them the
/// label in the output's language with the step that supplied it. A new label is a new label row,
/// never a change to stored readings.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConceptLabel {
    /// Permanent concept number.
    pub concept: std::num::NonZeroU32,
    /// Language of the wording; none for the dictionary's own or the frozen key.
    pub language: Option<String>,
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
        kyubi_core::kinds::owner::<context_audit::MappingChange>(),
        kyubi_core::kinds::owner::<access_audit::AccessAudit>(),
        kyubi_core::kinds::owner::<evidence::Evidence>(),
        kyubi_core::kinds::owner::<evidence::Decision>(),
    ]
}
