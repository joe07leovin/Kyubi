//! One integration-test executable for this crate: every file under tests/it/ is a module,
//! so the crate links its tests once. A test file is added by declaring it here.
// The nested screen samples in web_contract need more expansion depth than the default.
#![recursion_limit = "256"]
#[path = "it/contract.rs"]
mod contract;
#[path = "it/web_contract.rs"]
mod web_contract;
