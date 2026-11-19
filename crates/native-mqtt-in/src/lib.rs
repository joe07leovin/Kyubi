//! The source role of the MQTT package: the same connection, TLS, credentials and
//! Sparkplug codec as the output, reading instead of publishing. A source holds
//! readings until Kyubi sealed them; the output waits for the far side's acknowledgement.
pub mod broker;
pub mod influx;
pub mod language;
pub mod package;
pub mod recording;
pub mod session;
pub mod sparkplug_in;
