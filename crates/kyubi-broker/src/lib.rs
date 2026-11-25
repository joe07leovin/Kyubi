//! Kyubi's own MQTT broker, its first slice (ADR 0018 "Own MQTT broker"): one listener with TLS,
//! authentication and per-user topic permissions, MQTT 5 sessions with exact-topic routing at
//! QoS 0 and 1, and retained messages on the lease topics only. It keeps the site's writer
//! lease (audit N02, docs/designs/site-exclusion.md) on a third machine.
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

pub use server::Broker;
pub use settings::Settings;
