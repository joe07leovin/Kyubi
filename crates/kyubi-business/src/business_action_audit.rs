//! Typed business request/review evidence. No event here authorizes dispatch.
use crate::business_action::{
    BusinessActionPolicy, BusinessActionRequest, BusinessActionReview, review,
};
use kyubi_command_contract::command::{CommandRefusal, identity_valid as actor_valid};
use kyubi_core::{ActorId, DecodeError, Hash32, LogKind, RecordRef, TimestampMs, ValueError};
use kyubi_core::{Decoder, Encoder};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Body {
    Requested(BusinessActionRequest),
    Approved {
        request: RecordRef,
        by: ActorId,
        at: TimestampMs,
        policy: Hash32,
        observation: RecordRef,
    },
    Rejected {
        request: RecordRef,
        by: ActorId,
        at: TimestampMs,
        reason: CommandRefusal,
    },
}
/// Sealed business action request or decision linked to its original request.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BusinessActionAudit(Body);
fn invalid() -> ValueError {
    ValueError::InvalidBusiness
}
impl BusinessActionAudit {
    /// Records a validated request without approving it.
    pub fn requested(request: BusinessActionRequest) -> Self {
        Self(Body::Requested(request))
    }
    /// Computes a decision using current policy and trusted evidence.
    /// The caller supplies the durably sealed request reference and must seal
    /// this result before creating a distinct execution intent.
    ///
    /// # Errors
    /// The request is not in a write log, the gateway identity is invalid, or successful review lacks matching same-edge observation and approval evidence. Refused reviews produce rejection records.
    pub fn reviewed(
        request_ref: RecordRef,
        request: &BusinessActionRequest,
        policy: Option<&BusinessActionPolicy>,
        state: &BusinessActionReview,
        gateway: ActorId,
    ) -> Result<Self, ValueError> {
        if request_ref.log.kind != LogKind::Write || !actor_valid(&gateway) {
            return Err(invalid());
        }
        let body = match review(request, policy, state) {
            Ok(()) => {
                let evidence = state.observation.as_ref().ok_or_else(invalid)?;
                if evidence.record.log.edge != request_ref.log.edge {
                    return Err(invalid());
                }
                Body::Approved {
                    request: request_ref,
                    by: state.approver.clone().ok_or_else(invalid)?,
                    at: state.now,
                    policy: request.context().policy,
                    observation: evidence.record.clone(),
                }
            }
            Err(reason) => Body::Rejected {
                request: request_ref,
                by: gateway,
                at: state.now,
                reason,
            },
        };
        Ok(Self(body))
    }
    /// Original request, present only in the request event.
    pub fn request(&self) -> Option<&BusinessActionRequest> {
        if let Body::Requested(value) = &self.0 {
            Some(value)
        } else {
            None
        }
    }
    /// Durable original request reference for a decision.
    pub fn request_ref(&self) -> Option<&RecordRef> {
        match &self.0 {
            Body::Requested(_) => None,
            Body::Approved { request, .. } | Body::Rejected { request, .. } => Some(request),
        }
    }
    /// Normal-source evidence retained by an approval.
    pub fn observation_ref(&self) -> Option<&RecordRef> {
        if let Body::Approved { observation, .. } = &self.0 {
            Some(observation)
        } else {
            None
        }
    }
    /// Actor whose action is recorded; authenticated by the application.
    pub fn actor(&self) -> &ActorId {
        match &self.0 {
            Body::Requested(value) => &value.context().by,
            Body::Approved { by, .. } | Body::Rejected { by, .. } => by,
        }
    }
    /// Local receive/decision time; envelope sequence establishes order.
    pub fn at(&self) -> TimestampMs {
        match &self.0 {
            Body::Requested(value) => value.context().received_at,
            Body::Approved { at, .. } | Body::Rejected { at, .. } => *at,
        }
    }
    /// Approval is a decision, never a dispatch permit.
    pub fn is_approved(&self) -> bool {
        matches!(self.0, Body::Approved { .. })
    }
    /// Policy revision retained by a request or approval.
    pub fn policy_digest(&self) -> Option<Hash32> {
        match &self.0 {
            Body::Requested(request) => Some(request.context().policy),
            Body::Approved { policy, .. } => Some(*policy),
            Body::Rejected { .. } => None,
        }
    }
    /// Stable refusal code for a rejected decision.
    pub fn refusal(&self) -> Option<CommandRefusal> {
        if let Body::Rejected { reason, .. } = self.0 {
            Some(reason)
        } else {
            None
        }
    }
    pub(crate) fn encode(&self, enc: &mut Encoder) {
        match &self.0 {
            Body::Requested(value) => {
                enc.u8(1);
                value.encode(enc);
            }
            Body::Approved {
                request,
                by,
                at,
                policy,
                observation,
            } => {
                enc.u8(2);
                request.encode(enc);
                enc.text(by.as_str()).i64(at.get()).hash(policy);
                observation.encode(enc);
            }
            Body::Rejected {
                request,
                by,
                at,
                reason,
            } => {
                enc.u8(3);
                request.encode(enc);
                enc.text(by.as_str()).i64(at.get()).u8(reason.code());
            }
        }
    }
    pub(crate) fn decode(dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        let tag = dec.u8()?;
        if tag == 1 {
            return Ok(Self::requested(BusinessActionRequest::decode(dec)?));
        }
        if !matches!(tag, 2 | 3) {
            return Err(invalid().into());
        }
        let request = RecordRef::decode(dec)?;
        let by = ActorId::new(dec.text()?)?;
        let at = TimestampMs::new(dec.i64()?);
        if request.log.kind != LogKind::Write || !actor_valid(&by) {
            return Err(invalid().into());
        }
        let body = if tag == 2 {
            let policy = dec.hash()?;
            let observation = RecordRef::decode(dec)?;
            if observation.log.kind != LogKind::Raw || observation.log.edge != request.log.edge {
                return Err(invalid().into());
            }
            Body::Approved {
                request,
                by,
                at,
                policy,
                observation,
            }
        } else {
            let reason = dec.code("command refusal", CommandRefusal::from_code)?;
            Body::Rejected {
                request,
                by,
                at,
                reason,
            }
        };
        Ok(Self(body))
    }
}
impl std::fmt::Display for BusinessActionAudit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.0 {
            Body::Requested(value) => write!(
                f,
                "business action {} {} requested by {}",
                value.id().as_str(),
                value.action().as_str(),
                self.actor()
            ),
            Body::Approved { request, .. } => write!(
                f,
                "business action request {} approved by {}",
                request.seq.get(),
                self.actor()
            ),
            Body::Rejected {
                request, reason, ..
            } => write!(
                f,
                "business action request {} refused: {reason:?}",
                request.seq.get()
            ),
        }
    }
}

kyubi_core::record_kind!(BusinessActionAudit, "BusinessActionAudit");
