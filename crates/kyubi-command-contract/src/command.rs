//! Protocol-neutral command audit contract and pure review rules (ADR 0012).
//!
//! This module performs no I/O and confers no execution capability. A gateway
//! must authenticate identities, seal the request and review before writing,
//! and re-check freshness, current value and rate limits at execution time.
use kyubi_core::{
    ActorId, ChannelId, DecodeError, Hash32, LogKind, PayloadEncoding, QualityClass, RecordRef,
    SourceChannel, TimestampMs, ValueError,
};
use kyubi_core::{Decoder, Encoder};

fn invalid(reason: &'static str) -> ValueError {
    ValueError::InvalidCommand { reason }
}
/// An actor name a review accepts: 1 to 128 bytes, no control characters.
pub fn identity_valid(actor: &ActorId) -> bool {
    !actor.as_str().trim().is_empty()
        && actor.as_str().len() <= 128
        && !actor.as_str().chars().any(char::is_control)
}

fn target_valid(target: &SourceChannel) -> bool {
    (value::writable(target.encoding) || target.encoding == PayloadEncoding::Json)
        && target.address.as_str().len() <= 4096
        && !target.address.as_str().chars().any(char::is_control)
        && target.device.as_str().len() <= 128
        && !target.device.as_str().trim().is_empty()
        && !target.device.as_str().chars().any(char::is_control)
}

/// A command's value in its target's encoding. Sealed as one signed 64-bit number whose meaning
/// is the target's `PayloadEncoding`, the same value model the CLR seals readings with:
/// integers of every width as themselves (an unsigned 64-bit one as its bits), a boolean as 0
/// or 1, a float as its exact IEEE-754 bits. A read-back matches only the exact same value.
pub mod value {
    use kyubi_core::{PayloadEncoding, ScalarValue};

    /// Whether a command may write values of this encoding (numbers and booleans).
    pub fn writable(encoding: PayloadEncoding) -> bool {
        !matches!(
            encoding,
            PayloadEncoding::Json | PayloadEncoding::Utf8 | PayloadEncoding::Bytes
        )
    }

    /// The sealed number of a typed value, when the encoding holds it exactly.
    pub fn raw(encoding: PayloadEncoding, value: ScalarValue) -> Option<i64> {
        use PayloadEncoding as E;
        use ScalarValue as S;
        let fits = |v: i128, lo: i128, hi: i128| (lo..=hi).contains(&v).then_some(v);
        let int = |v: i128| -> Option<i64> {
            match encoding {
                E::I8 => fits(v, i8::MIN.into(), i8::MAX.into()),
                E::I16Be => fits(v, i16::MIN.into(), i16::MAX.into()),
                E::I32Be => fits(v, i32::MIN.into(), i32::MAX.into()),
                E::I64Be => fits(v, i64::MIN.into(), i64::MAX.into()),
                E::U8 => fits(v, 0, u8::MAX.into()),
                E::U16Be => fits(v, 0, u16::MAX.into()),
                E::U32Be => fits(v, 0, u32::MAX.into()),
                E::U64Be => {
                    return fits(v, 0, u64::MAX.into())
                        .and_then(|v| u64::try_from(v).ok())
                        .map(|v| i64::from_ne_bytes(v.to_ne_bytes()));
                }
                E::Bool => fits(v, 0, 1),
                _ => None,
            }
            .and_then(|v| i64::try_from(v).ok())
        };
        match (encoding, value) {
            (E::F32Be, S::Float32(v)) => Some(i64::from(v.to_bits())),
            (E::F64Be, S::Float64(v)) => Some(i64::from_ne_bytes(v.to_bits().to_ne_bytes())),
            (E::Bool, S::Boolean(v)) => Some(i64::from(v)),
            (_, S::Signed(v)) => int(v.into()),
            (_, S::Unsigned(v)) => int(v.into()),
            _ => None,
        }
    }

    /// The typed value a sealed number stands for in this encoding.
    pub fn scalar(encoding: PayloadEncoding, raw: i64) -> Option<ScalarValue> {
        use PayloadEncoding as E;
        use ScalarValue as S;
        let value = match encoding {
            E::F32Be => S::Float32(f32::from_bits(u32::try_from(raw).ok()?)),
            E::F64Be => S::Float64(f64::from_bits(u64::from_ne_bytes(raw.to_ne_bytes()))),
            E::Bool => S::Boolean(match raw {
                0 => false,
                1 => true,
                _ => return None,
            }),
            E::U8 | E::U16Be | E::U32Be | E::U64Be => {
                S::Unsigned(u64::from_ne_bytes(raw.to_ne_bytes()))
            }
            _ => S::Signed(raw),
        };
        // Only a value the encoding holds: the same check both ways.
        (self::raw(encoding, value) == Some(raw)).then_some(value)
    }

