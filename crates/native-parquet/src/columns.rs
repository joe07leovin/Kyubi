//! The archive's own envelope-reading columns (`config/parquet-columns.toml`). The output's CLR port
//! (`main-work/parquet-clr`, docs/designs/parquet-archive-clr.md) replaces this file with the
//! writer's typed rows; until then it is the one place in the workspace that reads envelopes into
//! Arrow arrays, and the architecture guard skips this package for that reason (`clr_pending.toml`).
use arrow_array::{
    ArrayRef, BooleanArray, Float64Array, Int64Array, RecordBatch, StringArray,
    TimestampMillisecondArray, UInt8Array, UInt64Array, builder::FixedSizeBinaryBuilder,
};
use kyubi_core::{ChannelId, Envelope, Hash32, PayloadEncoding, Record, ScalarValue};
use std::sync::Arc;
#[derive(Default)]
struct Values<'a> {
    channel: Option<ChannelId>,
    address: Option<&'a str>,
    time: Option<i64>,
    origin: Option<i64>,
    quality: Option<String>,
    status: Option<u64>,
    gap_cause: Option<u8>,
    gap_start: Option<i64>,
    gap_end: Option<i64>,
    gap_lost: Option<u64>,
    float: Option<f64>,
    integer: Option<i64>,
    boolean: Option<bool>,
    text: Option<String>,
}

