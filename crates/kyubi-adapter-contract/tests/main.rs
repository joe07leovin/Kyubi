//! One integration-test executable for this crate: every file under tests/it/ is a module,
//! so the crate links its tests once. A test file is added by declaring it here.
#[path = "it/credential_contract.rs"]
mod credential_contract;
#[path = "it/essential_fields.rs"]
mod essential_fields;
#[path = "it/external_source.rs"]
mod external_source;
#[path = "it/opened_delivery.rs"]
mod opened_delivery;
#[path = "it/runtime_known_answer.rs"]
mod runtime_known_answer;
#[path = "it/saved_connections_carry.rs"]
mod saved_connections_carry;
#[path = "it/typed_errors.rs"]
mod typed_errors;
#[path = "it/typed_lists.rs"]
mod typed_lists;
