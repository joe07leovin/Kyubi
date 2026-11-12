use crate::Error;
use std::num::NonZeroUsize;
use tokio::io::{AsyncRead, AsyncReadExt};
pub(crate) struct PrivateInput<R> {
    input: R,
    bytes: zeroize::Zeroizing<Vec<u8>>,
    used: usize,
    consumed: usize,
}
impl<R: AsyncRead + Unpin> PrivateInput<R> {
    pub(crate) fn new(input: R, limit: NonZeroUsize) -> Self {
        Self {
            input,
            bytes: zeroize::Zeroizing::new(vec![0; limit.get()]),
            used: 0,
            consumed: 0,
        }
    }
    pub(crate) async fn frame(&mut self) -> Result<&[u8], Error> {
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
                return Err(Error::Protocol);
            }
            let count = self
                .input
                .read(&mut self.bytes[self.used..])
                .await
                .map_err(|error| Error::Detail(error.to_string()))?;
            if count == 0 {
                return Err(Error::Io);
            }
            self.used += count;
        }
    }
    pub(crate) fn clear_frame(&mut self) {
        use zeroize::Zeroize as _;
        self.bytes[..self.consumed].zeroize();
    }
}

pub(crate) fn within_depth(bytes: &[u8], maximum: usize) -> bool {
    let (mut depth, mut string, mut escaped) = (0_usize, false, false);
    for &byte in bytes {
        if string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                string = false;
            }
        } else {
            match byte {
                b'"' => string = true,
                b'{' | b'[' => {
                    depth += 1;
                    if depth > maximum {
                        return false;
                    }
                }
                b'}' | b']' => {
                    let Some(previous) = depth.checked_sub(1) else {
                        return false;
                    };
                    depth = previous;
                }
                _ => {}
            }
        }
    }
    depth == 0 && !string
}
