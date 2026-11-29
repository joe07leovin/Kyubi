//! Word comparison for declared language packs.
use serde::Deserialize;
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

/// Comparison settings read from a language pack's `[fold]` table.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fold {
    /// Compare using Unicode lowercase.
    pub case: bool,
    /// Remove combining marks after decomposing accented characters.
    pub strip_marks: bool,
    /// Literal substitutions, in priority order at each input position.
    pub replace: Vec<(String, String)>,
    /// Literal separators that become spaces between words.
    pub separators: Vec<String>,
}

/// Whether a name part uses more than one Unicode writing system. Spaces, digits
/// and combining marks shared across scripts do not by themselves flag a name.
pub fn uses_multiple_scripts(word: &str) -> bool {
    use icu_properties::{CodePointMapData, props::Script};
    if word.is_ascii() {
        return false;
    }
    let scripts = CodePointMapData::<Script>::new();
    let mut significant = word
        .chars()
        .map(|c| scripts.get(c))
        .filter(|s| !matches!(*s, Script::Common | Script::Inherited | Script::Unknown));
    significant
        .next()
        .is_some_and(|first| significant.any(|script| script != first))
}

/// Return a comparison key without changing the original display wording.
/// Apply NFKC, optional lowercase, then the first matching substitution at
/// each position. Substitutions do not recursively consume their own output.
/// Finally normalize marks and collapse separators and whitespace to one space.
pub fn fold(word: &str, rules: &Fold) -> String {
    // Ordinary alphanumeric tags need neither Unicode normalization nor separator work.
    if word.bytes().all(|b| b.is_ascii_alphanumeric())
        && rules.replace.is_empty()
        && rules
            .separators
            .iter()
            .all(|sep| sep.bytes().any(|b| !b.is_ascii_alphanumeric()))
    {
        return if rules.case {
            word.to_ascii_lowercase()
        } else {
            word.to_owned()
        };
    }
    let mut text: String = word.nfkc().collect();
    if rules.case {
        text = text.to_lowercase();
    }
    let mut rest = text.as_str();
    let mut replaced = String::new();
    while let Some(c) = rest.chars().next() {
        if let Some((from, to)) = rules
            .replace
            .iter()
            .find(|(from, _)| !from.is_empty() && rest.starts_with(from))
        {
            replaced.push_str(to);
            rest = &rest[from.len()..];
        } else {
            replaced.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    if rules.strip_marks {
        replaced = replaced
            .nfd()
            .filter(|c| !is_combining_mark(*c))
            .nfc()
            .collect();
    }
    let mut result = String::new();
    let mut gap = false;
    let mut rest = replaced.as_str();
    while let Some(c) = rest.chars().next() {
        if let Some(sep) = rules
            .separators
            .iter()
            .find(|s| !s.is_empty() && rest.starts_with(s.as_str()))
        {
            rest = &rest[sep.len()..];
            gap = true;
        } else {
            rest = &rest[c.len_utf8()..];
            if c.is_whitespace() {
                gap = true;
            } else {
                if gap && !result.is_empty() {
                    result.push(' ');
                }
                result.push(c);
                gap = false;
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_rules_compare_equivalent_spellings_and_keep_unrelated_scripts_distinct() {
        let mut rules = Fold {
            case: true,
            strip_marks: true,
            replace: vec![("ü".into(), "ue".into())],
            separators: vec!["_".into(), "::".into()],
        };
        assert_eq!(fold("  ＦÜLL::Ni\u{301}vel__水 ", &rules), "fuell nivel 水");
        assert_ne!(fold("A", &rules), fold("А", &rules));
        rules.case = false;
        rules.strip_marks = false;
        assert_eq!(fold("Ni\u{301}vel", &rules), "Nível");
    }
}
