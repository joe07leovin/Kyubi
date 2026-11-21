//! Business action intent, independent of vendor APIs and execution adapters.
use crate::business::BusinessObservation;
use kyubi_adapter_contract::submission::{IdentityPart, Operation, Revision, payload_digest};
use kyubi_command_contract::command::{CommandContext, CommandId};
use kyubi_command_contract::command::{CommandRefusal, review_approver, review_request_context};
use kyubi_core::ValueError;
use kyubi_core::{ActorId, Hash32, LogKind, RecordRef, TimestampMs};
use std::num::NonZeroU32;

/// Exact resource ownership, independent of vendor URLs and location paths.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BusinessTarget {
    /// Stable dataset namespace.
    pub scope: IdentityPart,
    /// Configured adapter instance.
    pub instance: IdentityPart,
    /// Explicit vendor resource kind.
    pub entity_kind: IdentityPart,
    /// Exact external resource identity.
    pub external_id: IdentityPart,
}

/// Explicit local capability policy. Empty principal lists deny access.
#[derive(Debug, Clone)]
pub struct BusinessActionPolicy {
    /// Exact configured resource.
    pub target: BusinessTarget,
    /// Exact named capability.
    pub action: IdentityPart,
    /// Digest of the active policy revision.
    pub digest: Hash32,
    /// Exact connector profile used by acceptable normal-source evidence.
    pub connection_digest: Hash32,
    /// Authenticated principals permitted to request.
    pub requesters: Vec<ActorId>,
    /// Independently authenticated principals permitted to approve.
    pub approvers: Vec<ActorId>,
    /// Maximum request lifetime from deployment settings.
    pub max_ttl_ms: NonZeroU32,
    /// Maximum local receipt age of normal-source evidence.
    pub max_observation_age_ms: NonZeroU32,
}

/// Trusted evidence assembled from the verified raw WAL, not an action response.
#[derive(Debug, Clone)]
pub struct BusinessActionObservation {
    /// Record reference resolved by the application.
    pub record: RecordRef,
    /// Exact sealed observation.
    pub observation: BusinessObservation,
}

/// Volatile execution checks; absent facts fail closed.
#[derive(Debug, Clone)]
pub struct BusinessActionReview {
    /// Local wall time.
    pub now: TimestampMs,
    /// Transport-authenticated requester.
    pub requester: Option<ActorId>,
    /// Separately authenticated reviewer.
    pub approver: Option<ActorId>,
    /// Unknown or enabled blocks mutation.
    pub kill_switch: Option<bool>,
    /// Retained delivery cannot initiate a mutation.
    pub retained: bool,
    /// Normal-source sealed evidence for the reviewed resource revision.
    pub observation: Option<BusinessActionObservation>,
    /// Application's per-resource and global rate-limit decision.
    pub rate_limit_ok: bool,
    /// Application's durable resource claim check.
    pub ownership_ok: bool,
}

/// Pure local review, with the same common identity/expiry/approval rules as
/// scalar commands. Success grants no execution permit. Seal review and intent,
/// then recheck volatile state before dispatch. Vendor schema/precondition
/// qualification remains mandatory and independent of this local check.
///
/// # Errors
/// Kill state, allowlisting, authentication, lifetime, policy binding, observation, ownership, rate or approval checks refuse the action.
pub fn review(
    request: &BusinessActionRequest,
    policy: Option<&BusinessActionPolicy>,
    state: &BusinessActionReview,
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
    if request.target != policy.target || request.action != policy.action {
        return Err(R::NotAllowlisted);
    }
    review_request_context(
        request.context(),
        policy.digest,
        &policy.requesters,
        state.requester.as_ref(),
        state.now,
        policy.max_ttl_ms.get(),
    )?;
    let evidence = state
        .observation
        .as_ref()
        .ok_or(R::ObservationUnavailable)?;
    let observation = &evidence.observation;
    let identity = &observation.identity;
    if evidence.record.log.kind != LogKind::Raw
        || observation.config_digest != policy.connection_digest
        || identity.scope != request.target.scope
        || identity.instance != request.target.instance
        || identity.entity_kind != request.target.entity_kind
        || identity.external_id != request.target.external_id
        || identity.revision != request.expected
    {
        return Err(R::ObservationUnavailable);
    }
    if observation.operation != Operation::Upsert || observation.validate().is_err() {
        return Err(R::ObservationUnusable);
    }
    let age = i128::from(state.now.get()) - i128::from(observation.received_at.get());
    if age < 0 || age > i128::from(policy.max_observation_age_ms.get()) {
        return Err(R::ObservationStale);
    }
    if !state.ownership_ok {
        return Err(R::TargetBusy);
    }
    if !state.rate_limit_ok {
        return Err(R::RateLimited);
    }
    review_approver(
        request.context(),
        &policy.approvers,
        state.approver.as_ref(),
    )
}

