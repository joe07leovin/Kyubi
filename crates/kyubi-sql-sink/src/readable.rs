//! A neutral, lossless projection of the fields actually supplied to a sink.
use kyubi_core::{Envelope, PayloadEncoding, Record, channel::ScalarValue};
/// Queryable fields; absent source/context information stays absent.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Readable {
    /// Record kind code.
    pub kind: u8,
    /// Device clock, never substituted with receipt time.
    pub source_time_ms: Option<i64>,
    /// Host receipt clock for records without a device clock.
    pub observed_time_ms: Option<i64>,
    /// Device identity.
    pub device: Option<String>,
    /// Native point address.
    pub point: Option<String>,
    /// Payload encoding; interpretation is never guessed.
    pub value_type: Option<String>,
    /// Signed integer value.
    pub value_i64: Option<i64>,
    /// Unsigned integer value, exact through u64::MAX.
    pub value_u64: Option<u64>,
    /// Finite floating point value.
    pub value_f64: Option<f64>,
    /// Boolean value.
    pub value_bool: Option<bool>,
    /// UTF-8/JSON text, or raw hex for undecodable payloads.
    pub value_text: Option<String>,
    /// Native quality class code.
    pub quality: Option<u8>,
    /// Native status bits.
    pub native_status: Option<u32>,
}
impl Readable {
    /// Project only fields present in the immutable raw record.
    pub fn from_envelope(e: &Envelope) -> Self {
        let mut r = Self {
            kind: e.record().kind().code(),
            source_time_ms: None,
            observed_time_ms: None,
            device: None,
            point: None,
            value_type: None,
            value_i64: None,
            value_u64: None,
            value_f64: None,
            value_bool: None,
            value_text: None,
            quality: None,
            native_status: None,
        };
        if let Record::RawPayload(v) = e.record() {
            r.source_time_ms = v.t_origin.map(|t| t.get());
            r.observed_time_ms = Some(v.t_wall.get());
            r.device = Some(v.channel.device.to_string());
            r.point = Some(v.channel.address.to_string());
            r.value_type = Some(v.channel.encoding.name().into());
            r.quality = v.source_quality.map(|q| q.class.code());
            r.native_status = v.source_quality.and_then(|q| q.native);
            match v.channel.encoding.decode_scalar(v.payload.as_bytes()) {
                Some(ScalarValue::Signed(x)) => r.value_i64 = Some(x),
                Some(ScalarValue::Unsigned(x)) => r.value_u64 = Some(x),
                Some(ScalarValue::Boolean(x)) => r.value_bool = Some(x),
                Some(ScalarValue::Float32(x)) if x.is_finite() => r.value_f64 = Some(f64::from(x)),
                Some(ScalarValue::Float64(x)) if x.is_finite() => r.value_f64 = Some(x),
                _ => {
                    r.value_text = Some(
                        if matches!(
                            v.channel.encoding,
                            PayloadEncoding::Json | PayloadEncoding::Utf8
                        ) {
                            std::str::from_utf8(v.payload.as_bytes())
                                .map(str::to_owned)
                                .unwrap_or_else(|_| crate::hex(v.payload.as_bytes()))
                        } else {
                            crate::hex(v.payload.as_bytes())
                        },
                    )
                }
            }
        }
        r
    }
    /// Standard SQL literal list; MySQL sessions explicitly disable backslash escaping.
    pub fn sql_values(&self) -> String {
        self.sql_values_prefixed("")
    }
    /// Driver-supplied string literal prefix (for example Unicode SQL literals).
    pub fn sql_values_prefixed(&self, prefix: &str) -> String {
        fn number<T: ToString>(x: Option<T>) -> String {
            x.map(|v| v.to_string()).unwrap_or_else(|| "NULL".into())
        }
        fn text(x: &Option<String>, prefix: &str) -> String {
            x.as_ref()
                .map(|v| format!("{prefix}'{}'", v.replace('\'', "''")))
                .unwrap_or_else(|| "NULL".into())
        }
        [
            self.kind.to_string(),
            number(self.source_time_ms),
            number(self.observed_time_ms),
            text(&self.device, prefix),
            text(&self.point, prefix),
            text(&self.value_type, prefix),
            number(self.value_i64),
            number(self.value_u64),
            number(self.value_f64),
            number(self.value_bool.map(u8::from)),
            text(&self.value_text, prefix),
            number(self.quality),
            number(self.native_status),
        ]
        .join(",")
    }
}
/// Stable projection column order; SQL types are owned by each driver.
pub const COLUMNS: &str = "kind,source_time_ms,observed_time_ms,device,point,value_type,value_i64,value_u64,value_f64,value_bool,value_text,quality,native_status";
#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use kyubi_core::*;
    fn reading(encoding: PayloadEncoding, bytes: Vec<u8>) -> Envelope {
        Envelope::seal(
            SeqId::new(1).unwrap(),
            Hash32::from_bytes([0; 32]),
            Record::RawPayload(RawReading {
                channel: SourceChannel {
                    device: DeviceId::new("fixture").unwrap(),
                    adapter: "fixture".into(),
                    address: ChannelAddress::new("temperature").unwrap(),
                    encoding,
                },
                payload: bytes.into(),
                run: RunId::new(1),
                t_wall: TimestampMs::new(2000),
                t_mono: MonoNs::new(0),
                t_origin: Some(TimestampMs::new(1000)),
                source_id: None,
                source_quality: Some(SourceQuality {
                    class: QualityClass::Uncertain,
                    native: Some(42),
                }),
                late: None,
            }),
        )
    }
    #[test]
    fn time_range_query_retains_exact_unsigned_value_and_quality() {
        let e = reading(PayloadEncoding::U64Be, u64::MAX.to_be_bytes().to_vec());
        let table = std::collections::BTreeMap::from([(e.id().get(), Readable::from_envelope(&e))]);
        let rows: Vec<_> = table
            .values()
            .filter(|r| {
                r.point.as_deref() == Some("temperature")
                    && r.source_time_ms.is_some_and(|t| (900..=1100).contains(&t))
            })
            .collect();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].value_u64, Some(u64::MAX));
        assert_eq!(rows[0].quality, Some(2));
        assert_eq!(rows[0].native_status, Some(42));
        assert!(rows[0].sql_values().contains("18446744073709551615"));
    }
    #[test]
    fn nonfinite_bits_and_opaque_bytes_are_not_fabricated_text_or_numbers() {
        let e = reading(PayloadEncoding::F64Be, f64::NAN.to_be_bytes().to_vec());
        let r = Readable::from_envelope(&e);
        assert!(r.value_f64.is_none());
        assert_eq!(r.value_text, Some(crate::hex(&f64::NAN.to_be_bytes())));
        let r = Readable::from_envelope(&reading(PayloadEncoding::Bytes, vec![0, 39, 92]));
        assert_eq!(r.value_text.as_deref(), Some("00275c"));
    }
    #[test]
    fn text_is_literal_and_unicode_is_preserved_by_the_driver_prefix() {
        let r = Readable::from_envelope(&reading(
            PayloadEncoding::Utf8,
            "水'; DROP TABLE x; --".as_bytes().to_vec(),
        ));
        assert!(
            r.sql_values_prefixed("N")
                .contains("N'水''; DROP TABLE x; --'")
        );
    }
}
