//! The gateway's installed packages: write drivers and command intake, each its
//! own process on the `write-v2` / `intake-v2` pipes (frames in
//! [`kyubi_adapter_contract::adapter_write`]).
//!
//! [`host`] is the gateway side: [`host::PackageDriver`] is a [`WriteDriver`]
//! that forwards one attempt to a package process, [`host::PackageIntake`]
//! carries requests in and results out. [`package`] is the package side:
//! [`package::serve_driver`] and [`package::serve_intake`] wrap a package's own
//! driver or transport. Nothing here names a protocol.
//!
//! [`WriteDriver`]: kyubi_command_contract::write::WriteDriver
pub mod fence;
pub mod host;
pub mod package;

use kyubi_adapter_contract::adapter_write::{WireNotSent, WireOutcome, WireRefusal};
use kyubi_command_contract::write::{NativeStatus, NotSentReason, Refusal, WriteOutcome};

/// The port's outcome on the wire.
pub fn to_wire(outcome: WriteOutcome) -> WireOutcome {
    match outcome {
        WriteOutcome::Accepted(status) => WireOutcome::Accepted(status.get()),
        WriteOutcome::Rejected(status) => WireOutcome::Rejected(status.get()),
        WriteOutcome::Refused(why) => WireOutcome::Refused(match why {
            Refusal::Stale => WireRefusal::Stale,
            Refusal::Moved => WireRefusal::Moved,
        }),
        WriteOutcome::Uncertain => WireOutcome::Uncertain,
        WriteOutcome::Created(id) => WireOutcome::Created(id),
        WriteOutcome::NotSent(reason) => WireOutcome::NotSent(match reason {
            NotSentReason::NotConnected => WireNotSent::NotConnected,
            NotSentReason::UnsupportedTarget => WireNotSent::UnsupportedTarget,
            NotSentReason::InvalidValue => WireNotSent::InvalidValue,
            NotSentReason::DeadlineExpired => WireNotSent::DeadlineExpired,
            NotSentReason::Fenced => WireNotSent::Fenced,
            NotSentReason::Reseed => WireNotSent::Reseed,
        }),
    }
}

/// The wire's outcome on the port.
pub fn from_wire(outcome: WireOutcome) -> WriteOutcome {
    match outcome {
        WireOutcome::Accepted(status) => WriteOutcome::Accepted(NativeStatus::new(status)),
        WireOutcome::Rejected(status) => WriteOutcome::Rejected(NativeStatus::new(status)),
        WireOutcome::Refused(why) => WriteOutcome::Refused(match why {
            WireRefusal::Stale => Refusal::Stale,
            WireRefusal::Moved => Refusal::Moved,
        }),
        WireOutcome::Uncertain => WriteOutcome::Uncertain,
        WireOutcome::Created(id) => WriteOutcome::Created(id),
        WireOutcome::NotSent(reason) => WriteOutcome::NotSent(match reason {
            WireNotSent::NotConnected => NotSentReason::NotConnected,
            WireNotSent::UnsupportedTarget => NotSentReason::UnsupportedTarget,
            WireNotSent::InvalidValue => NotSentReason::InvalidValue,
            WireNotSent::DeadlineExpired => NotSentReason::DeadlineExpired,
            WireNotSent::Fenced => NotSentReason::Fenced,
            WireNotSent::Reseed => NotSentReason::Reseed,
        }),
    }
}

/// A single-line, control-free reason for logs and refusals (the frame bound
/// already bounds its length).
pub(crate) fn plain(reason: &str) -> String {
    reason
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// The one contract test every write-capable package passes (fence forms, hole 31).
#[cfg(feature = "test-support")]
pub mod contract;
pub mod parameters;
