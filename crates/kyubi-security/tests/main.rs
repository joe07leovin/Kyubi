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
#[path = "it/enrolment.rs"]
mod enrolment;
#[path = "it/pem_file.rs"]
mod pem_file;
#[path = "it/preparation.rs"]
mod preparation;
#[path = "it/secret_key_race.rs"]
mod secret_key_race;
