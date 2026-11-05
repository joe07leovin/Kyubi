//! Offline projection of verified WAL records into standard Parquet.
use std::{future::poll_fn, io::Write, num::NonZeroUsize, ops::Range, sync::Arc};

use arrow_array::{
    ArrayRef, BooleanArray, Float64Array, Int64Array, RecordBatch, StringArray,
    TimestampMillisecondArray, UInt8Array, UInt64Array, builder::FixedSizeBinaryBuilder,
};
use kyubi_core::{
    ChannelId, Envelope, Hash32, LogReplay, LogStoreError, PayloadEncoding, QualityClass, Record,
    SeqId, channel::ScalarValue,
};
use parquet::{arrow::ArrowWriter, file::properties::WriterProperties};

/// Errors that prevent publication of a complete export.
#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    /// The source could not be read.
    #[error(transparent)]
    Replay(#[from] LogStoreError),
    /// An expected sequence was absent from the source.
    #[error("WAL range is incomplete at record {0}")]
    Incomplete(SeqId),
    /// The requested range has no records.
    #[error("WAL export range must be nonempty")]
    Empty,
    /// Arrow or Parquet could not represent the projection.
    #[error(transparent)]
    Parquet(#[from] parquet::errors::ParquetError),
}

#[derive(Default)]
struct Values<'a> {
    channel: Option<ChannelId>,
    address: Option<&'a str>,
    time: Option<i64>,
    origin: Option<i64>,
    quality: Option<&'static str>,
    status: Option<u64>,
    gap_cause: Option<u8>,
    gap_start: Option<i64>,
    gap_end: Option<i64>,
    float: Option<f64>,
    integer: Option<i64>,
    boolean: Option<bool>,
    text: Option<String>,
}

impl<'a> From<&'a Envelope> for Values<'a> {
    fn from(envelope: &'a Envelope) -> Self {
        match envelope.record() {
            Record::RawPayload(reading) => {
                let mut row = Self {
                    channel: Some(reading.channel.id()),
                    address: Some(reading.channel.address.as_str()),
                    time: Some(reading.t_wall.get()),
                    origin: reading.t_origin.map(kyubi_core::TimestampMs::get),
                    quality: reading.source_quality.map(|quality| match quality.class {
                        QualityClass::Good => "good",
                        QualityClass::Uncertain => "uncertain",
                        QualityClass::Bad => "bad",
                    }),
                    status: reading
                        .source_quality
                        .and_then(|quality| quality.native)
                        .map(u64::from),
                    ..Self::default()
                };
                let encoding = reading.channel.encoding;
                let bytes = reading.payload.as_bytes();
                match encoding.decode_scalar(bytes) {
                    Some(ScalarValue::Float32(value)) => row.float = Some(value.into()),
                    Some(ScalarValue::Float64(value)) => row.float = Some(value),
                    Some(ScalarValue::Signed(value)) => row.integer = Some(value),
                    Some(ScalarValue::Unsigned(value)) => match i64::try_from(value) {
                        Ok(value) => row.integer = Some(value),
                        Err(_) => row.text = Some(value.to_string()),
                    },
                    Some(ScalarValue::Boolean(value)) => row.boolean = Some(value),
                    None if matches!(encoding, PayloadEncoding::Utf8 | PayloadEncoding::Json) => {
                        row.text = std::str::from_utf8(bytes).ok().map(str::to_owned);
                    }
                    None => {}
                }
                row
            }
            Record::DataGap(gap) => Self {
                channel: Some(gap.channel),
                time: Some(gap.last_seen.get()),
                quality: Some("gap"),
                gap_cause: Some(gap.cause.code()),
                gap_start: Some(gap.last_seen.get()),
                gap_end: Some(gap.detected_at.get()),
                ..Self::default()
            },
            _ => Self::default(),
        }
    }
}

