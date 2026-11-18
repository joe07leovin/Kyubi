//! Package-owned broker transport boundary.
use crate::PublishToken;
use async_trait::async_trait;
use kyubi_core::AdapterError;
/// Failure of a [`KokonoeTransport`](crate::KokonoeTransport) (ADR 0018).
#[derive(Debug, thiserror::Error)]
pub enum KokonoeTransportError {
    /// Last broker-owned connection cause; exposed only through a redacted package reply.
    #[error("{0}")]
    Connection(String),
    /// The adapter's broker failover list is empty.
    #[error("no broker configured")]
    NoBrokers,
    /// A transport setting is out of range.
    #[error("invalid transport config: {0}")]
    InvalidConfig(&'static str),
    /// Every broker in the failover list refused the connection.
    #[error("every broker in the failover list refused the connection")]
    AllBrokersUnreachable,
    /// A broker in the failover list is configured for TLS but the adapter
    /// has no TLS material, or the broker rejected it.
    #[error("TLS configuration rejected")]
    Tls(#[source] AdapterError),
    /// Closing the connection failed.
    #[error("disconnect failed")]
    Disconnect(#[source] AdapterError),
    /// `publish` was called before `connect` or after `disconnect`.
    #[error("not connected")]
    NotConnected,
    /// The adapter could not queue the publish.
    #[error("publish failed")]
    Publish(#[source] AdapterError),
}

/// Data out, to an external MQTT broker: Kokonoe's only broker-facing seam
/// (ADR 0014, ADR 0018). The topic tree, payload encoding and offset
/// tracking (later M6 steps) depend only on this port and hold no MQTT
/// type, so a different broker becomes a second adapter, not a rewrite.
///
/// Step 1: `connect` and `disconnect`; an adapter tries each broker in its
/// own configured failover list, over TLS where configured. Step 4 adds
/// QoS 1 `publish`, the `PUBACK`s (`try_next_ack`, `next_ack`) and
/// `session_present`. Step 5 adds the will (`set_will`) and the session
/// of each (re)connect (`try_next_session`). **This shape is final for
/// M6** (README M6 row).
#[async_trait]
pub trait KokonoeTransport: Send {
    /// Latest transport failure for the private, credential-redacted package reply.
    fn failure_reason(&self) -> Option<String> {
        None
    }
    /// Connects, trying each broker in the adapter's failover list in
    /// order, moving to the next after the adapter's configured number of
    /// consecutive failures. Fails only once every broker has failed.
    async fn connect(&mut self) -> Result<(), KokonoeTransportError>;

    /// Registers the will: `payload` published retained at QoS 1 to
    /// `topic` by the broker on an ungraceful drop (ADR 0018, Birth).
    /// Takes effect from the next `connect`.
    fn set_will(&mut self, topic: &str, payload: Vec<u8>);

    /// Topic filters to subscribe at QoS 1 on every `connect` (standard
    /// commands, ADR 0042). Takes effect from the next `connect`. A
    /// transport without inbound support ignores it.
    fn set_subscriptions(&mut self, _filters: Vec<String>) {}

    /// The next publication received on the subscribed filters as
    /// (topic, payload), if one is waiting. Never blocks; the adapter
    /// bounds what it keeps and drops (and logs) beyond that.
    fn try_next_message(&mut self) -> Option<(String, Vec<u8>)> {
        None
    }

    /// An unconsumed (re)connect observation, if any. Never blocks.
    /// Bounded adapters may coalesce observations, but must report that a
    /// reconnect occurred and preserve any `false` until consumed. `false`
    /// requires rebirth of the compacted view. This is a resynchronization
    /// obligation, not a connection counter; observers measure link transitions.
    fn try_next_session(&mut self) -> Option<bool>;

    /// Closes the connection gracefully. A no-op if not connected.
    async fn disconnect(&mut self) -> Result<(), KokonoeTransportError>;

    /// Publishes `payload` to `topic` at QoS 1 (ADR 0018, Delivery) and
    /// returns its token. The adapter resends unacknowledged publishes
    /// after a reconnect; the token is acknowledged once, on `PUBACK`.
    async fn publish(
        &mut self,
        topic: &str,
        payload: Vec<u8>,
        retain: bool,
    ) -> Result<PublishToken, KokonoeTransportError>;

    /// The next acknowledged token, if one is waiting. Never blocks.
    fn try_next_ack(&mut self) -> Option<PublishToken>;

    /// Waits for the next acknowledged token. `None` once the transport
    /// is disconnected. May wait indefinitely while the broker is down:
    /// callers bound it with their own timeout.
    async fn next_ack(&mut self) -> Option<PublishToken>;

    /// Whether the broker resumed the session on the last connect; `None`
    /// before the first connect.
    fn session_present(&self) -> Option<bool>;
}
