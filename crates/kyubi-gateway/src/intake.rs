//! Neutral intake and result ports. A transport authenticates the actor from
//! its own access control (never from the payload) and is composed in main.
use kyubi_core::BoxFuture;

/// One authenticated inbound message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Delivery {
    /// Actor established by the transport's access control.
    pub actor: String,
    /// Requested action segment, compared against the layout.
    pub action: String,
    /// Whether the transport replayed a stored message.
    pub retained: bool,
    /// Exact message bytes.
    pub payload: Vec<u8>,
}
/// Transport failure; the runtime waits and continues.
#[derive(Debug, thiserror::Error)]
#[error("command intake unavailable")]
pub struct Unavailable;
/// Intake failure.
#[derive(Debug, thiserror::Error)]
pub enum IntakeError {
    /// Temporarily unavailable; the runtime waits and continues.
    #[error("command intake unavailable")]
    Unavailable,
    /// The transport's access-control or address contract failed; the gateway stops.
    #[error("intake access-control/address contract failed")]
    Contract,
}
/// Next authenticated delivery, `None` for a transport heartbeat.
pub trait Intake: Send {
    /// Wait for the next event.
    fn next(&mut self) -> BoxFuture<'_, Result<Option<Delivery>, IntakeError>>;
}
/// Result publication to one actor. Publication is a notice, never durable state.
pub trait Results: Send + Sync {
    /// Publish one result body.
    fn send<'a>(&'a self, actor: &'a str, body: Vec<u8>) -> BoxFuture<'a, Result<(), Unavailable>>;
}
