//! One OPC UA `DataValue` to one `RawReading` (ADR 0008, "Mapping").
//!
//! Pure: no session, no clock. The connector stamps the receive times and
//! passes them in, then acts on the two flags in [`Mapped`].

use kyubi_core::{
    MonoNs, Payload, PayloadEncoding, QualityClass, RawReading, RunId, SourceChannel,
    SourceQuality, TimestampMs,
};
use opcua::types::{BinaryEncodable, Context, DataValue, Variant};

/// Milliseconds from the OPC UA epoch (1601-01-01) to the Unix epoch (1970-01-01).
const OPC_UA_EPOCH_TO_UNIX_MS: i64 = 11_644_473_600_000;

/// OPC UA `DateTime` ticks (100 ns) per millisecond.
const TICKS_PER_MS: i64 = 10_000;

/// When and in which run the connector received a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Received {
    /// The process run; qualifies `t_mono`.
    pub run: RunId,
    /// Wall-clock receive time.
    pub t_wall: TimestampMs,
    /// Monotonic receive time.
    pub t_mono: MonoNs,
}

/// A mapped value, with what the connector must do about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mapped {
    /// The reading, with the encoding actually used.
    pub reading: RawReading,
    /// The value has a type that does not fit the configured encoding, so it
    /// was stored as `Bytes`. Names the OPC UA type found. The
    /// connector logs it once per channel per session and counts it.
    pub type_mismatch: Option<&'static str>,
    /// The server set the overflow bit: it discarded values of this channel
    /// before this one. The connector emits an `Overflow` gap before the reading.
    pub server_overflow: bool,
}

