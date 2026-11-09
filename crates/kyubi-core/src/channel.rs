//! Source channels: where a reading comes from and how its bytes are encoded.

use std::fmt;

use crate::encoding::{CHANNEL_TAG, Decoder, Encoder};
use crate::error::DecodeError;
use crate::id::Hash32;

/// Wire protocol a channel is read over. Codes are part of the hash encoding and are never reused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Protocol {
    /// OPC UA subscription.
    OpcUa = 1,
    /// Modbus polling.
    Modbus = 2,
    /// MQTT / Sparkplug B subscription.
    Mqtt = 3,
    /// Adapter-owned protocol namespace, with a canonical external address envelope.
    External = 4,
}

impl Protocol {
    /// Returns the stable code used in hash encodings.
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// Returns the variant with this code, if any.
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::OpcUa),
            2 => Some(Self::Modbus),
            3 => Some(Self::Mqtt),
            4 => Some(Self::External),
            _ => None,
        }
    }
}

/// How a channel's payload bytes are to be decoded. Codes are part of the hash encoding and are never reused.
///
/// A payload holds the value exactly as the source sent it, re-encoded
/// losslessly where the protocol's own form is not one of these (ADR 0002,
/// amendment 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum PayloadEncoding {
    /// IEEE 754 32-bit float, big-endian, bit pattern kept.
    F32Be = 1,
    /// Signed 16-bit integer, big-endian.
    I16Be = 2,
    /// Unsigned 16-bit integer, big-endian.
    U16Be = 3,
    /// UTF-8 JSON document.
    Json = 4,
    /// Opaque bytes with no numeric interpretation.
    Bytes = 5,
    /// IEEE 754 64-bit float, big-endian, bit pattern kept.
    F64Be = 6,
    /// Signed 32-bit integer, big-endian.
    I32Be = 7,
    /// Unsigned 32-bit integer, big-endian.
    U32Be = 8,
    /// Signed 64-bit integer, big-endian.
    I64Be = 9,
    /// Unsigned 64-bit integer, big-endian.
    U64Be = 10,
    /// Signed 8-bit integer.
    I8 = 11,
    /// Unsigned 8-bit integer.
    U8 = 12,
    /// One byte: `0x00` false, `0x01` true.
    Bool = 13,
    /// UTF-8 text, without a length prefix.
    Utf8 = 14,
    /// An OPC UA Variant in OPC UA Binary encoding (Part 6), including its
    /// encoding byte; little-endian inside, as OPC UA defines.
    OpcUaBinary = 15,
}

/// Primitive value decoded from a canonical scalar payload.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ScalarValue {
    /// Single-precision floating-point value.
    Float32(f32),
    /// Double-precision floating-point value.
    Float64(f64),
    /// Signed integer, widened exactly.
    Signed(i64),
    /// Unsigned integer, widened exactly.
    Unsigned(u64),
    /// Boolean value.
    Boolean(bool),
}

fn fixed<const N: usize>(bytes: &[u8]) -> Option<[u8; N]> {
    bytes.try_into().ok()
}

impl PayloadEncoding {
    /// Decode a canonical primitive without converting it to a wire format.
    /// Malformed, textual, opaque and protocol-specific payloads return None.
    pub fn decode_scalar(self, bytes: &[u8]) -> Option<ScalarValue> {
        use ScalarValue::{Boolean, Float32, Float64, Signed, Unsigned};
        const ENCODED_FALSE: u8 = 0x00;
        const ENCODED_TRUE: u8 = 0x01;
        Some(match self {
            Self::F32Be => Float32(f32::from_be_bytes(fixed(bytes)?)),
            Self::F64Be => Float64(f64::from_be_bytes(fixed(bytes)?)),
            Self::I8 => Signed(i8::from_be_bytes(fixed(bytes)?).into()),
            Self::I16Be => Signed(i16::from_be_bytes(fixed(bytes)?).into()),
            Self::I32Be => Signed(i32::from_be_bytes(fixed(bytes)?).into()),
            Self::I64Be => Signed(i64::from_be_bytes(fixed(bytes)?)),
            Self::U8 => Unsigned(u8::from_be_bytes(fixed(bytes)?).into()),
            Self::U16Be => Unsigned(u16::from_be_bytes(fixed(bytes)?).into()),
            Self::U32Be => Unsigned(u32::from_be_bytes(fixed(bytes)?).into()),
            Self::U64Be => Unsigned(u64::from_be_bytes(fixed(bytes)?)),
            Self::Bool => match bytes {
                [ENCODED_FALSE] => Boolean(false),
                [ENCODED_TRUE] => Boolean(true),
                _ => return None,
            },
            Self::Json | Self::Utf8 | Self::Bytes | Self::OpcUaBinary => return None,
        })
    }

