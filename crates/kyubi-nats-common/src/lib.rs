//! NATS protocol pieces shared by the NATS packages: bounded framing (`wire`), the
//! client connection with plaintext login by reference (`client`), the loopback
//! server loop their simulators plug their own subject handling into (`server`), and
//! the JetStream domain prefix for streams behind a leaf node (`domain`).
//! Plaintext NATS only; no TLS.
pub mod client;
pub mod domain;
pub mod server;
pub mod wire;
