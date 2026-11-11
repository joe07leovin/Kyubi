//! Property tests for the mapping value types (ADR 0009).

// Test-only file: fixtures are valid by construction.
#![allow(clippy::unwrap_used)]

use kyubi_context::Isa95Segment;
use kyubi_core::EngineeringRange;
use proptest::prelude::*;

fn is_valid(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !s.starts_with('-')
        && !s.ends_with('-')
}

proptest! {
    #[test]
    fn segment_built_iff_it_follows_the_format(s in "\\PC{0,70}") {
        prop_assert_eq!(Isa95Segment::new(s.clone()).is_ok(), is_valid(&s));
    }

    #[test]
    fn a_valid_segment_survives_display(s in "[a-z0-9]([a-z0-9-]{0,62}[a-z0-9])?") {
        let seg = Isa95Segment::new(s.clone()).unwrap();
        prop_assert_eq!(seg.to_string(), s);
    }

    #[test]
    fn segment_never_holds_topic_metacharacters(s in "\\PC{0,20}") {
        if let Ok(seg) = Isa95Segment::new(s) {
            prop_assert!(!seg.as_str().contains(['/', '+', '#', '$']));
        }
    }

    #[test]
    fn range_built_iff_finite_and_ordered(a in any::<f64>(), b in any::<f64>()) {
        let ok = a.is_finite() && b.is_finite() && a <= b;
        prop_assert_eq!(EngineeringRange::new(a, b).is_ok(), ok);
    }
}
