//! One integration-test executable for this crate: every file under tests/it/ is a module,
//! so the crate links its tests once. A test file is added by declaring it here.
#[path = "it/cards.rs"]
mod cards;
#[path = "common/mod.rs"]
mod common;
#[path = "it/core.rs"]
mod core;
#[path = "it/loopback.rs"]
mod loopback;
