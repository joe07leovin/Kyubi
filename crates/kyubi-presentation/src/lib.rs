//! Presentation: caller-injected words (quality classes remain immutable domain facts) and the
//! terminal-independent appearance document.
//! Moved from kyubi-core unchanged (core split, leaves).

/// Terminal-independent appearance document shared by file and form consumers.
pub mod appearance;
#[cfg(feature = "arrow")]
pub mod arrow;

/// Failure while validating presentation.
#[derive(Debug, thiserror::Error)]
pub enum PresentationError {
    /// Quality words must be distinct nonempty single-line labels.
    #[error("Quality words must be distinct nonempty single-line labels")]
    QualityWords,
}

use kyubi_core::QualityClass;
/// One text table shared by payloads, readers and exports.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QualityWords {
    /// Explicitly good source quality.
    pub good: String,
    /// Indeterminate source quality.
    pub uncertain: String,
    /// Explicitly bad source quality.
    pub bad: String,
    /// Missing observation, not a value.
    pub gap: String,
}
include!(concat!(env!("OUT_DIR"), "/quality_words.rs"));
include!(concat!(env!("OUT_DIR"), "/gap_causes.rs"));

fn gap_cause_row(cause: kyubi_core::GapCause) -> (&'static str, &'static str) {
    GAP_CAUSES
        .iter()
        .find(|r| r.0 == cause.code())
        .map_or(("", ""), |r| (r.1, r.2))
}

/// A gap cause's published name, from the gap-cause table in `config/kinds.toml`.
pub fn gap_cause_name(cause: kyubi_core::GapCause) -> &'static str {
    gap_cause_row(cause).0
}

/// What a person reads for a gap cause, from the gap-cause table in `config/kinds.toml`.
pub fn gap_cause_word(cause: kyubi_core::GapCause) -> &'static str {
    gap_cause_row(cause).1
}
impl QualityWords {
    /// Select a supplied word without changing the underlying quality class.
    pub fn word(&self, class: QualityClass) -> &str {
        match class {
            QualityClass::Good => &self.good,
            QualityClass::Uncertain => &self.uncertain,
            QualityClass::Bad => &self.bad,
        }
    }
    /// Reject invisible, multiline or ambiguous labels.
    ///
    /// # Errors
    /// Quality words are empty, repeated or contain line breaks.
    pub fn validate(&self) -> Result<(), PresentationError> {
        let words = [&self.good, &self.uncertain, &self.bad, &self.gap];
        if words
            .iter()
            .any(|s| s.is_empty() || s.chars().any(char::is_control))
            || words
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len()
                != words.len()
        {
            return Err(PresentationError::QualityWords);
        }
        Ok(())
    }
}
