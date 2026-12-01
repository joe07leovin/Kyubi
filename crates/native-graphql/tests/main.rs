//! One integration-test executable for this crate: every file under tests/it/ is a module,
//! so the crate links its tests once. A test file is added by declaring it here.
#[path = "it/http.rs"]
mod http;
#[path = "it/installed.rs"]
mod installed;
#[path = "it/operations.rs"]
mod operations;
#[path = "it/subscription.rs"]
mod subscription;
