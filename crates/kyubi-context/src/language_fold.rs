//! Word comparison for declared language packs.
//!
//! A word and every pattern of its language's `[fold]` table go through the same steps, so a
//! pattern written in capitals or composed differently still matches: NFKC, then full Unicode case
//! folding (`ß` and `SS` compare equal, which plain lowercase does not do), then the literal
//! substitutions, then removal of combining marks on letters of the scripts the file lists, then
//! separators and white space collapsed to one space. Marks are removed per script: a Latin accent
//! is spelling, a Japanese kana's voicing mark (dakuten, `か` against `が`) is a different word, so
//! a Japanese file lists no script there.
//!
//! Gap, said: text with no spaces between words (Japanese, Chinese, Thai) is compared as one word;
//! nothing here splits it into words.
use icu_properties::{
    CodePointMapData, PropertyParser,
    props::{DefaultIgnorableCodePoint, Script},
};
use serde::Deserialize;
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

/// Comparison settings read from a language pack's `[fold]` table.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fold {
    /// Compare using full Unicode case folding.
    pub case: bool,
    /// Scripts (Unicode names, `"Latin"`) whose combining marks are removed after decomposing:
    /// marks on letters of any other script are kept. Empty keeps every mark.
    pub strip_marks: Vec<String>,
    /// Literal substitutions, in priority order at each input position.
    pub replace: Vec<(String, String)>,
    /// Literal separators that become spaces between words.
    pub separators: Vec<String>,
    /// `strip_marks` resolved by [`Fold::prepared`].
    #[serde(skip)]
    mark_scripts: Vec<Script>,
}

impl Fold {
    /// Settings as a language file states them, before [`Fold::prepared`].
    pub fn new(
        case: bool,
        strip_marks: Vec<String>,
        replace: Vec<(String, String)>,
        separators: Vec<String>,
    ) -> Self {
        Self {
            case,
            strip_marks,
            replace,
            separators,
            mark_scripts: Vec::new(),
        }
    }

    /// The settings with every pattern folded the way text is (NFKC, then case folding when
    /// `case`), and the scripts of `strip_marks` resolved.
    ///
    /// # Errors
    /// An empty pattern, or a script name Unicode does not have.
    pub fn prepared(mut self) -> Result<Self, String> {
        if self.replace.iter().any(|(from, _)| from.is_empty())
            || self.separators.iter().any(String::is_empty)
        {
            return Err("empty fold pattern".into());
        }
        let parser = PropertyParser::<Script>::new();
        self.mark_scripts = self
            .strip_marks
            .iter()
            .map(|name| {
                parser
                    .get_strict(name)
                    .ok_or_else(|| format!("unknown script {name:?} in strip_marks"))
            })
            .collect::<Result<_, _>>()?;
        let case = self.case;
        let form = |text: &str| {
            let text: String = text.nfkc().collect();
            if case { case_fold(&text) } else { text }
        };
        for (from, to) in &mut self.replace {
            *from = form(from);
            *to = form(to);
        }
        for separator in &mut self.separators {
            *separator = form(separator);
        }
        if self.replace.iter().any(|(from, _)| from.is_empty())
            || self.separators.iter().any(String::is_empty)
        {
            return Err("a fold pattern folds to nothing".into());
        }
        Ok(self)
    }
}

/// Full Unicode case folding (not lowercase): `Straße` and `STRASSE` fold alike.
fn case_fold(text: &str) -> String {
    icu_casemap::CaseMapper::new()
        .fold_string(text)
        .into_owned()
}

/// The writing systems one word may mix: `config/script-mixes.toml`, or a site's own file.
#[derive(Debug, Clone)]
pub struct ScriptMixes {
    mixes: Vec<(Vec<Script>, Vec<char>)>,
}

/// One allowed mix as the file writes it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Mix {
    scripts: Vec<String>,
    #[serde(default)]
    symbols: String,
}

/// The file.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MixesFile {
    mix: Vec<Mix>,
}

/// The shipped mixes.
const SHIPPED_MIXES: &str = include_str!("../../../config/script-mixes.toml");

