//! One integration-test executable for this crate: every file under tests/it/ is a module,
//! so the crate links its tests once. A test file is added by declaring it here.
#[path = "it/command.rs"]
mod command;
#[path = "it/command_known_answer.rs"]
mod command_known_answer;
#[path = "it/execution_known_answer.rs"]
mod execution_known_answer;
#[path = "it/old_layout.rs"]
mod old_layout;
