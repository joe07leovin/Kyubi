//! Shared ordering and bounded progress; no source/plugin owns durability.
#![allow(clippy::unwrap_used)]
use kyubi_ingest_json::{
    delivery::DeliveryError,
    outbox::{Outbox, OutboxLimits},
    traversal::*,
};
use std::{cell::RefCell, num::NonZeroUsize};
const BODY: &[u8] = include_bytes!("../../../../fixtures/business/submission-v1.json");
fn limits() -> OutboxLimits {
    OutboxLimits {
        items: NonZeroUsize::new(5).unwrap(),
        bytes: NonZeroUsize::new(262144).unwrap(),
        receipt_bytes: NonZeroUsize::new(8192).unwrap(),
        database_bytes: NonZeroUsize::new(1048576).unwrap(),
    }
}
fn receipt(item: &kyubi_ingest_json::outbox::PendingSubmission) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({"version":1,"durable":true,"identity_digest":item.key.identity.to_string(),"content_digest":item.key.content.to_string(),"record_ref":{"log":"demo/raw","seq":7},"record_hash":"ab".repeat(32)})).unwrap()
}
#[test]
fn recovery_precedes_reads_and_final_retained_page_does_not_restart_polling() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("outbox.db");
    let mut box_ = Outbox::open(&path, "plant-a", "cmms-1", limits()).unwrap();
    box_.stage([BODY], None, Some("opaque-next")).unwrap();
    drop(box_);
    let mut box_ = Outbox::open(&path, "plant-a", "cmms-1", limits()).unwrap();
    let events = RefCell::new(Vec::new());
    let report = traverse(
        &mut box_,
        TraversalLimits {
            pages: NonZeroUsize::new(2).unwrap(),
        },
        |token| {
            assert_eq!(token, Some("opaque-next"));
            events.borrow_mut().push("read");
            Ok(RetainedPage {
                bodies: vec![BODY.to_vec()],
                next_token: None,
            })
        },
        |item| {
            events.borrow_mut().push("send");
            Ok(receipt(item))
        },
        || false,
    )
    .unwrap();
    assert_eq!(*events.borrow(), vec!["send", "read", "send"]);
    assert_eq!(report.pages, 2);
    box_.stage([BODY], None, None).unwrap();
    drop(box_);
    let mut box_ = Outbox::open(&path, "plant-a", "cmms-1", limits()).unwrap();
    let report = traverse(
        &mut box_,
        TraversalLimits {
            pages: NonZeroUsize::new(1).unwrap(),
        },
        |_| panic!("final retained page must finish without a new poll"),
        |item| Ok(receipt(item)),
        || false,
    )
    .unwrap();
    assert_eq!(report.pages, 1);
    assert!(!box_.has_page().unwrap());
}
#[test]
fn failed_delivery_never_polls_and_cursor_cycles_are_rejected_before_staging() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("outbox.db");
    let mut box_ = Outbox::open(&path, "plant-a", "cmms-1", limits()).unwrap();
    box_.stage([BODY], None, Some("next")).unwrap();
    assert_eq!(
        traverse(
            &mut box_,
            TraversalLimits {
                pages: NonZeroUsize::new(3).unwrap()
            },
            |_| panic!("must recover first"),
            |_| Err(DeliveryError::Uncertain),
            || false
        ),
        Err(TraversalError::Delivery(DeliveryError::Uncertain))
    );
    assert!(box_.has_page().unwrap());
    assert_eq!(box_.checkpoint().unwrap(), None);
    let error = traverse(
        &mut box_,
        TraversalLimits {
            pages: NonZeroUsize::new(3).unwrap(),
        },
        |_| {
            Ok(RetainedPage {
                bodies: vec![BODY.to_vec()],
                next_token: Some("next".into()),
            })
        },
        |item| Ok(receipt(item)),
        || false,
    )
    .unwrap_err();
    assert_eq!(error, TraversalError::Progress);
    assert_eq!(box_.checkpoint().unwrap().as_deref(), Some("next"));
    assert!(!box_.has_page().unwrap());
}