impl ScriptMixes {
    /// Read a mixes file; every script by its Unicode name (`"Latin"`).
    ///
    /// # Errors
    /// The text is not a mixes file, or names a script Unicode does not have.
    pub fn parse(text: &str) -> Result<Self, String> {
        let file: MixesFile = toml::from_str(text).map_err(|e| format!("script mixes: {e}"))?;
        let names = PropertyParser::<Script>::new();
        let mixes = file
            .mix
            .into_iter()
            .map(|mix| {
                let scripts = mix
                    .scripts
                    .iter()
                    .map(|name| {
                        names
                            .get_strict(name)
                            .ok_or_else(|| format!("script mixes: no Unicode script {name:?}"))
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                Ok((scripts, mix.symbols.chars().collect()))
            })
            .collect::<Result<_, String>>()?;
        Ok(Self { mixes })
    }

    /// The shipped mixes, read once.
    pub fn shipped() -> &'static Self {
        static SHIPPED: std::sync::OnceLock<ScriptMixes> = std::sync::OnceLock::new();
        SHIPPED.get_or_init(|| {
            #[allow(clippy::expect_used)]
            Self::parse(SHIPPED_MIXES).expect("the shipped script mixes are checked by a test")
        })
    }

    /// Whether a name part uses more than one writing system, by each character's
    /// Script_Extensions: a character several scripts share (`ー`, the Devanagari danda) counts for
    /// each, so a word is one script when one script holds every letter. A mixed word passes when
    /// one allowed mix holds every letter (one of its scripts, or one of its symbols). Characters
    /// common to all scripts and combining marks never count.
    pub fn mixed(&self, word: &str) -> bool {
        if word.is_ascii() {
            return false;
        }
        let scripts = icu_properties::script::ScriptWithExtensions::new();
        let letters: Vec<(char, Vec<Script>)> = word
            .chars()
            .filter_map(|c| {
                let set: Vec<Script> = scripts.get_script_extensions_val(c).iter().collect();
                (!set
                    .iter()
                    .all(|s| matches!(s, &Script::Common | &Script::Inherited | &Script::Unknown)))
                .then_some((c, set))
            })
            .collect();
        let Some((_, first)) = letters.first() else {
            return false;
        };
        if first
            .iter()
            .any(|script| letters.iter().all(|(_, set)| set.contains(script)))
        {
            return false;
        }
        !self.mixes.iter().any(|(allowed, symbols)| {
            letters.iter().all(|(c, set)| {
                symbols.contains(c) || set.iter().any(|script| allowed.contains(script))
            })
        })
    }
}

/// Whether a name part uses more than one Unicode writing system, by the shipped mixes
/// ([`ScriptMixes::mixed`]).
pub fn uses_multiple_scripts(word: &str) -> bool {
    ScriptMixes::shipped().mixed(word)
}

/// Return a comparison key without changing the original display wording.
/// Apply NFKC, optional full case folding, then the first matching substitution at each position.
/// Substitutions do not recursively consume their own output. Then remove the marks of the listed
/// scripts and collapse separators and whitespace to one space. Patterns are compared as
/// [`Fold::prepared`] left them.
pub fn fold(word: &str, rules: &Fold) -> String {
    // Ordinary alphanumeric tags need neither Unicode normalization nor separator work; case
    // folding of ASCII is ASCII lowercase.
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
    // Default-ignorable code points (among them the joiners Persian and Hindi keep) never make
    // two spellings differ.
    let ignorable = icu_properties::CodePointSetData::new::<DefaultIgnorableCodePoint>();
    let mut text: String = word.nfkc().filter(|c| !ignorable.contains(*c)).collect();
    if rules.case {
        text = case_fold(&text);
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
    if !rules.mark_scripts.is_empty() {
        let scripts = CodePointMapData::<Script>::new();
        let mut base = Script::Unknown;
        let mut kept = String::with_capacity(replaced.len());
        for c in replaced.nfd() {
            if is_combining_mark(c) {
                if rules.mark_scripts.contains(&base) {
                    continue;
                }
            } else {
                base = scripts.get(c);
            }
            kept.push(c);
        }
        replaced = kept.nfc().collect();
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
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn latin(replace: Vec<(String, String)>, separators: Vec<String>) -> Fold {
        Fold::new(true, vec!["Latin".into()], replace, separators)
            .prepared()
            .unwrap()
    }

    #[test]
    fn language_rules_compare_equivalent_spellings_and_keep_unrelated_scripts_distinct() {
        let rules = latin(
            vec![("ü".into(), "ue".into())],
            vec!["_".into(), "::".into()],
        );
        assert_eq!(fold("  ＦÜLL::Ni\u{301}vel__水 ", &rules), "fuell nivel 水");
        assert_ne!(fold("A", &rules), fold("А", &rules));
        let kept = Fold::new(false, vec![], vec![], vec![]).prepared().unwrap();
        assert_eq!(fold("Ni\u{301}vel", &kept), "Nível");
    }

    /// Full case folding, not lowercase: `ß` against `SS`, and the final sigma.
    #[test]
    fn case_folding_is_full_unicode_folding() {
        let rules = latin(vec![], vec![]);
        assert_eq!(fold("Straße", &rules), fold("STRASSE", &rules));
        assert_eq!(fold("ΣΟΦΟΣ", &rules), fold("σοφο\u{3c2}", &rules));
        assert_ne!("Straße".to_lowercase(), "STRASSE".to_lowercase());
    }

    /// A pattern written in capitals, or decomposed, matches the folded text all the same.
    #[test]
    fn patterns_are_folded_like_the_text() {
        let rules = latin(vec![("U\u{308}".into(), "UE".into())], vec!["＿".into()]);
        assert_eq!(fold("Füll＿Stand", &rules), "fuell stand");
        assert_eq!(fold("FU\u{308}LL_stand", &rules), "fuell stand");
    }

    /// Marks go only on the listed scripts: a kana's voicing mark is kept even where Latin
    /// accents go.
    #[test]
    fn marks_are_removed_per_script_and_never_a_kanas_voicing_mark() {
        let rules = latin(vec![], vec![]);
        assert_eq!(fold("Café", &rules), "cafe");
        assert_ne!(fold("ガス", &rules), fold("カス", &rules));
        assert_eq!(fold("ガス", &rules), "ガス");
        assert!(
            Fold::new(true, vec!["Klingon".into()], vec![], vec![])
                .prepared()
                .unwrap_err()
                .contains("Klingon")
        );
    }

    /// The joiners Persian and Hindi keep in a word do not make it another word.
    #[test]
    fn default_ignorables_do_not_part_two_spellings() {
        let rules = Fold::new(true, vec![], vec![], vec![]).prepared().unwrap();
        assert_eq!(
            fold("\u{645}\u{6cc}\u{200c}\u{62e}\u{648}\u{627}\u{647}\u{645}", &rules),
            fold("\u{645}\u{6cc}\u{62e}\u{648}\u{627}\u{647}\u{645}", &rules)
        );
        assert_eq!(
            fold("\u{915}\u{94d}\u{200d}\u{937}", &rules),
            fold("\u{915}\u{94d}\u{937}", &rules)
        );
        assert_eq!(fold("so\u{ad}da", &rules), "soda");
    }

    #[test]
    fn scripts_mixed_as_one_language_writes_them_are_not_flagged() {
        assert!(!uses_multiple_scripts("遠心ポンプ"));
        assert!(!uses_multiple_scripts("pHセンサー"));
        assert!(!uses_multiple_scripts("Mês 2"));
        assert!(uses_multiple_scripts("Мesswert"));
        assert!(uses_multiple_scripts("ポンプΩ"));
    }

    /// Script_Extensions: a character several scripts share counts for each of them and for no
    /// other: the Arabic-Indic digits in a Thaana word, the danda in Devanagari and Bengali, the
    /// kana prolonged sound mark in kana but not after Latin letters.
    #[test]
    fn a_character_shared_by_scripts_counts_for_each() {
        assert!(!uses_multiple_scripts("\u{78b}\u{663}"));
        assert!(!uses_multiple_scripts("ポンプー"));
        assert!(!uses_multiple_scripts("\u{915}\u{964}"));
        assert!(!uses_multiple_scripts("\u{995}\u{964}"));
        assert!(uses_multiple_scripts("Pumpeー"));
        assert!(uses_multiple_scripts("Pumpe\u{964}"));
    }

    /// The mixes come from data: Greek measure letters beside Latin ones pass, a Greek letter
    /// that looks like a Latin one does not; another file allows what it lists.
    #[test]
    fn allowed_mixes_come_from_the_mixes_file() {
        ScriptMixes::parse(SHIPPED_MIXES).unwrap();
        assert!(!uses_multiple_scripts("ΔP"));
        assert!(!uses_multiple_scripts("Δp_Filter"));
        assert!(!uses_multiple_scripts("λ-Sonde"));
        assert!(uses_multiple_scripts("\u{3a1}umpe"));
        let site = ScriptMixes::parse("[[mix]]\nscripts = [\"Latin\", \"Cyrillic\"]\n").unwrap();
        assert!(!site.mixed("Мesswert"));
        assert!(site.mixed("ΔP"));
        assert!(
            ScriptMixes::parse("[[mix]]\nscripts = [\"Klingon\"]\n")
                .unwrap_err()
                .contains("Klingon")
        );
    }
}
