//! Gateway driver boundary: native writes only, without policy or WAL ownership.
use crate::command::{CommandId, CommandRequest};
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
    fence: FencePair,
    expect: Option<Expected>,
}

/// A conditional write's condition (docs/designs/write-ownership.md, section 6): the controller
/// applies the value only while the point holds `value` (raw, in the target's encoding) within
/// `tolerance` in the point's own value, so compare before write happens at the controller too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Expected {
    /// The value the approval was judged against, raw.
    pub value: i64,
    /// The point's one tolerance, an `f64`'s bits (hole 35).
    tolerance: u64,
}
impl Expected {
    /// The condition `value` within `tolerance`; a tolerance that is no finite non-negative
    /// number is taken as 0 (exactly the value).
    pub fn new(value: i64, tolerance: f64) -> Self {
        let tolerance = if tolerance.is_finite() && tolerance >= 0.0 {
            tolerance
        } else {
            0.0
        };
        Self {
            value,
            tolerance: tolerance.to_bits(),
        }
    }
    /// The tolerance, in the point's own value.
    pub fn tolerance(self) -> f64 {
        f64::from_bits(self.tolerance)
    }
}

/// A write's proof at the controller (docs/designs/write-ownership.md, sections 1-2): the lease
/// generation of the box that sends it and that box's sequence within it. The request id is the
/// command id. Ordered: a controller applies a value only under a pair above the last it took.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FencePair {
    /// The lease generation (the witness's counter); 0 on a box with no lease.
    pub generation: u64,
    /// The holder's sequence within the generation, sealed before the request leaves.
    pub sequence: u64,
}

/// How a point's writes prove themselves, as its package declares from its profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fencing {
    /// The value travels in one request with the pair and the request id (a fence form), and
    /// the controller checks it.
    Fenced {
        /// The form's neutral name (`register-block`, `method-call`, `session-message`).
        form: String,
        /// How the controller keeps the last pair across its own restart.
        keeps: Keeps,
    },
    /// No fence form: the controller cannot tell an old box's write from the current one's. The
    /// box sends only while it holds the lease; receipts say the rest is assumed.
    Unfenced {
        /// Why, in plain words (no form in the profile, no restart signal, a business system).
        reason: String,
    },
}

/// How a controller remembers the last accepted pair across its own restart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keeps {
    /// In retentive storage the profile declares.
    Retentive,
    /// It forgets; a restart signal the profile names shows the restart, and only the lease
    /// holder re-seeds it ([`WriteDriver::reseed`]) before it takes writes again.
    Reseed,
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
            fence: FencePair::default(),
            expect: None,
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
            fence: FencePair::default(),
            expect: None,
        }
    }
    /// The same, carrying the sending box's pair.
    #[must_use]
    pub fn with_fence(mut self, fence: FencePair) -> Self {
        self.fence = fence;
        self
    }
    /// The pair this write carries to the controller.
    pub fn fence(&self) -> FencePair {
        self.fence
    }
    /// The same, as a conditional write: applied only while the point holds `expect`.
    #[must_use]
    pub fn with_expect(mut self, expect: Expected) -> Self {
        self.expect = Some(expect);
        self
    }
    /// The condition a conditional write carries; none for a plain write.
    pub fn expect(&self) -> Option<Expected> {
        self.expect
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
        crate::command::value::scalar(self.target.encoding, self.value)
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
    /// Any code, unchecked: only the protocol adapter knows what it means.
    pub const fn new(value: u32) -> Self {
        Self(value)
    }
    /// The code as given; the write log keeps it in `ExecutionResult::Accepted`/`Rejected`.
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
    /// The pair is not above the last one taken for another request (a standby took over, or
    /// a delayed request arrived after a newer one): this write is refused.
    Fenced,
    /// The controller restarted and forgot its last pair: it takes nothing until the lease
    /// holder re-seeds it.
    Reseed,
}

/// Why a controller refused a request it received, in neutral words (its program's answer, not
/// a protocol code).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// Its pair is not above the last one the controller took for another request: an older
    /// box, a delayed copy, or a deliberately stale commissioning write.
    Stale,
    /// A conditional write: the point no longer holds the value it was approved against.
    Moved,
}
impl Refusal {
    /// The status the write log keeps for it: above every one-byte protocol code, so it is never
    /// mistaken for one.
    pub const fn code(self) -> u32 {
        match self {
            Self::Stale => 0x100,
            Self::Moved => 0x101,
        }
    }
}
/// One native attempt's result, never a read-back confirmation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WriteOutcome {
    /// Server accepted the operation; normal-source read-back is still required.
    Accepted(NativeStatus),
    /// Server returned a definite refusal.
    Rejected(NativeStatus),
    /// The controller's program refused the request, and said why (a fence or a conditional
    /// write); nothing was applied.
    Refused(Refusal),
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
    /// How this point's writes prove themselves; every driver declares it.
    fn fencing(&self) -> Fencing;
    /// Whether the point's profile declares a conditional write: the controller applies a write
    /// carrying [`NativeWrite::expect`] only while the point holds that value, and answers
    /// [`Refusal::Moved`] otherwise. Most protocols offer none.
    fn conditional(&self) -> bool {
        false
    }
    /// Re-seed a controller that restarted with the lease holder's pair (only for
    /// [`Keeps::Reseed`]); the caller has confirmed with the witness that it holds the lease.
    /// A driver whose controller keeps its pair, or has none, sends nothing.
    fn reseed(&mut self, _fence: FencePair, _timeout: WriteTimeout) -> BoxFuture<'_, WriteOutcome> {
        Box::pin(async { WriteOutcome::NotSent(NotSentReason::UnsupportedTarget) })
    }
    /// Commissioning (write-ownership.md, 11): one deliberately stale write, sent to the
    /// controller as it is (past any check of the box's own, which would refuse it before it left)
    /// so that the controller's refusal is seen. Its pair is below one this box sent and its value
    /// is the one the point holds. A driver with no check of its own just writes it.
    fn stale<'a>(&'a mut self, command: &'a NativeWrite) -> BoxFuture<'a, WriteOutcome> {
        self.write(command)
    }
    /// The caller gave up on the attempt in flight at its deadline (or a permissive dropped):
    /// close the connection it went on, so nothing more of it is sent (write-ownership.md, 4).
    fn abandon(&mut self) {}
}
