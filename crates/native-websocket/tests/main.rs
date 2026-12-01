//! One integration-test executable for this crate: every file under tests/it/ is a module,
//! so the crate links its tests once. A test file is added by declaring it here.
#[path = "it/framing.rs"]
mod framing;
#[path = "it/installed.rs"]
mod installed;
#[path = "it/peer.rs"]
mod peer;
