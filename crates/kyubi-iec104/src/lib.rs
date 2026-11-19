//! Read-only IEC 104 installed package; protocol code never enters the host.
mod codec;
mod link;
pub mod package;
mod profile;
mod settings;
mod tls;

#[cfg(test)]
mod tests;