/// A value that could not be stored as received.
#[derive(Debug, thiserror::Error)]
pub enum MappingError {
    /// The value could not be re-encoded in OPC UA Binary.
    #[error("the value could not be re-encoded as OPC UA Binary")]
    Encode(#[source] opcua::types::Error),
    /// The shared value model refused the sample.
    #[error("the value could not be carried by the shared value model")]
    Model(#[source] kyubi_clr::Error),
}

/// Maps `value`, received on `channel`, to a reading.
///
/// The value goes through the OPC UA language on the shared translation port
/// ([`super::language`]): the reading is built from the value model it decodes to.
///
/// - **Payload:** the value exactly as received, in the configured encoding
///   if its type fits it, otherwise as `Bytes` (ADR 0002, amendment 3).
///   No value at all (a Bad status, an empty Variant, a null string) is the
///   null Variant or the null value in `Bytes`; that is not a type
///   mismatch.
/// - **Quality:** class from the two severity bits, `native` the full status
///   code. No status is Good (`0`), as OPC UA defines.
/// - **`t_origin`:** the source timestamp in Unix milliseconds, rounded
///   down. None if absent or null. The server timestamp is never used.
///
/// `ctx` is the session's encoding context, used for `Bytes`.
pub fn map_data_value(
    value: &DataValue,
    channel: &SourceChannel,
    received: Received,
    ctx: &Context<'_>,
) -> Result<Mapped, MappingError> {
    let model = model(value, channel.address.as_str().to_owned(), ctx)?;
    let (encoding, payload) =
        kyubi_clr::sample::payload(&model.value).map_err(MappingError::Model)?;
    let variant = value.value.as_ref().unwrap_or(&Variant::Empty);
    let type_mismatch =
        if encoding == channel.encoding || channel.encoding == PayloadEncoding::Bytes {
            None
        } else {
            type_name(variant)
        };
    let status = model.status.unwrap_or(0);
    Ok(Mapped {
        reading: RawReading {
            channel: SourceChannel {
                encoding,
                ..channel.clone()
            },
            payload: Payload::from(payload),
            run: received.run,
            t_wall: received.t_wall,
            t_mono: received.t_mono,
            t_origin: model.time_ms.map(TimestampMs::new),
            source_id: None,
            source_quality: Some(SourceQuality {
                class: quality_from_status(status),
                native: Some(status),
            }),
            late: None,
        },
        type_mismatch,
        server_overflow: overflow_bit(status),
    })
}

/// The value model of one `DataValue` read at `key`: the language's decode, shared by the
/// live, history and translation-port paths.
pub(super) fn model(
    value: &DataValue,
    key: String,
    ctx: &Context<'_>,
) -> Result<kyubi_clr::profile::Model, MappingError> {
    let variant = value.value.as_ref().unwrap_or(&Variant::Empty);
    let (encoding, payload) = match scalar(variant) {
        Some(found) => found,
        None => (PayloadEncoding::Bytes, opc_ua_binary(variant, ctx)?),
    };
    let status = value.status.map_or(0, |s| s.bits());
    Ok(kyubi_clr::profile::Model {
        key,
        value: kyubi_clr::sample::value(encoding, &payload).map_err(MappingError::Model)?,
        time_ms: value
            .source_timestamp
            .filter(|t| !t.is_null())
            .map(|t| unix_ms(t.ticks()).get()),
        quality: Some(quality_from_status(status).code()),
        unit: None,
        status: Some(status),
    })
}

/// The `DataValue` a value model stands for; the language's encode.
pub(super) fn data_value(model: &kyubi_clr::profile::Model) -> Result<DataValue, kyubi_clr::Error> {
    use PayloadEncoding as E;
    let (encoding, payload) = kyubi_clr::sample::payload(&model.value)?;
    let width = |_| kyubi_clr::Error::Wire("payload width does not fit its encoding");
    let variant = match encoding {
        E::Bool => match payload.as_slice() {
            [0] => Variant::Boolean(false),
            [1] => Variant::Boolean(true),
            _ => {
                return Err(kyubi_clr::Error::Wire(
                    "payload width does not fit its encoding",
                ));
            }
        },
        E::I8 => Variant::SByte(i8::from_be_bytes(payload.try_into().map_err(width)?)),
        E::U8 => Variant::Byte(u8::from_be_bytes(payload.try_into().map_err(width)?)),
        E::I16Be => Variant::Int16(i16::from_be_bytes(payload.try_into().map_err(width)?)),
        E::U16Be => Variant::UInt16(u16::from_be_bytes(payload.try_into().map_err(width)?)),
        E::I32Be => Variant::Int32(i32::from_be_bytes(payload.try_into().map_err(width)?)),
        E::U32Be => Variant::UInt32(u32::from_be_bytes(payload.try_into().map_err(width)?)),
        E::I64Be => Variant::Int64(i64::from_be_bytes(payload.try_into().map_err(width)?)),
        E::U64Be => Variant::UInt64(u64::from_be_bytes(payload.try_into().map_err(width)?)),
        E::F32Be => Variant::Float(f32::from_be_bytes(payload.try_into().map_err(width)?)),
        E::F64Be => Variant::Double(f64::from_be_bytes(payload.try_into().map_err(width)?)),
        E::Utf8 => Variant::String(
            String::from_utf8(payload)
                .map_err(|_| kyubi_clr::Error::Wire("OPC UA text is UTF-8"))?
                .into(),
        ),
        E::Bytes => Variant::ByteString(payload.into()),
        E::Json => return Err(kyubi_clr::Error::Wire("OPC UA has no JSON value")),
    };
    Ok(DataValue {
        value: Some(variant),
        status: model.status.map(opcua::types::StatusCode::from),
        source_timestamp: model
            .time_ms
            .map(|ms| {
                ms.checked_add(OPC_UA_EPOCH_TO_UNIX_MS)
                    .and_then(|t| t.checked_mul(TICKS_PER_MS))
                    .filter(|t| *t > 0)
                    .map(opcua::types::DateTime::from)
                    .ok_or(kyubi_clr::Error::Wire("time outside the OPC UA range"))
            })
            .transpose()?,
        ..DataValue::null()
    })
}

/// The scalar encodings of ADR 0008's table, or `None` for a type that only
/// fits `Bytes` (including null strings and byte strings).
fn scalar(variant: &Variant) -> Option<(PayloadEncoding, Vec<u8>)> {
    use PayloadEncoding as E;
    Some(match variant {
        Variant::Boolean(v) => (E::Bool, vec![u8::from(*v)]),
        Variant::SByte(v) => (E::I8, v.to_be_bytes().to_vec()),
        Variant::Byte(v) => (E::U8, vec![*v]),
        Variant::Int16(v) => (E::I16Be, v.to_be_bytes().to_vec()),
        Variant::UInt16(v) => (E::U16Be, v.to_be_bytes().to_vec()),
        Variant::Int32(v) => (E::I32Be, v.to_be_bytes().to_vec()),
        Variant::UInt32(v) => (E::U32Be, v.to_be_bytes().to_vec()),
        Variant::Int64(v) => (E::I64Be, v.to_be_bytes().to_vec()),
        Variant::UInt64(v) => (E::U64Be, v.to_be_bytes().to_vec()),
        // `to_be_bytes` keeps the bit pattern: NaN payloads, negative zero.
        Variant::Float(v) => (E::F32Be, v.to_be_bytes().to_vec()),
        Variant::Double(v) => (E::F64Be, v.to_be_bytes().to_vec()),
        Variant::String(s) => (E::Utf8, s.value().as_ref()?.as_bytes().to_vec()),
        Variant::ByteString(b) => (E::Bytes, b.value.clone()?),
        _ => return None,
    })
}

/// The OPC UA type of a value, or `None` when there is no value.
fn type_name(variant: &Variant) -> Option<&'static str> {
    Some(match variant {
        Variant::Empty => return None,
        Variant::String(s) if s.is_null() => return None,
        Variant::ByteString(b) if b.is_null() => return None,
        Variant::Boolean(_) => "Boolean",
        Variant::SByte(_) => "SByte",
        Variant::Byte(_) => "Byte",
        Variant::Int16(_) => "Int16",
        Variant::UInt16(_) => "UInt16",
        Variant::Int32(_) => "Int32",
        Variant::UInt32(_) => "UInt32",
        Variant::Int64(_) => "Int64",
        Variant::UInt64(_) => "UInt64",
        Variant::Float(_) => "Float",
        Variant::Double(_) => "Double",
        Variant::String(_) => "String",
        Variant::DateTime(_) => "DateTime",
        Variant::Guid(_) => "Guid",
        Variant::StatusCode(_) => "StatusCode",
        Variant::ByteString(_) => "ByteString",
        Variant::XmlElement(_) => "XmlElement",
        Variant::QualifiedName(_) => "QualifiedName",
        Variant::LocalizedText(_) => "LocalizedText",
        Variant::NodeId(_) => "NodeId",
        Variant::ExpandedNodeId(_) => "ExpandedNodeId",
        Variant::ExtensionObject(_) => "ExtensionObject",
        Variant::Variant(_) => "Variant",
        Variant::DataValue(_) => "DataValue",
        Variant::DiagnosticInfo(_) => "DiagnosticInfo",
        Variant::Array(_) => "Array",
    })
}

/// The Variant in OPC UA Binary, encoding byte included.
///
/// Uses `encode` and checks it: the library's `encode_to_vec` discards
/// encoding errors and would return truncated bytes.
fn opc_ua_binary(variant: &Variant, ctx: &Context<'_>) -> Result<Vec<u8>, MappingError> {
    let mut bytes = Vec::with_capacity(variant.byte_len(ctx));
    variant
        .encode(&mut bytes, ctx)
        .map_err(MappingError::Encode)?;
    Ok(bytes)
}

/// OPC UA ticks (100 ns since 1601) to Unix milliseconds, rounded down.
fn unix_ms(ticks: i64) -> TimestampMs {
    TimestampMs::new(ticks.div_euclid(TICKS_PER_MS) - OPC_UA_EPOCH_TO_UNIX_MS)
}

/// Whether a status code says the server discarded values (Part 4, 7.39):
/// the Overflow bit (`0x80`) with InfoType DataValue (`01`). InfoType `00`
/// is accepted too: async-opcua's server sets the bit without it (ADR 0008,
/// finding 6). Reserved InfoTypes are not read as overflow.
fn overflow_bit(status: u32) -> bool {
    let info_type = (status >> 10) & 0b11;
    status & 0x80 != 0 && info_type <= 0b01
}

/// OPC UA Part 4 status severity is interpreted only by this adapter.
pub const fn quality_from_status(status: u32) -> QualityClass {
    match status >> 30 {
        0 => QualityClass::Good,
        1 => QualityClass::Uncertain,
        _ => QualityClass::Bad,
    }
}

#[cfg(test)]
mod tests {
    use kyubi_core::{ChannelAddress, DeviceId};
    use opcua::types::{
        ByteString, ContextOwned, DateTime, StatusCode, UAString, VariantScalarTypeId,
    };
    use proptest::prelude::*;