fn batch(log: &str, envelopes: &[Envelope]) -> Result<RecordBatch, ExportError> {
    const SHA256_BYTES: i32 = 32;
    let rows: Vec<_> = envelopes.iter().map(Values::from).collect();
    let mut hashes = FixedSizeBinaryBuilder::new(SHA256_BYTES);
    for envelope in envelopes {
        hashes
            .append_value(Hash32::as_bytes(envelope.hash()))
            .map_err(parquet::errors::ParquetError::from)?;
    }
    macro_rules! field {
        ($name:literal, $nullable:expr, $array:expr) => {
            ($name, Arc::new($array) as ArrayRef, $nullable)
        };
    }
    Ok(RecordBatch::try_from_iter_with_nullable([
        field!(
            "log",
            false,
            StringArray::from_iter_values(envelopes.iter().map(|_| log))
        ),
        field!(
            "record",
            false,
            UInt64Array::from_iter_values(envelopes.iter().map(|e| e.id().get()))
        ),
        field!("hash", false, hashes.finish()),
        field!(
            "record_kind",
            false,
            UInt8Array::from_iter_values(envelopes.iter().map(|e| e.record().kind().code()))
        ),
        field!(
            "channel",
            true,
            StringArray::from_iter(rows.iter().map(|r| r.channel.map(|id| id.to_string())))
        ),
        field!(
            "name",
            true,
            StringArray::from_iter(rows.iter().map(|r| r.address))
        ),
        field!(
            "time",
            true,
            TimestampMillisecondArray::from_iter(rows.iter().map(|r| r.time)).with_timezone_utc()
        ),
        field!(
            "time_origin",
            true,
            TimestampMillisecondArray::from_iter(rows.iter().map(|r| r.origin)).with_timezone_utc()
        ),
        field!(
            "quality",
            true,
            StringArray::from_iter(rows.iter().map(|r| r.quality))
        ),
        field!(
            "status",
            true,
            UInt64Array::from_iter(rows.iter().map(|r| r.status))
        ),
        field!(
            "gap_cause",
            true,
            UInt8Array::from_iter(rows.iter().map(|r| r.gap_cause))
        ),
        field!(
            "gap_start",
            true,
            TimestampMillisecondArray::from_iter(rows.iter().map(|r| r.gap_start))
                .with_timezone_utc()
        ),
        field!(
            "gap_end",
            true,
            TimestampMillisecondArray::from_iter(rows.iter().map(|r| r.gap_end))
                .with_timezone_utc()
        ),
        field!(
            "value_f64",
            true,
            Float64Array::from_iter(rows.iter().map(|r| r.float))
        ),
        field!(
            "value_i64",
            true,
            Int64Array::from_iter(rows.iter().map(|r| r.integer))
        ),
        field!(
            "value_bool",
            true,
            BooleanArray::from_iter(rows.iter().map(|r| r.boolean))
        ),
        field!(
            "value_text",
            true,
            StringArray::from_iter(rows.iter().map(|r| r.text.as_deref()))
        ),
    ])
    .map_err(parquet::errors::ParquetError::from)?)
}

/// Write one immutable sequence range. The caller supplies an unpublished
/// destination and publishes it only after this function succeeds.
pub async fn write_range(
    log: &dyn LogReplay,
    range: Range<SeqId>,
    batch_rows: NonZeroUsize,
    destination: impl Write + Send,
) -> Result<(), ExportError> {
    if range.is_empty() {
        return Err(ExportError::Empty);
    }
    let log_id = log.log().to_string();
    let schema = batch(&log_id, &[])?.schema();
    let properties = WriterProperties::builder()
        .set_max_row_group_row_count(Some(batch_rows.get()))
        .build();
    let mut writer = ArrowWriter::try_new(destination, schema, Some(properties))?;
    let mut replay = log.replay(range.start);
    let mut expected = range.start;
    let mut rows = Vec::new();
    while expected < range.end {
        let envelope = poll_fn(|cx| replay.as_mut().poll_next(cx))
            .await
            .transpose()?
            .filter(|record| record.id() == expected)
            .ok_or(ExportError::Incomplete(expected))?;
        rows.push(envelope);
        if rows.len() == batch_rows.get() {
            writer.write(&batch(&log_id, &rows)?)?;
            rows.clear();
        }
        expected = expected
            .next()
            .map_err(|_| ExportError::Incomplete(expected))?;
    }
    if !rows.is_empty() {
        writer.write(&batch(&log_id, &rows)?)?;
    }
    writer.close()?;
    Ok(())
}
