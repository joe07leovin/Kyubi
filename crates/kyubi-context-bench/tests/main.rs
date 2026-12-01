//! One integration-test executable for this crate: every file under tests/it/ is a module,
//! so the crate links its tests once. A test file is added by declaring it here.
#[path = "it/measure.rs"]
mod measure;
#[path = "it/source_files.rs"]
mod source_files;