    /// Returns the stable code used in hash encodings.
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// Returns the variant with this code, if any.
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::F32Be),
            2 => Some(Self::I16Be),
            3 => Some(Self::U16Be),
            4 => Some(Self::Json),
            5 => Some(Self::Bytes),
            6 => Some(Self::F64Be),
            7 => Some(Self::I32Be),
            8 => Some(Self::U32Be),
            9 => Some(Self::I64Be),
            10 => Some(Self::U64Be),
            11 => Some(Self::I8),
            12 => Some(Self::U8),
            13 => Some(Self::Bool),
            14 => Some(Self::Utf8),
            15 => Some(Self::OpcUaBinary),
            _ => None,
        }
    }

    /// Every encoding, in code order.
    pub const ALL: [Self; 15] = [
        Self::F32Be,
        Self::I16Be,
        Self::U16Be,
        Self::Json,
        Self::Bytes,
        Self::F64Be,
        Self::I32Be,
        Self::U32Be,
        Self::I64Be,
        Self::U64Be,
        Self::I8,
        Self::U8,
        Self::Bool,
        Self::Utf8,
        Self::OpcUaBinary,
    ];

    /// The stable name used in configuration and messages, e.g. `f32be`.
    pub const fn name(self) -> &'static str {
        match self {
            Self::F32Be => "f32be",
            Self::I16Be => "i16be",
            Self::U16Be => "u16be",
            Self::Json => "json",
            Self::Bytes => "bytes",
            Self::F64Be => "f64be",
            Self::I32Be => "i32be",
            Self::U32Be => "u32be",
            Self::I64Be => "i64be",
            Self::U64Be => "u64be",
            Self::I8 => "i8",
            Self::U8 => "u8",
            Self::Bool => "bool",
            Self::Utf8 => "utf8",
            Self::OpcUaBinary => "opcua_binary",
        }
    }

    /// Returns the encoding with this name, if any.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|e| e.name() == name)
    }
}

text_id!(
    /// Name of a plant device, e.g. `plc-salts-01`.
    DeviceId,
    "device id"
);

text_id!(
    /// Protocol-specific address within a device: an OPC UA node id, a Modbus register, or an MQTT topic.
    ChannelAddress,
    "channel address"
);

/// Stable identity of a channel: a domain-tagged SHA-256 of device, protocol and address.
///
/// The payload encoding is deliberately not part of the identity, so fixing a
/// misconfigured encoding keeps the same `ChannelId`. Changing the address
/// creates a new `ChannelId` (see ADR 0002).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ChannelId(Hash32);

impl ChannelId {
    /// Wraps a hash read back from storage.
    pub(crate) const fn from_hash(hash: Hash32) -> Self {
        Self(hash)
    }

    /// Returns the underlying hash.
    pub const fn as_hash(&self) -> &Hash32 {
        &self.0
    }
}

impl fmt::Display for ChannelId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// One readable point on a device.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SourceChannel {
    /// Device the channel belongs to.
    pub device: DeviceId,
    /// Protocol the channel is read over.
    pub protocol: Protocol,
    /// Address within the device.
    pub address: ChannelAddress,
    /// How the payload bytes are encoded.
    pub encoding: PayloadEncoding,
}

impl SourceChannel {
    /// Validate the additive external identity envelope; native address rules stay adapter-owned.
    pub fn validate(&self) -> Result<(), crate::ValueError> {
        if self.protocol == Protocol::External {
            crate::adapter_source::split_external_address(self.address.as_str())?;
        }
        Ok(())
    }
    /// Computes this channel's stable identity from device, protocol and address.
    pub fn id(&self) -> ChannelId {
        let mut enc = Encoder::new(CHANNEL_TAG);
        enc.text(self.device.as_str())
            .u8(self.protocol.code())
            .text(self.address.as_str());
        ChannelId(enc.finish())
    }

    pub(crate) fn encode(&self, enc: &mut Encoder) {
        enc.text(self.device.as_str())
            .u8(self.protocol.code())
            .text(self.address.as_str())
            .u8(self.encoding.code());
    }

