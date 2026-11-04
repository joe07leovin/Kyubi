//! Errors shared by the on-disk formats (ADR 0003).

use selvedge_core::{DecodeError, ValueError};

/// Bytes that are not a valid frame, segment header or manifest.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FormatError {
    /// The structure does not start with its magic bytes.
    #[error("{what}: bad magic {found:02x?}")]
    BadMagic {
        /// Which structure.
        what: &'static str,
        /// The bytes found where the magic should be (up to its length).
        found: Vec<u8>,
    },
    /// A format version this build does not read.
    #[error("{what}: unsupported version {version}")]
    UnsupportedVersion {
        /// Which structure.
        what: &'static str,
        /// The version found.
        version: u8,
    },
    /// The stored CRC does not match the bytes it covers.
    #[error("{what}: crc mismatch (stored {stored:08x}, computed {computed:08x})")]
    CrcMismatch {
        /// Which structure.
        what: &'static str,
        /// CRC read from storage.
        stored: u32,
        /// CRC computed over the bytes read.
        computed: u32,
    },
    /// A fixed-size structure is shorter than its size.
    #[error("{what}: truncated ({available} of {needed} bytes)")]
    Truncated {
        /// Which structure.
        what: &'static str,
        /// Bytes the structure needs.
        needed: usize,
        /// Bytes available.
        available: usize,
    },
    /// A frame declares a payload longer than any valid frame.
    #[error("frame: payload length {len} exceeds the maximum {max}")]
    TooLarge {
        /// Declared payload length.
        len: u32,
        /// Largest valid payload length.
        max: u32,
    },
    /// A field decoded but is not a valid value.
    #[error("{what}: invalid value")]
    InvalidValue {
        /// Which structure.
        what: &'static str,
        /// Why the value is invalid.
        #[source]
        source: ValueError,
    },
    /// A manifest names a log mode this build does not know.
    #[error("manifest: unknown log mode {0}")]
    UnknownMode(u8),
    /// A frame passed its CRC but its payload is not a valid envelope:
    /// written that way, not torn. Includes a failed hash check.
    #[error("frame: payload is not a valid envelope")]
    Envelope(#[from] DecodeError),
}

/// CRC-32C (Castagnoli) of `parts`, in order.
pub(crate) fn crc(parts: &[&[u8]]) -> u32 {
    parts
        .iter()
        .fold(0, |acc, part| crc32c::crc32c_append(acc, part))
}

/// Checks that `buf` starts with `magic`, comparing only the bytes present.
pub(crate) fn check_magic(what: &'static str, magic: &[u8], buf: &[u8]) -> Result<(), FormatError> {
    let n = buf.len().min(magic.len());
    if buf[..n] == magic[..n] {
        Ok(())
    } else {
        Err(FormatError::BadMagic {
            what,
            found: buf[..n].to_vec(),
        })
    }
}

pub(crate) fn be_u32(bytes: &[u8]) -> u32 {
    let mut b = [0u8; 4];
    b.copy_from_slice(&bytes[..4]);
    u32::from_be_bytes(b)
}

pub(crate) fn be_u64(bytes: &[u8]) -> u64 {
    let mut b = [0u8; 8];
    b.copy_from_slice(&bytes[..8]);
    u64::from_be_bytes(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_is_castagnoli() {
        // The standard CRC-32C check value.
        assert_eq!(crc(&[b"123456789"]), 0xe306_9283);
        assert_eq!(crc(&[b"1234", b"56789"]), 0xe306_9283);
    }

    #[test]
    fn partial_magic_is_compared_on_what_is_present() {
        assert!(check_magic("x", b"SWLF", b"SW").is_ok());
        assert!(check_magic("x", b"SWLF", b"").is_ok());
        assert!(check_magic("x", b"SWLF", b"RX").is_err());
    }
}
