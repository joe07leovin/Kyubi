//! NATS protocol pieces shared by the NATS packages: bounded framing (`wire`), the
//! client connection with plaintext login by reference (`client`), and the loopback
//! server loop their simulators plug their own subject handling into (`server`).
//! Plaintext NATS only; no TLS.
pub mod client;
pub mod server;
pub mod wire;
