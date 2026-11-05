//! Business adapters receive resource actions without scalar PLC identities.
#![allow(clippy::unwrap_used)]
use kyubi_command::business::*;
use kyubi_command::{NotSentReason, WriteTimeout};
use kyubi_core::BoxFuture;
use kyubi_core::business::{IdentityPart, MAX_PAYLOAD_BYTES, Revision};
use kyubi_core::command::CommandId;

fn part(value: &str) -> IdentityPart {
    IdentityPart::new(value).unwrap()
}
fn operation(parameters: Vec<u8>) -> Result<BusinessWrite, kyubi_core::business::BusinessError> {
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
    let context = kyubi_core::testing::command::request("context")
        .context()
        .clone();
    let native = operation(b"exact parameters".to_vec()).unwrap();
    let request = kyubi_core::business_action::BusinessActionRequest::new(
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
