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
#[path = "it/bounds.rs"]
mod bounds;
#[path = "it/crash.rs"]
mod crash;
#[path = "support/cut.rs"]
mod cut;
#[path = "it/exception.rs"]
mod exception;
#[path = "it/functions.rs"]
mod functions;
#[path = "it/history.rs"]
mod history;
#[path = "it/logic.rs"]
mod logic;
#[path = "support/measured.rs"]
mod measured;
#[path = "it/pause.rs"]
mod pause;
#[path = "it/read_tables.rs"]
mod read_tables;
#[path = "it/recovery.rs"]
mod recovery;
#[path = "it/restart_cost.rs"]
mod restart_cost;
#[path = "it/scenarios.rs"]
mod scenarios;
#[path = "support/mod.rs"]
mod support;