/// Validated reviewed data, without an execution capability.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BusinessActionRequest {
    id: CommandId,
    target: BusinessTarget,
    expected: Revision,
    action: IdentityPart,
    parameters: Vec<u8>,
    context: CommandContext,
}
impl BusinessActionRequest {
    /// Bounds exact parameter bytes and validates the common request context.
    /// Vendor schema validation and local authorization remain separate checks.
    ///
    /// # Errors
    /// The common command context is invalid or the parameter bytes exceed the payload limit.
    pub fn new(
        id: CommandId,
        target: BusinessTarget,
        expected: Revision,
        action: IdentityPart,
        parameters: Vec<u8>,
        context: CommandContext,
    ) -> Result<Self, ValueError> {
        context.validate()?;
        payload_digest(&parameters).map_err(|_| ValueError::InvalidBusiness)?;
        Ok(Self {
            id,
            target,
            expected,
            action,
            parameters,
            context,
        })
    }
    /// Stable identity across retries.
    pub fn id(&self) -> &CommandId {
        &self.id
    }
    /// Exact resource ownership.
    pub fn target(&self) -> &BusinessTarget {
        &self.target
    }
    /// Revision used to review the request; not an atomic vendor precondition.
    pub fn expected(&self) -> &Revision {
        &self.expected
    }
    /// Named adapter capability.
    pub fn action(&self) -> &IdentityPart {
        &self.action
    }
    /// Exact reviewed bytes; no implicit JSON or numeric normalization.
    pub fn parameters(&self) -> &[u8] {
        &self.parameters
    }
    /// Requester, policy, reason and exclusive expiry.
    pub fn context(&self) -> &CommandContext {
        &self.context
    }
    /// Only receive time may differ on an otherwise identical redelivery.
    pub fn same_intent(&self, other: &Self) -> bool {
        self.id == other.id
            && self.target == other.target
            && self.expected == other.expected
            && self.action == other.action
            && self.parameters == other.parameters
            && self.context.same_intent(&other.context)
    }
    pub(crate) fn encode(&self, enc: &mut kyubi_core::Encoder) {
        enc.text(self.id.as_str());
        for part in [
            &self.target.scope,
            &self.target.instance,
            &self.target.entity_kind,
            &self.target.external_id,
        ] {
            enc.text(part.as_str());
        }
        match &self.expected {
            Revision::Native(value) => {
                enc.u8(0).text(value.as_str());
            }
            Revision::Content(value) => {
                enc.u8(1).hash(value);
            }
        }
        enc.text(self.action.as_str())
            .bytes(&self.parameters)
            .text(self.context.by.as_str())
            .i64(self.context.issued_at.get())
            .i64(self.context.expires_at.get())
            .i64(self.context.received_at.get())
            .text(&self.context.reason)
            .hash(&self.context.policy);
    }
    pub(crate) fn decode(
        dec: &mut kyubi_core::Decoder<'_>,
    ) -> Result<Self, kyubi_core::DecodeError> {
        let id = CommandId::new(dec.text()?)?;
        let mut part = || {
            IdentityPart::new(dec.text()?)
                .map_err(|_| kyubi_core::DecodeError::from(ValueError::InvalidBusiness))
        };
        let target = BusinessTarget {
            scope: part()?,
            instance: part()?,
            entity_kind: part()?,
            external_id: part()?,
        };
        let expected = match dec.u8()? {
            0 => Revision::Native(
                IdentityPart::new(dec.text()?).map_err(|_| ValueError::InvalidBusiness)?,
            ),
            1 => Revision::Content(dec.hash()?),
            _ => return Err(ValueError::InvalidBusiness.into()),
        };
        let action = IdentityPart::new(dec.text()?).map_err(|_| ValueError::InvalidBusiness)?;
        let parameters = dec.bytes()?;
        if parameters.len() > kyubi_adapter_contract::submission::MAX_PAYLOAD_BYTES {
            return Err(ValueError::InvalidBusiness.into());
        }
        let parameters = parameters.to_vec();
        let context = CommandContext {
            by: ActorId::new(dec.text()?)?,
            issued_at: TimestampMs::new(dec.i64()?),
            expires_at: TimestampMs::new(dec.i64()?),
            received_at: TimestampMs::new(dec.i64()?),
            reason: dec.text()?.to_owned(),
            policy: dec.hash()?,
        };
        Ok(Self::new(
            id, target, expected, action, parameters, context,
        )?)
    }
}
