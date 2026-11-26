//! WebSocket client upgrade over an injected TCP or TLS stream.
use crate::Limits;
use crate::{Error, Result};
use std::io::{Read, Write};
use tungstenite::{
    HandshakeError, WebSocket,
    client::{IntoClientRequest, client_with_config},
};

/// Upgrade an authenticated request and apply the profile budgets before reading frames.
pub fn upgrade<S: Read + Write>(
    stream: S,
    request: impl IntoClientRequest,
    limits: &Limits,
) -> Result<WebSocket<S>> {
    match client_with_config(request, stream, Some(limits.config()?)) {
        Ok((socket, _)) => Ok(socket),
        Err(HandshakeError::Failure(tungstenite::Error::Http(response))) => {
            Err(Error::Upgrade(response.status().as_u16()))
        }
        Err(_) => Err(Error::Invalid("WebSocket upgrade failed")),
    }
}