    /// The value as a number, for limits, steps and tolerance (a finite float, an integer
    /// exactly up to 2^53, a boolean as 0 or 1).
    pub fn number(encoding: PayloadEncoding, raw: i64) -> Option<f64> {
        use ScalarValue as S;
        #[expect(
            clippy::cast_precision_loss,
            reason = "limits compare in f64; documented"
        )]
        let n = match scalar(encoding, raw)? {
            S::Float32(v) => f64::from(v),
            S::Float64(v) => v,
            S::Signed(v) => v as f64,
            S::Unsigned(v) => v as f64,
            S::Boolean(v) => f64::from(u8::from(v)),
        };
        n.is_finite().then_some(n)
    }

    /// Whether two sealed values are the same within `tolerance` in the point's own value (the
    /// one tolerance of hole 35): exactly equal always is; otherwise both must be numbers.
    pub fn within(encoding: PayloadEncoding, a: i64, b: i64, tolerance: f64) -> bool {
        a == b
            || (tolerance.is_finite()
                && number(encoding, a)
                    .zip(number(encoding, b))
                    .is_some_and(|(a, b)| (a - b).abs() <= tolerance))
    }

    /// A point's one tolerance (hole 35), in its own value: the largest of what its encoding
    /// resolves at `magnitude` (an integer or a boolean exactly, a float one unit in its last
    /// place), the step the device keeps (`resolution`: a device that rounds or scales), and its
    /// `deadband` (a change smaller than the deadband is never reported). A `setting` may only
    /// tighten it, never below what the encoding and the device resolve.
    pub fn tolerance(
        encoding: PayloadEncoding,
        resolution: f64,
        deadband: f64,
        magnitude: f64,
        setting: Option<f64>,
    ) -> f64 {
        use PayloadEncoding as E;
        let encoded = match encoding {
            E::F32Be => magnitude.abs() * f64::from(f32::EPSILON),
            E::F64Be => magnitude.abs() * f64::EPSILON,
            _ => 0.0,
        };
        let resolution = encoded.max(resolution.abs());
        let derived = resolution.max(deadband.abs());
        match setting {
            Some(s) if s.is_finite() && s >= resolution => s.min(derived),
            _ => derived,
        }
    }

    /// The sealed number for a number a person or a rule asked for: an integer encoding takes
    /// only a whole number within its range, a float encoding the nearest float, a boolean 0
    /// or 1.
    pub fn from_number(encoding: PayloadEncoding, n: f64) -> Option<i64> {
        use PayloadEncoding as E;
        use ScalarValue as S;
        if !n.is_finite() {
            return None;
        }
        #[expect(clippy::cast_possible_truncation, reason = "checked below to be exact")]
        let value = match encoding {
            E::F32Be => S::Float32(n as f32),
            E::F64Be => S::Float64(n),
            _ if n.fract() != 0.0 => return None,
            E::Bool => S::Boolean(match n {
                0.0 => false,
                1.0 => true,
                _ => return None,
            }),
            _ if n < 0.0 => S::Signed(n as i64),
            _ => S::Unsigned(n as u64),
        };
        let raw = raw(encoding, value)?;
        // Integers beyond 2^53 cannot be asked for exactly as a number: refused.
        (!matches!(value, S::Signed(_) | S::Unsigned(_)) || number(encoding, raw) == Some(n))
            .then_some(raw)
    }
}

