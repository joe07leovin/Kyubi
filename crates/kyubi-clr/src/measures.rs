//! What an output writes of the measure each channel measures (the thesaurus, carried by the
//! format, docs/designs/output-tables.md "Measures by number"): the measure's permanent number,
//! its label in the output's language with the step that supplied it, and, for a format with a
//! labels table, one row per label the target does not hold yet, numbered after the last one of
//! its meaning and language and dated when the label took effect.
//!
//! The output's composition root injects them into its writer
//! ([`crate::writer::Writer::measuring`]), the way it injects the things its selection admits:
//! the writer looks a record's channel up once, never scans, and never reads a label itself.
use std::collections::BTreeMap;
use std::num::NonZeroU32;

use kyubi_context_contract::ConceptLabel;

/// A meaning and the language a label of it is in (`""` for the dictionary's own wording).
pub type LabelKey = (NonZeroU32, String);

/// One channel's measure: its label and when that label took effect (milliseconds since the
/// Unix epoch: the sealed time of its label-in-force record, never a host's clock).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Measured {
    pub label: ConceptLabel,
    pub since_ms: i64,
}

impl Measured {
    /// The meaning and language this label is numbered under.
    #[must_use]
    pub fn key(&self) -> LabelKey {
        (
            self.label.concept,
            self.label.language.clone().unwrap_or_default(),
        )
    }

    /// The step that supplied the label, by its data name (`output`, `site`, ...).
    #[must_use]
    pub fn source(&self) -> String {
        serde_json::to_value(self.label.source)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_default()
    }
}

/// Every channel's measure an output writes, and the number each label the target does not
/// hold yet is written under.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Measures {
    by_point: BTreeMap<String, Measured>,
    numbers: BTreeMap<LabelKey, u64>,
    version: String,
}

impl Measures {
    /// The measure of each channel, by its point id.
    #[must_use]
    pub fn new(by_point: BTreeMap<String, Measured>) -> Self {
        Self {
            by_point,
            numbers: BTreeMap::new(),
            version: String::new(),
        }
    }

    /// The same measures, with the number each label the target does not hold yet takes (the
    /// labels table's next number for its meaning and language) and the version of the labels
    /// written together (a digest of exactly what they hold).
    #[must_use]
    pub fn numbered(mut self, numbers: BTreeMap<LabelKey, u64>, version: String) -> Self {
        self.numbers = numbers;
        self.version = version;
        self
    }

    /// Each channel's measure, by point id.
    pub fn by_point(&self) -> &BTreeMap<String, Measured> {
        &self.by_point
    }

    /// The channel's measure: one lookup.
    #[must_use]
    pub fn of(&self, point: &str) -> Option<&Measured> {
        self.by_point.get(point)
    }

    /// The number a label not in the target yet is written under; none: it is there already.
    #[must_use]
    pub fn number(&self, key: &LabelKey) -> Option<u64> {
        self.numbers.get(key).copied()
    }

    pub fn version(&self) -> &str {
        &self.version
    }

    /// The version of a set of labels: a digest of exactly what it holds. The same labels in any
    /// order have one version; labels of one meaning that differ only in their text are two.
    #[must_use]
    pub fn version_of<'a>(labels: impl IntoIterator<Item = &'a ConceptLabel>) -> String {
        use sha2::{Digest as _, Sha256};
        let source =
            |label: &ConceptLabel| serde_json::to_string(&label.source).unwrap_or_default();
        let mut sorted: Vec<&ConceptLabel> = labels.into_iter().collect();
        sorted.sort_by(|a, b| {
            (a.concept, &a.language, &a.text, source(a)).cmp(&(
                b.concept,
                &b.language,
                &b.text,
                source(b),
            ))
        });
        sorted.dedup();
        let bytes = serde_json::to_vec(&sorted).unwrap_or_default();
        kyubi_fs::hex::encode(&Sha256::digest(bytes))[..32].to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kyubi_context_contract::LabelSource;

    fn label(concept: u32, text: &str) -> Option<ConceptLabel> {
        Some(ConceptLabel {
            concept: NonZeroU32::new(concept)?,
            language: Some("pt".into()),
            text: text.into(),
            source: LabelSource::Output,
        })
    }

    /// The same labels in any order have one version; labels of one meaning that differ only in
    /// their text are two labels, never one.
    #[test]
    fn the_labels_version_holds_each_text() -> Result<(), &'static str> {
        let a = label(151, "Temperatura").ok_or("a label")?;
        let b = label(151, "Temperatura do ar").ok_or("a label")?;
        assert_eq!(
            Measures::version_of([&a, &b]),
            Measures::version_of([&b, &a])
        );
        assert_eq!(
            Measures::version_of([&a, &b, &a]),
            Measures::version_of([&a, &b])
        );
        assert_ne!(Measures::version_of([&a, &b]), Measures::version_of([&a]));
        Ok(())
    }
}
