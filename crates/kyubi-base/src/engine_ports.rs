//! What the engine takes from outside, at the composition root (refactor R1): the wall clock
//! (here), the log, the secret store and the record owners. Tests pass their own.
use kyubi_core::TimestampMs;
use std::sync::Arc;

/// Wall-clock time for the timestamps the engine seals and reports.
pub trait WallClock: Send + Sync + std::fmt::Debug {
    /// The time now.
    fn now(&self) -> TimestampMs;
}

/// The machine's clock: the production wall clock.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

impl WallClock for SystemClock {
    fn now(&self) -> TimestampMs {
        crate::log_view::now()
    }
}

/// The wall clock as the engine holds it.
pub type Clock = Arc<dyn WallClock>;

/// The production clock.
pub fn system_clock() -> Clock {
    Arc::new(SystemClock)
}

/// Where the engine's logs are stored (the log's own storage port): the disk in production,
/// a faulty or in-memory storage in a test.
pub type LogStorage = Arc<dyn kyubi_wal::Storage>;

/// The production storage: the machine's disk.
pub fn disk() -> LogStorage {
    Arc::new(kyubi_wal::OsStorage)
}

/// The engine's clock as the log takes it (alarm times, quarantine names).
pub fn log_clock(clock: &Clock) -> kyubi_wal::Clock {
    let clock = clock.clone();
    Arc::new(move || clock.now())
}

/// Everything the engine takes from outside, built once at the composition root.
#[derive(Clone)]
pub struct Ports {
    /// The secret store.
    pub credentials: Arc<dyn kyubi_credentials::CredentialProvider>,
    /// The owners of record kinds the core does not open.
    pub owners: kyubi_core::KindOwners,
    /// The wall clock.
    pub clock: Clock,
    /// Where the logs are stored.
    pub storage: LogStorage,
}
