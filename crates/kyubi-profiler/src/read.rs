//! The read side: sealed records in, profile updates out. There is no second collection path;
//! the profiler sees exactly what the log holds, in seal order, a bounded page at a time.
use crate::Profiler;
use kyubi_core::{Envelope, Limit, QualityClass, ReadError, Record, RowReader, ScalarValue, SeqId};

/// Profile one sealed record. Only raw readings with a plain number count; text, opaque
/// payloads and readings the source marked bad are left alone.
pub fn feed(profiler: &mut Profiler, envelope: &Envelope) {
    let Record::RawPayload(reading) = envelope.record() else {
        return;
    };
    if reading
        .source_quality
        .is_some_and(|q| q.class == QualityClass::Bad)
    {
        return;
    }
    let Some(scalar) = reading
        .channel
        .encoding
        .decode_scalar(reading.payload.as_bytes())
    else {
        return;
    };
    let value = match scalar {
        ScalarValue::Float32(v) => f64::from(v),
        ScalarValue::Float64(v) => v,
        ScalarValue::Signed(v) => v as f64,
        ScalarValue::Unsigned(v) => v as f64,
        ScalarValue::Boolean(v) => f64::from(u8::from(v)),
    };
    profiler.observe(
        reading.channel.device.as_str(),
        reading.channel.address.as_str(),
        reading.t_origin.unwrap_or(reading.t_wall).get(),
        value,
    );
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

    /// Read one bounded page, never past the head captured when the step began, and profile
    /// it. A failed read changes nothing: the next step reads the same page again.
    ///
    /// # Errors
    /// The log cannot be read or decoded.
    pub async fn advance(
        &mut self,
        profiler: &mut Profiler,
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
            feed(profiler, envelope);
            self.after = Some(envelope.id());
            read += 1;
        }
        Ok(Step {
            read,
            caught_up: self.after.is_some_and(|at| at >= head.id()),
        })
    }
}
