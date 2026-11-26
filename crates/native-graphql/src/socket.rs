//! Drive an acknowledged GraphQL operation over the bounded WebSocket session.
use crate::{Action, Subscription};
use crate::{Error, Result};
use kyubi_websocket_framing::{Event, subscription::Session};
use serde_json::Value;
use std::io::{Read, Write};

/// Pull status for one operation.
pub enum Update {
    /// Heartbeat, acknowledgment or another control message.
    Pending,
    /// A response for the configured operation.
    Data(Value),
    /// The peer completed this operation.
    Complete,
}

/// Process the next message. Each data result is consumed before the next socket read.
pub fn poll<S: Read + Write>(
    socket: &mut Session<S>,
    operation: &mut Subscription,
) -> Result<Update> {
    match socket.poll()? {
        Some(Event::Json(frame)) => match operation.receive(frame)? {
            Action::Send(reply) => {
                socket.send_json(&reply)?;
                Ok(Update::Pending)
            }
            Action::Idle => Ok(Update::Pending),
            Action::Data(value) => Ok(Update::Data(value)),
            Action::Complete => Ok(Update::Complete),
        },
        Some(_) => Err(Error::Invalid("expected JSON in a GraphQL subscription")),
        None => Ok(Update::Pending),
    }
}

/// Timing for the socket and the protocol acknowledgment, supplied by the site.
pub struct Timing {
    /// Interval between WebSocket pings.
    pub heartbeat: std::time::Duration,
    /// Maximum wait for the peer pong.
    pub pong_timeout: std::time::Duration,
    /// Maximum wait for connection_ack.
    pub ack_timeout: std::time::Duration,
}

/// One negotiated graphql-transport-ws session.
pub struct Connection<S> {
    socket: Session<S>,
    operation: Subscription,
    ack_deadline: std::time::Instant,
}

impl<S: Read + Write> Connection<S> {
    /// Upgrade the HTTP-core-prepared request on an authenticated, time-bounded stream.
    pub fn open(
        stream: S,
        mut request: tungstenite::http::Request<()>,
        start: (Subscription, Value),
        limits: &kyubi_websocket_framing::Limits,
        timing: &Timing,
    ) -> Result<Self> {
        request.headers_mut().insert(
            tungstenite::http::header::SEC_WEBSOCKET_PROTOCOL,
            tungstenite::http::HeaderValue::from_static("graphql-transport-ws"),
        );
        let wire = kyubi_websocket_framing::upgrade::upgrade(stream, request, limits)?;
        Self::from_wire(wire, start, limits, timing)
    }
    /// Start an acknowledged subscription on an already negotiated socket.
    pub fn from_wire(
        wire: tungstenite::WebSocket<S>,
        start: (Subscription, Value),
        limits: &kyubi_websocket_framing::Limits,
        timing: &Timing,
    ) -> Result<Self> {
        let now = std::time::Instant::now();
        let ack_deadline = now
            .checked_add(timing.ack_timeout)
            .ok_or(Error::Invalid("invalid acknowledgment deadline"))?;
        let (operation, init) = start;
        let socket = Session::subscribe(
            wire,
            &init,
            limits,
            timing.heartbeat,
            timing.pong_timeout,
            now,
        )?;
        Ok(Self {
            socket,
            operation,
            ack_deadline,
        })
    }
    /// Poll using the same heartbeat and frame limits as a generic WebSocket source.
    pub fn poll(&mut self) -> Result<Update> {
        if self.operation.phase == crate::Phase::AwaitAck
            && std::time::Instant::now() >= self.ack_deadline
        {
            return Err(Error::Invalid("GraphQL acknowledgment timed out"));
        }
        poll(&mut self.socket, &mut self.operation)
    }
}
