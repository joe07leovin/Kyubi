//! Profile and transport regression checks.
use anyhow::Result;
use kyubi_websocket_framing::{Event, Limits, receive, subscription::Changes};
use serde_json::json;
use std::io::Cursor;
use tungstenite::{WebSocket, protocol::Role};

fn read_frame(bytes: Vec<u8>) -> kyubi_websocket_framing::Result<Event> {
    let limits = Limits {
        frame_bytes: 16,
        message_bytes: 20,
    };
    receive(&mut WebSocket::from_raw_socket(
        Cursor::new(bytes),
        Role::Client,
        Some(limits.config()?),
    ))
}

#[test]
fn reject_oversize_before_body_and_fragmented_overflow() {
    assert!(read_frame(vec![0x82, 127, 0, 0, 0, 1, 0, 0, 0, 0]).is_err());
    let mut frames = vec![0x02, 16];
    frames.extend([0; 16]);
    frames.extend([0x80, 5, 0, 0, 0, 0, 0]);
    assert!(read_frame(frames).is_err());
}

#[test]
fn binary_roundtrip_and_bad_json_or_dropped_frame() -> Result<()> {
    assert_eq!(
        read_frame(vec![0x82, 2, 0, 255])?,
        Event::Binary(vec![0, 255])
    );
    assert!(read_frame(vec![0x81, 1, b'{']).is_err());
    assert!(read_frame(vec![0x82, 2, 1]).is_err());
    Ok(())
}

#[test]
fn backpressure_keeps_every_change_and_failed_delivery_can_retry() -> Result<()> {
    let mut changes = Changes::default();
    let mut accepted = 0;
    for index in 0..10000 {
        let value = || Event::Json(json!({"value": index}));
        assert!(
            changes
                .deliver(value(), |_| Err(kyubi_websocket_framing::Error::Invalid(
                    "consumer down"
                )))
                .is_err()
        );
        for _ in 0..2 {
            changes.deliver(value(), |_| {
                accepted += 1;
                Ok(())
            })?;
        }
    }
    assert_eq!(accepted, 10000);
    Ok(())
}
