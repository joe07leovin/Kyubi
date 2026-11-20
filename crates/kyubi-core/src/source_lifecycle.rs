//! Protocol-neutral source origin and worker lifecycle evidence.
use crate::encoding::{Decoder, Encoder};
use crate::{ActorId, DecodeError, DeviceId, Hash32, LogKind, RecordRef, TimestampMs, ValueError};
use sha2::{Digest, Sha256};
/// Identifies a protocol endpoint without interpreting its native syntax.
/// Adapters supply the exact validated endpoint they connect to.
pub fn source_origin(adapter: &str, endpoint: &str) -> Hash32 {
    let mut hash = Sha256::new();
    hash.update(b"\x73elvedge-source-origin-v1\0");
    hash.update((adapter.len() as u64).to_be_bytes());
    hash.update(adapter.as_bytes());
    hash.update((endpoint.len() as u64).to_be_bytes());
    hash.update(endpoint.as_bytes());
    Hash32::from_bytes(hash.finalize().into())
}
/// Open establishes an epoch: its raw envelope sequence becomes RawReading.run.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SourceTransition {
    /// One malformed-data failure per fault episode; collection is retried later.
    ReadFailed {
        /// First scheduled long retry, in the host's local clock.
        next_try: TimestampMs,
    },
    /// Sealed before the source is constructed or connected.
    Opened,
    /// The worker and its backfill drained before this marker.
    Closed(RecordRef),
    /// The worker failed; existing evidence must no longer authorize commands.
    Failed(RecordRef),
    /// Bounded source-wide evidence while its original loss remains open.
    StillDown {
        /// First observed loss cause, unchanged by retries.
        cause: crate::GapCause,
        /// Original loss time.
        since: TimestampMs,
        /// Attempts observed in this outage.
        attempts: u64,
    },
    /// The first good reading restored the source; other channel gaps may remain open.
    Recovered {
        /// Original loss time.
        since: TimestampMs,
    },
    /// The running connection took a settings revision on the same process:
    /// from here on it reads on the revision named by `selected`. Not a new epoch.
    Revised,
}
/// Earliest safe history/dedupe context after an origin change.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SourceHistory {
    /// Pre-origin-binding logs retain their existing history behavior.
    Legacy,
    /// This opening envelope starts a new origin scope.
    ThisEpoch,
    /// Reuse a sealed same-origin scope established earlier.
    Since(RecordRef),
}
/// A source worker decision in the raw log, without protocol-specific fields.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SourceLifecycle {
    /// Runtime recorder.
    pub by: ActorId,
    /// Exact configured device identity.
    pub device: DeviceId,
    /// Hash of the adapter's validated protocol endpoint.
    pub origin: Hash32,
    /// Runtime snapshot from which this worker was built.
    pub selected: Hash32,
    /// History must not cross a known endpoint change.
    pub history: SourceHistory,
    /// Local recording time.
    pub at: TimestampMs,
    /// Lifecycle and reference to the opening epoch where appropriate.
    pub transition: SourceTransition,
}
impl SourceLifecycle {
    /// Validates actor/device bounds and raw epoch references.
    ///
    /// # Errors
    /// An actor/device identifier is invalid, a history or epoch reference is not raw-log evidence, or transition timing, cause or attempt count is invalid.
    pub fn validate(&self) -> Result<(), ValueError> {
        let valid =
            |s: &str| !s.trim().is_empty() && s.len() <= 128 && !s.chars().any(char::is_control);
        if matches!(&self.transition, SourceTransition::ReadFailed {next_try} if *next_try < self.at)
            || matches!(&self.transition,SourceTransition::StillDown {cause,since,attempts} if !matches!(cause,crate::GapCause::Disconnected|crate::GapCause::Silence) || *attempts==0 || *since>self.at)
            || matches!(&self.transition,SourceTransition::Recovered {since} if *since>self.at)
            || matches!(&self.history,SourceHistory::Since(r) if r.log.kind!=LogKind::Raw)
            || !valid(self.by.as_str())
            || !valid(self.device.as_str())
            || matches!(&self.transition,SourceTransition::Closed(r)|SourceTransition::Failed(r) if r.log.kind!=LogKind::Raw)
        {
            return Err(ValueError::InvalidRuntimeConfig);
        }
        Ok(())
    }
    pub(crate) fn encode(&self, e: &mut Encoder) {
        e.text(self.by.as_str())
            .text(self.device.as_str())
            .hash(&self.origin)
            .hash(&self.selected);
        match &self.history {
            SourceHistory::Legacy => {
                e.u8(0);
            }
            SourceHistory::ThisEpoch => {
                e.u8(1);
            }
            SourceHistory::Since(r) => {
                e.u8(2);
                r.encode(e);
            }
        }
        e.i64(self.at.get());
        match &self.transition {
            SourceTransition::ReadFailed { next_try } => {
                e.u8(6).i64(next_try.get());
            }
            SourceTransition::Opened => {
                e.u8(1);
            }
            SourceTransition::Closed(r) => {
                e.u8(2);
                r.encode(e);
            }
            SourceTransition::Failed(r) => {
                e.u8(3);
                r.encode(e);
            }
            SourceTransition::StillDown {
                cause,
                since,
                attempts,
            } => {
                e.u8(4).u8(cause.code()).i64(since.get()).u64(*attempts);
            }
            SourceTransition::Recovered { since } => {
                e.u8(5).i64(since.get());
            }
            SourceTransition::Revised => {
                e.u8(7);
            }
        }
    }
    pub(crate) fn decode(d: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        let by = ActorId::new(d.text()?)?;
        let device = DeviceId::new(d.text()?)?;
        let origin = d.hash()?;
        let selected = d.hash()?;
        let history = match d.u8()? {
            0 => SourceHistory::Legacy,
            1 => SourceHistory::ThisEpoch,
            2 => SourceHistory::Since(RecordRef::decode(d)?),
            n => {
                return Err(DecodeError::UnknownCode {
                    field: "source history",
                    code: n,
                });
            }
        };
        let at = TimestampMs::new(d.i64()?);
        let transition = match d.u8()? {
            6 => SourceTransition::ReadFailed {
                next_try: TimestampMs::new(d.i64()?),
            },
            1 => SourceTransition::Opened,
            2 => SourceTransition::Closed(RecordRef::decode(d)?),
            3 => SourceTransition::Failed(RecordRef::decode(d)?),
            4 => SourceTransition::StillDown {
                cause: {
                    let code = d.u8()?;
                    crate::GapCause::from_code(code).ok_or(DecodeError::UnknownCode {
                        field: "outage cause",
                        code,
                    })?
                },
                since: TimestampMs::new(d.i64()?),
                attempts: d.u64()?,
            },
            5 => SourceTransition::Recovered {
                since: TimestampMs::new(d.i64()?),
            },
            7 => SourceTransition::Revised,
            n => {
                return Err(DecodeError::UnknownCode {
                    field: "source transition",
                    code: n,
                });
            }
        };
        let value = Self {
            by,
            device,
            origin,
            selected,
            history,
            at,
            transition,
        };
        value.validate()?;
        Ok(value)
    }
}
impl std::fmt::Display for SourceLifecycle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.transition {
            SourceTransition::ReadFailed { next_try } => {
                return write!(
                    f,
                    "source {} Failed: malformed data; next try {}",
                    self.device,
                    next_try.get()
                );
            }
            SourceTransition::StillDown {
                since, attempts, ..
            } => {
                return write!(
                    f,
                    "source {} still down since {} ({} attempts)",
                    self.device,
                    since.get(),
                    attempts
                );
            }
            SourceTransition::Recovered { since } => {
                return write!(
                    f,
                    "source {} recovered (down since {})",
                    self.device,
                    since.get()
                );
            }
            SourceTransition::Revised => {
                return write!(
                    f,
                    "connection {} on revision {} at {}",
                    self.device,
                    self.selected,
                    self.at.get()
                );
            }
            _ => {}
        }
        write!(
            f,
            "source {} {:?}; origin {}, snapshot {}",
            self.device, self.transition, self.origin, self.selected
        )
    }
}

crate::kinds::record_kind!(SourceLifecycle, "SourceLifecycle");
