//! Owned central-role work. HTTP cancellation cannot cancel an accepted import or approval.
mod copies;
/// Typed failures, retained through the internal operation boundary.
pub mod error;
mod registry;
mod service;
/// Configured operating limits and injected time.
pub mod settings;
/// Verified-copy storage port and production implementation.
pub use copies::{Copies, WalCopies};
/// Central capability owner.
pub use service::Service;

#[cfg(test)]
mod tests;

/// Controlled storage/time fixtures, never selected by production settings.
#[cfg(any(test, feature = "test-support"))]
pub mod testing;
