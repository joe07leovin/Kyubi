//! A sealed record of one call at an entrance (the front door): who, which group, which step
//! and what was decided. It holds fixed words only, never a token, a submitted document or a
//! credential reference, so it can be kept and shown without redaction.
use crate::{
    encoding::{Decoder, Encoder},
    error::{DecodeError, ValueError},
    time::TimestampMs,
};

/// Bytes of one word in an access record; words are short fixed identifiers.
pub const WORD_BYTES: usize = 128;

/// One entrance decision.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AccessAudit {
    /// Engine clock.
    pub at: TimestampMs,
    /// Authenticated person, if any.
    pub person: Option<String>,
    /// Their configured role, if any.
    pub role: Option<String>,
    /// Capability group, when a route was established.
    pub group: Option<String>,
    /// Step: read, review, apply or transport.
    pub phase: String,
    /// Fixed decision word.
    pub outcome: String,
}

fn word(value: &str) -> Result<(), ValueError> {
    if value.is_empty()
        || value.len() > WORD_BYTES
        || !value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    {
        return Err(ValueError::InvalidAdapterSource);
    }
    Ok(())
}

impl AccessAudit {
    /// Refuse anything but short fixed identifiers.
    ///
    /// # Errors
    /// A word is empty, too long or holds characters outside letters, digits, `-`, `_`, `.`.
    pub fn validate(&self) -> Result<(), ValueError> {
        for value in [&self.person, &self.role, &self.group]
            .into_iter()
            .flatten()
        {
            word(value)?;
        }
        word(&self.phase)?;
        word(&self.outcome)
    }
    pub(crate) fn encode(&self, e: &mut Encoder) {
        e.i64(self.at.get());
        for value in [&self.person, &self.role, &self.group] {
            e.option_tag(value.is_some());
            if let Some(value) = value {
                e.text(value);
            }
        }
        e.text(&self.phase).text(&self.outcome);
    }
    pub(crate) fn decode(d: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        let at = TimestampMs::new(d.i64()?);
        let mut optional = || -> Result<Option<String>, DecodeError> {
            Ok(if d.option_tag()? {
                Some(d.text()?.to_owned())
            } else {
                None
            })
        };
        let person = optional()?;
        let role = optional()?;
        let group = optional()?;
        let value = Self {
            at,
            person,
            role,
            group,
            phase: d.text()?.to_owned(),
            outcome: d.text()?.to_owned(),
        };
        value.validate()?;
        Ok(value)
    }
}

impl std::fmt::Display for AccessAudit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "access {} {} by {} ({}): {}",
            self.group.as_deref().unwrap_or("-"),
            self.phase,
            self.person.as_deref().unwrap_or("unknown"),
            self.role.as_deref().unwrap_or("-"),
            self.outcome
        )
    }
}

crate::kinds::record_kind!(AccessAudit, "AccessAudit");