impl<'a> Values<'a> {
    fn from_with_words(envelope: &'a Envelope, words: &kyubi_presentation::QualityWords) -> Self {
        match envelope.record() {
            Record::RawPayload(reading) => {
                let mut row = Self {
                    channel: Some(reading.channel.id()),
                    address: Some(reading.channel.address.as_str()),
                    time: Some(reading.t_wall.get()),
                    origin: reading.t_origin.map(kyubi_core::TimestampMs::get),
                    quality: reading
                        .source_quality
                        .map(|quality| words.word(quality.class).to_owned()),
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
                quality: Some(words.gap.clone()),
                gap_cause: Some(gap.cause.code()),
                gap_start: Some(gap.last_seen.get()),
                gap_end: Some(gap.detected_at.get()),
                gap_lost: gap.lost.map(|lost| lost.values),
                ..Self::default()
            },
            _ => Self::default(),
        }
    }
}

/// Project envelopes into one typed batch using the reviewed column layout.
pub fn batch(
    log: &str,
    envelopes: &[Envelope],
    layout: &Layout,
) -> Result<RecordBatch, arrow_schema::ArrowError> {
    project(log, envelopes, layout, false)
}

/// Present exactly representable integers in the numeric mapping column as well as their native column.
pub fn numeric_batch(
    log: &str,
    envelopes: &[Envelope],
    layout: &Layout,
) -> Result<RecordBatch, arrow_schema::ArrowError> {
    project(log, envelopes, layout, true)
}

fn project(
    log: &str,
    envelopes: &[Envelope],
    layout: &Layout,
    numeric: bool,
) -> Result<RecordBatch, arrow_schema::ArrowError> {
    const SHA256_BYTES: i32 = 32;
    let rows: Vec<_> = envelopes
        .iter()
        .map(|e| Values::from_with_words(e, &layout.quality))
        .collect();
    let mut hashes = FixedSizeBinaryBuilder::new(SHA256_BYTES);
    for envelope in envelopes {
        hashes.append_value(Hash32::as_bytes(envelope.hash()))?;
    }
    macro_rules! field {
        ($name:expr, $nullable:expr, $array:expr) => {
            ($name, Arc::new($array) as ArrayRef, $nullable)
        };
    }
    RecordBatch::try_from_iter_with_nullable([
        field!(
            layout.column("site"),
            false,
            StringArray::from_iter_values(envelopes.iter().map(|e| {
                e.assigned_site()
                    .map_or_else(|| log.split('/').next().unwrap_or(log), |s| s.as_str())
            }))
        ),
        field!(
            layout.column("evidence_log"),
            false,
            StringArray::from_iter_values(envelopes.iter().map(|_| log))
        ),
        field!(
            layout.column("sequence"),
            false,
            UInt64Array::from_iter_values(envelopes.iter().map(|e| e.id().get()))
        ),
        field!(layout.column("evidence_hash"), false, hashes.finish()),
        field!(
            layout.column("record_type"),
            false,
            UInt8Array::from_iter_values(envelopes.iter().map(|e| e.record().kind().code()))
        ),
        field!(
            layout.column("channel_identity"),
            true,
            StringArray::from_iter(rows.iter().map(|r| r.channel.map(|id| id.to_string())))
        ),
        field!(
            layout.column("source_address"),
            true,
            StringArray::from_iter(rows.iter().map(|r| r.address))
        ),
        field!(
            layout.column("receive_timestamp"),
            true,
            TimestampMillisecondArray::from_iter(rows.iter().map(|r| r.time)).with_timezone_utc()
        ),
        field!(
            layout.column("origin_timestamp"),
            true,
            TimestampMillisecondArray::from_iter(rows.iter().map(|r| r.origin)).with_timezone_utc()
        ),
        field!(
            layout.column("source_quality"),
            true,
            StringArray::from_iter(rows.iter().map(|r| r.quality.as_deref()))
        ),
        field!(
            layout.column("native_status"),
            true,
            UInt64Array::from_iter(rows.iter().map(|r| r.status))
        ),
        field!(
            layout.column("loss_reason"),
            true,
            UInt8Array::from_iter(rows.iter().map(|r| r.gap_cause))
        ),
        field!(
            layout.column("loss_start"),
            true,
            TimestampMillisecondArray::from_iter(rows.iter().map(|r| r.gap_start))
                .with_timezone_utc()
        ),
        field!(
            layout.column("loss_end"),
            true,
            TimestampMillisecondArray::from_iter(rows.iter().map(|r| r.gap_end))
                .with_timezone_utc()
        ),
        field!(
            layout.column("loss_count"),
            true,
            UInt64Array::from_iter(rows.iter().map(|r| r.gap_lost))
        ),
        field!(
            layout.column("floating_value"),
            true,
            Float64Array::from_iter(rows.iter().map(|r| r.float.or_else(|| {
                let n = r.integer.filter(|_| numeric)?;
                let f = n as f64;
                ((f as i128) == i128::from(n)).then_some(f)
            })))
        ),
        field!(
            layout.column("integer_value"),
            true,
            Int64Array::from_iter(rows.iter().map(|r| r.integer))
        ),
        field!(
            layout.column("boolean_value"),
            true,
            BooleanArray::from_iter(rows.iter().map(|r| r.boolean))
        ),
        field!(
            layout.column("text_value"),
            true,
            StringArray::from_iter(rows.iter().map(|r| r.text.as_deref()))
        ),
    ])
}

/// Physical names are data; logical field slots and typed values remain stable.
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layout {
    /// Logical export slot to physical column name.
    pub columns: std::collections::BTreeMap<String, String>,
    /// Shared quality word table injected by the caller.
    #[serde(skip)]
    pub quality: kyubi_presentation::QualityWords,
}
impl Default for Layout {
    fn default() -> Self {
        #[allow(clippy::expect_used, reason = "shipped column layout tested")]
        toml::from_str(include_str!("../../../config/parquet-columns.toml"))
            .expect("valid shipped export layout")
    }
}
impl Layout {
    /// Validate a site document before creating any output.
    pub fn from_document(text: &str) -> Result<Self, String> {
        let layout: Self =
            toml::from_str(text).map_err(|e| format!("Invalid export layout: {e}"))?;
        layout.validate()?;
        Ok(layout)
    }
    /// Require exactly the supported slots and distinct usable physical names.
    pub fn validate(&self) -> Result<(), String> {
        self.quality.validate().map_err(|error| error.to_string())?;
        let defaults = Self::default();
        if self.columns.keys().ne(defaults.columns.keys())
            || self
                .columns
                .values()
                .any(|s| s.is_empty() || s.chars().any(char::is_control))
            || self
                .columns
                .values()
                .collect::<std::collections::BTreeSet<_>>()
                .len()
                != self.columns.len()
        {
            return Err(
                "Export columns must define every slot with distinct nonempty names".into(),
            );
        }
        Ok(())
    }
    fn column(&self, role: &str) -> &str {
        #[allow(
            clippy::expect_used,
            reason = "complete layout validated before export"
        )]
        self.columns.get(role).expect("declared export slot")
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod layout_tests {
    use super::*;
    #[test]
    fn renamed_columns_and_quality_words_reach_the_projection() {
        let mut layout = Layout::default();
        layout
            .columns
            .insert("source_quality".into(), "condition".into());
        layout.quality.gap = "missing".into();
        let record = Envelope::seal(
            kyubi_core::SeqId::new(1).unwrap(),
            Hash32::from_bytes([0; 32]),
            Record::DataGap(kyubi_core::DataGap {
                channel: kyubi_core::SourceChannel {
                    device: kyubi_core::DeviceId::new("fixture").unwrap(),
                    adapter: "fixture".into(),
                    address: kyubi_core::ChannelAddress::new("point").unwrap(),
                    encoding: PayloadEncoding::Json,
                }
                .id(),
                last_seen: kyubi_core::TimestampMs::new(0),
                detected_at: kyubi_core::TimestampMs::new(1),
                cause: kyubi_core::GapCause::Disconnected,
                lost: None,
            }),
        );
        layout.validate().unwrap();
        let projected = batch("fixture/raw", &[record], &layout).unwrap();
        let column = projected
            .column_by_name("condition")
            .unwrap()
            .as_any()
            .downcast_ref::<StringArray>()
            .unwrap();
        assert_eq!(column.value(0), "missing");
        assert!(projected.column_by_name("quality").is_none());
        layout
            .columns
            .insert("native_status".into(), "condition".into());
        assert!(layout.validate().unwrap_err().contains("distinct"));
    }
}
