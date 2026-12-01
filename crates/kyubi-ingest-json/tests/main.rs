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
#[path = "it/contract.rs"]
mod contract;
#[path = "it/delivery.rs"]
mod delivery;
#[path = "it/field_report.rs"]
mod field_report;
#[path = "it/http_read.rs"]
mod http_read;
#[path = "it/mapping.rs"]
mod mapping;
#[path = "it/openmaint_plugin.rs"]
mod openmaint_plugin;
#[path = "it/outbox.rs"]
mod outbox;
#[path = "it/plugin.rs"]
mod plugin;
#[path = "it/plugin_read.rs"]
mod plugin_read;
#[path = "it/plugin_server.rs"]
mod plugin_server;
#[path = "it/receipt.rs"]
mod receipt;
#[path = "it/snapshot.rs"]
mod snapshot;
#[path = "it/traversal.rs"]
mod traversal;
