//! The local channel: one request and one reply on this computer, where the server knows who the
//! operating system says is calling and the caller knows the server is the service, not a
//! package running under the service's account.
//!
//! The endpoint is made by the service manager, not by Kyubi (a systemd or launchd socket, a
//! pipe the Service Control Manager's own process creates), so the account a package runs
//! under cannot make or replace it. [`unix`] and [`windows`] hold the operating system
//! calls; this file holds the frames, which are the same everywhere.

use std::io::{self, Read, Write};

#[cfg(unix)]
#[allow(unsafe_code)]
pub mod unix;
#[cfg(windows)]
#[allow(unsafe_code)]
pub mod windows;

/// Who the operating system says is on the other end: never what the request says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Peer {
    /// The uid, or the SID as text.
    pub os_id: String,
    /// The account's name, or its id as text when it has no name.
    pub os_account: String,
}

/// Why the channel refused.
#[derive(Debug, thiserror::Error)]
pub enum ChannelError {
    /// The server is not the service: the path, its owner or its mode is wrong, or the peer is
    /// not the service manager's endpoint. Nothing was sent.
    #[error("the local channel is not the service's: {0}")]
    NotTheService(String),
    /// The caller is not allowed (not root, not an elevated Administrator).
    #[error("only root or an elevated Administrator may do that")]
    NotAllowed,
    /// A frame was larger than allowed, or a deadline passed.
    #[error("the request was refused: {0}")]
    Refused(&'static str),
    /// The service is not listening here.
    #[error("the service is not running (no local channel)")]
    NotRunning,
    #[error("the local channel failed: {0}")]
    Io(#[from] io::Error),
}

/// Write one frame: four bytes of length (big endian), then the body.
///
/// # Errors
/// The body is larger than `limit`, or the write fails.
pub fn write_frame(out: &mut impl Write, body: &[u8], limit: usize) -> Result<(), ChannelError> {
    if body.len() > limit {
        return Err(ChannelError::Refused("a frame is too large"));
    }
    let length = u32::try_from(body.len()).map_err(|_| ChannelError::Refused("too large"))?;
    out.write_all(&length.to_be_bytes())?;
    out.write_all(body)?;
    out.flush()?;
    Ok(())
}

/// Read one frame of at most `limit` bytes. The length is checked before the body is read, so
/// an oversized frame costs four bytes of reading and no memory.
///
/// # Errors
/// The frame is larger than `limit`, or the stream ends or fails (a deadline shows as
/// `TimedOut` or `WouldBlock`, as the stream was set).
pub fn read_frame(input: &mut impl Read, limit: usize) -> Result<Vec<u8>, ChannelError> {
    let mut head = [0_u8; 4];
    input.read_exact(&mut head)?;
    let length = u32::from_be_bytes(head) as usize;
    if length > limit {
        return Err(ChannelError::Refused("a frame is too large"));
    }
    let mut body = vec![0_u8; length];
    input.read_exact(&mut body)?;
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_reads_back_and_an_oversized_one_is_refused_before_its_body() {
        let mut wire = Vec::new();
        write_frame(&mut wire, b"hello", 16).expect("written");
        assert_eq!(
            read_frame(&mut wire.as_slice(), 16).expect("read"),
            b"hello"
        );
        assert!(write_frame(&mut Vec::new(), &[0; 17], 16).is_err());
        // A header that claims 4 GB, with no body behind it: refused, nothing allocated.
        let lie = u32::MAX.to_be_bytes();
        assert!(matches!(
            read_frame(&mut lie.as_slice(), 4096),
            Err(ChannelError::Refused(_))
        ));
        // A short body is an error, not a hang.
        let mut short = 10_u32.to_be_bytes().to_vec();
        short.extend_from_slice(b"abc");
        assert!(read_frame(&mut short.as_slice(), 4096).is_err());
    }
}
