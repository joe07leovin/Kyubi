//! One integration-test executable for this crate: every file under tests/it/ is a module,
//! so the crate links its tests once. A test file is added by declaring it here.
#[path = "../../kyubi-context/tests/support/schema.rs"]
mod schema_fixture;
#[path = "it/workbook.rs"]
mod workbook;
#[path = "it/workspace.rs"]
mod workspace;
