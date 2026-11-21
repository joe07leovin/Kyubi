//! The read side: sealed records in, profile updates out. There is no second collection path;
//! the profiler sees exactly what the log holds, in seal order, a bounded page at a time. The
//! follower and the number a record carries are shared with the other read sides (`Feed`).
use crate::Profiler;
use kyubi_core::{Envelope, Limit, QualityClass, ReadError, Record, RowReader, ScalarValue, SeqId};

/// One plain number a sealed record carries: its source, point, source time and value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Number<'a> {
    /// The source (device) that sent it.
    pub device: &'a str,
    /// The point's address at that source.
    pub address: &'a str,
    /// Source time when the source gave one, else receive time.
    pub at_ms: i64,
    /// The value as a number.
    pub value: f64,
}

/// The plain number in one sealed record, if it has one. Only raw readings with a plain number
/// count; text, opaque payloads and readings the source marked bad are left alone. Every read
/// side that wants numbers takes them from here.
pub fn number(envelope: &Envelope) -> Option<Number<'_>> {
    let Record::RawPayload(reading) = envelope.record() else {
        return None;
    };
    if reading
        .source_quality
        .is_some_and(|q| q.class == QualityClass::Bad)
    {
        return None;
    }
    let value = scalar(reading)?;
    Some(Number {
        device: reading.channel.device.as_str(),
        address: reading.channel.address.as_str(),
        at_ms: reading.t_origin.unwrap_or(reading.t_wall).get(),
        value,
    })
}

/// The plain number a raw reading carries, whatever its quality; `None` for text or opaque
/// payloads.
pub fn scalar(reading: &kyubi_core::RawReading) -> Option<f64> {
    let scalar = reading
        .channel
        .encoding
        .decode_scalar(reading.payload.as_bytes())?;
    Some(match scalar {
        ScalarValue::Float32(v) => f64::from(v),
        ScalarValue::Float64(v) => v,
        ScalarValue::Signed(v) => v as f64,
        ScalarValue::Unsigned(v) => v as f64,
        ScalarValue::Boolean(v) => f64::from(u8::from(v)),
    })
}

/// A read side the follower feeds, one sealed record at a time, in seal order.
pub trait Feed {
    /// Take one sealed record.
    fn feed(&mut self, envelope: &Envelope);
}

impl Feed for Profiler {
    fn feed(&mut self, envelope: &Envelope) {
        feed(self, envelope);
    }
}

/// Profile one sealed record.
pub fn feed(profiler: &mut Profiler, envelope: &Envelope) {
    if let Some(n) = number(envelope) {
        profiler.observe(n.device, n.address, n.at_ms, n.value);
    }
}

/// Where the read side stands in one log.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Follower {
    after: Option<SeqId>,
}

/// One step's outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    /// Records read in this step.
    pub read: usize,
    /// Nothing more was sealed when the step began.
    pub caught_up: bool,
}

impl Follower {
    /// Start after `after`; `None` starts at the first record.
    pub fn after(after: Option<SeqId>) -> Self {
        Self { after }
    }

    /// The last record profiled.
    pub fn position(&self) -> Option<SeqId> {
        self.after
    }

    /// Read one bounded page, never past the head captured when the step began, and feed it to
    /// the read side. A failed read changes nothing: the next step reads the same page again.
    ///
    /// # Errors
    /// The log cannot be read or decoded.
    pub async fn advance<F: Feed + ?Sized + Send>(
        &mut self,
        read_side: &mut F,
        reader: &dyn RowReader,
        page: Limit,
    ) -> Result<Step, ReadError> {
        let Some(head) = reader.head().await? else {
            return Ok(Step {
                read: 0,
                caught_up: true,
            });
        };
        if self.after.is_some_and(|at| at >= head.id()) {
            return Ok(Step {
                read: 0,
                caught_up: true,
            });
        }
        let rows = reader.rows_since(self.after, page).await?;
        let mut read = 0;
        for envelope in rows.iter().take_while(|e| e.id() <= head.id()) {
            read_side.feed(envelope);
            self.after = Some(envelope.id());
            read += 1;
        }
        Ok(Step {
            read,
            caught_up: self.after.is_some_and(|at| at >= head.id()),
        })
    }
}