    use super::*;

    fn channel(encoding: PayloadEncoding) -> SourceChannel {
        SourceChannel {
            device: DeviceId::new("opc-plc").unwrap(),
            adapter: "opcua".into(),
            address: ChannelAddress::new("nsu=http://microsoft.com/Opc/OpcPlc/;s=StepUp").unwrap(),
            encoding,
        }
    }

    fn received() -> Received {
        Received {
            run: RunId::new(7),
            t_wall: TimestampMs::new(1_793_297_324_776),
            t_mono: MonoNs::new(42),
        }
    }

    fn map(value: DataValue, encoding: PayloadEncoding) -> Mapped {
        let ctx = ContextOwned::default();
        map_data_value(&value, &channel(encoding), received(), &ctx.context()).unwrap()
    }

    fn of(variant: impl Into<Variant>) -> DataValue {
        DataValue::value_only(variant)
    }

    fn binary(variant: &Variant) -> Vec<u8> {
        let ctx = ContextOwned::default();
        opc_ua_binary(variant, &ctx.context()).unwrap()
    }

    #[test]
    fn each_scalar_type_maps_to_its_encoding() {
        use PayloadEncoding as E;
        let cases: Vec<(Variant, E, Vec<u8>)> = vec![
            (Variant::Boolean(true), E::Bool, vec![1]),
            (Variant::Boolean(false), E::Bool, vec![0]),
            (Variant::SByte(-2), E::I8, vec![0xfe]),
            (Variant::Byte(200), E::U8, vec![200]),
            (Variant::Int16(-2), E::I16Be, vec![0xff, 0xfe]),
            (Variant::UInt16(0x1234), E::U16Be, vec![0x12, 0x34]),
            (Variant::Int32(-2), E::I32Be, vec![0xff, 0xff, 0xff, 0xfe]),
            (Variant::UInt32(0x0102_0304), E::U32Be, vec![1, 2, 3, 4]),
            (Variant::Int64(-1), E::I64Be, vec![0xff; 8]),
            (Variant::UInt64(1), E::U64Be, vec![0, 0, 0, 0, 0, 0, 0, 1]),
            (Variant::Float(10.0), E::F32Be, vec![0x41, 0x20, 0, 0]),
            (
                Variant::Double(12.5),
                E::F64Be,
                vec![0x40, 0x29, 0, 0, 0, 0, 0, 0],
            ),
            (
                Variant::String("Tank 1".into()),
                E::Utf8,
                b"Tank 1".to_vec(),
            ),
            (Variant::String("".into()), E::Utf8, vec![]),
            (
                Variant::ByteString(ByteString::from(vec![9, 8])),
                E::Bytes,
                vec![9, 8],
            ),
        ];
        for (variant, encoding, bytes) in cases {
            let mapped = map(of(variant.clone()), encoding);
            assert_eq!(mapped.reading.channel.encoding, encoding, "{variant:?}");
            assert_eq!(mapped.reading.payload.as_bytes(), bytes, "{variant:?}");
            assert_eq!(mapped.type_mismatch, None, "{variant:?}");
        }
    }

