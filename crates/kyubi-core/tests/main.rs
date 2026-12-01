//! One integration-test executable for this crate: every file under tests/it/ is a module,
//! so the crate links its tests once. A test file is added by declaring it here.
#[path = "it/adapter_agnostic.rs"]
mod adapter_agnostic;
#[path = "it/alarms.rs"]
mod alarms;
#[path = "it/chain_props.rs"]
mod chain_props;
#[path = "it/codec.rs"]
mod codec;
#[path = "it/fakes.rs"]
mod fakes;
#[path = "it/gap_causes.rs"]
mod gap_causes;
#[path = "it/log_import_contract.rs"]
mod log_import_contract;
#[path = "it/log_store_contract.rs"]
mod log_store_contract;
#[path = "it/open_records.rs"]
mod open_records;
#[path = "it/source_known_answer.rs"]
mod source_known_answer;
