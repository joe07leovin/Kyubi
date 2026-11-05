//! Shared JSON projection conformance, without a server or vendor dependency.
#![allow(clippy::unwrap_used)]
use kyubi_ingest_json::mapping::{JsonMapping, MappingError, MappingLimits};
use std::num::{NonZeroU8, NonZeroUsize};
fn limits(bytes: usize) -> MappingLimits {
    MappingLimits {
        document_bytes: NonZeroUsize::new(bytes).unwrap(),
        rules: NonZeroUsize::new(10).unwrap(),
        path_depth: NonZeroU8::new(8).unwrap(),
    }
}
fn compile(fields: serde_json::Value) -> Result<JsonMapping, MappingError> {
    JsonMapping::compile(
        &serde_json::to_vec(&serde_json::json!({"version":1,"fields":fields})).unwrap(),
        limits(4096),
    )
}
fn rule(from: &str, to: &str, required: bool, kind: &str) -> serde_json::Value {
    serde_json::json!({"from":from,"to":to,"required":required,"kind":kind})
}
#[test]
fn vendor_and_generic_documents_share_selection_renaming_and_nested_output() {
    let mapping = compile(serde_json::json!([
        rule("/customer/id", "/identity/id", true, "string"),
        rule("/lines/0/qty", "/quantity", true, "number"),
        rule("/a~1b/~0key", "/escaped~1field", true, "boolean"),
        rule("/missing", "/optional", false, "any"),
        rule("/nothing", "/explicit_null", false, "null")
    ]))
    .unwrap();
    let input = br#"{"customer":{"id":"C-7"},"lines":[{"qty":18446744073709551615}],"a/b":{"~key":true},"nothing":null}"#;
    let before = input.to_vec();
    let first = mapping.project(input).unwrap();
    let output: serde_json::Value = serde_json::from_slice(&first).unwrap();
    assert_eq!(
        output,
        serde_json::json!({"identity":{"id":"C-7"},"quantity":u64::MAX,"escaped/field":true,"explicit_null":null})
    );
    assert_eq!(first, mapping.project(input).unwrap());
    assert_eq!(input, before.as_slice());
}
#[test]
fn missing_null_wrong_type_duplicate_keys_and_invalid_json_are_distinct() {
    let mapping = compile(serde_json::json!([rule("/id", "/id", true, "string")])).unwrap();
    assert_eq!(mapping.project(b"{}").unwrap_err(), MappingError::Missing);
    assert_eq!(
        mapping.project(br#"{"id":null}"#).unwrap_err(),
        MappingError::Type
    );
    assert_eq!(
        mapping.project(br#"{"id":7}"#).unwrap_err(),
        MappingError::Type
    );
    for invalid in [
        br#"{"id":"a","id":"b"}"#.as_slice(),
        br#"{"id":"a","nested":{"x":1,"x":2}}"#,
        br#"{"id":"a"} trailing"#,
    ] {
        assert_eq!(
            mapping.project(invalid).unwrap_err(),
            MappingError::Document
        );
    }
}
#[test]
fn ambiguous_destinations_bad_pointers_and_unknown_configuration_are_refused() {
    for (first, second) in [("/a", "/a"), ("/a", "/a/b"), ("/a/b", "/a")] {
        assert!(matches!(
            compile(serde_json::json!([
                rule("/x", first, true, "any"),
                rule("/y", second, false, "any")
            ])),
            Err(MappingError::Path)
        ));
    }
    for path in ["a", "/~2", "/~", "/bad\nfield"] {
        assert!(matches!(
            compile(serde_json::json!([rule(path, "/out", true, "any")])),
            Err(MappingError::Path)
        ));
    }
    assert!(matches!(
        compile(serde_json::json!([rule("/id", "", true, "any")])),
        Err(MappingError::Path)
    ));
    for config in [
        br#"{"version":2,"fields":[]}"#.as_slice(),
        br#"{"version":1,"version":1,"fields":[]}"#,
        br#"{"version":1,"fields":[],"script":"anything"}"#,
    ] {
        assert!(JsonMapping::compile(config, limits(4096)).is_err());
    }
    assert!(matches!(
        compile(serde_json::json!([rule(
            "/id",
            "/a/b/c/d/e/f/g/h/i",
            true,
            "any"
        )])),
        Err(MappingError::Budget)
    ));
}
#[test]
fn output_amplification_and_all_document_budgets_are_enforced() {
    let fields = serde_json::json!([
        rule("/value", "/one", true, "string"),
        rule("/value", "/two", true, "string")
    ]);
    let config = serde_json::to_vec(&serde_json::json!({"version":1,"fields":fields})).unwrap();
    let budget = config.len() + 20;
    let mapping = JsonMapping::compile(&config, limits(budget)).unwrap();
    let input = serde_json::to_vec(&serde_json::json!({"value":"x".repeat(budget/2+1)})).unwrap();
    assert_eq!(mapping.project(&input).unwrap_err(), MappingError::Budget);
    assert_eq!(
        mapping.project(&vec![b' '; budget + 1]).unwrap_err(),
        MappingError::Budget
    );
    assert!(matches!(
        JsonMapping::compile(&config, limits(config.len() - 1)),
        Err(MappingError::Budget)
    ));
    let mut constrained = limits(4096);
    constrained.rules = NonZeroUsize::new(1).unwrap();
    assert!(matches!(
        JsonMapping::compile(&config, constrained),
        Err(MappingError::Budget)
    ));
}

#[test]
fn configuration_digest_root_selection_and_numeric_types_are_explicit() {
    let fields = serde_json::json!([rule("", "/payload", true, "object")]);
    let config = serde_json::to_vec(&serde_json::json!({"version":1,"fields":fields})).unwrap();
    let first = JsonMapping::compile(&config, limits(4096)).unwrap();
    let second = JsonMapping::compile(&config, limits(8192)).unwrap();
    assert_eq!(first.digest(), second.digest());
    let mut different_bytes = config.clone();
    different_bytes.push(b' ');
    assert_ne!(
        first.digest(),
        JsonMapping::compile(&different_bytes, limits(4096))
            .unwrap()
            .digest()
    );
    let result: serde_json::Value = serde_json::from_slice(
        &first
            .project(br#"{"signed":-9223372036854775808,"fraction":1.25}"#)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        result,
        serde_json::json!({"payload":{"signed":i64::MIN,"fraction":1.25}})
    );
}

#[test]
fn selected_subtrees_cannot_exceed_the_combined_output_depth_budget() {
    let config = serde_json::to_vec(
        &serde_json::json!({"version":1,"fields":[rule("/value","/nested/out",true,"object")]}),
    )
    .unwrap();
    let mut budget = limits(4096);
    budget.path_depth = NonZeroU8::new(2).unwrap();
    let mapping = JsonMapping::compile(&config, budget).unwrap();
    assert_eq!(
        mapping.project(br#"{"value":{}}"#).unwrap_err(),
        MappingError::Budget
    );
    budget.path_depth = NonZeroU8::new(3).unwrap();
    let mapping = JsonMapping::compile(&config, budget).unwrap();
    assert!(mapping.project(br#"{"value":{}}"#).is_ok());
}
