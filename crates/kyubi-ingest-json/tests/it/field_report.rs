//! Per-field reports supplement, never replace, exact source evidence.
#![allow(clippy::unwrap_used)]
use kyubi_ingest_json::mapping::*;
use std::num::{NonZeroU8, NonZeroUsize};
fn limits() -> MappingLimits {
    MappingLimits {
        document_bytes: NonZeroUsize::new(16384).unwrap(),
        rules: NonZeroUsize::new(10).unwrap(),
        path_depth: NonZeroU8::new(8).unwrap(),
    }
}
#[test]
fn rejected_field_does_not_hide_good_or_unknown_fields() {
    let mapping=JsonMapping::compile(br#"{"version":1,"fields":[{"from":"/a","to":"/value","kind":"string","required":true,"pattern":"^[0-9]+$"},{"from":"/b","to":"/good","kind":"number","required":true}]}"#,limits()).unwrap();
    let raw = br#"{ "a":"changed", "b":5, "new":{}, "nested":{"original":true} }"#;
    let report = mapping.inspect(raw).unwrap();
    assert_eq!(report.raw, raw);
    assert_eq!(report.mapped, serde_json::json!({"good":5}));
    assert!(report.proposals.contains(&FieldIssue {
        path: "/a".into(),
        cause: FieldCause::Format
    }));
    assert!(report.proposals.contains(&FieldIssue {
        path: "/new".into(),
        cause: FieldCause::Unmapped
    }));
    assert!(report.proposals.contains(&FieldIssue {
        path: "/nested/original".into(),
        cause: FieldCause::Unmapped
    }));
    assert!(mapping.project(raw).is_err());
}
#[test]
fn duplicate_keys_and_unanchored_formats_are_never_guessed() {
    let mapping = JsonMapping::compile(
        br#"{"version":1,"fields":[{"from":"/a","to":"/a","kind":"string","required":true}]}"#,
        limits(),
    )
    .unwrap();
    assert!(mapping.inspect(br#"{"a":"first","a":"second"}"#).is_err());
    assert!(JsonMapping::compile(br#"{"version":1,"fields":[{"from":"/a","to":"/a","kind":"string","required":true,"pattern":"partial"}]}"#,limits()).is_err());
    assert_eq!(
        mapping.inspect(br#"{"a":""}"#).unwrap().proposals[0].cause,
        FieldCause::Empty
    );
    assert_eq!(
        mapping.inspect(br#"{}"#).unwrap().proposals[0].cause,
        FieldCause::Missing
    );
}
