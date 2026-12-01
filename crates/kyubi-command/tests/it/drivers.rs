//! Driver contract substitution: faults and native state stay per instance.
#![allow(clippy::unwrap_used)]
use kyubi_command_contract::testing as f;
use kyubi_command_contract::write::*;
use kyubi_core::{BoxFuture, DeviceId};
struct FakeDriver {
    device: DeviceId,
    adapter: String,
    outcome: WriteOutcome,
    calls: usize,
}
impl WriteDriver for FakeDriver {
    fn write<'a>(&'a mut self, command: &'a NativeWrite) -> BoxFuture<'a, WriteOutcome> {
        Box::pin(async move {
            if command.target().device != self.device || command.target().adapter != self.adapter {
                return WriteOutcome::NotSent(NotSentReason::UnsupportedTarget);
            }
            self.calls += 1;
            self.outcome.clone()
        })
    }
    fn fencing(&self) -> Fencing {
        Fencing::Unfenced {
            reason: "a test double".into(),
        }
    }
}
#[tokio::test]
async fn interchangeable_drivers_have_independent_failures_and_receive_no_coordinator() {
    let operation =
        NativeWrite::from_request(&f::request("id"), WriteTimeout::from_millis(500).unwrap());
    let mut failing = FakeDriver {
        device: f::target().device,
        adapter: f::target().adapter,
        outcome: WriteOutcome::Uncertain,
        calls: 0,
    };
    let mut other_target = f::target();
    other_target.device = DeviceId::new("healthy-device").unwrap();
    other_target.adapter = "modbus".into();
    let request = kyubi_command_contract::command::CommandRequest::new(
        kyubi_command_contract::command::CommandId::new("other").unwrap(),
        other_target.clone(),
        20_847,
        f::request("other").context().clone(),
    )
    .unwrap();
    let other_operation =
        NativeWrite::from_request(&request, WriteTimeout::from_millis(500).unwrap());
    let mut healthy = FakeDriver {
        device: other_target.device,
        adapter: "modbus".into(),
        outcome: WriteOutcome::Accepted(NativeStatus::new(0)),
        calls: 0,
    };
    let failing_port: &mut dyn WriteDriver = &mut failing;
    assert_eq!(
        failing_port.write(&operation).await,
        WriteOutcome::Uncertain
    );
    let healthy_port: &mut dyn WriteDriver = &mut healthy;
    assert_eq!(
        healthy_port.write(&other_operation).await,
        WriteOutcome::Accepted(NativeStatus::new(0))
    );
    assert_eq!((failing.calls, healthy.calls), (1, 1));
    assert_eq!(operation.value(), 20_847);
    assert_eq!(operation.timeout().duration().as_millis(), 500);
}
#[tokio::test]
async fn a_driver_rejects_foreign_targets_without_a_native_attempt() {
    let operation =
        NativeWrite::from_request(&f::request("id"), WriteTimeout::from_millis(1).unwrap());
    let mut driver = FakeDriver {
        device: DeviceId::new("other-device").unwrap(),
        adapter: "modbus".into(),
        outcome: WriteOutcome::Accepted(NativeStatus::new(0)),
        calls: 0,
    };
    assert_eq!(
        driver.write(&operation).await,
        WriteOutcome::NotSent(NotSentReason::UnsupportedTarget)
    );
    assert_eq!(driver.calls, 0);
    assert!(WriteTimeout::from_millis(0).is_none());
    assert!(WriteTimeout::from_millis(30_001).is_none());
}
