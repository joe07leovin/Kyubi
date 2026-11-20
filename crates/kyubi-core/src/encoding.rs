//! Canonical byte encoding used as hash input (see ADR 0002).
//!
//! Integers are big-endian at fixed width. Byte strings and text carry a `u64`
//! big-endian length prefix. `Option` is a tag byte (0 = none, 1 = some)
//! followed by the value. Enums are written as their `repr(u8)` code.
//! Changing any of this changes every hash, so it needs a new domain tag.
//! The escaped leading byte in the version-one tags preserves the original
//! domain bytes across the product rename.
//!
//! [`Decoder`] reads the same layout back. It never trusts a length prefix:
//! every read is bounds-checked against the remaining input.

use sha2::{Digest, Sha256};

use crate::error::DecodeError;
use crate::id::Hash32;

/// Domain tag that starts every envelope hash input.
pub(crate) const ENVELOPE_TAG: &[u8] = b"\x73elvedge.envelope.v1";
/// Domain tag that starts every channel id hash input.
pub(crate) const CHANNEL_TAG: &[u8] = b"\x73elvedge.channel.v1";
/// Domain tag that starts every log genesis hash input.
pub(crate) const GENESIS_TAG: &[u8] = b"\x73elvedge.genesis.v1";

/// Accumulates canonical bytes for one hash or one record body.
#[derive(Debug)]
pub struct Encoder(Vec<u8>);

impl Encoder {
    /// Starts an encoding with its domain tag.
    pub fn new(domain_tag: &[u8]) -> Self {
        let mut enc = Self(Vec::new());
        enc.bytes(domain_tag);
        enc
    }

    /// Writes one byte.
    pub fn u8(&mut self, value: u8) -> &mut Self {
        self.0.push(value);
        self
    }

    /// Writes a big-endian `u32`.
    pub fn u32(&mut self, value: u32) -> &mut Self {
        self.0.extend_from_slice(&value.to_be_bytes());
        self
    }

    /// Writes a big-endian `u64`.
    pub fn u64(&mut self, value: u64) -> &mut Self {
        self.0.extend_from_slice(&value.to_be_bytes());
        self
    }

    /// The tag of an `Option`: 0 for none, 1 for some (the value follows).
    pub fn option_tag(&mut self, present: bool) -> &mut Self {
        self.u8(u8::from(present))
    }

    /// Writes a big-endian `i64`.
    pub fn i64(&mut self, value: i64) -> &mut Self {
        self.0.extend_from_slice(&value.to_be_bytes());
        self
    }

    /// Writes a 32-byte hash.
    pub fn hash(&mut self, value: &Hash32) -> &mut Self {
        self.0.extend_from_slice(value.as_bytes());
        self
    }

    /// Writes a `u64` length, then the bytes.
    pub fn bytes(&mut self, value: &[u8]) -> &mut Self {
        // usize is at most 64 bits on every supported target, so this is lossless.
        self.u64(value.len() as u64);
        self.0.extend_from_slice(value);
        self
    }

    /// Writes bytes as they are, with no length: a body kept exactly as sealed.
    pub fn raw(&mut self, value: &[u8]) -> &mut Self {
        self.0.extend_from_slice(value);
        self
    }

    /// Writes UTF-8 text as bytes.
    pub fn text(&mut self, value: &str) -> &mut Self {
        self.bytes(value.as_bytes())
    }

    /// Writes an optional `i64`.
    pub fn opt_i64(&mut self, value: Option<i64>) -> &mut Self {
        match value {
            None => self.option_tag(false),
            Some(v) => self.option_tag(true).i64(v),
        }
    }

    /// Returns the SHA-256 of everything written.
    pub fn finish(&self) -> Hash32 {
        Hash32::from_bytes(Sha256::digest(&self.0).into())
    }

    /// Returns everything written.
    pub fn into_bytes(self) -> Vec<u8> {
        self.0
    }

