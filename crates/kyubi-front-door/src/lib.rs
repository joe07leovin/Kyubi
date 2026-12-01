//! Bounded HTTP entrance. Business state, reviews, approvals, jobs and audit
//! ownership remain in the engine. No real engine is constructed here.
mod audit;
mod deadline;
mod encryption;
mod first_run;
mod health;
mod identity;
mod limiter;
/// Provider-neutral work-account verification; browser flow is composed separately.
pub mod oidc;
mod rights;
mod server;
/// Captured settings and typed startup refusals.
pub mod settings;
pub mod tag_pattern;
mod web;
mod wire;
pub use first_run::{PluginCard, Plugins};
pub use limiter::Clock;
pub use server::{Application, Engine, FirstRunPorts, Server, Usage};
pub use wire::look_json;

/// Explicit simulator/test support, with no real engine wiring.
#[cfg(any(test, feature = "test-support"))]
pub mod fake;
#[cfg(any(test, feature = "test-support"))]
mod fake_approvals;
#[cfg(any(test, feature = "test-support"))]
mod fake_ask;
#[cfg(any(test, feature = "test-support"))]
mod fake_contracts;
#[cfg(any(test, feature = "test-support"))]
mod fake_data;
#[cfg(any(test, feature = "test-support"))]
mod fake_kinds;
#[cfg(any(test, feature = "test-support"))]
mod fake_language;
#[cfg(any(test, feature = "test-support"))]
mod fake_links;
#[cfg(any(test, feature = "test-support"))]
mod fake_packages;
#[cfg(any(test, feature = "test-support"))]
mod fake_plant;
#[cfg(any(test, feature = "test-support"))]
mod fake_plc;
#[cfg(any(test, feature = "test-support"))]
mod fake_source_contracts;
#[cfg(any(test, feature = "test-support"))]
mod fake_tags;

#[cfg(test)]
mod ask_tests;
#[cfg(test)]
mod data_tests;
#[cfg(test)]
mod first_run_tests;
#[cfg(test)]
mod tests;
