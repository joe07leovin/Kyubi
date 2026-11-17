//! Shared implementations of the existing canonical encoding for rules fields.
use super::Finite;
use crate::{
    DecodeError, Hash32, ValueError,
    encoding::{Decoder, Encoder},
    log::{LogId, RecordRef},
};

pub(super) fn invalid(reason: impl Into<String>) -> ValueError {
    ValueError::InvalidRules {
        reason: reason.into(),
    }
}
pub(super) trait Wire: Sized {
    fn put(&self, enc: &mut Encoder);
    fn get(dec: &mut Decoder<'_>) -> Result<Self, DecodeError>;
}
macro_rules! primitive {
    ($ty:ty, $method:ident) => {
        impl Wire for $ty {
            fn put(&self, enc: &mut Encoder) {
                enc.$method(*self);
            }
            fn get(dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
                dec.$method()
            }
        }
    };
}
primitive!(u32, u32);
primitive!(u64, u64);
primitive!(i64, i64);
impl Wire for bool {
    fn put(&self, enc: &mut Encoder) {
        enc.option_tag(*self);
    }
    fn get(dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        dec.option_tag()
    }
}
impl Wire for String {
    fn put(&self, enc: &mut Encoder) {
        enc.text(self);
    }
    fn get(dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        Ok(dec.text()?.into())
    }
}
impl Wire for Hash32 {
    fn put(&self, enc: &mut Encoder) {
        enc.hash(self);
    }
    fn get(dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        dec.hash()
    }
}
impl Wire for Finite {
    fn put(&self, enc: &mut Encoder) {
        enc.u64(self.0);
    }
    fn get(dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        Ok(Self::new(f64::from_bits(dec.u64()?))?)
    }
}
impl<T: Wire> Wire for Option<T> {
    fn put(&self, enc: &mut Encoder) {
        enc.option_tag(self.is_some());
        if let Some(v) = self {
            v.put(enc);
        }
    }
    fn get(dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        if dec.option_tag()? {
            Ok(Some(T::get(dec)?))
        } else {
            Ok(None)
        }
    }
}
impl<T: Wire> Wire for Vec<T> {
    fn put(&self, enc: &mut Encoder) {
        enc.u64(self.len() as u64);
        for v in self {
            v.put(enc);
        }
    }
    fn get(dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        let n = dec.u64()?;
        // Every supported list item consumes at least one byte. Check before allocation.
        if n > dec.remaining() as u64 {
            return Err(invalid("list count exceeds remaining frame").into());
        }
        let mut out = Vec::new();
        for _ in 0..n {
            out.push(T::get(dec)?);
        }
        Ok(out)
    }
}
impl Wire for LogId {
    fn put(&self, enc: &mut Encoder) {
        self.encode(enc);
    }
    fn get(dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        Self::decode(dec)
    }
}
impl Wire for RecordRef {
    fn put(&self, enc: &mut Encoder) {
        self.encode(enc);
    }
    fn get(dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        Self::decode(dec)
    }
}
impl Wire for super::Bytes {
    fn put(&self, enc: &mut Encoder) {
        enc.bytes(&self.0);
    }
    fn get(dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        Ok(Self(dec.bytes()?.to_vec()))
    }
}
