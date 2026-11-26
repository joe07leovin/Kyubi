//! Kyubi's own MQTT broker, its first slice (ADR 0018 "Own MQTT broker"): one listener with TLS,
//! authentication and per-user topic permissions, MQTT 5 sessions with exact-topic routing at
//! QoS 0 and 1, and retained messages on the lease topics only. It keeps the site's writer
//! lease (audit N02, docs/designs/site-exclusion.md) on a third machine, and its witness
//! package (`kyubi-broker-witness`), which a box's write gateway runs behind the lease frame
//! contract.
//!
//! Not supported yet, each refused with its MQTT 5 reason code and a reason string the client
//! sees: wildcard and shared subscriptions, QoS 2, wills, topic aliases, retained messages
//! outside the lease topics, extended authentication. The full broker extends these same
//! listener, authentication and session layers.

pub mod codec;
pub mod lease;
pub mod server;
pub mod settings;
mod tls;
pub mod witness;

pub use server::Broker;
pub use settings::Settings;

/// A credential reference's value from this process's environment (`env:NAME`): the broker on
/// its own machine reads its secrets there; nothing secret is in its settings file.
///
/// # Errors
/// Another kind of reference, or a variable that is not set.
pub fn from_environment(reference: &str) -> Result<String, String> {
    let name = reference
        .strip_prefix("env:")
        .filter(|n| {
            !n.is_empty()
                && n.bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
        })
        .ok_or_else(|| format!("{reference} is not an env:NAME reference"))?;
    std::env::var(name).map_err(|_| format!("{name} is not set"))
}
