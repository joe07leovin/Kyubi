//! Generic JSON resource snapshots preserve entity slices and declare selectors.
#![allow(clippy::unwrap_used)]
use kyubi_adapter_contract::submission::IdentityPart;
use kyubi_core::Hash32;
use kyubi_ingest_json::{
    plugin::read::{PageBinding, PageLimits},
    snapshot::*,
};
use std::num::{NonZeroU8, NonZeroUsize};
fn source(records: &str, identity: &str) -> JsonSnapshot {
    JsonSnapshot::new(
        SnapshotSettings {
            records: records.into(),
            identity: identity.into(),
        },
        PageBinding {
            scope: IdentityPart::new("site-a").unwrap(),
            instance: IdentityPart::new("erp-orders").unwrap(),
            entity_kind: IdentityPart::new("purchase_order").unwrap(),
            config_digest: Hash32::from_bytes([7; 32]),
        },
        PageLimits {
            entities: NonZeroUsize::new(5).unwrap(),
            payload_bytes: NonZeroUsize::new(8192).unwrap(),
            continuation_bytes: NonZeroUsize::new(128).unwrap(),
            json_depth: 128,
        },
        NonZeroU8::new(8).unwrap(),
    )
    .unwrap()
}
#[test]
fn arrays_single_objects_and_custom_fields_preserve_original_entity_bytes() {
    let page=source("/result/items","/external~1id").decode(br#"{"result":{"items":[ { "external/id":"PO-42", "custom": {"calibrated": true}, "value":1.00 },{"external/id":17,"status":"Open"}]}}"#).unwrap();
    assert_eq!(page.submissions.len(), 2);
    assert_eq!(
        page.submissions[0].payload,
        br#"{ "external/id":"PO-42", "custom": {"calibrated": true}, "value":1.00 }"#
    );
    assert_eq!(page.submissions[1].identity.external_id.as_str(), "17");
    assert!(page.next_token.is_none());
    let bytes = page.submissions[0].encode().unwrap();
    let roundtrip = kyubi_ingest_json::decode(&bytes).unwrap();
    assert_eq!(roundtrip.payload, page.submissions[0].payload);
    assert_eq!(roundtrip.identity, page.submissions[0].identity);
    let one = source("", "/key")
        .decode(br#"{ "key": "crm-contact-7", "phone": null }"#)
        .unwrap();
    assert_eq!(one.submissions.len(), 1);
    assert_eq!(
        one.submissions[0].payload,
        br#"{ "key": "crm-contact-7", "phone": null }"#
    );
    assert!(
        source("", "/id")
            .decode(b"[]")
            .unwrap()
            .submissions
            .is_empty()
    );
}
#[test]
fn ambiguity_missing_identity_wrong_shape_and_limits_fail_closed() {
    assert!(matches!(
        source("", "/id").decode(br#"[{"id":1,"status":"Open"},{"id":1,"status":"Closed"}]"#),
        Err(SnapshotError::Invalid)
    ));
    for body in [
        br#"{"id":"a","id":"b"}"#.as_slice(),
        br#"{"id":1.5}"#,
        br#"{"id":null}"#,
        br#"{"other":7}"#,
        br#"[7]"#,
        br#"{"id":"a","nested":{"x":1,"x":2}}"#,
    ] {
        assert!(matches!(
            source("", "/id").decode(body),
            Err(SnapshotError::Invalid)
        ));
    }
    assert!(matches!(
        source("/missing", "/id").decode(br#"{"items":[]}"#),
        Err(SnapshotError::Invalid)
    ));
    assert!(matches!(
        source("", "/id").decode(&vec![b' '; 8193]),
        Err(SnapshotError::Budget)
    ));
    assert!(matches!(
        source("", "/id").decode(br#"[{"id":1},{"id":2},{"id":3},{"id":4},{"id":5},{"id":6}]"#),
        Err(SnapshotError::Budget)
    ));
}
#[test]
fn generic_snapshot_uses_the_shared_retention_and_traversal_action() {
    use kyubi_ingest_json::{
        outbox::{Outbox, OutboxLimits},
        traversal::*,
    };
    let dir = tempfile::tempdir().unwrap();
    let limits = OutboxLimits {
        items: NonZeroUsize::new(5).unwrap(),
        bytes: NonZeroUsize::new(262144).unwrap(),
        receipt_bytes: NonZeroUsize::new(8192).unwrap(),
        database_bytes: NonZeroUsize::new(1048576).unwrap(),
    };
    let mut outbox = Outbox::open(
        &dir.path().join("outbox.db"),
        "site-a",
        "erp-orders",
        limits,
    )
    .unwrap();
    let page = source("/items", "/id")
        .decode(
            br#"{"items":[ { "id": "PO-1", "custom":true },{"id":"PO-2","vendor":"external"}]}"#,
        )
        .unwrap();
    let original: Vec<_> = page
        .submissions
        .iter()
        .map(|value| value.payload.clone())
        .collect();
    let mut page = Some(RetainedPage::from_decoded(page, limits.bytes).unwrap());
    let mut seen = Vec::new();
    let report=traverse(&mut outbox,TraversalLimits {pages:NonZeroUsize::new(1).unwrap()},|token| {
        assert_eq!(token,None);Ok(page.take().unwrap())
    },|item| {
        seen.push(kyubi_ingest_json::decode(&item.body).unwrap().payload);
        Ok(serde_json::to_vec(&serde_json::json!({"version":1,"durable":true,"identity_digest":item.key.identity.to_string(),"content_digest":item.key.content.to_string(),"record_ref":{"log":"demo/raw","seq":7},"record_hash":"ab".repeat(32)})).unwrap())
    },||false).unwrap();
    assert_eq!(report.acknowledged, 2);
    assert_eq!(seen, original);
    assert!(!outbox.has_page().unwrap());
}
