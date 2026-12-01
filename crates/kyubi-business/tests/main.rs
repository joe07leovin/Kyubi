//! One integration-test executable for this crate: every file under tests/it/ is a module,
//! so the crate links its tests once. A test file is added by declaring it here.
#[path = "it/business_action.rs"]
mod business_action;
#[path = "it/business_execution.rs"]
mod business_execution;
#[path = "it/business_known_answer.rs"]
mod business_known_answer;
