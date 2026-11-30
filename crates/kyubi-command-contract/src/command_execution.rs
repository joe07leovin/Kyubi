//! Durable execution intent, result, confirmation and rejected ingress (ADR 0012).
use crate::command::{CommandId, CommandObservation, CommandRefusal};
use kyubi_core::{
    ActorId, ChannelId, DecodeError, Hash32, LogKind, QualityClass, RecordRef, TimestampMs,
    ValueError,
};
use kyubi_core::{Decoder, Encoder};
/// Native operation result. Acceptance is not confirmation.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ExecutionResult {
    /// Server accepted the write; read-back is still required.
    Accepted(u32),
    /// Server definitely rejected the operation.
    Rejected(u32),
    /// No device operation was sent.
    NotSent,
    /// Side effects cannot be excluded; ownership remains held.
    Uncertain,
    /// A business system created the record and named it: written; the id is read back next.
    Created(String),
}
/// Execution events, all linked to existing command/review state.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ExecutionEvent {
    /// A business write's durable intent, before touching a driver (no device reading).
    Sending {
        /// The command whose state it sets ([`ExecutionEvent::state_after`]).
        id: CommandId,
        /// Approval being acted on.
        approval: RecordRef,
    },
    /// After a business write: the business reader recorded the created record's id.
    Found {
        /// The command whose state it sets ([`ExecutionEvent::state_after`]).
        id: CommandId,
        /// The write-log record it follows, on the same edge as `record`.
        previous: RecordRef,
        /// The business record that shows it.
        record: RecordRef,
        /// The id the business system gave it.
        external_id: String,
    },
    /// After the read-back: the paired process value came within tolerance of the target.
    Reached {
        /// The command whose state it sets ([`ExecutionEvent::state_after`]).
        id: CommandId,
        /// The write-log confirmation it follows.
        previous: RecordRef,
        /// The paired process value's reading: Good, from the raw log on the same edge, not
        /// later than the event.
        observation: CommandObservation,
    },
    /// After the read-back: the paired process value did not come within tolerance in time.
    NotReached {
        /// The command whose state it sets ([`ExecutionEvent::state_after`]).
        id: CommandId,
        /// The write-log confirmation it follows.
        previous: RecordRef,
    },
    /// A request or approval that was never sent, and now never will be.
    Cancelled {
        /// The command whose state it sets ([`ExecutionEvent::state_after`]).
        id: CommandId,
        /// Its request or approval record.
        previous: RecordRef,
        /// Why it was not sent.
        reason: CancelReason,
    },
    /// The uncertainty timeout expired. The target is free, but this command stays uncertain.
    ManualCheckRequired {
        /// Command that must never be dispatched again.
        id: CommandId,
        /// Its latest durable outcome/intent.
        previous: RecordRef,
    },
    /// Durable target claim and execution intent, before touching a driver.
    Attempt {
        /// The command whose state it sets ([`ExecutionEvent::state_after`]).
        id: CommandId,
        /// Approval being acted on.
        approval: RecordRef,
        /// Fresh read evidence before dispatch.
        baseline: CommandObservation,
    },
    /// One native attempt's outcome, or a later transition to uncertainty.
    Result {
        /// The command whose state it sets ([`ExecutionEvent::state_after`]).
        id: CommandId,
        /// Immediately preceding attempt/result event.
        previous: RecordRef,
        /// Native result.
        outcome: ExecutionResult,
        /// Bounded diagnostic without secrets.
        note: String,
    },
    /// A new normal-source reading observed the requested value.
    Confirmed {
        /// The command whose state it sets ([`ExecutionEvent::state_after`]).
        id: CommandId,
        /// Immediately preceding result/attempt event.
        previous: RecordRef,
        /// Normal-source evidence.
        observation: CommandObservation,
    },
    /// A new normal-source reading observed the requested value within the point's one
    /// tolerance (a device that rounds or scales never reads back exactly; hole 35). The
    /// tolerance is sealed with it, so replay checks the same rule.
    ConfirmedWithin {
        /// The command whose state it sets ([`ExecutionEvent::state_after`]).
        id: CommandId,
        /// Immediately preceding result/attempt event.
        previous: RecordRef,
        /// Normal-source evidence.
        observation: CommandObservation,
        /// The tolerance it was judged within, in the point's own value (an `f64`'s bits).
        tolerance: u64,
    },
    /// Input which cannot become a valid command, without fabricating a request.
    IngressRefused {
        /// Correlation identity if it could be parsed.
        id: Option<CommandId>,
        /// Hash of received bytes, never raw secrets.
        digest: Hash32,
        /// Bounded fixed diagnostic.
        reason: String,
    },
}
/// Historical request/review state, never permission to execute after replay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandState {
    /// Request is durable and awaits independent review.
    Pending,
    /// Approval was sealed; no execution is implied.
    Approved,
    /// Execution intent and target claim are durable.
    Executing,
    /// Server accepted; normal-source confirmation is pending.
    AwaitingReadback,
    /// Outcome is uncertain; the claim may be released only by durable manual-check evidence.
    Uncertain,
    /// Normal-source read-back confirmed the requested value.
    Confirmed,
    /// The native operation was definitely not applied.
    Failed,
    /// Review refused the request.
    Refused(CommandRefusal),
    /// Requested or approved, never sent, and now never will be.
    Cancelled(CancelReason),
    /// Read back, and the paired process value came within tolerance.
    Reached,
    /// Read back, but the paired process value did not come within tolerance in time.
    NotReached,
}
impl CommandState {
    /// Whether a command in this state is still open: waiting for its review, or approved and
    /// waiting for its send. The one rule for every reader of the write log (the gateway's
    /// ledger and the screens' copy of the approval trust).
    #[must_use]
    pub fn is_open(self) -> bool {
        matches!(self, Self::Pending | Self::Approved)
    }
}
impl ExecutionEvent {
    /// The command this event names and the state it leaves it in, once the reader has checked
    /// the transition holds: the one rule the gateway's ledger and the screens both apply
    /// (`None`: the event names no command).
    #[must_use]
    pub fn state_after(&self) -> Option<(&CommandId, CommandState)> {
        Some(match self {
            Self::Attempt { id, .. } | Self::Sending { id, .. } => (id, CommandState::Executing),
            Self::Cancelled { id, reason, .. } => (id, CommandState::Cancelled(*reason)),
            Self::Result { id, outcome, .. } => (
                id,
                match outcome {
                    ExecutionResult::Accepted(_) => CommandState::AwaitingReadback,
                    ExecutionResult::Uncertain => CommandState::Uncertain,
                    ExecutionResult::Rejected(_) | ExecutionResult::NotSent => CommandState::Failed,
                    // A business system created the record and named it: written.
                    ExecutionResult::Created(_) => CommandState::Confirmed,
                },
            ),
            Self::ManualCheckRequired { id, .. } => (id, CommandState::Uncertain),
            Self::Confirmed { id, .. } | Self::ConfirmedWithin { id, .. } => {
                (id, CommandState::Confirmed)
            }
            Self::Found { id, .. } | Self::Reached { id, .. } => (id, CommandState::Reached),
            Self::NotReached { id, .. } => (id, CommandState::NotReached),
            Self::IngressRefused { .. } => return None,
        })
    }
}
/// Why a request or an approved command was cancelled before it was sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CancelReason {
    /// Its expiry passed before it could be sent; it is never sent late.
    Expired,
    /// A newer request for the same point took its place.
    Replaced,
    /// The gateway restarted after the approval and before sending.
    Restarted,
    /// Checked again just before sending, it no longer passed (the refusal says which check).
    Rechecked(CommandRefusal),
}
impl CancelReason {
    fn code(self) -> (u8, u8) {
        match self {
            Self::Expired => (1, 0),
            Self::Replaced => (2, 0),
            Self::Restarted => (3, 0),
            Self::Rechecked(r) => (4, r.code()),
        }
    }
    fn from_code(kind: u8, refusal: u8) -> Option<Self> {
        Some(match (kind, refusal) {
            (1, 0) => Self::Expired,
            (2, 0) => Self::Replaced,
            (3, 0) => Self::Restarted,
            (4, r) => Self::Rechecked(CommandRefusal::from_code(r)?),
            _ => return None,
        })
    }
}
impl std::fmt::Display for CancelReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Expired => f.write_str("its time ran out before it was sent"),
            Self::Replaced => f.write_str("a newer request for the same point took its place"),
            Self::Restarted => f.write_str("the gateway restarted before sending it"),
            Self::Rechecked(r) => write!(f, "checked again before sending, it failed: {r:?}"),
        }
    }
}
/// One sealed execution event in the existing WAL engine's Write chain.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CommandExecutionRecord {
    by: ActorId,
    at: TimestampMs,
    event: ExecutionEvent,
}
fn invalid() -> ValueError {
    ValueError::InvalidCommand {
        reason: "invalid execution audit",
    }
}
fn text_valid(s: &str) -> bool {
    !s.trim().is_empty() && s.len() <= 128 && !s.chars().any(char::is_control)
}
fn observation_valid(o: &CommandObservation) -> bool {
    o.record.log.kind == LogKind::Raw && o.quality == Some(QualityClass::Good)
}
impl CommandExecutionRecord {
    /// Validates structure; lifecycle/order is checked by the coordinator.
    ///
    /// # Errors
    /// The actor or execution event has invalid or inconsistent command evidence.
    pub fn new(by: ActorId, at: TimestampMs, event: ExecutionEvent) -> Result<Self, ValueError> {
        if !text_valid(by.as_str()) {
            return Err(invalid());
        }
        let valid = match &event {
            ExecutionEvent::Attempt {
                approval, baseline, ..
            } => {
                approval.log.kind == LogKind::Write
                    && observation_valid(baseline)
                    && approval.log.edge == baseline.record.log.edge
                    && baseline.at <= at
            }
            ExecutionEvent::ManualCheckRequired { previous, .. }
            | ExecutionEvent::NotReached { previous, .. }
            | ExecutionEvent::Cancelled { previous, .. } => previous.log.kind == LogKind::Write,
            ExecutionEvent::Reached {
                previous,
                observation,
                ..
            } => {
                previous.log.kind == LogKind::Write
                    && observation_valid(observation)
                    && previous.log.edge == observation.record.log.edge
                    && observation.at <= at
            }
            ExecutionEvent::Result {
                previous,
                note,
                outcome,
                ..
            } => {
                previous.log.kind == LogKind::Write
                    && text_valid(note)
                    && !matches!(outcome, ExecutionResult::Created(id) if !text_valid(id))
            }
            ExecutionEvent::Confirmed {
                previous,
                observation,
                ..
            } => {
                previous.log.kind == LogKind::Write
                    && observation_valid(observation)
                    && previous.log.edge == observation.record.log.edge
                    && observation.at <= at
            }
            ExecutionEvent::ConfirmedWithin {
                previous,
                observation,
                tolerance,
                ..
            } => {
                let tolerance = f64::from_bits(*tolerance);
                previous.log.kind == LogKind::Write
                    && observation_valid(observation)
                    && previous.log.edge == observation.record.log.edge
                    && observation.at <= at
                    && tolerance.is_finite()
                    && tolerance >= 0.0
            }
            ExecutionEvent::IngressRefused { reason, .. } => text_valid(reason),
            ExecutionEvent::Sending { approval, .. } => approval.log.kind == LogKind::Write,
            ExecutionEvent::Found {
                previous,
                record,
                external_id,
                ..
            } => {
                previous.log.kind == LogKind::Write
                    && record.log.kind == LogKind::Raw
                    && record.log.edge == previous.log.edge
                    && text_valid(external_id)
            }
        };
        if !valid {
            return Err(invalid());
        }
        Ok(Self { by, at, event })
    }
    /// Trusted recording actor.
    pub fn actor(&self) -> &ActorId {
        &self.by
    }
    /// Recording time; sequence numbers define order.
    pub fn at(&self) -> TimestampMs {
        self.at
    }
    /// The event, structurally checked by [`Self::new`]; its lifecycle order is not checked here.
    pub fn event(&self) -> &ExecutionEvent {
        &self.event
    }
    pub(crate) fn encode(&self, e: &mut Encoder) {
        e.text(self.by.as_str()).i64(self.at.get());
        match &self.event {
            ExecutionEvent::Sending { id, approval } => {
                e.u8(9).text(id.as_str());
                approval.encode(e);
            }
            ExecutionEvent::Found {
                id,
                previous,
                record,
                external_id,
            } => {
                e.u8(10).text(id.as_str());
                previous.encode(e);
                record.encode(e);
                e.text(external_id);
            }
            ExecutionEvent::Reached {
                id,
                previous,
                observation,
            } => {
                e.u8(7).text(id.as_str());
                previous.encode(e);
                encode_observation(observation, e);
            }
            ExecutionEvent::NotReached { id, previous } => {
                e.u8(8).text(id.as_str());
                previous.encode(e);
            }
            ExecutionEvent::Cancelled {
                id,
                previous,
                reason,
            } => {
                let (kind, refusal) = reason.code();
                e.u8(6).text(id.as_str());
                previous.encode(e);
                e.u8(kind).u8(refusal);
            }
            ExecutionEvent::ManualCheckRequired { id, previous } => {
                e.u8(5).text(id.as_str());
                previous.encode(e);
            }
            ExecutionEvent::Attempt {
                id,
                approval,
                baseline,
            } => {
                e.u8(1).text(id.as_str());
                approval.encode(e);
                encode_observation(baseline, e);
            }
            ExecutionEvent::Result {
                id,
                previous,
                outcome,
                note,
            } => {
                e.u8(2).text(id.as_str());
                previous.encode(e);
                match outcome {
                    ExecutionResult::Accepted(n) => {
                        e.u8(1).u32(*n);
                    }
                    ExecutionResult::Rejected(n) => {
                        e.u8(2).u32(*n);
                    }
                    ExecutionResult::NotSent => {
                        e.u8(3);
                    }
                    ExecutionResult::Uncertain => {
                        e.u8(4);
                    }
                    ExecutionResult::Created(id) => {
                        e.u8(5).text(id);
                    }
                }
                e.text(note);
            }
            ExecutionEvent::Confirmed {
                id,
                previous,
                observation,
            } => {
                e.u8(3).text(id.as_str());
                previous.encode(e);
                encode_observation(observation, e);
            }
            ExecutionEvent::ConfirmedWithin {
                id,
                previous,
                observation,
                tolerance,
            } => {
                e.u8(11).text(id.as_str());
                previous.encode(e);
                encode_observation(observation, e);
                e.u64(*tolerance);
            }
            ExecutionEvent::IngressRefused { id, digest, reason } => {
                e.u8(4).option_tag(id.is_some());
                if let Some(id) = id {
                    e.text(id.as_str());
                }
                e.hash(digest).text(reason);
            }
        }
    }
    pub(crate) fn decode(d: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        let by = ActorId::new(d.text()?)?;
        let at = TimestampMs::new(d.i64()?);
        let event = match d.u8()? {
            9 => ExecutionEvent::Sending {
                id: CommandId::new(d.text()?)?,
                approval: RecordRef::decode(d)?,
            },
            10 => ExecutionEvent::Found {
                id: CommandId::new(d.text()?)?,
                previous: RecordRef::decode(d)?,
                record: RecordRef::decode(d)?,
                external_id: d.text()?.into(),
            },
            7 => ExecutionEvent::Reached {
                id: CommandId::new(d.text()?)?,
                previous: RecordRef::decode(d)?,
                observation: decode_observation(d)?,
            },
            8 => ExecutionEvent::NotReached {
                id: CommandId::new(d.text()?)?,
                previous: RecordRef::decode(d)?,
            },
            6 => {
                let id = CommandId::new(d.text()?)?;
                let previous = RecordRef::decode(d)?;
                let (kind, refusal) = (d.u8()?, d.u8()?);
                ExecutionEvent::Cancelled {
                    id,
                    previous,
                    reason: CancelReason::from_code(kind, refusal).ok_or(
                        DecodeError::UnknownCode {
                            field: "cancel reason",
                            code: kind,
                        },
                    )?,
                }
            }
            5 => ExecutionEvent::ManualCheckRequired {
                id: CommandId::new(d.text()?)?,
                previous: RecordRef::decode(d)?,
            },
            1 => ExecutionEvent::Attempt {
                id: CommandId::new(d.text()?)?,
                approval: RecordRef::decode(d)?,
                baseline: decode_observation(d)?,
            },
            2 => {
                let id = CommandId::new(d.text()?)?;
                let previous = RecordRef::decode(d)?;
                let outcome = match d.u8()? {
                    1 => ExecutionResult::Accepted(d.u32()?),
                    2 => ExecutionResult::Rejected(d.u32()?),
                    3 => ExecutionResult::NotSent,
                    4 => ExecutionResult::Uncertain,
                    5 => ExecutionResult::Created(d.text()?.into()),
                    n => {
                        return Err(DecodeError::UnknownCode {
                            field: "execution result",
                            code: n,
                        });
                    }
                };
                ExecutionEvent::Result {
                    id,
                    previous,
                    outcome,
                    note: d.text()?.into(),
                }
            }
            3 => ExecutionEvent::Confirmed {
                id: CommandId::new(d.text()?)?,
                previous: RecordRef::decode(d)?,
                observation: decode_observation(d)?,
            },
            11 => ExecutionEvent::ConfirmedWithin {
                id: CommandId::new(d.text()?)?,
                previous: RecordRef::decode(d)?,
                observation: decode_observation(d)?,
                tolerance: d.u64()?,
            },
            4 => ExecutionEvent::IngressRefused {
                id: if d.option_tag()? {
                    Some(CommandId::new(d.text()?)?)
                } else {
                    None
                },
                digest: d.hash()?,
                reason: d.text()?.into(),
            },
            n => {
                return Err(DecodeError::UnknownCode {
                    field: "execution event",
                    code: n,
                });
            }
        };
        Ok(Self::new(by, at, event)?)
    }
}
fn encode_observation(o: &CommandObservation, e: &mut Encoder) {
    o.record.encode(e);
    e.hash(o.channel.as_hash()).i64(o.value).i64(o.at.get());
}
fn decode_observation(d: &mut Decoder<'_>) -> Result<CommandObservation, DecodeError> {
    Ok(CommandObservation {
        record: RecordRef::decode(d)?,
        channel: ChannelId::from_hash(d.hash()?),
        quality: Some(QualityClass::Good),
        value: d.i64()?,
        at: TimestampMs::new(d.i64()?),
    })
}
impl std::fmt::Display for CommandExecutionRecord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let ExecutionEvent::NotReached { id, .. } = &self.event {
            return write!(
                f,
                "command {}: written, but the process value did not reach the target in time",
                id.as_str()
            );
        }
        if let ExecutionEvent::Cancelled { id, reason, .. } = &self.event {
            return write!(f, "command {}: cancelled, not sent: {reason}", id.as_str());
        }
        if let ExecutionEvent::ManualCheckRequired { id, .. } = &self.event {
            return write!(
                f,
                "command {}: uncertain; target released; a person must check the machine; command will not be resent",
                id.as_str()
            );
        }
        write!(f, "command execution by {}: {:?}", self.by, self.event)
    }
}

kyubi_core::record_kind!(CommandExecutionRecord, "CommandExecution");
