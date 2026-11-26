/// Protocol failures contain reviewed descriptions or a bounded status code.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// HTTP policy, authentication or delivery failed.
    #[error(transparent)]
    Http(#[from] kyubi_http_common::Error),
    /// The peer returned invalid JSON.
    #[error("invalid GraphQL response JSON")]
    Json(#[from] serde_json::Error),
    /// Invalid message, configuration, or session state.
    #[error("{0}")]
    Invalid(&'static str),
    /// WebSocket subscription failed.
    #[error("WebSocket subscription failed")]
    Socket(#[from] kyubi_websocket_framing::Error),
}
/// Result of an adapter operation.
pub type Result<T, E = Error> = std::result::Result<T, E>;

pub(crate) fn require(condition: bool, message: &'static str) -> Result<()> {
    if condition {
        Ok(())
    } else {
        Err(Error::Invalid(message))
    }
}
