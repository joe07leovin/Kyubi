/// Protocol failures contain reviewed descriptions or a bounded status code.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Connection failed before the upgrade reached the peer.
    #[error("connection failed")]
    Connect,
    /// Invalid message, configuration, or session state.
    #[error("{0}")]
    Invalid(&'static str),
    #[error("Invalid JSON message")]
    Json(#[from] serde_json::Error),
    #[error("WebSocket framing or I/O failure")]
    Socket(#[source] Box<tungstenite::Error>),
    /// A rejected upgrade, without server headers or body.
    #[error("WebSocket upgrade refused with HTTP {0}")]
    Upgrade(u16),
}
pub type Result<T, E = Error> = std::result::Result<T, E>;

pub(crate) fn require(condition: bool, message: &'static str) -> Result<()> {
    if condition {
        Ok(())
    } else {
        Err(Error::Invalid(message))
    }
}
impl From<tungstenite::Error> for Error {
    fn from(error: tungstenite::Error) -> Self {
        Self::Socket(Box::new(error))
    }
}
