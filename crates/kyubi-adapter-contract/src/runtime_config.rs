//! Runtime activation audit, distinct from stored mapping revisions (ADR 0023).
use kyubi_core::{ActorId, DecodeError, Hash32, LogKind, RecordRef, TimestampMs, ValueError};
use kyubi_core::{Decoder, Encoder};
/// Runtime configuration transition. Stable codes are never reused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum ActivationOutcome {
    /// A process selected this snapshot at startup.
    Started = 1,
    /// A candidate passed validation and is about to replace publication tasks.
    Prepared = 2,
    /// The runtime selected this snapshot at the sealed raw-log boundary.
    Activated = 3,
    /// The runtime kept its previous snapshot.
    Rejected = 4,
    /// Replacement failed after old workers were drained.
    Failed = 5,
    /// Previous worker configuration was selected again after a failed replacement.
    Restored = 6,
}
/// One runtime decision in the raw chain. The enclosing envelope is its exact
/// raw-log boundary. Stored/imported does not imply runtime activation.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RuntimeConfigChange {
    /// Runtime actor, not a claim of end-user authentication.
    pub by: ActorId,
    /// Collector clock time of the decision, Unix milliseconds UTC.
    pub at: TimestampMs,
    /// Previously active snapshot, absent on first start.
    pub from: Option<Hash32>,
    /// Candidate snapshot digest, including config, mapping, rules and collection.
    pub to: Hash32,
    /// Candidate immutable mapping bundle name, if any.
    pub bundle: Option<String>,
    /// Sealed import record that authorized the stored candidate, if available.
    pub imported: Option<RecordRef>,
    /// Outcome; Activated means runtime selection, not broker acknowledgement.
    pub outcome: ActivationOutcome,
    /// Fixed bounded diagnostic, without config values or secrets.
    pub reason: String,
}
impl RuntimeConfigChange {
    /// Validates bounds and mapping provenance references.
    ///
    /// # Errors
    /// The configuration change contains invalid identity or activation evidence.
    pub fn validate(&self) -> Result<(), ValueError> {
        let text = |s: &str, max: usize| {
            !s.trim().is_empty() && s.len() <= max && !s.chars().any(char::is_control)
        };
        if (self.outcome == ActivationOutcome::Started) != self.from.is_none()
            || !text(self.by.as_str(), 128)
            || !text(&self.reason, 128)
            || self.bundle.as_ref().is_some_and(|s| !text(s, 64))
            || self
                .imported
                .as_ref()
                .is_some_and(|r| r.log.kind != LogKind::Mapping)
        {
            return Err(ValueError::InvalidRuntimeConfig);
        }
        Ok(())
    }
    pub(crate) fn encode(&self, e: &mut Encoder) {
        e.text(self.by.as_str())
            .i64(self.at.get())
            .option_tag(self.from.is_some());
        if let Some(hash) = self.from {
            e.hash(&hash);
        }
        e.hash(&self.to).option_tag(self.bundle.is_some());
        if let Some(bundle) = &self.bundle {
            e.text(bundle);
        }
        e.option_tag(self.imported.is_some());
        if let Some(reference) = &self.imported {
            reference.encode(e);
        }
        e.u8(self.outcome as u8).text(&self.reason);
    }
    pub(crate) fn decode(d: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        let by = ActorId::new(d.text()?)?;
        let at = TimestampMs::new(d.i64()?);
        let from = if d.option_tag()? {
            Some(d.hash()?)
        } else {
            None
        };
        let to = d.hash()?;
        let bundle = if d.option_tag()? {
            Some(d.text()?.into())
        } else {
            None
        };
        let imported = if d.option_tag()? {
            Some(RecordRef::decode(d)?)
        } else {
            None
        };
        let outcome = match d.u8()? {
            1 => ActivationOutcome::Started,
            2 => ActivationOutcome::Prepared,
            3 => ActivationOutcome::Activated,
            4 => ActivationOutcome::Rejected,
            5 => ActivationOutcome::Failed,
            6 => ActivationOutcome::Restored,
            n => {
                return Err(DecodeError::UnknownCode {
                    field: "runtime activation outcome",
                    code: n,
                });
            }
        };
        let result = Self {
            by,
            at,
            from,
            to,
            bundle,
            imported,
            outcome,
            reason: d.text()?.into(),
        };
        result.validate()?;
        Ok(result)
    }
}
impl std::fmt::Display for RuntimeConfigChange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "runtime {:?} by {}: {:?} -> {} bundle {:?}, import {:?}; {}",
            self.outcome, self.by, self.from, self.to, self.bundle, self.imported, self.reason
        )
    }
}

kyubi_core::record_kind!(RuntimeConfigChange, "RuntimeConfig");
