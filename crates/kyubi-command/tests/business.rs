//! Business adapters receive resource actions without scalar PLC identities.
#![allow(clippy::unwrap_used)]
use kyubi_adapter_contract::submission::{IdentityPart, MAX_PAYLOAD_BYTES, Revision};
use kyubi_business::business_action::BusinessTarget;
use kyubi_command::business::*;
use kyubi_command_contract::command::CommandId;
use kyubi_command_contract::write::{NotSentReason, WriteTimeout};
use kyubi_core::BoxFuture;

fn part(value: &str) -> IdentityPart {
    IdentityPart::new(value).unwrap()
}
fn operation(
    parameters: Vec<u8>,
) -> Result<BusinessWrite, kyubi_business::business::BusinessError> {
    BusinessWrite::new(
        CommandId::new("reviewed-action").unwrap(),
        BusinessTarget {
            scope: part("site-a"),
            instance: part("cmms-a"),
            entity_kind: part("work-order"),
            external_id: part("WO-17"),
        },
        Revision::Native(part("revision-8")),
        part("reschedule"),
        parameters,
        WriteTimeout::from_millis(500).unwrap(),
    )
}
struct Adapter {
    instance: IdentityPart,
    outcome: BusinessWriteOutcome,
    attempts: usize,
}
impl BusinessWriteDriver for Adapter {
    fn write<'a>(&'a mut self, command: &'a BusinessWrite) -> BoxFuture<'a, BusinessWriteOutcome> {
        Box::pin(async move {
            if command.target().instance != self.instance
                || command.action().as_str() != "reschedule"
            {
                return BusinessWriteOutcome::NotSent(NotSentReason::UnsupportedTarget);
            }
            self.attempts += 1;
            self.outcome.clone()
        })
    }
}
#[tokio::test]
async fn adapters_preserve_resource_ownership_and_ambiguous_outcomes() {
    let command = operation(br#"{"date":"2026-11-06"}"#.to_vec()).unwrap();
    let mut foreign = Adapter {
        instance: part("erp-b"),
        outcome: BusinessWriteOutcome::Accepted { receipt: None },
        attempts: 0,
    };
    let mut owned = Adapter {
        instance: part("cmms-a"),
        outcome: BusinessWriteOutcome::Uncertain,
        attempts: 0,
    };
    let port: &mut dyn BusinessWriteDriver = &mut foreign;
    assert_eq!(
        port.write(&command).await,
        BusinessWriteOutcome::NotSent(NotSentReason::UnsupportedTarget)
    );
    let port: &mut dyn BusinessWriteDriver = &mut owned;
    assert_eq!(port.write(&command).await, BusinessWriteOutcome::Uncertain);
    assert_eq!((foreign.attempts, owned.attempts), (0, 1));
    assert_eq!(command.id().as_str(), "reviewed-action");
    assert_eq!(command.target().external_id.as_str(), "WO-17");
    assert_eq!(command.expected(), &Revision::Native(part("revision-8")));
    assert_eq!(command.parameters(), br#"{"date":"2026-11-06"}"#);
    assert_eq!(command.timeout().duration().as_millis(), 500);
}
#[test]
fn mutation_parameters_share_the_existing_business_payload_bound() {
    assert!(operation(vec![0; MAX_PAYLOAD_BYTES]).is_ok());
    assert!(operation(vec![0; MAX_PAYLOAD_BYTES + 1]).is_err());
}

#[test]
fn driver_data_is_extracted_without_changing_the_reviewed_request() {
    let context = kyubi_command_contract::testing::request("context")
        .context()
        .clone();
    let native = operation(b"exact parameters".to_vec()).unwrap();
    let request = kyubi_business::business_action::BusinessActionRequest::new(
        native.id().clone(),
        native.target().clone(),
        native.expected().clone(),
        native.action().clone(),
        native.parameters().to_vec(),
        context,
    )
    .unwrap();
    assert_eq!(
        BusinessWrite::from_request(&request, native.timeout()),
        native
    );
}

#[tokio::test]
async fn typed_business_audit_survives_real_wal_close_and_reopen() {
    use kyubi_business::business_action::{BusinessActionRequest, BusinessActionReview};
    use kyubi_business::business_action_audit::BusinessActionAudit;
    use kyubi_command_contract::testing as f;
    use kyubi_core::testing::RecordingAlarms;
    use kyubi_core::{ActorId, LogReplay, LogStore, Record, RecordRef, SeqId, TimestampMs};
    use kyubi_wal::{LogMode, Sealing, WalConfig, WalWriter};
    use std::sync::Arc;
    let dir = tempfile::tempdir().unwrap();
    let storage = kyubi_wal::testing::FaultyStorage::new();
    storage.set_filesystem("ext4");
    let config = || {
        WalConfig::builder(
            dir.path(),
            f::log(),
            LogMode::Sealing,
            Arc::new(RecordingAlarms::new()),
        )
        .storage(Arc::new(storage.clone()))
        .plaintext("test fixture")
        .build()
        .unwrap()
    };
    let operation = operation(b"{}".to_vec()).unwrap();
    let request = BusinessActionRequest::new(
        operation.id().clone(),
        operation.target().clone(),
        operation.expected().clone(),
        operation.action().clone(),
        operation.parameters().to_vec(),
        f::request("metadata").context().clone(),
    )
    .unwrap();
    let mut writer = WalWriter::<Sealing>::open(config()).await.unwrap();
    let requested = writer
        .append(vec![
            Record::of(&BusinessActionAudit::requested(request.clone())).unwrap(),
        ])
        .await
        .unwrap()
        .remove(0);
    let decision = BusinessActionAudit::reviewed(
        RecordRef {
            log: f::log(),
            seq: requested.id(),
        },
        &request,
        None,
        &BusinessActionReview {
            now: TimestampMs::new(110),
            requester: None,
            approver: None,
            kill_switch: None,
            retained: false,
            observation: None,
            rate_limit_ok: false,
            ownership_ok: false,
        },
        ActorId::new("gateway").unwrap(),
    )
    .unwrap();
    let rejected = writer
        .append(vec![Record::of(&decision).unwrap()])
        .await
        .unwrap()
        .remove(0);
    writer.close().await.unwrap();
    let writer = WalWriter::<Sealing>::open(config()).await.unwrap();
    {
        let mut replay = writer.replay(SeqId::new(1).unwrap());
        assert_eq!(
            std::future::poll_fn(|cx| replay.as_mut().poll_next(cx))
                .await
                .unwrap()
                .unwrap(),
            requested
        );
        assert_eq!(
            std::future::poll_fn(|cx| replay.as_mut().poll_next(cx))
                .await
                .unwrap()
                .unwrap(),
            rejected
        );
        assert!(
            std::future::poll_fn(|cx| replay.as_mut().poll_next(cx))
                .await
                .is_none()
        );
    }
    writer.close().await.unwrap();
}