    pub(crate) fn decode(dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        let channel = Self {
            device: DeviceId::new(dec.text()?)?,
            protocol: dec.code("protocol", Protocol::from_code)?,
            address: ChannelAddress::new(dec.text()?)?,
            encoding: dec.code("payload encoding", PayloadEncoding::from_code)?,
        };
        channel.validate()?;
        Ok(channel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scalar_decode_preserves_values_before_output_policy() {
        assert_eq!(
            PayloadEncoding::U64Be.decode_scalar(&u64::MAX.to_be_bytes()),
            Some(ScalarValue::Unsigned(u64::MAX))
        );
        assert_eq!(
            PayloadEncoding::I64Be.decode_scalar(&i64::MIN.to_be_bytes()),
            Some(ScalarValue::Signed(i64::MIN))
        );
        let negative_zero = -f64::default();
        let Some(ScalarValue::Float64(decoded)) =
            PayloadEncoding::F64Be.decode_scalar(&negative_zero.to_be_bytes())
        else {
            panic!("expected a double-precision value");
        };
        assert_eq!(decoded.to_bits(), negative_zero.to_bits());
        assert_eq!(
            PayloadEncoding::F32Be.decode_scalar(&f32::INFINITY.to_be_bytes()),
            Some(ScalarValue::Float32(f32::INFINITY))
        );
        assert_eq!(PayloadEncoding::Bool.decode_scalar(&[u8::MAX]), None);
    }

    fn channel() -> SourceChannel {
        SourceChannel {
            device: DeviceId::new("plc-salts-01").unwrap(),
            protocol: Protocol::OpcUa,
            address: ChannelAddress::new("ns=2;s=Tank1.Level").unwrap(),
            encoding: PayloadEncoding::F32Be,
        }
    }

    #[test]
    fn text_ids_reject_empty() {
        assert!(DeviceId::new("").is_err());
        assert!(ChannelAddress::new("").is_err());
    }

    #[test]
    fn codes_are_fixed() {
        assert_eq!(
            [Protocol::OpcUa, Protocol::Modbus, Protocol::Mqtt].map(Protocol::code),
            [1, 2, 3]
        );
        assert_eq!(
            [
                PayloadEncoding::F32Be,
                PayloadEncoding::I16Be,
                PayloadEncoding::U16Be,
                PayloadEncoding::Json,
                PayloadEncoding::Bytes,
                PayloadEncoding::F64Be,
                PayloadEncoding::I32Be,
                PayloadEncoding::U32Be,
                PayloadEncoding::I64Be,
                PayloadEncoding::U64Be,
                PayloadEncoding::I8,
                PayloadEncoding::U8,
                PayloadEncoding::Bool,
                PayloadEncoding::Utf8,
                PayloadEncoding::OpcUaBinary,
            ]
            .map(PayloadEncoding::code),
            [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15]
        );
    }

    #[test]
    fn from_code_inverts_code() {
        for code in 0..=u8::MAX {
            if let Some(p) = Protocol::from_code(code) {
                assert_eq!(p.code(), code);
            }
            if let Some(e) = PayloadEncoding::from_code(code) {
                assert_eq!(e.code(), code);
            }
        }
        assert_eq!((1..=3).filter_map(Protocol::from_code).count(), 3);
        assert_eq!((1..=15).filter_map(PayloadEncoding::from_code).count(), 15);
        assert_eq!(Protocol::from_code(0), None);
        assert_eq!(PayloadEncoding::from_code(16), None);
    }

    #[test]
    fn encoding_names_are_unique_and_invert() {
        assert_eq!(PayloadEncoding::ALL.map(PayloadEncoding::code), {
            let mut codes = [0u8; 15];
            for (i, c) in codes.iter_mut().enumerate() {
                *c = i as u8 + 1;
            }
            codes
        });
        for e in PayloadEncoding::ALL {
            assert_eq!(PayloadEncoding::from_name(e.name()), Some(e));
        }
        assert_eq!(PayloadEncoding::from_name("F32BE"), None);
        assert_eq!(PayloadEncoding::from_name("f16be"), None);
    }

    #[test]
    fn channel_id_is_stable() {
        assert_eq!(channel().id(), channel().id());
    }

    #[test]
    fn channel_id_changes_with_device_protocol_or_address() {
        let base = channel().id();
        let mut c = channel();
        c.device = DeviceId::new("plc-salts-02").unwrap();
        assert_ne!(c.id(), base);
        let mut c = channel();
        c.protocol = Protocol::Modbus;
        assert_ne!(c.id(), base);
        let mut c = channel();
        c.address = ChannelAddress::new("ns=2;s=Tank2.Level").unwrap();
        assert_ne!(c.id(), base);
    }

    #[test]
    fn channel_id_ignores_payload_encoding() {
        let mut c = channel();
        c.encoding = PayloadEncoding::U16Be;
        assert_eq!(c.id(), channel().id());
    }
}
