//! `syntax.toml`: the engine's limits and which grammar each place uses. Every value is a
//! setting; zero or an unknown key is refused.
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::Path;

const SHIPPED: &str = include_str!("../syntax.toml");

/// Why settings or a pack were refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct Refused(pub String);

/// The limits and the grammar of each place.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// Longest text checked, bytes.
    pub text_bytes: usize,
    /// Most tokens one text may hold.
    pub tokens: usize,
    /// Most suggestions and did-you-mean names returned.
    pub suggestions: usize,
    /// Largest edit distance of a did-you-mean name.
    pub distance: usize,
    /// Edits within which a valid name the site does not have reads as a typo of a real one.
    pub typo: usize,
    /// Most trie nodes one search may visit.
    pub search_nodes: usize,
    /// Most model names held.
    pub names: usize,
    /// Longest model name kept, characters.
    pub name_chars: usize,
    /// Fewest examples grammar inference needs.
    pub infer_examples: usize,
    /// Largest grammar pack, bytes.
    pub pack_bytes: usize,
    /// Most segments one grammar may have.
    pub segments: usize,
    /// Most entries one table may have.
    pub table_entries: usize,
    /// Most values a naming pattern shows per position.
    pub pattern_values: usize,
    /// Distinct values above which a letters-and-digits position reads as type and number.
    pub typed_distinct: usize,
    /// The grammar of each place (`setup`, `rule`, `ask`), by pack name.
    pub contexts: BTreeMap<String, String>,
    /// The levels proposed for a naming pattern's positions by their shape.
    pub roles: crate::roles::RoleRules,
}

impl Settings {
    /// The shipped settings.
    ///
    /// # Panics
    /// Never: the shipped file is checked by a test.
    #[must_use]
    #[expect(clippy::expect_used, reason = "the shipped file is checked by a test")]
    pub fn shipped() -> Self {
        Self::parse(SHIPPED).expect("shipped syntax.toml")
    }

    /// Settings from text, checked whole.
    ///
    /// # Errors
    /// Not TOML, an unknown key, a zero, or a place without a grammar.
    pub fn parse(text: &str) -> Result<Self, Refused> {
        let settings: Self =
            toml::from_str(text).map_err(|e| Refused(format!("syntax settings: {e}")))?;
        let numbers = [
            ("text_bytes", settings.text_bytes),
            ("tokens", settings.tokens),
            ("suggestions", settings.suggestions),
            ("distance", settings.distance),
            ("typo", settings.typo),
            ("search_nodes", settings.search_nodes),
            ("names", settings.names),
            ("name_chars", settings.name_chars),
            ("infer_examples", settings.infer_examples),
            ("pack_bytes", settings.pack_bytes),
            ("segments", settings.segments),
            ("table_entries", settings.table_entries),
            ("pattern_values", settings.pattern_values),
            ("typed_distinct", settings.typed_distinct),
            (
                "roles.few_values",
                usize::try_from(settings.roles.few_values).unwrap_or(usize::MAX),
            ),
        ];
        if let Some((key, _)) = numbers.iter().find(|(_, v)| *v == 0) {
            return Err(Refused(format!("syntax settings: {key} must be above 0")));
        }
        if let Some((place, _)) = settings.contexts.iter().find(|(_, pack)| pack.is_empty()) {
            return Err(Refused(format!(
                "syntax settings: place {place} names no grammar"
            )));
        }
        Ok(settings)
    }

    /// `syntax.toml` beside the configuration, else the shipped settings.
    ///
    /// # Errors
    /// The file is there but cannot be read or is refused.
    pub fn for_config(config: &Path) -> Result<Self, Refused> {
        let path = config.with_file_name("syntax.toml");
        match std::fs::read_to_string(&path) {
            Ok(text) => Self::parse(&text).map_err(|e| Refused(format!("{}: {e}", path.display()))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::shipped()),
            Err(e) => Err(Refused(format!("{}: {e}", path.display()))),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn the_shipped_settings_hold_and_a_zero_or_unknown_key_is_refused() {
        let shipped = Settings::shipped();
        assert_eq!(shipped.contexts["setup"], "isa-5.1-tags");
        let zero = SHIPPED.replace("distance = 2", "distance = 0");
        assert!(
            Settings::parse(&zero)
                .unwrap_err()
                .0
                .contains("distance must be above 0")
        );
        let unknown = format!("{SHIPPED}\nextra = 1\n");
        assert!(Settings::parse(&unknown).is_err());
    }
}
