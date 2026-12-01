//! One integration-test executable for this crate: every file under tests/it/ is a module,
//! so the crate links its tests once. A test file is added by declaring it here.
#[path = "it/appearance.rs"]
mod appearance;
#[path = "it/disk_settings_fail_closed.rs"]
mod disk_settings_fail_closed;
#[path = "it/document.rs"]
mod document;
#[path = "it/repository.rs"]
mod repository;
#[path = "it/setup.rs"]
mod setup;
