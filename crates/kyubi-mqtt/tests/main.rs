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
#[path = "it/broker_tls.rs"]
mod broker_tls;
#[path = "common/mod.rs"]
mod common;
#[path = "it/context_goldens.rs"]
mod context_goldens;
#[path = "it/describe.rs"]
mod describe;
#[path = "it/installed.rs"]
mod installed;
#[path = "it/kokonoe_birth.rs"]
mod kokonoe_birth;
#[path = "it/kokonoe_gaps.rs"]
mod kokonoe_gaps;
#[path = "it/kokonoe_position.rs"]
mod kokonoe_position;
#[path = "it/kokonoe_soak.rs"]
mod kokonoe_soak;
#[path = "it/kokonoe_sparkplug.rs"]
mod kokonoe_sparkplug;
#[path = "it/payload.rs"]
mod payload;
#[path = "../../kyubi-context/tests/support/schema.rs"]
mod schema_fixture;
#[path = "it/sparkplug_hostile.rs"]
mod sparkplug_hostile;