/// Stable command identity, reused unchanged across delivery retries.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CommandId(String);
impl CommandId {
    /// Accepts 1–64 printable ASCII characters, without whitespace.
    ///
    /// # Errors
    /// The identifier is empty, longer than 64 bytes, or contains non-graphic ASCII bytes.
    pub fn new(value: impl Into<String>) -> Result<Self, ValueError> {
        let value = value.into();
        if value.is_empty() || value.len() > 64 || !value.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(invalid(
                "command id must be 1–64 printable ASCII characters",
            ));
        }
        Ok(Self(value))
    }
    /// The identifier: 1–64 graphic ASCII bytes (checked by [`Self::new`]).
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Request metadata. Identity is checked against the authenticated transport.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CommandContext {
    /// Claimed requesting identity; never trusted without authentication.
    pub by: ActorId,
    /// Request creation time, UTC milliseconds.
    pub issued_at: TimestampMs,
    /// Gateway receive time, UTC milliseconds; distinct from sender issue time.
    pub received_at: TimestampMs,
    /// Exclusive expiry time, UTC milliseconds.
    pub expires_at: TimestampMs,
    /// Human reason, bounded to 512 bytes without control characters.
    pub reason: String,
    /// Digest of the exact allowlist, limits and approval policy requested.
    pub policy: Hash32,
}
impl CommandContext {
    /// Validates shared actor, reason and lifetime shape without authorising it.
    ///
    /// # Errors
    /// The requester or reason is invalid, or expiry does not follow issue time.
    pub fn validate(&self) -> Result<(), ValueError> {
        if !identity_valid(&self.by)
            || self.reason.trim().is_empty()
            || self.reason.len() > 512
            || self.reason.chars().any(char::is_control)
        {
            return Err(invalid("invalid requester or reason"));
        }
        if self.expires_at <= self.issued_at {
            return Err(invalid("expiry must follow issue time"));
        }
        Ok(())
    }
    /// Delivery-stable metadata; a retry may have a different receive time.
    pub fn same_intent(&self, other: &Self) -> bool {
        self.by == other.by
            && self.issued_at == other.issued_at
            && self.expires_at == other.expires_at
            && self.reason == other.reason
            && self.policy == other.policy
    }
}

/// One protocol-neutral command: a value (see [`value`]) for a target whose encoding says what
/// the value is. Adapters validate and encode native addresses and values. No source
/// namespace, MQTT topic or secondary source register syntax is interpreted here.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CommandRequest {
    id: CommandId,
    target: SourceChannel,
    value: i64,
    context: CommandContext,
    /// A business point's parameters (a JSON object); empty for a device point.
    parameters: Vec<u8>,
}
impl CommandRequest {
    /// Validates the bounded request shape; does not approve or execute it.
    ///
    /// # Errors
    /// The target is not a bounded number channel, the value does not fit its encoding, or the
    /// command context is invalid.
    pub fn new(
        id: CommandId,
        target: SourceChannel,
        value: i64,
        context: CommandContext,
    ) -> Result<Self, ValueError> {
        if !target_valid(&target) {
            return Err(invalid("target must be a bounded number channel"));
        }
        // A value its encoding holds, and a finite one: a write never asks for NaN or infinity.
        // A business point (JSON) carries parameters instead, and the value 0.
        let fits = if target.encoding == PayloadEncoding::Json {
            value == 0
        } else {
            value::number(target.encoding, value).is_some()
        };
        if !fits {
            return Err(invalid("value does not fit the target's encoding"));
        }
        context.validate()?;
        Ok(Self {
            id,
            target,
            value,
            context,
            parameters: Vec::new(),
        })
    }
    /// The same request carrying a business point's parameters: a JSON object of at most
    /// `limit` bytes (the gateway's setting), for a target whose encoding is JSON.
    ///
    /// # Errors
    /// Not a business point, or not a JSON object within `limit`.
    pub fn with_parameters(
        mut self,
        parameters: Vec<u8>,
        limit: usize,
    ) -> Result<Self, ValueError> {
        if self.target.encoding != PayloadEncoding::Json
            || parameters.is_empty()
            || parameters.len() > limit
            || !serde_json::from_slice::<serde_json::Value>(&parameters)
                .is_ok_and(|v| v.is_object())
        {
            return Err(invalid(
                "parameters must be a bounded JSON object for a business point",
            ));
        }
        self.parameters = parameters;
        Ok(self)
    }
    /// A business point's parameters (a JSON object); empty for a device point.
    pub fn parameters(&self) -> &[u8] {
        &self.parameters
    }
    /// Whether this writes a business record (parameters) rather than a device value.
    pub fn is_business(&self) -> bool {
        self.target.encoding == PayloadEncoding::Json
    }
    /// Retry-stable identity.
    pub fn id(&self) -> &CommandId {
        &self.id
    }
    /// Canonical channel to write and observe through the normal Source.
    pub fn target(&self) -> &SourceChannel {
        &self.target
    }
    /// Requested value, sealed as a number in the target's encoding ([`value`]).
    pub fn value(&self) -> i64 {
        self.value
    }
    /// The requested value as a number (always finite: checked when the request was made).
    pub fn number(&self) -> f64 {
        value::number(self.target.encoding, self.value).unwrap_or_default()
    }
    /// Compares delivery-stable intent. Gateway receive time is deliberately
    /// excluded: the same delivery received again is not a conflicting command.
    pub fn same_intent(&self, other: &Self) -> bool {
        self.id == other.id
            && self.target == other.target
            && self.value == other.value
            && self.parameters == other.parameters
            && self.context.same_intent(&other.context)
    }

