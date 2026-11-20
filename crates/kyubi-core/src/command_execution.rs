//! Durable execution intent, result, confirmation and rejected ingress (ADR 0012).
use crate::command::{CommandId, CommandObservation};
use crate::encoding::{Decoder, Encoder};
use crate::{
    ActorId, ChannelId, DecodeError, Hash32, LogKind, QualityClass, RecordRef, TimestampMs,
    ValueError,
};
/// Native operation result. Acceptance is not confirmation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ExecutionResult {
    /// Server accepted the write; read-back is still required.
    Accepted(u32),
    /// Server definitely rejected the operation.
    Rejected(u32),
    /// No device operation was sent.
    NotSent,
    /// Side effects cannot be excluded; ownership remains held.
    Uncertain,
}
/// Execution events, all linked to existing command/review state.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ExecutionEvent {
    /// The uncertainty timeout expired. The target is free, but this command stays uncertain.
    ManualCheckRequired {
        /// Command that must never be dispatched again.
        id: CommandId,
        /// Its latest durable outcome/intent.
        previous: RecordRef,
    },
    /// Durable target claim and execution intent, before touching a driver.
    Attempt {
        /// Command identity.
        id: CommandId,
        /// Approval being acted on.
        approval: RecordRef,
        /// Fresh read evidence before dispatch.
        baseline: CommandObservation,
    },
    /// One native attempt's outcome, or a later transition to uncertainty.
    Result {
        /// Command identity.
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
        /// Command identity.
        id: CommandId,
        /// Immediately preceding result/attempt event.
        previous: RecordRef,
        /// Normal-source evidence.
        observation: CommandObservation,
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
            ExecutionEvent::ManualCheckRequired { previous, .. } => {
                previous.log.kind == LogKind::Write
            }
            ExecutionEvent::Result { previous, note, .. } => {
                previous.log.kind == LogKind::Write && text_valid(note)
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
            ExecutionEvent::IngressRefused { reason, .. } => text_valid(reason),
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
    /// Typed event data.
    pub fn event(&self) -> &ExecutionEvent {
        &self.event
    }
    pub(crate) fn encode(&self, e: &mut Encoder) {
        e.text(self.by.as_str()).i64(self.at.get());
        match &self.event {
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
    e.hash(o.channel.as_hash())
        .i64(i64::from(o.value))
        .i64(o.at.get());
}
fn decode_observation(d: &mut Decoder<'_>) -> Result<CommandObservation, DecodeError> {
    Ok(CommandObservation {
        record: RecordRef::decode(d)?,
        channel: ChannelId::from_hash(d.hash()?),
        quality: Some(QualityClass::Good),
        value: i16::try_from(d.i64()?).map_err(|_| invalid())?,
        at: TimestampMs::new(d.i64()?),
    })
}
impl std::fmt::Display for CommandExecutionRecord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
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

crate::kinds::record_kind!(CommandExecutionRecord, "CommandExecution");
