//! Protocol sources.
//!
//! One `Source` implementation per protocol (OPC UA, Modbus,
//! MQTT/Sparkplug B). Sources only receive bytes and hand them over as
//! `RawReading`s, with a `DataGap` for every span without data; they never
//! check, name or write (ADR 0007).

mod clock;
pub mod opcua;

pub use clock::{Clock, SystemClock};

#[cfg(test)]
use kyubi_credential_test_support as credential_tests;