    /// Original request context, including the policy revision digest.
    pub fn context(&self) -> &CommandContext {
        &self.context
    }
    fn encode(&self, enc: &mut Encoder) {
        enc.text(self.id.as_str());
        self.target.encode(enc);
        enc.i64(self.value)
            .text(self.context.by.as_str())
            .i64(self.context.issued_at.get())
            .i64(self.context.expires_at.get())
            .i64(self.context.received_at.get())
            .text(&self.context.reason)
            .hash(&self.context.policy);
        // Only a business request (audit tag 4) carries parameters: a device request keeps its
        // bytes exactly.
        if !self.parameters.is_empty() {
            enc.bytes(&self.parameters);
        }
    }
    /// Reads a request; `with_parameters` for a business request (audit tag 4).
    fn decode(dec: &mut Decoder<'_>, with_parameters: bool) -> Result<Self, DecodeError> {
        let id = CommandId::new(dec.text()?)?;
        let target = SourceChannel::decode(dec)?;
        let value = dec.i64()?;
        let context = CommandContext {
            by: ActorId::new(dec.text()?)?,
            issued_at: TimestampMs::new(dec.i64()?),
            expires_at: TimestampMs::new(dec.i64()?),
            received_at: TimestampMs::new(dec.i64()?),
            reason: dec.text()?.to_owned(),
            policy: dec.hash()?,
        };
        let request = Self::new(id, target, value, context)?;
        if with_parameters {
            let parameters = dec.bytes()?;
            if !parameters.is_empty() {
                // Sealed already within the gateway's limit; the record's own bound holds it.
                let length = parameters.len();
                return Ok(request.with_parameters(parameters.to_vec(), length)?);
            }
        }
        Ok(request)
    }
}

/// A point's configured bounds, as numbers in the point's own value ([`value::number`]).
#[derive(Debug, Clone, Copy)]
pub struct CommandLimits {
    /// Inclusive smallest value.
    pub minimum: f64,
    /// Inclusive largest value.
    pub maximum: f64,
    /// Largest absolute change from a fresh observation.
    pub max_step: f64,
    /// Maximum requested lifetime, 1–300,000 ms.
    pub max_ttl_ms: u32,
    /// Maximum observation age, 1–60,000 ms.
    pub max_observation_age_ms: u32,
}
/// One explicitly allowlisted target and its named requester/approver lists.
#[derive(Debug, Clone)]
pub struct CommandPolicy {
    target: SourceChannel,
    limits: CommandLimits,
    digest: Hash32,
    requesters: Vec<ActorId>,
    approvers: Vec<ActorId>,
}
impl CommandPolicy {
    /// Builds a policy. Empty identity lists deny every request or approval.
    ///
    /// # Errors
    /// The target, range, lifetime, observation age or identity lists are invalid.
    pub fn new(
        target: SourceChannel,
        limits: CommandLimits,
        digest: Hash32,
        requesters: Vec<ActorId>,
        approvers: Vec<ActorId>,
    ) -> Result<Self, ValueError> {
        if !target_valid(&target)
            || !(limits.minimum.is_finite()
                && limits.maximum.is_finite()
                && limits.max_step.is_finite()
                && limits.minimum <= limits.maximum
                && limits.max_step >= 0.0)
            || !(1..=300_000).contains(&limits.max_ttl_ms)
            || !(1..=60_000).contains(&limits.max_observation_age_ms)
            || requesters
                .iter()
                .chain(&approvers)
                .any(|a| !identity_valid(a))
        {
            return Err(invalid("invalid target, limits or identity list"));
        }
        Ok(Self {
            target,
            limits,
            digest,
            requesters,
            approvers,
        })
    }
}

/// Evidence from the normal durable Source path; the gateway must derive it
/// from the verified reading for the exact command target, not MQTT input.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CommandObservation {
    /// Actual raw-log reading used for the step-limit decision.
    pub record: RecordRef,
    /// Verified channel identity of that raw reading.
    pub channel: ChannelId,
    /// Reported quality; unknown is not good.
    pub quality: Option<QualityClass>,
    /// Its value, sealed as a number in the channel's encoding ([`value`]).
    pub value: i64,
    /// Its gateway receive time, used for freshness.
    pub at: TimestampMs,
}

