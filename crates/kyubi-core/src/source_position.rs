//! Opaque replay positions, owned by a source and witnessed by the sealed log.

/// Failure while validating source position.
#[derive(Debug, thiserror::Error)]
pub enum PositionTokenError {
    /// source position token is empty.
    #[error("source position token is empty")]
    Empty,
    /// source position token exceeds declared byte budget.
    #[error("source position token exceeds declared byte budget")]
    Budget,
    /// source position token contains control characters.
    #[error("source position token contains control characters")]
    Control,
}

use crate::encoding::{Decoder, Encoder};
use crate::{DecodeError, DeviceId, Hash32, TimestampMs, ValueError};
/// A replay boundary. The host never interprets the token's contents.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SourcePosition {
    /// Stable connection identity.
    pub device: DeviceId,
    /// Exact captured connection ownership.
    pub origin: Hash32,
    /// Non-secret opaque package position.
    pub token: String,
    /// Host time of the batch, not the source clock.
    pub at: TimestampMs,
}
/// Reject malformed representation before any durable or far-side effect.
///
/// # Errors
/// The token is empty, exceeds `maximum` bytes, or contains control characters.
pub fn validate_token(token: &str, maximum: usize) -> Result<(), PositionTokenError> {
    if token.is_empty() {
        return Err(PositionTokenError::Empty);
    }
    if token.len() > maximum {
        return Err(PositionTokenError::Budget);
    }
    if token.chars().any(char::is_control) {
        return Err(PositionTokenError::Control);
    }
    Ok(())
}
impl SourcePosition {
    /// Validate the representation; the package's declared byte budget is checked at admission.
    ///
    /// # Errors
    /// The replay token is empty or contains control characters.
    pub fn validate(&self) -> Result<(), ValueError> {
        validate_token(&self.token, usize::MAX).map_err(|_| ValueError::InvalidAdapterSource)
    }
    pub(crate) fn encode(&self, e: &mut Encoder) {
        e.text(self.device.as_str())
            .hash(&self.origin)
            .text(&self.token)
            .i64(self.at.get());
    }
    pub(crate) fn decode(d: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        let value = Self {
            device: DeviceId::new(d.text()?)?,
            origin: d.hash()?,
            token: d.text()?.to_owned(),
            at: TimestampMs::new(d.i64()?),
        };
        value.validate()?;
        Ok(value)
    }
}
/// Receipt of an atomic durable append; never called for merely queued data.
pub trait SealObserver: Send + Sync {
    /// Publish a host-verified durable boundary to the live source session.
    ///
    /// # Errors
    /// The observer cannot accept the durable receipt.
    fn sealed(&self, position: SourcePosition) -> Result<(), crate::SourceError>;
}

/// Find the last verified boundary for exactly one connection ownership.
/// The log remains the only persistent position store.
///
/// # Errors
/// Replaying the log fails; no position is returned from an incomplete scan.
pub fn last_sealed<'a>(
    reader: &'a dyn crate::LogReplay,
    device: &DeviceId,
    origin: Hash32,
) -> crate::BoxFuture<'a, Result<Option<SourcePosition>, crate::LogStoreError>> {
    let mut rows = reader.replay(crate::SeqId::FIRST);
    let device = device.clone();
    Box::pin(async move {
        let mut found = None;
        while let Some(row) = std::future::poll_fn(|cx| rows.as_mut().poll_next(cx)).await {
            if let crate::Record::SourcePosition(p) = row?.record()
                && p.device == device
                && p.origin == origin
            {
                found = Some(p.clone());
            }
        }
        Ok(found)
    })
}

crate::kinds::record_kind!(SourcePosition, "SourcePosition");

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EdgeId, Envelope, LogId, LogReplay, LogStore, Record, testing::InMemoryLogStore};
    fn position(device: &str, origin: u8, token: &str) -> SourcePosition {
        SourcePosition {
            device: DeviceId::new(device).unwrap(),
            origin: Hash32::from_bytes([origin; 32]),
            token: token.into(),
            at: TimestampMs::new(123),
        }
    }
    #[tokio::test]
    async fn failed_atomic_append_never_advances_replay_and_other_owners_are_isolated() {
        let mut store = InMemoryLogStore::new(LogId::raw(EdgeId::new("fixture").unwrap()));
        let first = position("one", 1, "first");
        let rows = store
            .append(vec![Record::SourcePosition(first.clone())])
            .await
            .unwrap();
        assert_eq!(Envelope::decode(&rows[0].to_bytes()).unwrap(), rows[0]);
        let before = store.head();
        store.fail_next_append_after(1);
        assert!(
            store
                .append(vec![
                    Record::SourcePosition(position("two", 1, "other")),
                    Record::SourcePosition(position("one", 1, "unsealed"))
                ])
                .await
                .is_err()
        );
        assert_eq!(store.head(), before);
        assert_eq!(
            last_sealed(&store, &first.device, first.origin)
                .await
                .unwrap(),
            Some(first.clone())
        );
        store
            .append(vec![
                Record::SourcePosition(position("one", 2, "another-ownership")),
                Record::SourcePosition(position("two", 1, "another-source")),
            ])
            .await
            .unwrap();
        assert_eq!(
            last_sealed(&store, &first.device, first.origin)
                .await
                .unwrap(),
            Some(first)
        );
    }
    #[test]
    fn position_representation_is_bounded_in_bytes_without_interpreting_it() {
        assert!(validate_token("é", 2).is_ok());
        for token in ["", "a\n", "abc"] {
            assert!(validate_token(token, 2).is_err());
        }
    }
}
