//! Frames: one envelope's storage form, wrapped for the segment file.
//!
//! ```text
//! magic "SWLF" (4) | version (1) | payload length (u32 BE) | CRC-32C (u32 BE) | payload
//! ```
//!
//! The CRC covers version, length and payload. The payload is the envelope's
//! storage form (ADR 0003), decoded through `Envelope::decode`, so its hash is
//! always checked.

use kyubi_core::{Envelope, RecordKind as _};

use crate::format::{FormatError, be_u32, check_magic, crc};

/// Magic bytes that start every frame.
pub const FRAME_MAGIC: [u8; 4] = *b"SWLF";
/// The frame format version this build writes: its envelope's site, if any, is in the header,
/// so the body ends at the hash and no reader needs a kind's owner.
pub const FRAME_VERSION: u8 = 2;
/// The frame version written before open records: a site may follow the body. Still read;
/// a kind the core does not open needs its owner to find its site.
pub const OLD_FRAME_VERSION: u8 = 1;
/// Bytes of framing before the payload.
pub const FRAME_HEADER_LEN: usize = 13;
/// Longest payload any valid frame has. Larger declared lengths are corrupt,
/// so a damaged length field never makes a reader wait for or allocate them.
pub const MAX_FRAME_PAYLOAD: u32 = 16 * 1024 * 1024;

/// Appends `envelope` as one frame to `out`. Returns the frame's length.
///
/// Fails with [`FormatError::TooLarge`], leaving `out` unchanged, if the
/// envelope is larger than any reader accepts: such a frame could be written
/// but never read back.
pub fn encode_frame(envelope: &Envelope, out: &mut Vec<u8>) -> Result<usize, FormatError> {
    let payload = envelope.to_bytes();
    let len = u32::try_from(payload.len())
        .ok()
        .filter(|len| *len <= MAX_FRAME_PAYLOAD)
        .ok_or(FormatError::TooLarge {
            len: u32::try_from(payload.len()).unwrap_or(u32::MAX),
            max: MAX_FRAME_PAYLOAD,
        })?
        .to_be_bytes();
    // An old envelope keeps its old frame version: only those may hold a site after the body.
    let version = if envelope.old_layout() {
        OLD_FRAME_VERSION
    } else {
        FRAME_VERSION
    };
    let crc = crc(&[&[version], &len, &payload]).to_be_bytes();
    let start = out.len();
    out.extend_from_slice(&FRAME_MAGIC);
    out.push(version);
    out.extend_from_slice(&len);
    out.extend_from_slice(&crc);
    out.extend_from_slice(&payload);
    Ok(out.len() - start)
}

/// The result of reading a frame from the start of a buffer.
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(
    clippy::large_enum_variant,
    reason = "returned once per frame and destructured at once; boxing would add an allocation per frame on the read path"
)]
pub enum FrameRead {
    /// A whole, valid frame.
    Complete {
        /// The envelope it holds, hash-checked.
        envelope: Envelope,
        /// Bytes the frame occupies.
        len: usize,
    },
    /// The buffer ends before the frame does. Everything present is
    /// consistent with a valid frame: a torn write looks like this.
    Incomplete {
        /// Bytes the frame needs, as far as can be told.
        needed: usize,
        /// Bytes available.
        available: usize,
    },
}

/// Reads one frame from the start of `buf`.
///
/// Distinguishes a frame that is cut short ([`FrameRead::Incomplete`]) from
/// bytes that cannot be a valid frame (`Err`). A CRC that passes followed by
/// an invalid payload is [`FormatError::Envelope`]: those bytes were written
/// that way, not torn.
pub fn read_frame(buf: &[u8]) -> Result<FrameRead, FormatError> {
    read_frame_with(buf, &[])
}

