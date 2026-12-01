//! One integration-test executable for this crate: every file under tests/it/ is a module,
//! so the crate links its tests once. A test file is added by declaring it here.
/// The libtest name of a test in the calling module, for a test that starts this executable
/// again to run one of its own tests. The module path is never written out by hand.
macro_rules! own_test {
    ($name:expr) => {
        match module_path!().split_once("::") {
            Some((_, module)) => format!("{module}::{}", $name),
            None => ($name).to_string(),
        }
    };
}
/// The libtest filter that selects the calling module (the one a re-run belongs to).
macro_rules! own_module {
    () => {
        match module_path!().split_once("::") {
            Some((_, module)) => format!("{module}::"),
            None => String::new(),
        }
    };
}
#[path = "it/answer_key.rs"]
mod answer_key;
#[path = "common/mod.rs"]
mod common;
#[path = "it/conformance.rs"]
mod conformance;
#[path = "it/profiles.rs"]
mod profiles;
#[path = "it/runtime_documents.rs"]
mod runtime_documents;
