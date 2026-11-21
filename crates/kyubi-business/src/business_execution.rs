//! Durable business execution evidence; vendor behavior stays in its adapter.
use crate::business_action::BusinessActionObservation;
use kyubi_adapter_contract::submission::{IdentityPart, Revision};
use kyubi_command_contract::command::identity_valid;
use kyubi_core::{ActorId, DecodeError, Hash32, LogKind, RecordRef, TimestampMs, ValueError};
use kyubi_core::{Decoder, Encoder};

/// Compact reference to verified normal-source evidence. The application must
/// resolve the reference and match its exact resource before constructing it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BusinessEvidence {
    /// Sealed normal-source record.
    pub record: RecordRef,
    /// Local receipt time from that record.
    pub received_at: TimestampMs,
    /// Connector profile attribution.
    pub config_digest: Hash32,
    /// Exact source revision strategy and value.
    pub revision: Revision,
    /// Exact observation content digest.
    pub content_digest: Hash32,
}
impl BusinessEvidence {
    /// Extracts bounded metadata after checking the observation's content hash.
    ///
    /// # Errors
    /// The reference is not in a raw log or the observation fails payload/digest validation.
    pub fn from_observation(value: &BusinessActionObservation) -> Result<Self, ValueError> {
        if value.record.log.kind != LogKind::Raw || value.observation.validate().is_err() {
            return Err(ValueError::InvalidBusiness);
        }
        Ok(Self {
            record: value.record.clone(),
            received_at: value.observation.received_at,
            config_digest: value.observation.config_digest,
            revision: value.observation.identity.revision.clone(),
            content_digest: value.observation.content_digest,
        })
    }
    fn encode(&self, enc: &mut Encoder) {
        self.record.encode(enc);
        enc.i64(self.received_at.get()).hash(&self.config_digest);
        match &self.revision {
            Revision::Native(value) => {
                enc.u8(0).text(value.as_str());
            }
            Revision::Content(value) => {
                enc.u8(1).hash(value);
            }
        }
        enc.hash(&self.content_digest);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        let record = RecordRef::decode(dec)?;
        let received_at = TimestampMs::new(dec.i64()?);
        let config_digest = dec.hash()?;
        let revision = match dec.u8()? {
            0 => Revision::Native(
                IdentityPart::new(dec.text()?).map_err(|_| ValueError::InvalidBusiness)?,
            ),
            1 => Revision::Content(dec.hash()?),
            _ => return Err(ValueError::InvalidBusiness.into()),
        };
        Ok(Self {
            record,
            received_at,
            config_digest,
            revision,
            content_digest: dec.hash()?,
        })
    }
}
/// One native attempt's result; acceptance does not establish confirmation.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum BusinessExecutionResult {
    /// Accepted with an optional bounded vendor receipt.
    Accepted(Option<IdentityPart>),
    /// Definite refusal with a fixed adapter-specific code.
    Rejected(IdentityPart),
    /// Vendor atomically refused the precondition.
    PreconditionFailed,
    /// Possible dispatch; ownership must remain held pending reconciliation.
    Uncertain,
    /// Definitely not sent, with a fixed diagnostic code.
    NotSent(IdentityPart),
}
/// Typed lifecycle transition referring to the original business request.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum BusinessExecutionEvent {
    /// Free an uncertain target after its timeout; preserve the request as uncertain.
    ManualCheckRequired {
        /// Immediately preceding execution evidence.
        previous: RecordRef,
    },
    /// Claim resource ownership before returning data to the action adapter.
    Intent {
        /// Sealed independent approval.
        approval: RecordRef,
        /// Normal-source evidence used for fresh execution review.
        baseline: BusinessEvidence,
    },
    /// Record a single attempt outcome.
    Outcome {
        /// Latest execution record for this request.
        previous: RecordRef,
        /// Accepted, refused, definitely not sent or uncertain.
        result: BusinessExecutionResult,
    },
    /// Fresh normal-source evidence matched by the action's readback verifier.
    Confirmed {
        /// Latest outcome or recovered in-flight intent.
        previous: RecordRef,
        /// Independent observation retained for audit.
        evidence: BusinessEvidence,
    },
}
/// Canonical business lifecycle record. It performs no dispatch or retry.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BusinessExecutionRecord {
    request: RecordRef,
    by: ActorId,
    at: TimestampMs,
    event: BusinessExecutionEvent,
}
impl BusinessExecutionRecord {
    /// Validates bounded identities and cross-log reference shape.
    ///
    /// # Errors
    /// The actor, write-log references, reference ordering, or raw evidence scope/time is invalid.
    pub fn new(
        request: RecordRef,
        by: ActorId,
        at: TimestampMs,
        event: BusinessExecutionEvent,
    ) -> Result<Self, ValueError> {
        let (previous, evidence) = match &event {
            BusinessExecutionEvent::Intent { approval, baseline } => (approval, Some(baseline)),
            BusinessExecutionEvent::Outcome { previous, .. }
            | BusinessExecutionEvent::ManualCheckRequired { previous } => (previous, None),
            BusinessExecutionEvent::Confirmed { previous, evidence } => (previous, Some(evidence)),
        };
        if request.log.kind != LogKind::Write
            || !identity_valid(&by)
            || previous.log != request.log
            || previous.seq <= request.seq
            || evidence.is_some_and(|e| {
                e.record.log.kind != LogKind::Raw
                    || e.record.log.edge != request.log.edge
                    || e.received_at > at
            })
        {
            return Err(ValueError::InvalidBusiness);
        }
        Ok(Self {
            request,
            by,
            at,
            event,
        })
    }
    /// Original request's durable reference.
    pub fn request_ref(&self) -> &RecordRef {
        &self.request
    }
    /// Trusted executing/reconciling principal.
    pub fn actor(&self) -> &ActorId {
        &self.by
    }
    /// Local lifecycle time.
    pub fn at(&self) -> TimestampMs {
        self.at
    }
    /// Exact lifecycle transition.
    pub fn event(&self) -> &BusinessExecutionEvent {
        &self.event
    }
    pub(crate) fn encode(&self, enc: &mut Encoder) {
        self.request.encode(enc);
        enc.text(self.by.as_str()).i64(self.at.get());
        match &self.event {
            BusinessExecutionEvent::ManualCheckRequired { previous } => {
                enc.u8(4);
                previous.encode(enc);
            }
            BusinessExecutionEvent::Intent { approval, baseline } => {
                enc.u8(1);
                approval.encode(enc);
                baseline.encode(enc);
            }
            BusinessExecutionEvent::Outcome { previous, result } => {
                enc.u8(2);
                previous.encode(enc);
                match result {
                    BusinessExecutionResult::Accepted(receipt) => {
                        enc.u8(1).option_tag(receipt.is_some());
                        if let Some(receipt) = receipt {
                            enc.text(receipt.as_str());
                        }
                    }
                    BusinessExecutionResult::Rejected(code) => {
                        enc.u8(2).text(code.as_str());
                    }
                    BusinessExecutionResult::PreconditionFailed => {
                        enc.u8(3);
                    }
                    BusinessExecutionResult::Uncertain => {
                        enc.u8(4);
                    }
                    BusinessExecutionResult::NotSent(code) => {
                        enc.u8(5).text(code.as_str());
                    }
                }
            }
            BusinessExecutionEvent::Confirmed { previous, evidence } => {
                enc.u8(3);
                previous.encode(enc);
                evidence.encode(enc);
            }
        }
    }
    pub(crate) fn decode(dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        let request = RecordRef::decode(dec)?;
        let by = ActorId::new(dec.text()?)?;
        let at = TimestampMs::new(dec.i64()?);
        let tag = dec.u8()?;
        let previous = RecordRef::decode(dec)?;
        let event = match tag {
            1 => BusinessExecutionEvent::Intent {
                approval: previous,
                baseline: BusinessEvidence::decode(dec)?,
            },
            2 => {
                let result = match dec.u8()? {
                    1 => {
                        let receipt = match dec.u8()? {
                            0 => None,
                            1 => Some(
                                IdentityPart::new(dec.text()?)
                                    .map_err(|_| ValueError::InvalidBusiness)?,
                            ),
                            _ => return Err(ValueError::InvalidBusiness.into()),
                        };
                        BusinessExecutionResult::Accepted(receipt)
                    }
                    2 => BusinessExecutionResult::Rejected(
                        IdentityPart::new(dec.text()?).map_err(|_| ValueError::InvalidBusiness)?,
                    ),
                    3 => BusinessExecutionResult::PreconditionFailed,
                    4 => BusinessExecutionResult::Uncertain,
                    5 => BusinessExecutionResult::NotSent(
                        IdentityPart::new(dec.text()?).map_err(|_| ValueError::InvalidBusiness)?,
                    ),
                    _ => return Err(ValueError::InvalidBusiness.into()),
                };
                BusinessExecutionEvent::Outcome { previous, result }
            }
            4 => BusinessExecutionEvent::ManualCheckRequired { previous },
            3 => BusinessExecutionEvent::Confirmed {
                previous,
                evidence: BusinessEvidence::decode(dec)?,
            },
            _ => return Err(ValueError::InvalidBusiness.into()),
        };
        Ok(Self::new(request, by, at, event)?)
    }
}
impl std::fmt::Display for BusinessExecutionRecord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let state = match &self.event {
            BusinessExecutionEvent::ManualCheckRequired { .. } => {
                "uncertain; target released; a person must check the machine; command will not be resent"
            }
            BusinessExecutionEvent::Intent { .. } => "execution intent",
            BusinessExecutionEvent::Outcome { result, .. } => match result {
                BusinessExecutionResult::Accepted(_) => "accepted; awaiting readback",
                BusinessExecutionResult::Rejected(_) => "rejected",
                BusinessExecutionResult::PreconditionFailed => "precondition failed",
                BusinessExecutionResult::Uncertain => "uncertain; reconcile before retry",
                BusinessExecutionResult::NotSent(_) => "not sent",
            },
            BusinessExecutionEvent::Confirmed { .. } => "confirmed by independent readback",
        };
        write!(
            f,
            "business action request {}: {state}",
            self.request.seq.get()
        )
    }
}

kyubi_core::record_kind!(BusinessExecutionRecord, "BusinessExecution");