    #[cfg(test)]
    pub(crate) fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

impl Default for Encoder {
    /// An encoding with no domain tag, for storage rather than hashing.
    fn default() -> Self {
        Self(Vec::new())
    }
}

/// Reads canonical bytes written by [`Encoder`].
#[derive(Debug)]
pub struct Decoder<'a> {
    input: &'a [u8],
    pos: usize,
}

impl<'a> Decoder<'a> {
    /// Reads `input` from its start.
    pub fn new(input: &'a [u8]) -> Self {
        Self { input, pos: 0 }
    }

    /// Where the next read starts.
    pub fn position(&self) -> usize {
        self.pos
    }

    /// Bytes not yet read.
    pub fn remaining(&self) -> usize {
        self.input.len() - self.pos
    }

    fn take(&mut self, len: usize) -> Result<&'a [u8], DecodeError> {
        let remaining = self.input.len() - self.pos;
        if len > remaining {
            return Err(DecodeError::Truncated {
                offset: self.pos,
                needed: len,
                remaining,
            });
        }
        let slice = &self.input[self.pos..self.pos + len];
        self.pos += len;
        Ok(slice)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], DecodeError> {
        let mut out = [0u8; N];
        out.copy_from_slice(self.take(N)?);
        Ok(out)
    }

    /// Reads one byte.
    ///
    /// # Errors
    /// The input ends.
    pub fn u8(&mut self) -> Result<u8, DecodeError> {
        Ok(self.take(1)?[0])
    }

    /// Reads a big-endian `u32`.
    ///
    /// # Errors
    /// The input ends.
    pub fn u32(&mut self) -> Result<u32, DecodeError> {
        self.array().map(u32::from_be_bytes)
    }

    /// Reads a big-endian `u64`.
    ///
    /// # Errors
    /// The input ends.
    pub fn u64(&mut self) -> Result<u64, DecodeError> {
        self.array().map(u64::from_be_bytes)
    }

    /// Reads an `Option` tag: `true` if a value follows.
    ///
    /// # Errors
    /// The input ends or the tag is not 0 or 1.
    pub fn option_tag(&mut self) -> Result<bool, DecodeError> {
        let offset = self.pos;
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            tag => Err(DecodeError::InvalidOptionTag { offset, tag }),
        }
    }

    /// Reads an option tag that may also be 2 (a second kind of "some"; ADR 0002, amendment 6).
    ///
    /// # Errors
    /// The input ends or the tag is not 0, 1 or 2.
    pub fn option_tag_or_two(&mut self) -> Result<u8, DecodeError> {
        let offset = self.pos;
        match self.u8()? {
            tag @ 0..=2 => Ok(tag),
            tag => Err(DecodeError::InvalidOptionTag { offset, tag }),
        }
    }

    /// Reads a big-endian `i64`.
    ///
    /// # Errors
    /// The input ends.
    pub fn i64(&mut self) -> Result<i64, DecodeError> {
        self.array().map(i64::from_be_bytes)
    }

    /// Reads a 32-byte hash.
    ///
    /// # Errors
    /// The input ends.
    pub fn hash(&mut self) -> Result<Hash32, DecodeError> {
        self.array().map(Hash32::from_bytes)
    }

    /// Reads length-prefixed bytes; never trusts the length.
    ///
    /// # Errors
    /// The input ends before the stated length.
    pub fn bytes(&mut self) -> Result<&'a [u8], DecodeError> {
        let offset = self.pos;
        let len = self.u64()?;
        let len = usize::try_from(len).map_err(|_| DecodeError::Truncated {
            offset,
            needed: usize::MAX,
            remaining: self.input.len() - self.pos,
        })?;
        self.take(len)
    }

    /// Reads length-prefixed UTF-8 text.
    ///
    /// # Errors
    /// The input ends, or the text is not UTF-8.
    pub fn text(&mut self) -> Result<&'a str, DecodeError> {
        let offset = self.pos;
        std::str::from_utf8(self.bytes()?).map_err(|_| DecodeError::InvalidUtf8 { offset })
    }

    /// Reads text whose stated length is at most `limit`, refused before reading it.
    ///
    /// # Errors
    /// The stated length exceeds `limit`, the input ends, or the text is not UTF-8.
    pub fn text_within(
        &mut self,
        limit: usize,
        field: &'static str,
    ) -> Result<&'a str, DecodeError> {
        let offset = self.pos;
        let len = self.u64()?;
        if !usize::try_from(len).is_ok_and(|len| len <= limit) {
            return Err(DecodeError::Oversized { field, limit });
        }
        self.pos = offset;
        self.text()
    }

    /// Reads exactly `len` bytes.
    ///
    /// # Errors
    /// Fewer than `len` bytes are left.
    pub fn take_exact(&mut self, len: usize) -> Result<&'a [u8], DecodeError> {
        self.take(len)
    }

    /// Reads everything but the last `tail` bytes.
    ///
    /// # Errors
    /// Fewer than `tail` bytes are left.
    pub fn all_but(&mut self, tail: usize) -> Result<&'a [u8], DecodeError> {
        let len = self.remaining().checked_sub(tail);
        self.take(len.ok_or(DecodeError::Truncated {
            offset: self.pos,
            needed: tail,
            remaining: self.remaining(),
        })?)
    }

    /// Reads an optional `i64`.
    ///
    /// # Errors
    /// The input ends or the tag is invalid.
    pub fn opt_i64(&mut self) -> Result<Option<i64>, DecodeError> {
        if self.option_tag()? {
            self.i64().map(Some)
        } else {
            Ok(None)
        }
    }

    /// Reads an enum code and maps it with `from_code`.
    ///
    /// # Errors
    /// The input ends or `from_code` knows no such code.
    pub fn code<T>(
        &mut self,
        field: &'static str,
        from_code: impl FnOnce(u8) -> Option<T>,
    ) -> Result<T, DecodeError> {
        let code = self.u8()?;
        from_code(code).ok_or(DecodeError::UnknownCode { field, code })
    }

    /// Fails unless every byte has been read.
    ///
    /// # Errors
    /// Bytes are left over.
    pub fn finish(self) -> Result<(), DecodeError> {
        match self.input.len() - self.pos {
            0 => Ok(()),
            count => Err(DecodeError::TrailingBytes { count }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_is_length_prefixed_big_endian() {
        let mut enc = Encoder::new(b"t");
        enc.u8(7)
            .u64(1)
            .i64(-1)
            .text("ab")
            .opt_i64(None)
            .opt_i64(Some(2));
        let expected: Vec<u8> = [
            &[0, 0, 0, 0, 0, 0, 0, 1, b't'][..],
            &[7],
            &[0, 0, 0, 0, 0, 0, 0, 1],
            &[0xff; 8],
            &[0, 0, 0, 0, 0, 0, 0, 2, b'a', b'b'],
            &[0],
            &[1, 0, 0, 0, 0, 0, 0, 0, 2],
        ]
        .concat();
        assert_eq!(enc.as_bytes(), expected.as_slice());
    }

    #[test]
    fn adjacent_texts_cannot_be_shifted() {
        let mut a = Encoder::new(b"t");
        a.text("ab").text("c");
        let mut b = Encoder::new(b"t");
        b.text("a").text("bc");
        assert_ne!(a.finish(), b.finish());
    }

    #[test]
    fn none_differs_from_some_zero() {
        let mut a = Encoder::new(b"t");
        a.opt_i64(None);
        let mut b = Encoder::new(b"t");
        b.opt_i64(Some(0));
        assert_ne!(a.finish(), b.finish());
    }

    #[test]
    fn domain_tags_separate_hashes() {
        let hashes = [ENVELOPE_TAG, CHANNEL_TAG, GENESIS_TAG].map(|t| Encoder::new(t).finish());
        assert_ne!(hashes[0], hashes[1]);
        assert_ne!(hashes[0], hashes[2]);
        assert_ne!(hashes[1], hashes[2]);
    }
}
