//! Bounded, independently readable compressed records inside segment frames. Compression
//! precedes record encryption; the existing envelope seal covers the stored bytes. A named
//! kind keeps earlier frame versions readable and requires no new central kind number.
use crate::frame::MAX_FRAME_PAYLOAD;
use kyubi_core::{DecodeError, Record, RecordKind};

/// One compressed canonical record, with its exact expanded length.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Compressed {
    /// Canonical bytes before compression, bounded by the existing frame format.
    pub plain_bytes: u32,
    /// One standard compressed stream.
    pub bytes: Vec<u8>,
}
impl RecordKind for Compressed {
    const NAMES: &'static [&'static str] = &["StorageCompressed"];
    fn check(&self) -> Result<(), String> {
        if self.plain_bytes == 0
            || self.plain_bytes > MAX_FRAME_PAYLOAD
            || self.bytes.is_empty()
            || self.bytes.len() > MAX_FRAME_PAYLOAD as usize
        {
            return Err("compressed record exceeds its format bound".into());
        }
        Ok(())
    }
    fn encode_body(&self, e: &mut kyubi_core::Encoder) {
        e.u32(self.plain_bytes).bytes(&self.bytes);
    }
    fn decode_body(
        _: &str,
        version: u32,
        d: &mut kyubi_core::Decoder<'_>,
    ) -> Result<Self, DecodeError> {
        if version != Self::VERSION {
            return Err(invalid());
        }
        let plain_bytes = d.u32()?;
        if plain_bytes == 0 || plain_bytes > MAX_FRAME_PAYLOAD {
            return Err(invalid());
        }
        let bytes = d.bytes()?;
        if bytes.is_empty() || bytes.len() > MAX_FRAME_PAYLOAD as usize {
            return Err(invalid());
        }
        Ok(Self {
            plain_bytes,
            bytes: bytes.to_vec(),
        })
    }
}
fn invalid() -> DecodeError {
    kyubi_core::ValueError::RefusedByOwner {
        kind: "StorageCompressed".into(),
        reason: "invalid bounded compressed record".into(),
    }
    .into()
}
/// Whether the codec accepts the configured level.
pub fn valid_level(level: i32) -> bool {
    zstd::compression_level_range().contains(&level)
}

pub(crate) struct Compressor(zstd::bulk::Compressor<'static>);
impl Compressor {
    pub(crate) fn new(level: i32) -> Result<Self, String> {
        if !valid_level(level) {
            return Err("unsupported compression level".into());
        }
        zstd::bulk::Compressor::new(level)
            .map(Self)
            .map_err(|e| e.to_string())
    }
    pub(crate) fn record(
        &mut self,
        record: &Record,
        log: kyubi_core::LogKind,
    ) -> Result<Option<Record>, String> {
        // Already-compressed records and logs that do not admit the storage kind stay
        // byte-identical. The original kind's admission is checked by the caller first.
        if Compressed::is(&record.kind()) {
            return Ok(None);
        }
        let kind = kyubi_core::Kind::of(Compressed::NAMES[0], Compressed::VERSION)
            .map_err(|e| e.to_string())?;
        if kyubi_core::kinds::belongs(&kind, log).is_err() {
            return Ok(None);
        }
        let plain = record.to_bytes();
        if plain.len() > MAX_FRAME_PAYLOAD as usize {
            return Err("record exceeds the frame format bound".into());
        }
        let bytes = self.0.compress(&plain).map_err(|e| e.to_string())?;
        // An expanding stream may exceed the wrapper bound even though the raw frame fits.
        if bytes.len() >= plain.len() {
            return Ok(None);
        }
        let encoded = Record::of(&Compressed {
            plain_bytes: plain.len() as u32,
            bytes,
        })
        .map_err(|e| e.to_string())?;
        Ok((encoded.encoded_len() < plain.len()).then_some(encoded))
    }
}
/// Open a compressed record, accepting old uncompressed records unchanged. The declared
/// expanded length is checked before allocating or calling the codec; nested wrappers refuse.
///
/// # Errors
/// A damaged stream, an oversized expansion, a nested wrapper, or invalid canonical bytes.
pub fn open(record: &Record) -> Result<Record, String> {
    let Some(compressed) = record.open::<Compressed>() else {
        return Ok(record.clone());
    };
    let compressed = compressed.map_err(|e| e.to_string())?;
    let plain = zstd::bulk::decompress(&compressed.bytes, compressed.plain_bytes as usize)
        .map_err(|e| e.to_string())?;
    if plain.len() != compressed.plain_bytes as usize {
        return Err("compressed record expanded length differs".into());
    }
    let opened = Record::from_bytes(&plain).map_err(|e| e.to_string())?;
    if Compressed::is(&opened.kind()) {
        return Err("nested compressed record refused".into());
    }
    Ok(opened)
}

/// Open and validate one logical record after optional decryption.
///
/// # Errors
/// Compression or the observation contract is malformed.
pub fn opened_record(record: &Record) -> Result<Record, String> {
    let record = open(record)?;
    kyubi_observation_contract::validate(&record).map_err(|e| e.to_string())?;
    Ok(record)
}
