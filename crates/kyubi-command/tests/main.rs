//! One integration-test executable for this crate: every file under tests/it/ is a module,
//! so the crate links its tests once. A test file is added by declaring it here.
/// The libtest name of a test in the calling module, for a test that starts this executable
/// again to run one of its own tests. The module path is never written out by hand.
macro_rules! own_test {
    ($name:expr) => {
        match module_path!().split_once("::") {
            Some((_, module)) => format!("{module}::{}", $name),
            None => ($name).to_string(),
        }
    };
}
#[path = "it/approval_queue.rs"]
mod approval_queue;
#[path = "it/business.rs"]
mod business;
#[path = "it/business_coordinator.rs"]
mod business_coordinator;
#[path = "it/concurrency.rs"]
mod concurrency;
#[path = "it/coordinator.rs"]
mod coordinator;
#[path = "it/drivers.rs"]
mod drivers;
#[path = "it/execution.rs"]
mod execution;
