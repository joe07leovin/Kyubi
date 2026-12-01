//! One integration-test executable for this crate: every file under tests/it/ is a module,
//! so the crate links its tests once. A test file is added by declaring it here.
#[path = "it/small_volume.rs"]
mod small_volume;
#[path = "it/volume.rs"]
mod volume;
