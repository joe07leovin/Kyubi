//! Property tests for the mapping value types (ADR 0009).

// Test-only file: fixtures are valid by construction.
#![allow(clippy::unwrap_used)]

use kyubi_context_contract::context::ContextResolver;
use kyubi_core::EngineeringRange;
use proptest::prelude::*;

fn resolve(
    text: &str,
) -> Result<
    kyubi_context_contract::context::ResolvedContext,
    kyubi_context_contract::context::ContextError,
> {
    let mut fields = std::collections::BTreeMap::new();
    for name in ["enterprise", "site", "area", "unit", "equipment"] {
        fields.insert(name.to_owned(), "value".to_owned());
    }
    fields.insert("signal".into(), text.into());
    schema_fixture::engine(&["isa95"]).resolve(&fields, "address")
}

proptest! {
    #[test]
    fn resolved_segments_obey_pack_format(s in "\\PC{0,70}") {
        if let Ok(resolved) = resolve(&s) {
            let segment = &resolved.path.components().last().unwrap().segment;
            prop_assert!((1..=64).contains(&segment.len()));
            prop_assert!(segment.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'));
            prop_assert!(!segment.starts_with('-') && !segment.ends_with('-'));
        }
    }
    #[test]
    fn a_canonical_segment_survives_resolution(s in "[a-z0-9]([a-z0-9]|-[a-z0-9]){0,31}") {
        let resolved = resolve(&s).unwrap();
        prop_assert_eq!(&resolved.path.components().last().unwrap().segment, &s);
    }
    #[test]
    fn resolved_segment_never_holds_topic_metacharacters(s in "\\PC{0,20}") {
        if let Ok(resolved) = resolve(&s) {
            prop_assert!(!resolved.path.components().last().unwrap().segment.contains(['/', '+', '#', '$']));
        }
    }

    #[test]
    fn range_built_iff_finite_and_ordered(a in any::<f64>(), b in any::<f64>()) {
        let ok = a.is_finite() && b.is_finite() && a <= b;
        prop_assert_eq!(EngineeringRange::new(a, b).is_ok(), ok);
    }
}

#[path = "support/schema.rs"]
mod schema_fixture;

#[test]
fn selected_slug_rule_normalizes_repeated_separators_idempotently() {
    let once = resolve("0--0").unwrap();
    assert_eq!(once.path.components().last().unwrap().segment, "0-0");
    assert_eq!(resolve("0-0").unwrap(), once);
}