    #[test]
    fn float_bit_patterns_survive() {
        for bits in [0x7fc0_0001u32, 0xffc0_0000, 0x8000_0000, 0x7f80_0000] {
            let mapped = map(
                of(Variant::Float(f32::from_bits(bits))),
                PayloadEncoding::F32Be,
            );
            assert_eq!(mapped.reading.payload.as_bytes(), bits.to_be_bytes());
        }
        let bits = 0x7ff8_0000_0000_0001u64;
        let mapped = map(
            of(Variant::Double(f64::from_bits(bits))),
            PayloadEncoding::F64Be,
        );
        assert_eq!(mapped.reading.payload.as_bytes(), bits.to_be_bytes());
    }

    #[test]
    fn a_type_that_does_not_fit_is_stored_whole_and_flagged() {
        let mapped = map(of(Variant::Double(8.0)), PayloadEncoding::F32Be);
        assert_eq!(mapped.reading.channel.encoding, PayloadEncoding::F64Be);
        assert_eq!(mapped.reading.payload.as_bytes(), 8.0f64.to_be_bytes());
        assert_eq!(mapped.type_mismatch, Some("Double"));
        assert_eq!(
            mapped.reading.channel.id(),
            channel(PayloadEncoding::F32Be).id(),
            "the channel's identity does not change"
        );
    }

