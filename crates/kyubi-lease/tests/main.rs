//! One integration-test executable for this crate: every file under tests/it/ is a module,
//! so the crate links its tests once. A test file is added by declaring it here.
#[path = "it/k8s.rs"]
mod k8s;
#[path = "it/keeper.rs"]
mod keeper;
#[path = "it/package.rs"]
mod package;
#[path = "it/partition.rs"]
mod partition;
