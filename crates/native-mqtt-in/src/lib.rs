#![deny(
    missing_debug_implementations,
    clippy::allow_attributes_without_reason,
    clippy::missing_errors_doc,
    clippy::missing_panics_doc
)]
//! Read-only MQTT source package: the shared MQTT library's connection, TLS,
//! credentials and Sparkplug codec (kyubi-mqtt), reading instead of publishing,
//! with every wire language translated through the shared translation core
//! (kyubi-clr) and sealed through the shared handoff (kyubi-push-source). A source
//! holds readings until Kyubi sealed them; the output waits for the far side's
//! acknowledgement.
pub mod broker;
mod error;
pub use error::Error;
pub mod influx;
pub mod language;
pub mod package;
pub mod recording;
pub mod session;
pub mod sparkplug_in;