    #[test]
    fn arrays_and_structured_types_are_opc_ua_binary() {
        let array = Variant::from((VariantScalarTypeId::Double, vec![1.0f64, 2.0]));
        let mapped = map(of(array.clone()), PayloadEncoding::F64Be);
        assert_eq!(mapped.reading.channel.encoding, PayloadEncoding::Bytes);
        assert_eq!(mapped.reading.payload.as_bytes(), binary(&array));
        assert_eq!(mapped.type_mismatch, Some("Array"));

        let date = Variant::from(DateTime::from(134_377_709_247_762_360i64));
        let mapped = map(of(date.clone()), PayloadEncoding::Bytes);
        assert_eq!(mapped.reading.payload.as_bytes(), binary(&date));
        assert_eq!(mapped.type_mismatch, None, "configured as Bytes");
    }

    #[test]
    fn no_value_is_stored_as_null_and_is_not_a_type_change() {
        let bad = DataValue {
            status: Some(StatusCode::from(0x8005_0000)), // BadCommunicationError
            ..DataValue::null()
        };
        let mapped = map(bad, PayloadEncoding::F64Be);
        assert_eq!(mapped.reading.channel.encoding, PayloadEncoding::Bytes);
        assert_eq!(
            mapped.reading.payload.as_bytes(),
            [0x00],
            "the null Variant"
        );
        assert_eq!(mapped.type_mismatch, None);
        let quality = mapped.reading.source_quality.unwrap();
        assert_eq!(quality.class, QualityClass::Bad);
        assert_eq!(quality.native, Some(0x8005_0000));

        for (variant, encoding) in [
            (Variant::Empty, PayloadEncoding::F64Be),
            (Variant::String(UAString::null()), PayloadEncoding::Utf8),
            (
                Variant::ByteString(ByteString::null()),
                PayloadEncoding::Bytes,
            ),
        ] {
            let mapped = map(of(variant.clone()), encoding);
            assert_eq!(mapped.reading.channel.encoding, PayloadEncoding::Bytes);
            assert_eq!(mapped.reading.payload.as_bytes(), binary(&variant));
            assert_eq!(mapped.type_mismatch, None, "{variant:?}");
        }
        assert_eq!(
            binary(&Variant::String(UAString::null())),
            [0x0c, 0xff, 0xff, 0xff, 0xff],
            "a null string is length -1, distinct from an empty one"
        );
    }

    #[test]
    fn quality_keeps_the_full_status_code() {
        let mapped = map(of(Variant::Double(1.0)), PayloadEncoding::F64Be);
        assert_eq!(
            mapped.reading.source_quality,
            Some(SourceQuality {
                class: QualityClass::Good,
                native: Some(0),
            }),
            "no status is Good"
        );
        let uncertain = DataValue {
            status: Some(StatusCode::from(0x4090_0000)),
            ..of(Variant::Double(1.0))
        };
        assert_eq!(
            map(uncertain, PayloadEncoding::F64Be)
                .reading
                .source_quality,
            Some(SourceQuality {
                class: QualityClass::Uncertain,
                native: Some(0x4090_0000),
            })
        );
        let good_with_info_bits = DataValue {
            status: Some(StatusCode::from(0x0000_0480)),
            ..of(Variant::Double(1.0))
        };
        let quality = map(good_with_info_bits, PayloadEncoding::F64Be)
            .reading
            .source_quality
            .unwrap();
        assert_eq!(
            (quality.class, quality.native),
            (QualityClass::Good, Some(0x480))
        );
    }

    #[test]
    fn t_origin_is_the_source_timestamp_in_unix_milliseconds() {
        let at = |ticks: i64| {
            let value = DataValue {
                source_timestamp: Some(DateTime::from(ticks)),
                server_timestamp: Some(DateTime::from(ticks + 10_000_000)),
                ..of(Variant::Double(1.0))
            };
            map(value, PayloadEncoding::F64Be).reading.t_origin
        };
        let unix_epoch = OPC_UA_EPOCH_TO_UNIX_MS * TICKS_PER_MS;
        assert_eq!(at(unix_epoch), Some(TimestampMs::new(0)));
        assert_eq!(
            at(unix_epoch + 9_999),
            Some(TimestampMs::new(0)),
            "rounded down"
        );
        assert_eq!(at(unix_epoch + 10_000), Some(TimestampMs::new(1)));
        assert_eq!(
            at(unix_epoch - 1),
            Some(TimestampMs::new(-1)),
            "before 1970"
        );
        // From the spike: ticks 134377709247762360 were Unix ms 1793297324776.
        assert_eq!(
            at(134_377_709_247_762_360),
            Some(TimestampMs::new(1_793_297_324_776))
        );
        assert_eq!(at(0), None, "the null DateTime");
        let no_source = DataValue {
            server_timestamp: Some(DateTime::from(unix_epoch)),
            ..of(Variant::Double(1.0))
        };
        assert_eq!(
            map(no_source, PayloadEncoding::F64Be).reading.t_origin,
            None,
            "the server timestamp is never used"
        );
    }

