//! Typed read plans/pages preserve the existing business submission contract.
#![allow(clippy::unwrap_used)]
use kyubi_ingest_json::plugin::read::*;
use serde_json::{Value, json};
use std::num::{NonZeroU8, NonZeroUsize};
fn plan_limits() -> PlanLimits {
    PlanLimits {
        path_segments: NonZeroU8::new(8).unwrap(),
        query_parameters: NonZeroUsize::new(8).unwrap(),
        query_value_bytes: NonZeroUsize::new(256).unwrap(),
    }
}
fn fixture() -> Value {
    serde_json::from_str(include_str!(
        "../../../../fixtures/business/submission-v1.json"
    ))
    .unwrap()
}
fn binding() -> PageBinding {
    let entry = kyubi_ingest_json::decode(&serde_json::to_vec(&fixture()).unwrap()).unwrap();
    PageBinding {
        scope: entry.identity.scope,
        instance: entry.identity.instance,
        entity_kind: entry.identity.entity_kind,
        config_digest: entry.config_digest,
    }
}
fn page_limits() -> PageLimits {
    PageLimits {
        entities: NonZeroUsize::new(10).unwrap(),
        payload_bytes: NonZeroUsize::new(4096).unwrap(),
        continuation_bytes: NonZeroUsize::new(256).unwrap(),
        json_depth: 128,
    }
}
#[test]
fn read_plan_has_separate_relative_components_without_authority_or_mutation_fields() {
    let plan = ReadPlan::decode(json!({"path":["processes","CorrectiveMaint","instances"],"query":[{"name":"start","value":"0"}]}),plan_limits()).unwrap();
    assert_eq!(plan.path[1].as_str(), "CorrectiveMaint");
    assert_eq!(plan.query[0].0.as_str(), "start");
    assert_eq!(plan.query[0].1, "0");
    for path in [
        json!([]),
        json!([".."]),
        json!(["//other"]),
        json!(["a\\b"]),
        json!(["%2e%2e"]),
        json!(["http:"]),
        json!(["a?x"]),
        json!(["bad\nsegment"]),
    ] {
        assert!(ReadPlan::decode(json!({"path":path,"query":[]}), plan_limits()).is_err());
    }
    assert!(matches!(
        ReadPlan::decode(
            json!({"path":["objects"],"query":[],"method":"POST"}),
            plan_limits()
        ),
        Err(ResultError::Document)
    ));
    assert!(matches!(
        ReadPlan::decode(
            json!({"path":["objects"],"query":[],"url":"https://other"}),
            plan_limits()
        ),
        Err(ResultError::Document)
    ));
    assert!(matches!(
        ReadPlan::decode(
            json!({"path":["objects"],"query":[{"name":"id","value":"a"},{"name":"id","value":"b"}]}),
            plan_limits()
        ),
        Err(ResultError::Path)
    ));
}
#[test]
fn plan_and_cursor_budgets_are_checked() {
    let mut limits = plan_limits();
    limits.path_segments = NonZeroU8::new(1).unwrap();
    assert!(matches!(
        ReadPlan::decode(json!({"path":["a","b"],"query":[]}), limits),
        Err(ResultError::Budget)
    ));
    limits = plan_limits();
    limits.query_value_bytes = NonZeroUsize::new(1).unwrap();
    assert!(matches!(
        ReadPlan::decode(
            json!({"path":["a"],"query":[{"name":"x","value":"ab"}]}),
            limits
        ),
        Err(ResultError::Budget)
    ));
    for cursor in ["", "bad\ncursor"] {
        assert!(matches!(
            DecodedPage::decode(
                json!({"submissions":[],"next_token":cursor}),
                &binding(),
                page_limits()
            ),
            Err(ResultError::Budget)
        ));
    }
    let mut limits = page_limits();
    limits.continuation_bytes = NonZeroUsize::new(1).unwrap();
    assert!(matches!(
        DecodedPage::decode(
            json!({"submissions":[],"next_token":"ab"}),
            &binding(),
            limits
        ),
        Err(ResultError::Budget)
    ));
}
#[test]
fn page_retains_original_entity_bytes_hashes_and_scoped_identity() {
    let expected = kyubi_ingest_json::decode(&serde_json::to_vec(&fixture()).unwrap()).unwrap();
    let page = DecodedPage::decode(
        json!({"submissions":[fixture()],"next_token":"opaque"}),
        &binding(),
        page_limits(),
    )
    .unwrap();
    let actual = &page.submissions[0];
    assert_eq!(actual.payload, expected.payload);
    assert_eq!(actual.identity, expected.identity);
    assert_eq!(actual.content_digest, expected.content_digest);
    assert_eq!(page.next_token.as_deref(), Some("opaque"));
    let idle = DecodedPage::decode(
        json!({"submissions":[],"next_token":null}),
        &binding(),
        page_limits(),
    )
    .unwrap();
    assert!(idle.submissions.is_empty());
}
#[test]
fn plugin_cannot_submit_another_source_resource_or_active_profile() {
    for field in ["scope", "instance", "entity_kind", "config_digest"] {
        let mut entry = fixture();
        entry[field] = if field == "config_digest" {
            "11".repeat(32).into()
        } else {
            "other".into()
        };
        assert!(
            matches!(
                DecodedPage::decode(
                    json!({"submissions":[entry],"next_token":null}),
                    &binding(),
                    page_limits()
                ),
                Err(ResultError::Binding)
            ),
            "{field}"
        );
    }
}
#[test]
fn aggregate_payload_and_shared_page_conflict_rules_cannot_be_bypassed() {
    let expected = kyubi_ingest_json::decode(&serde_json::to_vec(&fixture()).unwrap()).unwrap();
    let mut limits = page_limits();
    limits.payload_bytes = NonZeroUsize::new(expected.payload.len()).unwrap();
    assert!(matches!(
        DecodedPage::decode(
            json!({"submissions":[fixture(),fixture()],"next_token":null}),
            &binding(),
            limits
        ),
        Err(ResultError::Budget)
    ));
    limits = page_limits();
    limits.entities = NonZeroUsize::new(1).unwrap();
    assert!(matches!(
        DecodedPage::decode(
            json!({"submissions":[fixture(),fixture()],"next_token":null}),
            &binding(),
            limits
        ),
        Err(ResultError::Budget)
    ));
    let mut conflicting = fixture();
    let payload = br#"{"id":"WO-1042","status":"Closed"}"#;
    conflicting["payload_hex"] = payload
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>()
        .into();
    conflicting["content_digest"] = kyubi_adapter_contract::submission::content_digest(
        kyubi_adapter_contract::submission::Operation::Upsert,
        kyubi_adapter_contract::submission::PayloadKind::Json,
        payload,
    )
    .unwrap()
    .to_string()
    .into();
    assert!(matches!(
        DecodedPage::decode(
            json!({"submissions":[fixture(),conflicting],"next_token":null}),
            &binding(),
            page_limits()
        ),
        Err(ResultError::Submission)
    ));
    let mut invalid = fixture();
    invalid["content_digest"] = "00".repeat(32).into();
    assert!(matches!(
        DecodedPage::decode(
            json!({"submissions":[invalid],"next_token":null}),
            &binding(),
            page_limits()
        ),
        Err(ResultError::Submission)
    ));
    let mut limits = page_limits();
    limits.entities = NonZeroUsize::new(1000).unwrap();
    limits.payload_bytes = NonZeroUsize::new(100_000).unwrap();
    assert!(matches!(
        DecodedPage::decode(
            json!({"submissions":vec![fixture();501],"next_token":null}),
            &binding(),
            limits
        ),
        Err(ResultError::Budget)
    ));
}
