//! Bounded framing for a WebSocket connection opened by the adapter.
mod error;
use error::require;
/// Protocol-specific result and errors.
pub use error::{Error, Result};
use serde::Deserialize;
use serde_json::Value;
use std::io::{Read, Write};
use tungstenite::{Message, WebSocket, protocol::WebSocketConfig};

/// Independent wire-message and frame budgets supplied by the profile.
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    /// Maximum reassembled payload.
    pub message_bytes: usize,
    /// Maximum individual frame.
    pub frame_bytes: usize,
}

impl Limits {
    /// Configure the decoder before the HTTP upgrade so fragmented input is bounded.
    pub fn config(&self) -> Result<WebSocketConfig> {
        require(
            self.frame_bytes > 0 && self.frame_bytes <= self.message_bytes,
            "invalid WebSocket frame or message budget",
        )?;
        Ok(WebSocketConfig::default()
            .max_frame_size(Some(self.frame_bytes))
            .max_message_size(Some(self.message_bytes)))
    }
}

/// Events visible to a subscription. Control traffic never enters profile mapping.
#[derive(Debug, PartialEq)]
pub enum Event {
    /// A decoded text message.
    Json(Value),
    /// An opaque binary payload.
    Binary(Vec<u8>),
    /// Peer answered a ping.
    Pong(Vec<u8>),
    /// Peer requested a pong and has been answered.
    Ping,
    /// Peer closed the subscription.
    Closed,
}

/// Read one peer event. Protocol, framing, and UTF-8 errors terminate this read.
pub fn receive<S: Read + Write>(socket: &mut WebSocket<S>) -> Result<Event> {
    match socket.read()? {
        Message::Text(text) => Ok(Event::Json(serde_json::from_slice(text.as_bytes())?)),
        Message::Binary(data) => Ok(Event::Binary(data.to_vec())),
        Message::Ping(_) => {
            socket.flush()?;
            Ok(Event::Ping)
        }
        Message::Pong(data) => Ok(Event::Pong(data.to_vec())),
        Message::Close(_) => {
            socket.flush()?;
            Ok(Event::Closed)
        }
        Message::Frame(_) => Err(Error::Invalid("unexpected raw WebSocket frame")),
    }
}

/// Write one application message within the configured budgets.
pub fn send<S: Read + Write>(
    socket: &mut WebSocket<S>,
    payload: Message,
    limits: &Limits,
) -> Result<()> {
    require(
        matches!(payload, Message::Text(_) | Message::Binary(_)),
        "expected a data message",
    )?;
    require(
        payload.len() <= limits.frame_bytes && payload.len() <= limits.message_bytes,
        "outbound WebSocket payload exceeds profile budget",
    )?;
    socket.send(payload)?;
    Ok(())
}

pub mod subscription;

pub mod upgrade;

pub mod reader;

pub mod client;
