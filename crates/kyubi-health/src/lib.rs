//! Health guard groundwork (health-guard (removed, in git history)). What does not need the engine bus:
//!
//! - [`settings`]: `health.toml`, every level and wait a setting, checked whole.
//! - [`watch`]: one watch's level (`ok`, `attention`, `short`, or `not measured` with why),
//!   which changes only after it has held for its hold time.
//! - [`probe`]: memory, CPU and disk measured behind one port (tests use a fake).
//! - [`fence`]: the warm standby's lease and fencing numbers, so a takeover never leaves two
//!   writers.
//!
//! - [`guard`]: what the guard decides from the watches and the engines' states (one shed at a
//!   time, in the settings' order; undone in reverse once every watch is back).
//! - [`engine`]: the guard as an engine on the bus (its governor), sealing [`record::HealthEvent`].
pub mod engine;
pub mod fence;
pub mod guard;
pub mod probe;
pub mod record;
pub mod settings;
pub mod standby;
pub mod watch;
