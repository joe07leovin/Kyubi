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
// Shared by every module: its global event capture is installed once per process.
#[path = "common/mod.rs"]
mod common;
#[path = "it/compression.rs"]
mod compression;
#[path = "it/crash.rs"]
mod crash;
#[path = "it/format_props.rs"]
mod format_props;
#[path = "it/import.rs"]
mod import;
#[path = "it/known_answer.rs"]
mod known_answer;
#[path = "it/open.rs"]
mod open;
#[path = "it/reader.rs"]
mod reader;
#[path = "it/segment_faults.rs"]
mod segment_faults;
#[path = "it/verified.rs"]
mod verified;
#[path = "it/writer.rs"]
mod writer;
