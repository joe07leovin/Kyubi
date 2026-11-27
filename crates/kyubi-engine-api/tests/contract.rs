//! Pure contract tests: no listener, filesystem or execution adapter.
#![allow(clippy::unwrap_used)]
use async_trait::async_trait;
use kyubi_engine_api::*;
use std::{
    num::NonZeroUsize,
    sync::atomic::{AtomicUsize, Ordering},
};
struct ReadOnly(AtomicUsize);
#[async_trait]
impl Look for ReadOnly {
    async fn look(&self, caller: &Caller, _: LookQuery, _: ReadBudget) -> Result<LookReply, Error> {
        if caller.person.as_ref().map(Name::as_str) != Some("reader") {
            return Err(Error::Unauthorized);
        }
        self.0.fetch_add(1, Ordering::Relaxed);
        Ok(LookReply::Health(Health {
            state: HealthState::Healthy,
            at_ms: 123,
        }))
    }
}
#[tokio::test]
async fn unchanged_suite_checks_identity_and_repeated_non_destructive_observations() {
    let engine = ReadOnly(AtomicUsize::new(0));
    let caller = Caller {
        person: Some(Name::new("reader").unwrap()),
        role: Some(Name::new("observer").unwrap()),
    };
    let cases = [conformance::LookCase {
        query: LookQuery::Health {},
        expected: LookReply::Health(Health {
            state: HealthState::Healthy,
            at_ms: 123,
        }),
    }];
    let budget = ReadBudget {
        calls: NonZeroUsize::new(4).unwrap(),
        items: NonZeroUsize::new(2).unwrap(),
        bytes: NonZeroUsize::new(4096).unwrap(),
    };
    conformance::look(&engine, &caller, budget, &cases)
        .await
        .unwrap();
    assert_eq!(engine.0.load(Ordering::Relaxed), 2);
    assert_eq!(
        engine
            .look(&Caller::anonymous(), LookQuery::Status {}, budget)
            .await
            .unwrap_err(),
        Error::Unauthorized
    );
}
struct Change;
#[async_trait]
impl Run for Change {
    async fn review(&self, _: &Caller, _: RunChange) -> Result<ReviewResult, Error> {
        Err(Error::Unsupported)
    }
    async fn apply(&self, _: &Caller, _: Apply) -> Result<JobHandle, Error> {
        Err(Error::UnknownReview)
    }
}
#[tokio::test]
async fn unknown_review_is_a_typed_refusal_not_a_permission() {
    conformance::unknown_review(
        &Change,
        &Caller::anonymous(),
        Digest(kyubi_core::Hash32::from_bytes([1; 32])),
    )
    .await
    .unwrap();
}
#[test]
fn hostile_identifiers_and_limits_are_not_constructible() {
    for value in ["", "..", "a/b", "a\nb"] {
        assert!(Name::new(value).is_err());
    }
    assert!(
        serde_json::from_str::<LookQuery>(r#"{"operation":"alarms","after":null,"limit":0}"#)
            .is_err()
    );
    assert!(serde_json::from_str::<Apply>(r#"{"digest":"not-a-digest","approvals":[]}"#).is_err());
    assert!(serde_json::from_str::<LookQuery>(r#"{"operation":"status","write":true}"#).is_err());
}
