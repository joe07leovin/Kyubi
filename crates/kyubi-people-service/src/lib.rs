//! The owner of the people store. See docs/designs/sign-in-recovery.md.
//!
//! - [`service::PeopleService`]: the running service; the only writer while it runs.
//! - [`serve`]: the local channel's request handling.
//! - [`offline`]: the same changes made by root or an elevated Administrator while the service
//!   is stopped.
//! - [`changer`]: seal first, save second, and the start-up check against the log.
//! - [`seal::Seal`]: the access log, as a port; [`wal_seal::WalSeal`]: the log opened by the
//!   offline path itself.

pub mod changer;
pub mod offline;
pub mod owner;
pub mod protocol;
pub mod seal;
pub mod serve;
pub mod service;
pub mod wal_seal;

pub use protocol::{Reply, Request};
pub use seal::{MemorySeal, Seal, SealError};
pub use service::{PeopleService, Setup};
