//! One integration-test executable for this crate: every file under tests/it/ is a module,
//! so the crate links its tests once. A test file is added by declaring it here.
#[path = "support/approval.rs"]
mod approval;
#[path = "it/business_evidence.rs"]
mod business_evidence;
#[path = "it/business_worker.rs"]
mod business_worker;
#[path = "it/business_write.rs"]
mod business_write;
#[path = "it/commission_walk.rs"]
mod commission_walk;
#[path = "it/configuration_input.rs"]
mod configuration_input;
#[path = "it/lease_walk.rs"]
mod lease_walk;
#[path = "it/write_path.rs"]
mod write_path;
