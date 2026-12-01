//! One integration-test executable for this crate: every file under tests/it/ is a module,
//! so the crate links its tests once. A test file is added by declaring it here.
#[path = "it/conformance.rs"]
mod conformance;
#[path = "it/contract_walk.rs"]
mod contract_walk;
#[path = "it/majors.rs"]
mod majors;
#[path = "it/tls_walk.rs"]
mod tls_walk;
