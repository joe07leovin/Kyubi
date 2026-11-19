//! Bounded newline-delimited frame reader shared by every package pipe host.
//! The buffer is cleared as frames are consumed, so secret-bearing frames do not linger.
use std::num::NonZeroUsize;
use tokio::io::{AsyncRead, AsyncReadExt};

/// Why no frame could be read.
#[derive(Debug, thiserror::Error)]
pub enum FrameError {
    /// A frame did not end within the byte bound.
    #[error("frame exceeds its byte bound")]
    TooLarge,
    /// The other side closed the pipe.
    #[error("pipe closed")]
    Closed,
    /// The pipe failed.
    #[error("{0}")]
    Io(String),
}

/// Reads frames of at most `limit` bytes (newline included) into one fixed buffer.
pub struct PrivateInput<R> {
    input: R,
    bytes: zeroize::Zeroizing<Vec<u8>>,
    used: usize,
    consumed: usize,
}
impl<R> std::fmt::Debug for PrivateInput<R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PrivateInput")
            .field("limit", &self.bytes.len())
            .finish_non_exhaustive()
    }
}
impl<R: AsyncRead + Unpin> PrivateInput<R> {
    /// A reader whose frames never exceed `limit` bytes.
    pub fn new(input: R, limit: NonZeroUsize) -> Self {
        Self {
            input,
            bytes: zeroize::Zeroizing::new(vec![0; limit.get()]),
            used: 0,
            consumed: 0,
        }
    }
    /// The next frame without its newline. Cancel-safe between frames.
    ///
    /// # Errors
    /// The frame is too large, or the pipe closed or failed.
    pub async fn frame(&mut self) -> Result<&[u8], FrameError> {
        use zeroize::Zeroize as _;
        if self.consumed != 0 {
            self.bytes.copy_within(self.consumed..self.used, 0);
            let remaining = self.used - self.consumed;
            self.bytes[remaining..self.used].zeroize();
            self.used = remaining;
            self.consumed = 0;
        }
        loop {
            if let Some(end) = self.bytes[..self.used]
                .iter()
                .position(|byte| *byte == b'\n')
            {
                self.consumed = end + 1; // Includes the immutable frame delimiter.
                return Ok(&self.bytes[..end]);
            }
            if self.used == self.bytes.len() {
                return Err(FrameError::TooLarge);
            }
            let count = self
                .input
                .read(&mut self.bytes[self.used..])
                .await
                .map_err(|error| FrameError::Io(error.to_string()))?;
            if count == 0 {
                return Err(FrameError::Closed);
            }
            self.used += count;
        }
    }
    /// Clear the frame last returned.
    pub fn clear_frame(&mut self) {
        use zeroize::Zeroize as _;
        self.bytes[..self.consumed].zeroize();
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    #[tokio::test]
    async fn frames_are_split_bounded_and_closed() {
        let mut input = PrivateInput::new(&b"ab\ncd\nxxxxxxxx"[..], NonZeroUsize::new(4).unwrap());
        assert_eq!(input.frame().await.unwrap(), b"ab");
        input.clear_frame();
        assert_eq!(input.frame().await.unwrap(), b"cd");
        assert!(matches!(input.frame().await, Err(FrameError::TooLarge)));
        let mut closed = PrivateInput::new(&b"ab"[..], NonZeroUsize::new(4).unwrap());
        assert!(matches!(closed.frame().await, Err(FrameError::Closed)));
    }
}
