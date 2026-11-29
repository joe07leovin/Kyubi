//! The broker's settings (`broker.toml`): its one listener, TLS, its users with what each may
//! publish and subscribe to, the leases it keeps, and its bounds.

use std::path::PathBuf;

/// `broker.toml`.
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// Where it listens, `host:port`.
    pub listen: String,
    /// Where it keeps what must survive a restart (each lease's highest generation).
    pub state_dir: PathBuf,
    /// TLS; required unless `plaintext_fixture`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tls: Option<Tls>,
    /// Plain TCP, for a test's broker only.
    #[serde(default)]
    pub plaintext_fixture: bool,
    /// Its bounds.
    pub limits: Limits,
    /// Who may connect.
    pub users: Vec<User>,
    /// The leases it keeps.
    #[serde(default)]
    pub leases: Vec<LeaseName>,
}

/// `[tls]`.
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Tls {
    /// The certificate chain, PEM.
    pub certificate: PathBuf,
    /// A credential reference for the private key, PEM.
    pub private_key: String,
}

/// `[limits]`.
#[derive(Debug, Clone, Copy, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    /// Largest packet read or written.
    pub max_packet_bytes: usize,
    /// Connections at once.
    pub connections: usize,
    /// Longest topic name or filter.
    pub max_topic_bytes: usize,
    /// Most filters in one SUBSCRIBE.
    pub max_filters: usize,
    /// Most properties in one packet.
    pub max_properties: usize,
    /// Subscriptions one session holds.
    pub subscriptions: usize,
    /// Packets waiting to be sent to one session; a full one is disconnected.
    pub outbox: usize,
    /// QoS 1 messages sent to a session and not yet acknowledged.
    pub inflight: u16,
    /// Packets one connection may send in a second; more is a flood, disconnected.
    pub packets_per_second: u32,
    /// How long a new connection has to send its CONNECT, and to finish TLS, ms.
    pub connect_ms: u64,
    /// The longest keep alive granted, seconds.
    pub keep_alive_s: u16,
    /// The longest lease any box asks, ms (a restarted broker gives none for this long).
    pub longest_lease_ms: u64,
    /// Longest client identifier, bytes (MQTT lets a client choose any UTF-8 identifier).
    pub client_id_bytes: usize,
    /// Topics with a retained state kept at once (the latest value a new subscriber gets).
    pub retained_topics: usize,
    /// Bytes of retained payloads kept at once.
    pub retained_bytes: usize,
}

/// One `[[users]]`.
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct User {
    /// The user name.
    pub name: String,
    /// A credential reference for the password.
    pub password: String,
    /// Topic prefixes it may publish to (whole segments).
    #[serde(default)]
    pub publish: Vec<String>,
    /// Topic prefixes it may subscribe to (whole segments).
    #[serde(default)]
    pub subscribe: Vec<String>,
    /// The leases it may hold (by name).
    #[serde(default)]
    pub leases: Vec<String>,
}

/// One `[[leases]]`.
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct LeaseName {
    /// The lease's name (one site's writer).
    pub name: String,
}

/// Whether `topic` starts with `prefix` on whole segments (`a/b` covers `a/b` and `a/b/c`).
pub fn under(topic: &str, prefix: &str) -> bool {
    topic == prefix
        || topic
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// The lease topics: requests, each holder's answers, and the retained state.
pub mod topics {
    /// Where a holder asks about lease `name`.
    pub fn request(name: &str) -> String {
        format!("$kyubi/lease/{name}/request")
    }
    /// Where `user` is answered about lease `name`.
    pub fn answer(name: &str, user: &str) -> String {
        format!("$kyubi/lease/{name}/answer/{user}")
    }
    /// The retained state of lease `name`.
    pub fn state(name: &str) -> String {
        format!("$kyubi/lease/{name}/state")
    }
    /// Whether `topic` is one of the lease topics (the only ones with retained messages).
    pub fn is_lease(topic: &str) -> bool {
        topic.starts_with("$kyubi/lease/")
    }
}
