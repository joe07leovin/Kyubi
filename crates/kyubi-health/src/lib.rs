//! Health guard groundwork (tasks/lanes/health-guard.md). What does not need the engine bus:
//!
//! - [`settings`]: `health.toml`, every level and wait a setting, checked whole.
//! - [`watch`]: one watch's level (`ok`, `attention`, `short`, or `not measured` with why),
//!   which changes only after it has held for its hold time.
//! - [`probe`]: memory, CPU and disk measured behind one port (tests use a fake).
//! - [`fence`]: the warm standby's lease and fencing numbers, so a takeover never leaves two
//!   writers.
//!
//! The guard engine itself (shedding through the bus, sealed `HealthEvent` records, the screen)
//! comes when R1's bus lands.
pub mod fence;
pub mod probe;
pub mod settings;
pub mod watch;
