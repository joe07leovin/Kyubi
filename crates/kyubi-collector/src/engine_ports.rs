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

/// The log as the engine takes it from outside: it opens the writer and the readers for a log,
/// on the storage it holds (the disk in production, a faulty or in-memory storage in a test).
pub trait LogOpener: Send + Sync {
    /// `builder` with this opener's at-rest choice (a log is never opened without one).
    fn at_rest(&self, builder: kyubi_wal::WalConfigBuilder) -> kyubi_wal::WalConfigBuilder;
    /// The storage the logs live on, for the configuration of a log about to be opened.
    fn storage(&self) -> Arc<dyn kyubi_wal::Storage>;
    /// Open a log for sealing.
    fn writer(
        &self,
        config: kyubi_wal::WalConfig,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<
                    Output = Result<kyubi_wal::WalWriter<kyubi_wal::Sealing>, kyubi_wal::WalError>,
                > + Send,
        >,
    >;
    /// Open a log for reading, beside any writer.
    fn reader(
        &self,
        config: kyubi_wal::WalConfig,
    ) -> Result<kyubi_wal::WalReader, kyubi_wal::OpenError>;
    /// How free space on the logs' volume is measured: the machine's volumes unless a test
    /// gives its own.
    fn free_space(&self) -> Arc<dyn kyubi_fs::free_space::FreeSpace> {
        Arc::new(kyubi_fs::free_space::System)
    }
}

/// The production log opener: kyubi-wal on the given storage.
#[derive(Clone)]
pub struct Wal(pub Arc<dyn kyubi_wal::Storage>);

impl LogOpener for Wal {
    fn at_rest(&self, builder: kyubi_wal::WalConfigBuilder) -> kyubi_wal::WalConfigBuilder {
        crate::at_rest::chosen(builder)
    }
    fn storage(&self) -> Arc<dyn kyubi_wal::Storage> {
        self.0.clone()
    }
    fn writer(
        &self,
        config: kyubi_wal::WalConfig,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<
                    Output = Result<kyubi_wal::WalWriter<kyubi_wal::Sealing>, kyubi_wal::WalError>,
                > + Send,
        >,
    > {
        Box::pin(kyubi_wal::WalWriter::<kyubi_wal::Sealing>::open(config))
    }
    fn reader(
        &self,
        config: kyubi_wal::WalConfig,
    ) -> Result<kyubi_wal::WalReader, kyubi_wal::OpenError> {
        kyubi_wal::WalReader::open_detached(config)
    }
}

/// The log opener as the engine holds it.
pub type Logs = Arc<dyn LogOpener>;

/// The production log opener: kyubi-wal on the machine's disk.
pub fn disk() -> Logs {
    Arc::new(Wal(Arc::new(kyubi_wal::OsStorage)))
}

/// The engine's clock as the log takes it (alarm times, quarantine names).
pub fn log_clock(clock: &Clock) -> kyubi_wal::Clock {
    let clock = clock.clone();
    Arc::new(move || clock.now())
}

/// How a line the engine reports is marked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// Fine.
    Ok,
    /// A warning or a link not yet up.
    Warn,
    /// A failure.
    Bad,
    /// A name.
    Bold,
    /// Secondary.
    Dim,
}

/// How the engine says what it is doing (its start summary, a status line every interval, its
/// totals at the stop): the terminal in production, nothing in a test or a service host.
pub trait Report: Send + Sync {
    /// `text` marked with `tone` (plain when the output is not styled).
    fn paint(&self, tone: Tone, text: &str) -> String;
    /// `text` marked as done.
    fn ok(&self, text: &str) -> String;
    /// Say one line.
    fn line(&self, text: &str);
}

/// The report as the engine holds it.
pub type Reporter = Arc<dyn Report>;

/// A report that marks nothing and says nothing.
#[derive(Debug, Default, Clone, Copy)]
pub struct Quiet;

impl Report for Quiet {
    fn paint(&self, _tone: Tone, text: &str) -> String {
        text.to_owned()
    }
    fn ok(&self, text: &str) -> String {
        text.to_owned()
    }
    fn line(&self, _text: &str) {}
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
    /// The log opener.
    pub logs: Logs,
}
