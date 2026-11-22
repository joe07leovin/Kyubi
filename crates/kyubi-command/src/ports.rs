//! Gateway driver boundary: native writes only, without policy or WAL ownership.
use kyubi_command_contract::command::{CommandId, CommandRequest};
use kyubi_core::{BoxFuture, SourceChannel};
use std::time::Duration;

/// Validated maximum duration of a single native write attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WriteTimeout(Duration);
impl WriteTimeout {
    /// Accepts 1–30,000 milliseconds; zero/unbounded attempts are forbidden.
    pub fn from_millis(ms: u32) -> Option<Self> {
        (1..=30_000)
            .contains(&ms)
            .then(|| Self(Duration::from_millis(u64::from(ms))))
    }
    /// The maximum native operation duration. The executor must enforce it too.
    pub fn duration(self) -> Duration {
        self.0
    }
}
/// Device-facing command data, not an authorisation or execution capability.
/// The future executor calls a driver only after durable execution intent and
/// a fresh guard recheck. Drivers never receive the WAL or approve themselves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeWrite {
    id: CommandId,
    target: SourceChannel,
    value: i64,
    parameters: Vec<u8>,
    timeout: WriteTimeout,
}
impl NativeWrite {
    /// Extracts native data without interpreting any protocol address syntax.
    pub fn from_request(request: &CommandRequest, timeout: WriteTimeout) -> Self {
        Self {
            id: request.id().clone(),
            target: request.target().clone(),
            value: request.value(),
            parameters: request.parameters().to_vec(),
            timeout,
        }
    }
    /// Rebuilds the same data on the far side of a package pipe.
    pub fn new(id: CommandId, target: SourceChannel, value: i64, timeout: WriteTimeout) -> Self {
        Self {
            id,
            target,
            value,
            parameters: Vec::new(),
            timeout,
        }
    }
    /// The same, for a business write: its sealed parameters (a JSON object).
    #[must_use]
    pub fn with_parameters(mut self, parameters: Vec<u8>) -> Self {
        self.parameters = parameters;
        self
    }
    /// A business write's sealed parameters (a JSON object); empty for a device write.
    pub fn parameters(&self) -> &[u8] {
        &self.parameters
    }
    /// Correlation identity, useful for diagnostics but never a retry instruction.
    pub fn id(&self) -> &CommandId {
        &self.id
    }
    /// Exact configured device/protocol/address and value encoding.
    pub fn target(&self) -> &SourceChannel {
        &self.target
    }
    /// The value as sealed: a number in the target's encoding (see the command contract's
    /// `value`), without implicit engineering-unit conversions.
    pub fn value(&self) -> i64 {
        self.value
    }
    /// The typed value the target's encoding gives it; `None` when it does not fit (a driver
    /// answers `NotSent(InvalidValue)`).
    pub fn scalar(&self) -> Option<kyubi_core::ScalarValue> {
        kyubi_command_contract::command::value::scalar(self.target.encoding, self.value)
    }
    /// Deadline budget for this one attempt.
    pub fn timeout(&self) -> WriteTimeout {
        self.timeout
    }
}
/// Native server status; its interpretation remains with the protocol adapter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NativeStatus(u32);
impl NativeStatus {
    /// Wraps a native protocol status code.
    pub const fn new(value: u32) -> Self {
        Self(value)
    }
    /// Returns that code unchanged.
    pub const fn get(self) -> u32 {
        self.0
    }
}
/// Reasons known before sending a device operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotSentReason {
    /// Device connection was not established; no write was sent.
    NotConnected,
    /// The driver does not own/support this exact target.
    UnsupportedTarget,
    /// Native value conversion or validation failed before dispatch.
    InvalidValue,
    /// No operation was sent before its deadline expired.
    DeadlineExpired,
    /// The package took a higher fencing number from another box (a standby took over): this
    /// box no longer writes.
    Fenced,
}
/// One native attempt's result, never a read-back confirmation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WriteOutcome {
    /// Server accepted the operation; normal-source read-back is still required.
    Accepted(NativeStatus),
    /// Server returned a definite refusal.
    Rejected(NativeStatus),
    /// The operation may have reached the device. Do not automatically retry.
    Uncertain,
    /// The adapter can establish that no operation was sent.
    NotSent(NotSentReason),
    /// A business system created the record and named it; read-back of that id still decides.
    Created(String),
}
/// One independently owned protocol/device write adapter.
///
/// Implementations translate/validate native addressing and perform one bounded
/// operation. No policy checks, approvals, audit orchestration, command dedupe, result
/// publication, automatic retries or read-back confirmation belong here.
/// A timeout/disconnect after possible dispatch is [`WriteOutcome::Uncertain`].
/// The gateway must schedule separate bounded workers per device; this port
/// deliberately owns no global driver mutex, task pool or broker connection.
pub trait WriteDriver: Send {
    /// Performs one attempt. Must reject targets outside the driver's ownership.
    fn write<'a>(&'a mut self, command: &'a NativeWrite) -> BoxFuture<'a, WriteOutcome>;
}