/// Trusted runtime observations supplied by the separate gateway, not MQTT JSON.
#[derive(Debug, Clone)]
pub struct CommandReview {
    /// Current gateway wall time.
    pub now: TimestampMs,
    /// Identity established by authentication, not the claimed request field.
    pub authenticated_requester: Option<ActorId>,
    /// Independently authenticated approving identity; no self-approval.
    pub approver: Option<ActorId>,
    /// True blocks writes; absent means unknown and also blocks writes.
    pub kill_switch: Option<bool>,
    /// Whether the MQTT delivery was retained.
    pub retained: bool,
    /// Fresh value and its receive time from the normal, durable reading path.
    pub observation: Option<CommandObservation>,
    /// Decision of the bounded per-point and per-gateway rate limiter.
    pub rate_limit_ok: bool,
}

/// Fixed refusal codes; never renumber existing values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum CommandRefusal {
    /// Local kill switch is on.
    KillSwitch = 1,
    /// Kill-switch state cannot be established.
    KillStateUnknown = 2,
    /// A retained MQTT command is forbidden.
    Retained = 3,
    /// The target has no exact allowlist entry.
    NotAllowlisted = 4,
    /// Missing authentication, mismatched identity or unlisted requester.
    RequesterDenied = 5,
    /// Requested policy digest differs from the active policy.
    PolicyChanged = 6,
    /// Expiry has been reached.
    Expired = 7,
    /// The request claims a future issue time.
    FutureRequest = 8,
    /// Requested lifetime is too long.
    LifetimeExceeded = 9,
    /// No read-back value is available.
    ObservationUnavailable = 10,
    /// The observation is old or lies in the future.
    ObservationStale = 11,
    /// Value is outside configured bounds.
    OutOfRange = 12,
    /// Change from current value is too large.
    StepExceeded = 13,
    /// Per-point or gateway rate limit was reached.
    RateLimited = 14,
    /// Approval has not been supplied.
    ApprovalRequired = 15,
    /// Approver is not permitted by policy.
    ApproverDenied = 16,
    /// Requester attempted to approve their own request.
    SelfApproval = 17,
    /// Observation quality is unknown, uncertain or bad.
    ObservationUnusable = 18,
    /// A different command retains ownership of this target.
    TargetBusy = 19,
    /// An approver looked at the request and refused it.
    RefusedByApprover = 20,
    /// Between approval and sending, an approver's key or role was withdrawn or the signed
    /// approval policy changed: approve again under the policy in force.
    ApprovalWithdrawn = 21,
    /// Compare before write: the point's value is no longer the one the approval was judged
    /// against (within its tolerance); approve again against the value there now.
    ValueMoved = 22,
    /// Another writer moved the point: it is held until an approver releases it.
    PointHeld = 23,
    /// The point's handshake permissive is off, or not read recently enough.
    PermissiveOff = 24,
    /// The point belongs to another writer; Kyubi never writes it.
    OtherWriterOwns = 25,
    /// A fenced point whose controller has not yet refused a deliberately stale write
    /// (commissioning): it takes no write until it has been commissioned.
    NotCommissioned = 26,
}
impl CommandRefusal {
    /// Stable canonical code.
    pub const fn code(self) -> u8 {
        self as u8
    }
    /// The refusal a stored code names; `None` for a code no refusal has.
    pub const fn from_code(code: u8) -> Option<Self> {
        Some(match code {
            1 => Self::KillSwitch,
            2 => Self::KillStateUnknown,
            3 => Self::Retained,
            4 => Self::NotAllowlisted,
            5 => Self::RequesterDenied,
            6 => Self::PolicyChanged,
            7 => Self::Expired,
            8 => Self::FutureRequest,
            9 => Self::LifetimeExceeded,
            10 => Self::ObservationUnavailable,
            11 => Self::ObservationStale,
            12 => Self::OutOfRange,
            13 => Self::StepExceeded,
            14 => Self::RateLimited,
            15 => Self::ApprovalRequired,
            16 => Self::ApproverDenied,
            17 => Self::SelfApproval,
            18 => Self::ObservationUnusable,
            19 => Self::TargetBusy,
            20 => Self::RefusedByApprover,
            21 => Self::ApprovalWithdrawn,
            22 => Self::ValueMoved,
            23 => Self::PointHeld,
            24 => Self::PermissiveOff,
            25 => Self::OtherWriterOwns,
            26 => Self::NotCommissioned,
            _ => return None,
        })
    }
}

