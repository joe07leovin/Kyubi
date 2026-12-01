//! One integration-test executable for this crate: every file under tests/it/ is a module,
//! so the crate links its tests once. A test file is added by declaring it here.
#[path = "it/contract_gate.rs"]
mod contract_gate;
#[path = "it/installed.rs"]
mod installed;
#[path = "it/resume_in_force.rs"]
mod resume_in_force;
#[path = "it/server.rs"]
mod server;
