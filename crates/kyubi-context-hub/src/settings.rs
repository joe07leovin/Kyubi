//! `hub.toml`: how much each producer counts, when a close call goes to a person, and the
//! bounds evidence is checked against.
use kyubi_context_contract::evidence::{Bounds, Source};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::Path;

const SHIPPED: &str = include_str!("../hub.toml");

/// Why settings or evidence were refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct Refused(pub String);

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Decide {
    conflict_ratio: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Limits {
    text_bytes: usize,
    reasons: usize,
    reason_bytes: usize,
    subjects: usize,
    why_bytes: usize,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    weights: BTreeMap<String, f64>,
    confidence: BTreeMap<String, f64>,
    decide: Decide,
    limits: Limits,
}

/// The hub's settings, checked whole.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    weights: BTreeMap<Source, f64>,
    confidence: BTreeMap<String, f64>,
    /// A runner-up at this share of the leader or more is a conflict.
    pub conflict_ratio: f64,
    /// Bounds evidence is checked against.
    pub bounds: Bounds,
    /// Most subjects held.
    pub subjects: usize,
    /// Longest why, bytes.
    pub why_bytes: usize,
}

impl Settings {
    /// The shipped settings.
    ///
    /// # Panics
    /// Never: the shipped file is checked by a test.
    #[must_use]
    #[expect(clippy::expect_used, reason = "the shipped file is checked by a test")]
    pub fn shipped() -> Self {
        Self::parse(SHIPPED).expect("shipped hub.toml")
    }

    /// Settings from text.
    ///
    /// # Errors
    /// Not TOML, an unknown key or source, a weight below 0 or not finite, a ratio outside
    /// (0, 1], a zero bound, or a producer without a weight.
    pub fn parse(text: &str) -> Result<Self, Refused> {
        let file: File = toml::from_str(text).map_err(|e| Refused(format!("hub settings: {e}")))?;
        let mut weights = BTreeMap::new();
        for (name, weight) in file.weights {
            let source = Source::parse(&name)
                .filter(|s| *s != Source::Person)
                .ok_or_else(|| {
                    Refused(format!(
                        "hub settings: {name} is not a producer (a person is not weighed)"
                    ))
                })?;
            if !weight.is_finite() || weight < 0.0 {
                return Err(Refused(format!(
                    "hub settings: the weight of {name} is a finite number of at least 0"
                )));
            }
            weights.insert(source, weight);
        }
        if let Some(missing) = Source::ALL
            .iter()
            .find(|s| **s != Source::Person && !weights.contains_key(s))
        {
            return Err(Refused(format!(
                "hub settings: {} has no weight",
                missing.name()
            )));
        }
        if let Some((word, _)) = file
            .confidence
            .iter()
            .find(|(_, w)| !w.is_finite() || **w < 0.0)
        {
            return Err(Refused(format!(
                "hub settings: the confidence {word} is a finite number of at least 0"
            )));
        }
        let ratio = file.decide.conflict_ratio;
        if !(ratio > 0.0 && ratio <= 1.0) {
            return Err(Refused(
                "hub settings: conflict_ratio is above 0 and at most 1".into(),
            ));
        }
        let l = file.limits;
        if [
            l.text_bytes,
            l.reasons,
            l.reason_bytes,
            l.subjects,
            l.why_bytes,
        ]
        .contains(&0)
        {
            return Err(Refused("hub settings: every limit is above 0".into()));
        }
        Ok(Self {
            weights,
            confidence: file.confidence,
            conflict_ratio: ratio,
            bounds: Bounds {
                text_bytes: l.text_bytes,
                reasons: l.reasons,
                reason_bytes: l.reason_bytes,
            },
            subjects: l.subjects,
            why_bytes: l.why_bytes,
        })
    }

    /// `hub.toml` beside the configuration, else the shipped settings.
    ///
    /// # Errors
    /// The file is there but cannot be read or is refused.
    pub fn for_config(config: &Path) -> Result<Self, Refused> {
        let path = config.with_file_name("hub.toml");
        match std::fs::read_to_string(&path) {
            Ok(text) => Self::parse(&text).map_err(|e| Refused(format!("{}: {e}", path.display()))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::shipped()),
            Err(e) => Err(Refused(format!("{}: {e}", path.display()))),
        }
    }

    /// The weight of a producer's confidence word (`high`, `medium`, `low`), if the settings
    /// know it.
    pub fn confidence(&self, word: &str) -> Option<f64> {
        self.confidence.get(&word.to_lowercase()).copied()
    }

    /// How much `source` counts.
    pub fn weight(&self, source: Source) -> f64 {
        self.weights.get(&source).copied().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shipped_settings_hold_and_contradictions_are_refused() {
        let shipped = Settings::shipped();
        assert!((shipped.weight(Source::Syntax) - 1.0).abs() < f64::EPSILON);
        for (from, to, why) in [
            ("syntax = 1.0", "syntax = -1.0", "at least 0"),
            ("syntax = 1.0", "people = 1.0", "not a producer"),
            ("learning = 1.0\n", "", "has no weight"),
            (
                "conflict_ratio = 0.75",
                "conflict_ratio = 1.5",
                "conflict_ratio",
            ),
            ("reasons = 8", "reasons = 0", "every limit"),
        ] {
            let error = Settings::parse(&SHIPPED.replace(from, to)).unwrap_err().0;
            assert!(error.contains(why), "{why}: {error}");
        }
        assert!(Settings::parse(&SHIPPED.replace("syntax = 1.0", "person = 1.0")).is_err());
    }
}
