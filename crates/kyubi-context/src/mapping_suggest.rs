//! Suggested ISA-95 parts from a browse path (ADR 0009, "Export"). Pure: the export adapter browses
//! the device and hands the names in; nothing is invented when the tree is too shallow.

/// One suggested part: a valid segment, and the original browse name it came from (kept as the
/// display name).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuggestedPart {
    /// The valid segment.
    pub segment: String,
    /// The browse name before it was turned into a segment.
    pub original: String,
}

/// The suggested parts of one variable. A part is `None` when the tree is too shallow, the name
/// leaves nothing usable, or (for `unit` and `area`) the name does not look like one; it is never
/// invented. There is no `site`: the site is not in a browse tree, it comes from `[edge]` config.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SuggestedParts {
    /// The variable's own name, without its parent's name as a prefix.
    pub signal: Option<SuggestedPart>,
    /// Its parent folder.
    pub equipment: Option<SuggestedPart>,
    /// The folder above the equipment, only if its name looks like a unit (`U200`, `Line 3`).
    pub unit: Option<SuggestedPart>,
    /// The folder above the unit, only if its name looks like an area (`Area 2`, `Zone B`).
    pub area: Option<SuggestedPart>,
}

/// Suggests the parts for a variable from its browse names, root first, the variable last
/// (without the `Objects` root). A child's name loses its parent's name as a prefix
/// (`ScalarStaticMass` / `ScalarStaticMassBoolean` gives `boolean`).
pub fn suggest_parts<S: AsRef<str>>(browse_path: &[S], max_bytes: usize) -> SuggestedParts {
    let names: Vec<&str> = browse_path.iter().map(AsRef::as_ref).collect();
    let count = names.len();
    // The part `nearest` places up from the variable (0 is the variable itself).
    let part = |nearest: usize, wanted: fn(&str) -> bool| -> Option<SuggestedPart> {
        let original = *names.get(count.checked_sub(nearest + 1)?)?;
        if !wanted(original) {
            return None;
        }
        let parent = count.checked_sub(nearest + 2).map(|i| names[i]);
        let text = parent
            .and_then(|p| strip_parent_prefix(original, p))
            .unwrap_or(original);
        Some(SuggestedPart {
            segment: suggest_segment_with_limit(text, max_bytes)?,
            original: original.to_owned(),
        })
    };
    SuggestedParts {
        signal: part(0, |_| true),
        equipment: part(1, |_| true),
        unit: part(2, looks_like_unit),
        area: part(3, looks_like_area),
    }
}

/// `child` without `parent` as a prefix, if `parent` is a prefix (ignoring case) that ends at a
/// word boundary (a separator, or a capital letter) and something is left.
pub fn strip_parent_prefix<'a>(child: &'a str, parent: &str) -> Option<&'a str> {
    let mut child_chars = child.char_indices();
    for p in parent.chars() {
        let (_, c) = child_chars.next()?;
        if !c.to_lowercase().eq(p.to_lowercase()) {
            return None;
        }
    }
    let rest = &child[child_chars.next().map_or(child.len(), |(i, _)| i)..];
    let boundary = rest
        .chars()
        .next()
        .is_some_and(|c| !c.is_alphanumeric() || c.is_uppercase());
    let rest = rest.trim_start_matches(|c: char| !c.is_alphanumeric());
    (!parent.is_empty() && boundary && rest.chars().any(char::is_alphabetic)).then_some(rest)
}

/// Whether a folder name looks like a unit: `U200`, `Unit 2`, `Line-3`, `Cell4`, `Train A1`.
pub fn looks_like_unit(name: &str) -> bool {
    let lower = name.to_lowercase();
    ["unit", "line", "cell", "train", "u"].iter().any(|word| {
        lower.strip_prefix(word).is_some_and(|rest| {
            let rest = rest.trim_start_matches([' ', '-', '_']);
            rest.chars().next().is_some_and(|c| c.is_ascii_digit())
        })
    })
}

/// Whether a folder name looks like an area: `Area 2`, `Zone-B`, `Hall3`, `Building 7`, or a name
/// that ends in one of those words (`Salts Area`).
pub fn looks_like_area(name: &str) -> bool {
    let lower = name.to_lowercase();
    let last = lower.rsplit([' ', '-', '_']).next().unwrap_or_default();
    if lower.len() > last.len() && ["area", "zone", "hall", "building"].contains(&last) {
        return true;
    }
    ["area", "zone", "hall", "building"].iter().any(|word| {
        lower.strip_prefix(word).is_some_and(|rest| {
            let rest = rest.trim_start_matches([' ', '-', '_']);
            rest.chars().next().is_some_and(char::is_alphanumeric)
        })
    })
}

