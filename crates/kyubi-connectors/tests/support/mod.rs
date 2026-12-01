#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "fixtures name their failures"
)]
//! Shared helpers for the OPC UA tests against `opc-plc` (ADR 0008,
//! "Testing"). Each test binary uses a part of them.

#![allow(dead_code, reason = "each test binary uses a different part")]

pub mod allowlist;
pub mod certs;
pub mod limit;
pub mod opc_plc;
pub mod proxy;
pub mod running;
pub mod session;
pub mod trace;