/// Pure, fail-closed review. Success is not an execution permit: seal the audit
/// first and revalidate all volatile checks immediately before execution.
///
/// # Errors
/// Kill state, allowlisting, authentication, lifetime, policy binding, observation, range, step, rate or approval checks refuse the request.
pub fn review(
    request: &CommandRequest,
    policy: Option<&CommandPolicy>,
    state: &CommandReview,
) -> Result<(), CommandRefusal> {
    use CommandRefusal as R;
    match state.kill_switch {
        None => return Err(R::KillStateUnknown),
        Some(true) => return Err(R::KillSwitch),
        Some(false) => {}
    }
    if state.retained {
        return Err(R::Retained);
    }
    let policy = policy.ok_or(R::NotAllowlisted)?;
    if request.target != policy.target {
        return Err(R::NotAllowlisted);
    }
    review_request_context(
        &request.context,
        policy.digest,
        &policy.requesters,
        state.authenticated_requester.as_ref(),
        state.now,
        policy.limits.max_ttl_ms,
    )?;
    // A business point has no device reading, range or step: its fields were checked against
    // its profile before the request was taken.
    if request.is_business() {
        if !state.rate_limit_ok {
            return Err(R::RateLimited);
        }
        return review_approver(&request.context, &policy.approvers, state.approver.as_ref());
    }
    let observation = state
        .observation
        .as_ref()
        .ok_or(R::ObservationUnavailable)?;
    if observation.record.log.kind != LogKind::Raw || observation.channel != request.target.id() {
        return Err(R::ObservationUnavailable);
    }
    if observation.quality != Some(QualityClass::Good) {
        return Err(R::ObservationUnusable);
    }
    let encoding = request.target.encoding;
    let current = value::number(encoding, observation.value).ok_or(R::ObservationUnusable)?;
    let asked = value::number(encoding, request.value).ok_or(R::OutOfRange)?;
    let at = observation.at;
    let age = i128::from(state.now.get()) - i128::from(at.get());
    if age < 0 || age > i128::from(policy.limits.max_observation_age_ms) {
        return Err(R::ObservationStale);
    }
    if asked < policy.limits.minimum || asked > policy.limits.maximum {
        return Err(R::OutOfRange);
    }
    if (asked - current).abs() > policy.limits.max_step {
        return Err(R::StepExceeded);
    }
    if !state.rate_limit_ok {
        return Err(R::RateLimited);
    }
    review_approver(&request.context, &policy.approvers, state.approver.as_ref())
}

