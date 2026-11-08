//! The manifest: which log a WAL directory holds and in which mode.
//!
//! ```text
//! magic "SWLM" (4) | version (1) | mode (1) | log id length (u16 BE) | log id (UTF-8, "<edge>/<kind>") | CRC-32C (u32 BE)
//! ```
//!
//! Written once when a log is created. Opening the directory as another log
//! or in the other mode fails (ADR 0004). The CRC covers everything between
//! the magic and the CRC.

use kyubi_core::LogId;

use crate::format::{FormatError, be_u32, check_magic, crc};

/// Magic bytes that start the manifest.
pub const MANIFEST_MAGIC: [u8; 4] = *b"SWLM";
/// The manifest version this build writes and reads.
pub const MANIFEST_VERSION: u8 = 1;
/// Largest possible v1 envelope, derived from its u16 identifier length and field widths.
pub const MAX_MANIFEST_LEN: usize = MANIFEST_MAGIC.len()
    + std::mem::size_of::<u8>()
    + std::mem::size_of::<u8>()
    + std::mem::size_of::<u16>()
    + u16::MAX as usize
    + std::mem::size_of::<u32>();

/// How a log is written. Fixed when the log is created. Codes are stored and never reused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum LogMode {
    /// The store seals records into the chain (`LogStore`).
    Sealing = 1,
    /// The store verifies and stores envelopes sealed elsewhere (`LogImport`).
    Import = 2,
}

impl LogMode {
    /// Returns the stored code.
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// Returns the mode with this code, if any.
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::Sealing),
            2 => Some(Self::Import),
            _ => None,
        }
    }
}

/// The contents of a WAL directory's manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    /// The log the directory holds.
    pub log: LogId,
    /// How it is written.
    pub mode: LogMode,
}

impl Manifest {
    /// The manifest's bytes.
    pub fn encode(&self) -> Vec<u8> {
        let id = self.log.to_string();
        // EdgeId is at most 64 bytes, so the text form fits a u16 easily.
        let id_len = (id.len() as u16).to_be_bytes();
        let mut out = Vec::with_capacity(4 + 1 + 1 + 2 + id.len() + 4);
        out.extend_from_slice(&MANIFEST_MAGIC);
        out.push(MANIFEST_VERSION);
        out.push(self.mode.code());
        out.extend_from_slice(&id_len);
        out.extend_from_slice(id.as_bytes());
        let crc = crc(&[&out[4..]]);
        out.extend_from_slice(&crc.to_be_bytes());
        out
    }

    /// Reads a manifest. The whole file must be exactly one manifest.
    pub fn decode(buf: &[u8]) -> Result<Self, FormatError> {
        const WHAT: &str = "manifest";
        check_magic(WHAT, &MANIFEST_MAGIC, buf)?;
        let truncated = |needed| FormatError::Truncated {
            what: WHAT,
            needed,
            available: buf.len(),
        };
        if buf.len() < 8 {
            return Err(truncated(8));
        }
        if buf[4] != MANIFEST_VERSION {
            return Err(FormatError::UnsupportedVersion {
                what: WHAT,
                version: buf[4],
            });
        }
        let id_len = usize::from(u16::from_be_bytes([buf[6], buf[7]]));
        let total = 8 + id_len + 4;
        if buf.len() < total {
            return Err(truncated(total));
        }
        let stored = be_u32(&buf[8 + id_len..total]);
        let computed = crc(&[&buf[4..8 + id_len]]);
        if stored != computed || buf.len() != total {
            return Err(FormatError::CrcMismatch {
                what: WHAT,
                stored,
                computed,
            });
        }
        let mode = LogMode::from_code(buf[5]).ok_or(FormatError::UnknownMode(buf[5]))?;
        let log = std::str::from_utf8(&buf[8..8 + id_len])
            .map_err(|_| FormatError::InvalidValue {
                what: WHAT,
                source: kyubi_core::ValueError::InvalidLogId {
                    value: String::from_utf8_lossy(&buf[8..8 + id_len]).into_owned(),
                },
            })?
            .parse()
            .map_err(|source| FormatError::InvalidValue { what: WHAT, source })?;
        Ok(Self { log, mode })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kyubi_core::testing::sample_log;

    fn manifest(mode: LogMode) -> Manifest {
        Manifest {
            log: sample_log(),
            mode,
        }
    }

    #[test]
    fn mode_codes_are_fixed() {
        assert_eq!(
            [LogMode::Sealing, LogMode::Import].map(LogMode::code),
            [1, 2]
        );
        assert_eq!(LogMode::from_code(0), None);
        assert_eq!(LogMode::from_code(3), None);
    }

    #[test]
    fn round_trip_both_modes() {
        for mode in [LogMode::Sealing, LogMode::Import] {
            let m = manifest(mode);
            assert_eq!(Manifest::decode(&m.encode()), Ok(m));
        }
    }

    #[test]
    fn layout() {
        let bytes = manifest(LogMode::Import).encode();
        assert_eq!(&bytes[..4], b"SWLM");
        assert_eq!(bytes[4], 1);
        assert_eq!(bytes[5], 2);
        assert_eq!(&bytes[8..bytes.len() - 4], b"pbg-salts-edge01/raw");
    }

    #[test]
    fn any_flipped_bit_is_rejected() {
        let bytes = manifest(LogMode::Sealing).encode();
        for i in 0..bytes.len() {
            for bit in 0..8 {
                let mut b = bytes.clone();
                b[i] ^= 1 << bit;
                assert!(Manifest::decode(&b).is_err(), "byte {i} bit {bit}");
            }
        }
    }

    #[test]
    fn truncated_and_trailing_bytes_are_rejected() {
        let bytes = manifest(LogMode::Sealing).encode();
        for n in 0..bytes.len() {
            assert!(Manifest::decode(&bytes[..n]).is_err(), "prefix {n}");
        }
        let mut longer = bytes.clone();
        longer.push(0);
        assert!(Manifest::decode(&longer).is_err());
    }

    #[test]
    fn unknown_mode_and_invalid_log_id_are_named_even_with_a_valid_crc() {
        let reseal = |mut b: Vec<u8>| {
            let n = b.len();
            let crc = crc(&[&b[4..n - 4]]).to_be_bytes();
            b[n - 4..].copy_from_slice(&crc);
            b
        };
        let mut bytes = manifest(LogMode::Sealing).encode();
        bytes[5] = 9;
        assert_eq!(
            Manifest::decode(&reseal(bytes)),
            Err(FormatError::UnknownMode(9))
        );
        let mut bytes = manifest(LogMode::Sealing).encode();
        bytes[8] = b'P';
        assert!(matches!(
            Manifest::decode(&reseal(bytes)),
            Err(FormatError::InvalidValue { .. })
        ));
    }
}