/// [`read_frame`] with the owners of kinds the core does not open, passed by the composition
/// root, for frames of the old version.
///
/// # Errors
/// As [`read_frame`].
pub fn read_frame_with(
    buf: &[u8],
    owners: &[Box<dyn kyubi_core::KindOwner>],
) -> Result<FrameRead, FormatError> {
    check_magic("frame", &FRAME_MAGIC, buf)?;
    let incomplete = |needed: usize| {
        Ok(FrameRead::Incomplete {
            needed,
            available: buf.len(),
        })
    };
    if buf.len() <= FRAME_MAGIC.len() {
        return incomplete(FRAME_HEADER_LEN);
    }
    let version = buf[4];
    if version != FRAME_VERSION && version != OLD_FRAME_VERSION {
        return Err(FormatError::UnsupportedVersion {
            what: "frame",
            version,
        });
    }
    if buf.len() < 9 {
        return incomplete(FRAME_HEADER_LEN);
    }
    let len = be_u32(&buf[5..9]);
    if len > MAX_FRAME_PAYLOAD {
        return Err(FormatError::TooLarge {
            len,
            max: MAX_FRAME_PAYLOAD,
        });
    }
    let total = FRAME_HEADER_LEN + len as usize;
    if buf.len() < total {
        return incomplete(total);
    }
    let stored = be_u32(&buf[9..13]);
    let payload = &buf[FRAME_HEADER_LEN..total];
    let computed = crc(&[&buf[4..9], payload]);
    if stored != computed {
        return Err(FormatError::CrcMismatch {
            what: "frame",
            stored,
            computed,
        });
    }
    let envelope = if version == OLD_FRAME_VERSION {
        Envelope::decode_old(payload, owners)?
    } else {
        Envelope::decode(payload)?
    };
    // The stored envelope is verified first. Opening compression preserves its original
    // sealed bytes; malformed compressed data is a complete invalid frame, never a torn tail.
    let envelope = if crate::compression::Compressed::is(&envelope.record().kind()) {
        let record = crate::compression::open(envelope.record()).map_err(|reason| {
            FormatError::Envelope(
                kyubi_core::ValueError::RefusedByOwner {
                    kind: "StorageCompressed".into(),
                    reason,
                }
                .into(),
            )
        })?;
        envelope.opened(record)
    } else {
        envelope
    };
    kyubi_observation_contract::validate(envelope.record()).map_err(FormatError::Envelope)?;
    Ok(FrameRead::Complete {
        envelope,
        len: total,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use kyubi_core::testing::{sample_log, sealed_chain};

    fn frame_of(n: u64) -> (Envelope, Vec<u8>) {
        let envelope = sealed_chain(&sample_log(), n).pop().unwrap();
        let mut out = Vec::new();
        encode_frame(&envelope, &mut out).unwrap();
        (envelope, out)
    }

    #[test]
    fn layout() {
        let (envelope, bytes) = frame_of(1);
        let payload = envelope.to_bytes();
        assert_eq!(&bytes[..4], b"SWLF");
        assert_eq!(bytes[4], FRAME_VERSION);
        assert_eq!(be_u32(&bytes[5..9]) as usize, payload.len());
        assert_eq!(&bytes[13..], payload.as_slice());
        assert_eq!(bytes.len(), FRAME_HEADER_LEN + payload.len());
    }

    #[test]
    fn oversized_envelope_is_refused_and_nothing_is_written() {
        use kyubi_core::{
            ChannelAddress, DeviceId, Hash32, MonoNs, Payload, PayloadEncoding, RawReading, Record,
            RunId, SeqId, SourceChannel, TimestampMs,
        };
        let reading = RawReading {
            channel: SourceChannel {
                device: DeviceId::new("d").unwrap(),
                adapter: "fixture-a".into(),
                address: ChannelAddress::new("a").unwrap(),
                encoding: PayloadEncoding::Bytes,
            },
            payload: Payload::from(vec![0u8; MAX_FRAME_PAYLOAD as usize + 1]),
            run: RunId::new(1),
            t_wall: TimestampMs::new(0),
            t_mono: MonoNs::new(0),
            t_origin: None,
            source_id: None,
            source_quality: None,
            late: None,
        };
        let envelope = Envelope::seal(
            SeqId::FIRST,
            Hash32::from_bytes([0; 32]),
            Record::RawPayload(reading),
        );
        let mut out = vec![1, 2, 3];
        assert!(matches!(
            encode_frame(&envelope, &mut out),
            Err(FormatError::TooLarge { .. })
        ));
        assert_eq!(out, [1, 2, 3]);
    }

    #[test]
    fn round_trip() {
        let (envelope, bytes) = frame_of(3);
        assert_eq!(
            read_frame(&bytes),
            Ok(FrameRead::Complete {
                envelope,
                len: bytes.len()
            })
        );
    }

    #[test]
    fn reads_only_the_first_of_several_frames() {
        let (first, mut bytes) = frame_of(1);
        let first_len = bytes.len();
        let (_, second) = frame_of(2);
        bytes.extend_from_slice(&second);
        assert_eq!(
            read_frame(&bytes),
            Ok(FrameRead::Complete {
                envelope: first,
                len: first_len
            })
        );
    }

    #[test]
    fn every_strict_prefix_is_incomplete() {
        let (_, bytes) = frame_of(2);
        for n in 0..bytes.len() {
            match read_frame(&bytes[..n]) {
                Ok(FrameRead::Incomplete { available, .. }) => assert_eq!(available, n),
                other => panic!("prefix of {n} bytes: {other:?}"),
            }
        }
    }

    #[test]
    fn wrong_magic_is_rejected_even_when_short() {
        assert!(matches!(
            read_frame(b"RX"),
            Err(FormatError::BadMagic { .. })
        ));
        assert!(matches!(
            read_frame(&[0u8; 32]),
            Err(FormatError::BadMagic { .. })
        ));
    }

    #[test]
    fn unknown_version_is_rejected() {
        let (_, mut bytes) = frame_of(1);
        bytes[4] = 3;
        assert_eq!(
            read_frame(&bytes),
            Err(FormatError::UnsupportedVersion {
                what: "frame",
                version: 3
            })
        );
    }

    #[test]
    fn oversized_length_is_rejected_before_waiting_for_data() {
        let mut bytes = Vec::from(FRAME_MAGIC);
        bytes.push(FRAME_VERSION);
        bytes.extend_from_slice(&(MAX_FRAME_PAYLOAD + 1).to_be_bytes());
        assert!(matches!(
            read_frame(&bytes),
            Err(FormatError::TooLarge { .. })
        ));
    }

    #[test]
    fn damaged_payload_fails_the_crc() {
        let (_, mut bytes) = frame_of(1);
        let last = bytes.len() - 1;
        bytes[last] ^= 0x01;
        assert!(matches!(
            read_frame(&bytes),
            Err(FormatError::CrcMismatch { .. })
        ));
    }

    #[test]
    fn rewritten_payload_with_recomputed_crc_fails_the_hash() {
        // A deliberate rewrite: the CRC is valid, so only the envelope hash catches it.
        let (_, mut bytes) = frame_of(1);
        let last = bytes.len() - 1;
        bytes[last] ^= 0x01;
        let len = bytes.len();
        let fixed = crc(&[&bytes[4..9], &bytes[13..len]]).to_be_bytes();
        bytes[9..13].copy_from_slice(&fixed);
        assert!(matches!(
            read_frame(&bytes),
            Err(FormatError::Envelope(kyubi_core::DecodeError::Hash(_)))
        ));
    }
}
