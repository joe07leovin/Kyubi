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
#[path = "it/behaviour.rs"]
mod behaviour;
#[path = "it/dictionary.rs"]
mod dictionary;
#[path = "it/equipment_templates.rs"]
mod equipment_templates;
#[path = "it/kind_proposals.rs"]
mod kind_proposals;
#[path = "it/language_load.rs"]
mod language_load;
#[path = "it/mapping_props.rs"]
mod mapping_props;
#[path = "it/mapping_rules_props.rs"]
mod mapping_rules_props;
#[path = "it/mapping_workspace.rs"]
mod mapping_workspace;
#[path = "it/naming_packs.rs"]
mod naming_packs;
#[path = "support/schema.rs"]
mod schema_fixture;
#[path = "it/schema_packs.rs"]
mod schema_packs;
#[path = "it/source_names.rs"]
mod source_names;
