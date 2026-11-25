//! Durable accounting of folded input. These are evidence records, not history readings.
use kyubi_core::{
    ChannelId, DecodeError, Hash32, RawReading, Record, RecordKind, RunId, SeqId, SourceMessageId,
    TimestampMs,
};
use kyubi_core::{Decoder, Encoder};

/// Count evidence sealed instead of repeated history rows, before acknowledging its batch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoldedReadings {
    /// Point whose received values were inside its declared band.
    pub channel: ChannelId,
    /// Last actual sealed reading used as the comparison baseline.
    pub baseline: SeqId,
    /// Messages represented by this receipt, excluding that baseline.
    pub count: u64,
    /// First receive wall time, advisory if the wall clock moves.
    pub since: TimestampMs,
    /// Last receive wall time.
    pub until: TimestampMs,
    /// Monotonic clock domain; folding never crosses it.
    pub run: RunId,
    /// First monotonic receive time.
    pub first_mono: u64,
    /// Last monotonic receive time.
    pub last_mono: u64,
    /// Exact captured reporting policy, itself sealed in this log.
    pub policy: Hash32,
    /// Sender identities retained when any folded input has one.
    pub message_ids: Vec<SourceMessageId>,
    /// Exact last received observation, independent of the baseline. Current tables and
    /// command readback use this, never a guessed value reconstructed from the band.
    pub last: RawReading,
}
fn invalid(kind: &str) -> DecodeError {
    kyubi_core::ValueError::RefusedByOwner {
        kind: kind.into(),
        reason: "invalid reporting evidence".into(),
    }
    .into()
}
impl RecordKind for FoldedReadings {
    const NAMES: &'static [&'static str] = &["FoldedReadings"];
    fn check(&self) -> Result<(), String> {
        if self.count == 0
            || self.message_ids.len() as u64 > self.count
            || self.first_mono > self.last_mono
            || self.last.channel.id() != self.channel
            || self.last.run != self.run
            || self.last.t_mono.get() != self.last_mono
            || self.last.t_wall != self.until
            || self.last.late.is_some()
            || self
                .last
                .source_id
                .as_ref()
                .is_some_and(|id| self.message_ids.last() != Some(id))
        {
            return Err("invalid folded count, sender identities or receive order".into());
        }
        Ok(())
    }
    fn encode_body(&self, e: &mut Encoder) {
        e.hash(self.channel.as_hash())
            .u64(self.baseline.get())
            .u64(self.count)
            .i64(self.since.get())
            .i64(self.until.get())
            .u64(self.run.get())
            .u64(self.first_mono)
            .u64(self.last_mono)
            .hash(&self.policy);
        let mut ids = Encoder::default();
        for id in &self.message_ids {
            ids.text(id.as_str());
        }
        e.bytes(&ids.into_bytes())
            .bytes(&Record::RawPayload(self.last.clone()).to_bytes());
    }
    fn decode_body(name: &str, version: u32, d: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        if version != Self::VERSION {
            return Err(invalid(name));
        }
        let channel = ChannelId::from_hash(d.hash()?);
        let baseline = SeqId::new(d.u64()?)?;
        let count = d.u64()?;
        let since = TimestampMs::new(d.i64()?);
        let until = TimestampMs::new(d.i64()?);
        let run = RunId::new(d.u64()?);
        let first_mono = d.u64()?;
        let last_mono = d.u64()?;
        let policy = d.hash()?;
        let mut ids = Decoder::new(d.bytes()?);
        let mut message_ids = Vec::new();
        while ids.remaining() != 0 {
            if message_ids.len() as u64 >= count {
                return Err(invalid(name));
            }
            message_ids.push(SourceMessageId::new(ids.text()?).map_err(|_| invalid(name))?);
        }
        let last = match Record::from_bytes(d.bytes()?).map_err(|_| invalid(name))? {
            Record::RawPayload(reading) => reading,
            _ => return Err(invalid(name)),
        };
        let value = Self {
            channel,
            baseline,
            count,
            since,
            until,
            run,
            first_mono,
            last_mono,
            policy,
            message_ids,
            last,
        };
        value.check().map_err(|_| invalid(name))?;
        Ok(value)
    }
}