    #[test]
    fn receive_stamps_and_identity_come_from_the_connector() {
        let reading = map(of(Variant::Double(1.0)), PayloadEncoding::F64Be).reading;
        assert_eq!(reading.run, received().run);
        assert_eq!(reading.t_wall, received().t_wall);
        assert_eq!(reading.t_mono, received().t_mono);
        assert_eq!(reading.source_id, None);
        assert_eq!(reading.late, None);
        assert_eq!(reading.channel, channel(PayloadEncoding::F64Be));
    }

    #[test]
    fn overflow_is_bit_7_with_info_type_data_value_or_unset() {
        for (status, overflow) in [
            (0x0000_0000, false),
            (0x0000_0080, true),  // async-opcua's server (finding 6)
            (0x0000_0480, true),  // InfoType DataValue + Overflow
            (0x4000_0480, true),  // Uncertain, with overflow
            (0x0000_0400, false), // InfoType DataValue, no overflow
            (0x0000_0880, false), // reserved InfoType
            (0x0000_0c80, false), // reserved InfoType
            (0x8034_0000, false),
        ] {
            assert_eq!(overflow_bit(status), overflow, "{status:#010x}");
            let value = DataValue {
                status: Some(StatusCode::from(status)),
                ..of(Variant::Double(1.0))
            };
            assert_eq!(
                map(value, PayloadEncoding::F64Be).server_overflow,
                overflow,
                "{status:#010x}"
            );
        }
    }

    proptest! {
        #[test]
        fn integers_decode_back_to_the_same_value(n in any::<i64>(), u in any::<u64>()) {
            let p = |v: Variant, e| map(of(v), e).reading.payload.into_vec();
            let i32_bytes = p(Variant::Int32(n as i32), PayloadEncoding::I32Be);
            prop_assert_eq!(i32::from_be_bytes(i32_bytes.try_into().unwrap()), n as i32);
            let u32_bytes = p(Variant::UInt32(u as u32), PayloadEncoding::U32Be);
            prop_assert_eq!(u32::from_be_bytes(u32_bytes.try_into().unwrap()), u as u32);
            let i64_bytes = p(Variant::Int64(n), PayloadEncoding::I64Be);
            prop_assert_eq!(i64::from_be_bytes(i64_bytes.try_into().unwrap()), n);
            let u64_bytes = p(Variant::UInt64(u), PayloadEncoding::U64Be);
            prop_assert_eq!(u64::from_be_bytes(u64_bytes.try_into().unwrap()), u);
        }

        #[test]
        fn doubles_decode_back_to_the_same_bits(bits in any::<u64>()) {
            let value = f64::from_bits(bits);
            let bytes = map(of(Variant::Double(value)), PayloadEncoding::F64Be)
                .reading
                .payload
                .into_vec();
            prop_assert_eq!(u64::from_be_bytes(bytes.try_into().unwrap()), bits);
        }

        #[test]
        fn timestamps_round_down_to_the_millisecond(ticks in 1i64..=i64::MAX / 2) {
            let ms = unix_ms(ticks).get();
            let back = (ms + OPC_UA_EPOCH_TO_UNIX_MS) * TICKS_PER_MS;
            prop_assert!(back <= ticks && ticks - back < TICKS_PER_MS);
        }
    }
}

#[cfg(test)]
mod severity_tests {
    use super::*;
    #[test]
    fn opc_ua_status_codes_map_by_severity_bits() {
        assert_eq!(quality_from_status(0x0000_0000), QualityClass::Good);
        assert_eq!(quality_from_status(0x4000_0000), QualityClass::Uncertain);
        assert_eq!(quality_from_status(0x8034_0000), QualityClass::Bad);
        assert_eq!(quality_from_status(0xC000_0000), QualityClass::Bad);
    }
}
