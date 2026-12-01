//! One integration-test executable for this crate: every file under tests/it/ is a module,
//! so the crate links its tests once. A test file is added by declaring it here.
#[path = "it/contract.rs"]
mod contract;
#[path = "it/languages.rs"]
mod languages;
#[path = "it/output.rs"]
mod output;
#[path = "it/writer.rs"]
mod writer;