/// Captured settings and unit data explaining how subsequent input is reported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportingPolicy {
    /// Digest named by every fold receipt.
    pub digest: Hash32,
    /// Bounded canonical capture of the pack defaults, explicit overrides and unit factors.
    pub evidence: Vec<u8>,
}
impl ReportingPolicy {
    fn digest(bytes: &[u8]) -> Hash32 {
        let mut e = Encoder::new(b"kyubi/reporting-policy/v1");
        e.bytes(bytes);
        e.finish()
    }
}
impl RecordKind for ReportingPolicy {
    const NAMES: &'static [&'static str] = &["ReportingPolicy"];
    fn check(&self) -> Result<(), String> {
        if self.evidence.is_empty()
            || self.evidence.len() > u32::MAX as usize
            || Self::digest(&self.evidence) != self.digest
        {
            return Err("invalid captured reporting policy".into());
        }
        Ok(())
    }
    fn encode_body(&self, e: &mut Encoder) {
        e.hash(&self.digest).bytes(&self.evidence);
    }
    fn decode_body(name: &str, version: u32, d: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        if version != Self::VERSION {
            return Err(invalid(name));
        }
        let value = Self {
            digest: d.hash()?,
            evidence: d.bytes()?.to_vec(),
        };
        value.check().map_err(|_| invalid(name))?;
        Ok(value)
    }
}
impl std::fmt::Display for FoldedReadings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}: unchanged x{} since {} (baseline #{})",
            self.channel,
            self.count,
            self.since.get(),
            self.baseline
        )
    }
}

/// Exact latest observation carried by a reading or by a durable fold receipt.
///
/// # Errors
/// A receipt cannot be decoded or does not carry its claimed channel/run/receive time.
pub fn latest(record: &Record) -> Result<Option<std::borrow::Cow<'_, RawReading>>, DecodeError> {
    match record {
        Record::RawPayload(reading) => Ok(Some(std::borrow::Cow::Borrowed(reading))),
        _ => record
            .open::<FoldedReadings>()
            .transpose()
            .map(|r| r.map(|r| std::borrow::Cow::Owned(r.last))),
    }
}
/// Number of received messages represented by a reading or a valid receipt.
///
/// # Errors
/// A receipt's accounting is malformed.
pub fn message_count(record: &Record) -> Result<u64, DecodeError> {
    match record {
        Record::RawPayload(_) => Ok(1),
        _ => record
            .open::<FoldedReadings>()
            .transpose()
            .map(|r| r.map_or(0, |r| r.count)),
    }
}

/// Validate the observation kinds this contract owns; other kinds remain their owner's job.
///
/// # Errors
/// A known receipt/policy body has an invalid version, count, ordering or latest observation.
pub fn validate(record: &Record) -> Result<(), DecodeError> {
    if let Some(value) = record.open::<FoldedReadings>() {
        value?;
    }
    if let Some(value) = record.open::<ReportingPolicy>() {
        value?;
    }
    Ok(())
}
/// A consumer-local latest-reading view. The caller still holds the original count receipt;
/// the view's log position, hash and encoded evidence remain the receipt's, never a new seal.
///
/// # Errors
/// A receipt is not valid independent observation evidence.
pub fn reading_view(
    envelope: &kyubi_core::Envelope,
) -> Result<std::borrow::Cow<'_, kyubi_core::Envelope>, DecodeError> {
    if let Some(value) = envelope.open::<FoldedReadings>() {
        Ok(std::borrow::Cow::Owned(
            envelope.opened(Record::RawPayload(value?.last)),
        ))
    } else {
        Ok(std::borrow::Cow::Borrowed(envelope))
    }
}
/// Owners supplied by the composition root; no engine or transport is involved.
pub fn owners() -> Vec<Box<dyn kyubi_core::KindOwner>> {
    vec![
        kyubi_core::kinds::owner::<FoldedReadings>(),
        kyubi_core::kinds::owner::<ReportingPolicy>(),
    ]
}

/// The latest-observation view for an owned input; ordinary readings move without cloning.
///
/// # Errors
/// A fold receipt is malformed or does not carry its claimed independent observation.
pub fn into_reading_view(
    envelope: kyubi_core::Envelope,
) -> Result<kyubi_core::Envelope, DecodeError> {
    match envelope.open::<FoldedReadings>() {
        Some(value) => Ok(envelope.opened(Record::RawPayload(value?.last))),
        None => Ok(envelope),
    }
}

#[cfg(any(test, feature = "test-support"))]
pub mod testing;
#[cfg(test)]
mod tests;
