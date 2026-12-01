//! One integration-test executable for this crate: every file under tests/it/ is a module,
//! so the crate links its tests once. A test file is added by declaring it here.
/// The libtest filter that selects the calling module (the one a re-run belongs to).
macro_rules! own_module {
    () => {
        match module_path!().split_once("::") {
            Some((_, module)) => format!("{module}::"),
            None => String::new(),
        }
    };
}
#[path = "it/conformance.rs"]
mod conformance;
#[path = "it/typed_readings.rs"]
mod typed_readings;
#[path = "it/value_kinds.rs"]
mod value_kinds;
