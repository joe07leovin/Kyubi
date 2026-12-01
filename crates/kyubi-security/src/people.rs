//! The people who sign in with a password: one store, one owner (the people service).
//!
//! - [`store`]: the people, their password hashes and reset codes, and the pure changes to them.
//! - [`code`]: the one-time reset code (80 random bits, only a salted hash kept).
//! - [`limits`]: wrong tries per name and per address, redeems per address and per box, and the
//!   password hashes allowed at once.
//! - [`record`]: the sealed record of every change (never a password, a hash or a code).
//! - [`migrate`]: the first admin, moved once out of `first-run.json`.
//! - [`port`]: what the front door asks of whoever owns the store.

pub mod code;
pub mod limits;
pub mod migrate;
pub mod policy;
pub mod port;
pub mod record;
pub mod store;

pub use policy::{LocalAdmin, Policy};
pub use record::{Action, By, PeopleChange, owners};