/// Turns free text into a valid segment where that is possible: lowercase, common non-ASCII
/// letters transliterated (`ä` → `ae`, `ø` → `oe`), other characters become `-`, runs of `-`
/// collapse, ends are trimmed. `None` if nothing is left.
pub fn suggest_segment(text: &str) -> Option<String> {
    suggest_segment_with_limit(text, usize::MAX)
}
/// Apply the existing normalization with the segment budget supplied by the selected pack.
pub fn suggest_segment_with_limit(text: &str, max_bytes: usize) -> Option<String> {
    let mut out = String::new();
    let mut push = |s: &str| {
        for c in s.chars() {
            if c.is_ascii_alphanumeric() {
                out.push(c.to_ascii_lowercase());
            } else if !out.is_empty() && !out.ends_with('-') {
                out.push('-');
            }
        }
    };
    for c in text.chars() {
        match transliterate(c) {
            Some(t) => push(t),
            None => push(c.encode_utf8(&mut [0; 4])),
        }
    }
    let out = out.trim_end_matches('-');
    let out = &out[..out.len().min(max_bytes)];
    let out = out.trim_end_matches('-');
    (!out.is_empty()).then(|| out.to_owned())
}

/// A name as a person reads it: split at `_`, `.`, `-`, spaces and case changes, each word
/// capitalised (`step-up`, `StepUp` and `STEP_UP` give `Step Up`). The reverse of
/// [`suggest_segment`] as far as words go; the stored form stays the segment.
pub fn readable_name(text: &str) -> String {
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    let chars: Vec<char> = text.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if matches!(c, '_' | '.' | '-') || c.is_whitespace() {
            words.push(std::mem::take(&mut word));
            continue;
        }
        let previous = i.checked_sub(1).map(|p| chars[p]);
        let next = chars.get(i + 1);
        let boundary = c.is_uppercase()
            && previous.is_some_and(|p| {
                p.is_lowercase() || (p.is_uppercase() && next.is_some_and(|n| n.is_lowercase()))
            });
        if boundary {
            words.push(std::mem::take(&mut word));
        }
        word.push(c);
    }
    words.push(word);
    words
        .iter()
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut chars = w.chars();
            chars.next().map_or_else(String::new, |first| {
                first.to_uppercase().chain(chars).collect::<String>()
            })
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// ASCII spelling of a non-ASCII Latin letter, or `None` for anything else.
fn transliterate(c: char) -> Option<&'static str> {
    Some(match c {
        'ä' | 'Ä' | 'æ' | 'Æ' => "ae",
        'ö' | 'Ö' | 'ø' | 'Ø' | 'œ' | 'Œ' => "oe",
        'ü' | 'Ü' => "ue",
        'ß' => "ss",
        'å' | 'Å' => "aa",
        'þ' | 'Þ' => "th",
        'à' | 'á' | 'â' | 'ã' | 'ā' | 'ă' | 'ą' | 'À' | 'Á' | 'Â' | 'Ã' | 'Ā' | 'Ă' | 'Ą' => {
            "a"
        }
        'ç' | 'ć' | 'č' | 'Ç' | 'Ć' | 'Č' => "c",
        'ď' | 'đ' | 'ð' | 'Ď' | 'Đ' | 'Ð' => "d",
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ę' | 'ě' | 'È' | 'É' | 'Ê' | 'Ë' | 'Ē' | 'Ę' | 'Ě' => {
            "e"
        }
        'ì' | 'í' | 'î' | 'ï' | 'ī' | 'Ì' | 'Í' | 'Î' | 'Ï' | 'Ī' => "i",
        'ł' | 'Ł' => "l",
        'ñ' | 'ń' | 'ň' | 'Ñ' | 'Ń' | 'Ň' => "n",
        'ò' | 'ó' | 'ô' | 'õ' | 'ō' | 'ő' | 'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ō' | 'Ő' => "o",
        'ř' | 'Ř' => "r",
        'ś' | 'š' | 'ş' | 'Ś' | 'Š' | 'Ş' => "s",
        'ť' | 'ţ' | 'Ť' | 'Ţ' => "t",
        'ù' | 'ú' | 'û' | 'ū' | 'ů' | 'ű' | 'Ù' | 'Ú' | 'Û' | 'Ū' | 'Ů' | 'Ű' => "u",
        'ý' | 'ÿ' | 'Ý' => "y",
        'ź' | 'ż' | 'ž' | 'Ź' | 'Ż' | 'Ž' => "z",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(path: &[&str]) -> [Option<String>; 4] {
        let p = suggest_parts(path, 64);
        [p.signal, p.equipment, p.unit, p.area].map(|x| x.map(|x| x.segment.to_string()))
    }

    fn s(x: &str) -> Option<String> {
        Some(x.to_owned())
    }

    #[test]
    fn opc_plc_paths_suggest_no_unit_or_area() {
        assert_eq!(
            parts(&["OpcPlc", "Telemetry", "Basic", "StepUp"]),
            [s("stepup"), s("basic"), None, None]
        );
    }

    #[test]
    fn a_childs_name_loses_its_parents_prefix() {
        assert_eq!(
            parts(&["Scalar_Static_Mass", "Scalar_Static_Mass_Boolean"]),
            [s("boolean"), s("scalar-static-mass"), None, None]
        );
        assert_eq!(
            parts(&["OpcPlc", "Telemetry", "Fast", "FastUInt1"]),
            [s("uint1"), s("fast"), None, None]
        );
        // Not at a word boundary, or nothing left: the name stays.
        assert_eq!(parts(&["Tank", "Tankful"])[0], s("tankful"));
        assert_eq!(parts(&["Level", "Level"])[0], s("level"));
        assert_eq!(parts(&["Tank", "Tank1"])[0], s("tank1"));
        assert_eq!(strip_parent_prefix("TankLevel", "Tank"), Some("Level"));
        assert_eq!(strip_parent_prefix("Tank-Level", "tank"), Some("Level"));
    }

    #[test]
    fn unit_and_area_only_when_the_names_look_like_them() {
        assert_eq!(
            parts(&["Plant", "Site", "Area 2", "U200", "TK201", "Level"]),
            [s("level"), s("tk201"), s("u200"), s("area-2")]
        );
        assert_eq!(
            parts(&["Salts", "Building", "Tank", "Level"]),
            [s("level"), s("tank"), None, None]
        );
        assert!(looks_like_unit("Line-3") && looks_like_unit("Unit 2"));
        assert!(!looks_like_unit("Unit") && !looks_like_unit("Utility"));
        assert!(looks_like_area("Zone B") && !looks_like_area("Area"));
    }

    #[test]
    fn shallow_trees_leave_parts_empty() {
        assert_eq!(parts(&["Level"]), [s("level"), None, None, None]);
        assert_eq!(
            parts(&["TK-201", "Level"]),
            [s("level"), s("tk-201"), None, None]
        );
        assert_eq!(parts(&[]), [None, None, None, None]);
    }

    #[test]
    fn unusable_names_are_left_empty_not_invented() {
        assert_eq!(
            parts(&["Area 1", "***", "Level"]),
            [s("level"), None, None, None]
        );
    }

    #[test]
    fn non_ascii_names_are_transliterated_and_the_original_kept() {
        let p = suggest_parts(&["Unit 1", "Größe", "Øl Tank"], 64);
        assert_eq!(p.signal.as_ref().unwrap().segment.as_str(), "oel-tank");
        assert_eq!(p.signal.unwrap().original, "Øl Tank");
        assert_eq!(p.equipment.unwrap().segment.as_str(), "groesse");
        assert_eq!(p.unit.unwrap().segment.as_str(), "unit-1");
        assert_eq!(suggest_segment("Åre"), s("aare"));
        assert_eq!(suggest_segment("温度"), None);
    }

    #[test]
    fn a_name_is_read_as_words_and_comes_back_to_the_same_segment() {
        for (text, readable) in [
            ("step-up", "Step Up"),
            ("StepUp", "Step Up"),
            ("STEP_UP", "STEP UP"),
            ("tank.level", "Tank Level"),
            ("level", "Level"),
            ("HTTPServer", "HTTP Server"),
            ("  tank   level ", "Tank Level"),
            ("", ""),
        ] {
            assert_eq!(readable_name(text), readable, "{text}");
        }
        for text in ["current-phase", "level", "agitator-running", "tank-1"] {
            assert_eq!(
                suggest_segment(&readable_name(text)).as_deref(),
                Some(text),
                "{text}"
            );
        }
    }

    #[test]
    fn segments_are_cleaned_and_bounded() {
        assert_eq!(suggest_segment("TK 201"), s("tk-201"));
        assert_eq!(suggest_segment("  --a__b.c--  "), s("a-b-c"));
        assert_eq!(suggest_segment("!!"), None);
        let long = format!("{}-{}", "a".repeat(63), "b");
        assert_eq!(
            suggest_segment_with_limit(
                &long,
                crate::test_schema::schema().segment_limit().unwrap()
            ),
            s(&"a".repeat(63))
        );
    }
}
