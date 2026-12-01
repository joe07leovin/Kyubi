//! One integration-test executable for this crate: every file under tests/it/ is a module,
//! so the crate links its tests once. A test file is added by declaring it here.
#[path = "it/bounded_planning.rs"]
mod bounded_planning;
#[path = "it/gap_recovery_codec.rs"]
mod gap_recovery_codec;
#[path = "it/known_answer.rs"]
mod known_answer;