/// Review a request's context against the policy: requester, policy, time and lifetime.
///
/// # Errors
/// The refusal that applies first.
pub fn review_request_context(
    context: &CommandContext,
    policy: Hash32,
    requesters: &[ActorId],
    authenticated: Option<&ActorId>,
    now: TimestampMs,
    max_ttl_ms: u32,
) -> Result<(), CommandRefusal> {
    use CommandRefusal as R;
    if authenticated != Some(&context.by) || !requesters.contains(&context.by) {
        return Err(R::RequesterDenied);
    }
    if context.policy != policy {
        return Err(R::PolicyChanged);
    }
    if now >= context.expires_at {
        return Err(R::Expired);
    }
    if now < context.issued_at || now < context.received_at {
        return Err(R::FutureRequest);
    }
    let ttl = i128::from(context.expires_at.get()) - i128::from(context.issued_at.get());
    if ttl > i128::from(max_ttl_ms) {
        return Err(R::LifetimeExceeded);
    }
    Ok(())
}
/// Review the approver: present, not the requester, valid and allowed.
///
/// # Errors
/// The refusal that applies first.
pub fn review_approver(
    context: &CommandContext,
    approvers: &[ActorId],
    authenticated: Option<&ActorId>,
) -> Result<(), CommandRefusal> {
    use CommandRefusal as R;
    let approver = authenticated.ok_or(R::ApprovalRequired)?;
    if *approver == context.by {
        return Err(R::SelfApproval);
    }
    if !identity_valid(approver) || !approvers.contains(approver) {
        return Err(R::ApproverDenied);
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum AuditBody {
    Requested(CommandRequest),
    Approved {
        id: CommandId,
        request: RecordRef,
        by: ActorId,
        at: TimestampMs,
        policy: Hash32,
        /// The device reading judged against; none for a business point.
        observation: Option<CommandObservation>,
    },
    Rejected {
        id: CommandId,
        request: RecordRef,
        by: ActorId,
        at: TimestampMs,
        reason: CommandRefusal,
    },
}
/// Sealed request or review outcome. Execution/confirmation records arrive in
/// the gateway milestone; no unsupported event codes are reserved here.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CommandAudit(AuditBody);
impl CommandAudit {
    /// The first audit record for a validated request shape.
    pub fn requested(request: CommandRequest) -> Self {
        Self(AuditBody::Requested(request))
    }
    /// Creates a review outcome referring to the request's write-log record.
    /// Caller must obtain `at` from the successfully sealed request, not a draft.
    /// The returned event must itself be sealed before any device write.
    ///
    /// # Errors
    /// The request is not in a write log, the gateway identity is invalid, or successful review lacks matching same-edge observation and approval evidence. Refused reviews produce rejection records.
    pub fn reviewed(
        at: RecordRef,
        request: &CommandRequest,
        policy: Option<&CommandPolicy>,
        state: &CommandReview,
        gateway: ActorId,
    ) -> Result<Self, ValueError> {
        if at.log.kind != LogKind::Write || !identity_valid(&gateway) {
            return Err(invalid(
                "review must reference a write-log request and bounded gateway identity",
            ));
        }
        let body = match review(request, policy, state) {
            Ok(()) => AuditBody::Approved {
                id: request.id.clone(),
                request: at.clone(),
                by: state
                    .approver
                    .clone()
                    .ok_or_else(|| invalid("missing approver"))?,
                at: state.now,
                policy: request.context.policy,
                observation: if request.is_business() {
                    None
                } else {
                    let observation = state
                        .observation
                        .clone()
                        .ok_or_else(|| invalid("missing observation"))?;
                    if observation.record.log.edge != at.log.edge {
                        return Err(invalid("observation belongs to another edge"));
                    }
                    Some(observation)
                },
            },
            Err(reason) => AuditBody::Rejected {
                id: request.id.clone(),
                request: at,
                by: gateway,
                at: state.now,
                reason,
            },
        };
        Ok(Self(body))
    }
    /// Records a fail-closed refusal imposed by the shared executor.
    ///
    /// # Errors
    /// The request is not in a write log or the refusing actor identity is invalid.
    pub fn denied(
        at: RecordRef,
        request: &CommandRequest,
        by: ActorId,
        now: TimestampMs,
        reason: CommandRefusal,
    ) -> Result<Self, ValueError> {
        if at.log.kind != LogKind::Write || !identity_valid(&by) {
            return Err(invalid("invalid refused request reference"));
        }
        Ok(Self(AuditBody::Rejected {
            id: request.id.clone(),
            request: at,
            by,
            at: now,
            reason,
        }))
    }
    /// Command identity common to request and review.
    pub fn id(&self) -> &CommandId {
        match &self.0 {
            AuditBody::Requested(r) => &r.id,
            AuditBody::Approved { id, .. } | AuditBody::Rejected { id, .. } => id,
        }
    }
    /// Recorded wall time; the envelope sequence defines authoritative order.
    pub fn at(&self) -> TimestampMs {
        match &self.0 {
            AuditBody::Requested(r) => r.context.received_at,
            AuditBody::Approved { at, .. } | AuditBody::Rejected { at, .. } => *at,
        }
    }
    /// Whether this event records approval. It is not an execution permit.
    pub fn is_approved(&self) -> bool {
        matches!(self.0, AuditBody::Approved { .. })
    }
    /// Fixed rejection reason, if refused.
    pub fn refusal(&self) -> Option<CommandRefusal> {
        match self.0 {
            AuditBody::Rejected { reason, .. } => Some(reason),
            _ => None,
        }
    }
    /// Original request data, present only in the request event.
    pub fn request(&self) -> Option<&CommandRequest> {
        match &self.0 {
            AuditBody::Requested(r) => Some(r),
            _ => None,
        }
    }
    /// The request event referenced by an outcome.
    pub fn request_ref(&self) -> Option<&RecordRef> {
        match &self.0 {
            AuditBody::Requested(_) => None,
            AuditBody::Approved { request, .. } | AuditBody::Rejected { request, .. } => {
                Some(request)
            }
        }
    }
    /// Requester, approver or refusing gateway, according to event kind.
    pub fn actor(&self) -> &ActorId {
        match &self.0 {
            AuditBody::Requested(r) => &r.context.by,
            AuditBody::Approved { by, .. } | AuditBody::Rejected { by, .. } => by,
        }
    }
    /// Read evidence retained by an approval. Its quality is necessarily Good.
    pub fn observation(&self) -> Option<&CommandObservation> {
        match &self.0 {
            AuditBody::Approved { observation, .. } => observation.as_ref(),
            _ => None,
        }
    }
    /// Policy revision named by a request/approval, absent for a refusal.
    pub fn policy_digest(&self) -> Option<Hash32> {
        match &self.0 {
            AuditBody::Requested(r) => Some(r.context.policy),
            AuditBody::Approved { policy, .. } => Some(*policy),
            _ => None,
        }
    }
    pub(crate) fn encode(&self, enc: &mut Encoder) {
        match &self.0 {
            AuditBody::Requested(r) => {
                enc.u8(if r.parameters.is_empty() { 1 } else { 4 });
                r.encode(enc);
            }
            AuditBody::Approved {
                id,
                request,
                by,
                at,
                policy,
                observation,
            } => {
                // 2: approved on a device reading; 5: a business approval, no reading.
                enc.u8(if observation.is_some() { 2 } else { 5 })
                    .text(id.as_str());
                request.encode(enc);
                enc.text(by.as_str()).i64(at.get()).hash(policy);
                if let Some(observation) = observation {
                    observation.record.encode(enc);
                    enc.hash(observation.channel.as_hash());
                    enc.i64(observation.value).i64(observation.at.get());
                }
            }
            AuditBody::Rejected {
                id,
                request,
                by,
                at,
                reason,
            } => {
                enc.u8(3).text(id.as_str());
                request.encode(enc);
                enc.text(by.as_str()).i64(at.get()).u8(reason.code());
            }
        }
    }
    pub(crate) fn decode(dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        let tag = dec.u8()?;
        // 1: a device request; 4: a business request, its parameters after it.
        if tag == 1 || tag == 4 {
            return Ok(Self::requested(CommandRequest::decode(dec, tag == 4)?));
        }
        if tag != 2 && tag != 3 && tag != 5 {
            return Err(DecodeError::UnknownCode {
                field: "command event",
                code: tag,
            });
        }
        let id = CommandId::new(dec.text()?)?;
        let request = RecordRef::decode(dec)?;
        let by = ActorId::new(dec.text()?)?;
        let at = TimestampMs::new(dec.i64()?);
        if request.log.kind != LogKind::Write || !identity_valid(&by) {
            return Err(invalid("invalid command review reference or actor").into());
        }
        Ok(Self(if tag == 5 {
            AuditBody::Approved {
                id,
                request,
                by,
                at,
                policy: dec.hash()?,
                observation: None,
            }
        } else if tag == 2 {
            AuditBody::Approved {
                id,
                request: request.clone(),
                by,
                at,
                policy: dec.hash()?,
                observation: Some({
                    let record = RecordRef::decode(dec)?;
                    let channel = ChannelId::from_hash(dec.hash()?);
                    let value = dec.i64()?;
                    let observed_at = TimestampMs::new(dec.i64()?);
                    if record.log.kind != LogKind::Raw
                        || record.log.edge != request.log.edge
                        || observed_at > at
                    {
                        return Err(invalid("invalid approval observation").into());
                    }
                    CommandObservation {
                        record,
                        channel,
                        quality: Some(QualityClass::Good),
                        value,
                        at: observed_at,
                    }
                }),
            }
        } else {
            AuditBody::Rejected {
                id,
                request,
                by,
                at,
                reason: dec.code("command refusal", CommandRefusal::from_code)?,
            }
        }))
    }
}
impl std::fmt::Display for CommandAudit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.0 {
            AuditBody::Requested(r) => write!(
                f,
                "command {} requested by {}: {}:{} = {}",
                r.id.as_str(),
                r.context.by,
                r.target.device,
                r.target.address,
                r.value
            ),
            AuditBody::Approved {
                id, request, by, ..
            } => write!(
                f,
                "command {} approved by {by}; request {request}",
                id.as_str()
            ),
            AuditBody::Rejected {
                id,
                request,
                by,
                reason,
                ..
            } => write!(
                f,
                "command {} rejected by {by}: {reason:?}; request {request}",
                id.as_str()
            ),
        }
    }
}

kyubi_core::record_kind!(CommandAudit, "CommandAudit");
