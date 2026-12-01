//! One integration-test executable for this crate: every file under tests/it/ is a module,
//! so the crate links its tests once. A test file is added by declaring it here.
#[path = "it/conformance.rs"]
mod conformance;
#[path = "it/session.rs"]
mod session;
#[path = "it/wire.rs"]
mod wire;
