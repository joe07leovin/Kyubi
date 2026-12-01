//! One integration-test executable for this crate: every file under tests/it/ is a module,
//! so the crate links its tests once. A test file is added by declaring it here.
#[path = "it/connection_setup.rs"]
mod connection_setup;
#[path = "support/workspace_fake.rs"]
mod fake;
#[path = "it/inspect.rs"]
mod inspect;
#[path = "it/keys.rs"]
mod keys;
#[path = "it/operate.rs"]
mod operate;
#[path = "support/screen_snapshot.rs"]
mod screen_snapshot;
#[path = "it/screens.rs"]
mod screens;
#[path = "it/shell.rs"]
mod shell;
#[path = "it/workspace_keys.rs"]
mod workspace_keys;
#[path = "it/workspace_screens.rs"]
mod workspace_screens;
