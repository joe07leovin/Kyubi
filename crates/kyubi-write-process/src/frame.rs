//! One newline-delimited JSON frame per message, bounded in both directions.
//! Used unchanged by the gateway host and the package server.
use crate::Error;
use serde::{Serialize, de::DeserializeOwned};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt};

/// Read one frame of at most `limit` bytes including its delimiter.
/// End of input before any byte is `None`; a partial or oversized frame fails.
pub async fn read<R: AsyncBufRead + Unpin, T: DeserializeOwned>(
    input: &mut R,
    limit: usize,
) -> Result<Option<T>, Error> {
    let mut bytes = Vec::new();
    let count = input
        .take(u64::try_from(limit).map_err(|_| Error::Protocol)?)
        .read_until(b'\n', &mut bytes)
        .await
        .map_err(|_| Error::Io)?;
    if count == 0 {
        return Ok(None);
    }
    if bytes.pop() != Some(b'\n') {
        return Err(if count >= limit {
            Error::Protocol
        } else {
            Error::Io
        });
    }
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|_| Error::Protocol)
}
/// Encode one frame, refusing anything over `limit` bytes including the delimiter.
pub fn encode<T: Serialize>(value: &T, limit: usize) -> Result<Vec<u8>, Error> {
    let mut bytes = serde_json::to_vec(value).map_err(|_| Error::Protocol)?;
    bytes.push(b'\n');
    if bytes.len() > limit {
        return Err(Error::Protocol);
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn frames_are_bounded_and_partial_frames_fail() {
        let mut ok = &b"[1]\n"[..];
        assert_eq!(
            read::<_, Vec<u8>>(&mut ok, 4).await.ok(),
            Some(Some(vec![1]))
        );
        assert!(matches!(read::<_, Vec<u8>>(&mut ok, 4).await, Ok(None)));
        let mut long = &b"[1,2]\n"[..];
        assert!(matches!(
            read::<_, Vec<u8>>(&mut long, 4).await,
            Err(Error::Protocol)
        ));
        let mut cut = &b"[1"[..];
        assert!(matches!(
            read::<_, Vec<u8>>(&mut cut, 64).await,
            Err(Error::Io)
        ));
        assert!(encode(&vec![1, 2], 5).is_err());
        assert_eq!(encode(&vec![1], 4).ok(), Some(b"[1]\n".to_vec()));
    }
}
