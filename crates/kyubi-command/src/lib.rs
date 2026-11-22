//! Shared command application layer, independent of protocols and async runtimes.
//!
//! [`CommandCoordinator`] owns durable request/review ordering and retry identity.
//! [`WriteDriver`] is a separate gateway-only port. Nothing here gives a Source
//! a write method, connects to a broker/device, or executes approved commands.
//! Execution claims and outcomes are durable. Per-driver worker scheduling stays
//! in the composition root; historical approval is never an execution permit.
pub mod business;
mod business_coordinator;
mod coordinator;
mod journal;
mod ledger;
pub mod ports;

pub use business_coordinator::BusinessCoordinator;
pub use coordinator::{CommandCoordinator, CoordinatorError, Dispatch, Receipt};
pub use ledger::{CommandState, LedgerLimits};
pub use ports::{
    NativeStatus, NativeWrite, NotSentReason, WriteDriver, WriteOutcome, WriteTimeout,
};
