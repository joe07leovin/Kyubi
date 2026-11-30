//! Structural name normalization and folder projection; recognition is injected data.
use crate::naming_pack::Naming;
use std::collections::BTreeMap;
/// One normalized part with its original source label.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuggestedPart {
    /// Normalized value.
    pub segment: String,
    /// Exact original label.
    pub original: String,
}
/// Project configured folder distances into arbitrary named destinations.
pub fn suggest_parts<S: AsRef<str>>(
    browse_path: &[S],
    max_bytes: usize,
    naming: &Naming,
) -> BTreeMap<String, SuggestedPart> {
    let names: Vec<&str> = browse_path.iter().map(AsRef::as_ref).collect();
    let mut out = BTreeMap::new();
    for field in &naming.data().fields {
        let Some(nearest) = field.nearest else {
            continue;
        };
        let Some(index) = names.len().checked_sub(nearest + 1) else {
            continue;
        };
        let original = names[index];
        if !naming.matches(&field.name, original) {
            continue;
        }
        let parent = index.checked_sub(1).map(|i| names[i]);
        let text = parent
            .and_then(|parent| strip_parent_prefix(original, parent))
            .unwrap_or(original);
        if let Some(segment) = naming.normalize_field(&field.name, text, max_bytes) {
            out.insert(
                field.name.clone(),
                SuggestedPart {
                    segment,
                    original: original.into(),
                },
            );
        }
    }
    out
}

/// The child name without the parent's name in front (case-insensitive), or `None` unless the
/// prefix ends at a word boundary (a separator, or a capital letter) and a letter is left.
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

/// ASCII-safe structural normalization; character expansion is supplied separately.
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
        push(c.encode_utf8(&mut [0; 4]));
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

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(path: &[&str]) -> [Option<String>; 4] {
        let p = suggest_parts(path, 64, &crate::test_schema::naming());
        ["signal", "equipment", "unit", "area"]
            .map(|name| p.get(name).map(|part| part.segment.clone()))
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
        assert!(
            crate::test_schema::naming().matches("unit", "Line-3")
                && crate::test_schema::naming().matches("unit", "Unit 2")
        );
        assert!(
            !crate::test_schema::naming().matches("unit", "Unit")
                && !crate::test_schema::naming().matches("unit", "Utility")
        );
        assert!(
            crate::test_schema::naming().matches("area", "Zone B")
                && !crate::test_schema::naming().matches("area", "Area")
        );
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
        let p = suggest_parts(
            &["Unit 1", "Größe", "Øl Tank"],
            64,
            &crate::test_schema::naming(),
        );
        assert_eq!(
            p.get("signal").cloned().as_ref().unwrap().segment.as_str(),
            "oel-tank"
        );
        assert_eq!(p.get("signal").cloned().unwrap().original, "Øl Tank");
        assert_eq!(
            p.get("equipment").cloned().unwrap().segment.as_str(),
            "groesse"
        );
        assert_eq!(p.get("unit").cloned().unwrap().segment.as_str(), "unit-1");
        assert_eq!(
            crate::test_schema::naming().normalize("Åre", usize::MAX),
            s("aare")
        );
        assert_eq!(
            crate::test_schema::naming().normalize("温度", usize::MAX),
            None
        );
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
                crate::test_schema::naming()
                    .normalize(&readable_name(text), usize::MAX)
                    .as_deref(),
                Some(text),
                "{text}"
            );
        }
    }

    #[test]
    fn segments_are_cleaned_and_bounded() {
        assert_eq!(
            crate::test_schema::naming().normalize("TK 201", usize::MAX),
            s("tk-201")
        );
        assert_eq!(
            crate::test_schema::naming().normalize("  --a__b.c--  ", usize::MAX),
            s("a-b-c")
        );
        assert_eq!(
            crate::test_schema::naming().normalize("!!", usize::MAX),
            None
        );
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
