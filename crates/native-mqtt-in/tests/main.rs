//! One integration-test executable for this crate: every file under tests/it/ is a module,
//! so the crate links its tests once. A test file is added by declaring it here.
#[path = "it/installed_source.rs"]
mod installed_source;
#[path = "it/line_golden.rs"]
mod line_golden;
#[path = "it/subscribe.rs"]
mod subscribe;
