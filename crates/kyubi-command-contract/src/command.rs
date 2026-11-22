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
    target.encoding == PayloadEncoding::I16Be
        && target.address.as_str().len() <= 4096
        && !target.address.as_str().chars().any(char::is_control)
        && target.device.as_str().len() <= 128
        && !target.device.as_str().trim().is_empty()
        && !target.device.as_str().chars().any(char::is_control)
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
    /// The command identity.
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

/// One protocol-neutral Int16 command. The first value type is intentionally
/// narrow; adapters validate and encode native addresses and values. No source
/// namespace, MQTT topic or secondary source register syntax is interpreted here.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CommandRequest {
    id: CommandId,
    target: SourceChannel,
    value: i16,
    context: CommandContext,
}
impl CommandRequest {
    /// Validates the bounded request shape; does not approve or execute it.
    ///
    /// # Errors
    /// The target is not a bounded Int16 channel or the command context is invalid.
    pub fn new(
        id: CommandId,
        target: SourceChannel,
        value: i16,
        context: CommandContext,
    ) -> Result<Self, ValueError> {
        if !target_valid(&target) {
            return Err(invalid("target must be a bounded Int16 channel"));
        }
        context.validate()?;
        Ok(Self {
            id,
            target,
            value,
            context,
        })
    }
    /// Retry-stable identity.
    pub fn id(&self) -> &CommandId {
        &self.id
    }
    /// Canonical channel to write and observe through the normal Source.
    pub fn target(&self) -> &SourceChannel {
        &self.target
    }
    /// Requested native Int16 value.
    pub fn value(&self) -> i16 {
        self.value
    }
    /// Compares delivery-stable intent. Gateway receive time is deliberately
    /// excluded: the same delivery received again is not a conflicting command.
    pub fn same_intent(&self, other: &Self) -> bool {
        self.id == other.id
            && self.target == other.target
            && self.value == other.value
            && self.context.same_intent(&other.context)
    }

    /// Original request context, including the policy revision digest.
    pub fn context(&self) -> &CommandContext {
        &self.context
    }
    fn encode(&self, enc: &mut Encoder) {
        enc.text(self.id.as_str());
        self.target.encode(enc);
        enc.i64(i64::from(self.value))
            .text(self.context.by.as_str())
            .i64(self.context.issued_at.get())
            .i64(self.context.expires_at.get())
            .i64(self.context.received_at.get())
            .text(&self.context.reason)
            .hash(&self.context.policy);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        let id = CommandId::new(dec.text()?)?;
        let target = SourceChannel::decode(dec)?;
        let value = i16::try_from(dec.i64()?).map_err(|_| invalid("value outside Int16"))?;
        let context = CommandContext {
            by: ActorId::new(dec.text()?)?,
            issued_at: TimestampMs::new(dec.i64()?),
            expires_at: TimestampMs::new(dec.i64()?),
            received_at: TimestampMs::new(dec.i64()?),
            reason: dec.text()?.to_owned(),
            policy: dec.hash()?,
        };
        Ok(Self::new(id, target, value, context)?)
    }
}

/// Configured bounds for the first simulator target.
#[derive(Debug, Clone, Copy)]
pub struct CommandLimits {
    /// Inclusive smallest value.
    pub minimum: i16,
    /// Inclusive largest value.
    pub maximum: i16,
    /// Largest absolute change from a fresh observation.
    pub max_step: u16,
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
            || limits.minimum > limits.maximum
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
    /// Its decoded native Int16 value.
    pub value: i16,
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
}
impl CommandRefusal {
    /// Stable canonical code.
    pub const fn code(self) -> u8 {
        self as u8
    }
    /// Decodes a stable refusal code.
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
    let current = observation.value;
    let at = observation.at;
    let age = i128::from(state.now.get()) - i128::from(at.get());
    if age < 0 || age > i128::from(policy.limits.max_observation_age_ms) {
        return Err(R::ObservationStale);
    }
    if request.value < policy.limits.minimum || request.value > policy.limits.maximum {
        return Err(R::OutOfRange);
    }
    if (i32::from(request.value) - i32::from(current)).unsigned_abs()
        > u32::from(policy.limits.max_step)
    {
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
        observation: CommandObservation,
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
                observation: {
                    let observation = state
                        .observation
                        .clone()
                        .ok_or_else(|| invalid("missing observation"))?;
                    if observation.record.log.edge != at.log.edge {
                        return Err(invalid("observation belongs to another edge"));
                    }
                    observation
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
            AuditBody::Approved { observation, .. } => Some(observation),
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
                enc.u8(1);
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
                enc.u8(2).text(id.as_str());
                request.encode(enc);
                enc.text(by.as_str()).i64(at.get()).hash(policy);
                observation.record.encode(enc);
                enc.hash(observation.channel.as_hash());
                enc.i64(i64::from(observation.value))
                    .i64(observation.at.get());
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
        if tag == 1 {
            return Ok(Self::requested(CommandRequest::decode(dec)?));
        }
        if tag != 2 && tag != 3 {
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
        Ok(Self(if tag == 2 {
            AuditBody::Approved {
                id,
                request: request.clone(),
                by,
                at,
                policy: dec.hash()?,
                observation: {
                    let record = RecordRef::decode(dec)?;
                    let channel = ChannelId::from_hash(dec.hash()?);
                    let value = i16::try_from(dec.i64()?)
                        .map_err(|_| invalid("observation outside Int16"))?;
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
                },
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
