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
/// Whether a wording holds a character that can hide or reorder it on screen: any control (Cc),
/// any format character (Cf, by the Unicode data: every Bidi_Control code point, zero-width
/// spaces, the soft hyphen, invisible operators), except the two joiners where a language needs
/// them (UAX #31 section 2.3, as UTS #39 allows them): ZWNJ or ZWJ right after a virama (A2, B:
/// Hindi's half forms), and ZWNJ between two joining letters of the Arabic script (A1: Persian's
/// non-joining forms). A joiner anywhere else is refused.
pub fn wording_controlled(text: &str) -> bool {
    use icu_properties::{CodePointMapData, props::GeneralCategory};
    let categories = CodePointMapData::<GeneralCategory>::new();
    let chars: Vec<char> = text.chars().collect();
    chars.iter().enumerate().any(|(at, &c)| {
        if c.is_control() {
            return true;
        }
        if categories.get(c) != GeneralCategory::Format {
            return false;
        }
        match c {
            ZWNJ => !(after_virama(&chars, at) || between_arabic_joiners(&chars, at)),
            ZWJ => !after_virama(&chars, at),
            _ => true,
        }
    })
}

/// ZERO WIDTH NON-JOINER.
const ZWNJ: char = '\u{200c}';
/// ZERO WIDTH JOINER.
const ZWJ: char = '\u{200d}';

/// UAX #31 A2 and B: `$L $M* $V $M1* ZWJ|ZWNJ`, a letter (and its marks) then a virama (then
/// other combining marks) just before the joiner.
fn after_virama(chars: &[char], at: usize) -> bool {
    use icu_properties::{
        CodePointMapData,
        props::{CanonicalCombiningClass, GeneralCategory, GeneralCategoryGroup},
    };
    let classes = CodePointMapData::<CanonicalCombiningClass>::new();
    let categories = CodePointMapData::<GeneralCategory>::new();
    let mark = |c: char| GeneralCategoryGroup::Mark.contains(categories.get(c));
    let mut i = at;
    // $M1*: combining marks of a non-zero class other than the virama's.
    while i > 0 && {
        let class = classes.get(chars[i - 1]);
        class != CanonicalCombiningClass::NotReordered && class != CanonicalCombiningClass::Virama
    } {
        i -= 1;
    }
    if i == 0 || classes.get(chars[i - 1]) != CanonicalCombiningClass::Virama {
        return false;
    }
    i -= 1;
    // $M*, then $L.
    while i > 0 && mark(chars[i - 1]) {
        i -= 1;
    }
    i > 0 && GeneralCategoryGroup::Letter.contains(categories.get(chars[i - 1]))
}

/// UAX #31 A1 for the Arabic script: `$LJ $T* ZWNJ $T* $RJ`, a letter that joins on its left
/// (left or dual joining) and one that joins on its right (right or dual), only transparent
/// characters between, both letters of the Arabic script.
fn between_arabic_joiners(chars: &[char], at: usize) -> bool {
    use icu_properties::{
        CodePointMapData,
        props::{JoiningType, Script},
        script::ScriptWithExtensions,
    };
    let joining = CodePointMapData::<JoiningType>::new();
    let arabic = |c: char| ScriptWithExtensions::new().has_script(c, Script::Arabic);
    let before = chars[..at]
        .iter()
        .rev()
        .find(|c| joining.get(**c) != JoiningType::Transparent);
    let after = chars[at + 1..]
        .iter()
        .find(|c| joining.get(**c) != JoiningType::Transparent);
    matches!(
        (before, after),
        (Some(&b), Some(&a))
            if matches!(joining.get(b), JoiningType::LeftJoining | JoiningType::DualJoining)
                && matches!(joining.get(a), JoiningType::RightJoining | JoiningType::DualJoining)
                && arabic(b)
                && arabic(a)
    )
}

#[cfg(test)]
mod tests {
    use super::wording_controlled as controlled;

    #[test]
    fn every_format_character_is_refused_and_letters_are_not() {
        for c in [
            '\u{061c}',
            '\u{200b}',
            '\u{200c}',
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
            assert!(controlled(&format!("a{c}b")), "{:04x}", u32::from(c));
        }
        for word in ["a", "ü", "ポ", "水", " ", "-"] {
            assert!(!controlled(word), "{word}");
        }
    }

    /// The joiners a language needs are part of its words, nowhere else (UAX #31 section 2.3).
    #[test]
    fn joiners_pass_only_where_persian_and_hindi_need_them() {
        // Persian "mi-khaham" (I want): ZWNJ between two dual-joining Arabic letters.
        assert!(!controlled(
            "\u{645}\u{6cc}\u{200c}\u{62e}\u{648}\u{627}\u{647}\u{645}"
        ));
        // Hindi "kssa": ZWJ after the virama (half form); ZWNJ after it (explicit virama).
        assert!(!controlled("\u{915}\u{94d}\u{200d}\u{937}"));
        assert!(!controlled("\u{915}\u{94d}\u{200c}\u{937}"));
        // A joiner without its context: Latin, at either edge, after an Arabic letter that joins
        // nothing on its left (alef), ZWJ between Arabic letters, a virama with no letter, no
        // virama at all.
        for word in [
            "pu\u{200c}mp",
            "pu\u{200d}mp",
            "\u{200c}\u{645}\u{6cc}",
            "\u{645}\u{6cc}\u{200c}",
            "\u{627}\u{200c}\u{628}",
            "\u{645}\u{6cc}\u{200d}\u{62e}\u{648}",
            "\u{94d}\u{200d}\u{937}",
            "\u{915}\u{200d}\u{937}",
        ] {
            assert!(controlled(word), "{word:?}");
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
