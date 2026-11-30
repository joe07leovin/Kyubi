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

/// What the sealing path says about storing records: the process log in production, a recorder
/// in a test. The engine decides when a line is said (once, then once per repeat interval);
/// this port only carries it, so a test sees exactly what was said without global log state.
pub trait StoreNotes: Send + Sync {
    /// An append was refused and will be tried again; `attempts` so far.
    fn cannot_store(&self, records: usize, attempts: u32, disk_full: bool, error: &anyhow::Error);
    /// An append went through after `attempts` refusals.
    fn stored_after(&self, attempts: u32);
    /// The run's statistics at `phase`.
    fn run_statistics(&self, phase: &'static str, worst_append_ms: u64);
}

/// The production notes: lines in the process log.
#[derive(Debug, Default, Clone, Copy)]
pub struct Traced;

impl StoreNotes for Traced {
    fn cannot_store(&self, records: usize, attempts: u32, disk_full: bool, error: &anyhow::Error) {
        tracing::error!(
            attempts,
            disk_full,
            "cannot store {records} records: {error:#}; trying again"
        );
    }
    fn stored_after(&self, attempts: u32) {
        tracing::warn!(attempts, "stored after {attempts} failed attempts");
    }
    fn run_statistics(&self, phase: &'static str, worst_append_ms: u64) {
        tracing::info!(phase, worst_append_ms, "run statistics");
    }
}

/// The store notes as the engine holds them; the process log unless a test gives its own.
#[derive(Clone)]
pub struct Notes(pub Arc<dyn StoreNotes>);

impl Default for Notes {
    fn default() -> Self {
        Self(Arc::new(Traced))
    }
}

impl std::fmt::Debug for Notes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Notes")
    }
}

/// Store notes kept as lines, for a test to read what the engine said.
#[cfg(test)]
#[derive(Debug, Default, Clone)]
pub(crate) struct Said(pub Arc<std::sync::Mutex<Vec<String>>>);

#[cfg(test)]
impl Said {
    /// The notes as engine-held notes that record here.
    pub(crate) fn notes(&self) -> Notes {
        Notes(Arc::new(self.clone()))
    }
    /// Every line said so far.
    pub(crate) fn lines(&self) -> Vec<String> {
        self.0.lock().map(|l| l.clone()).unwrap_or_default()
    }
    fn say(&self, line: String) {
        if let Ok(mut lines) = self.0.lock() {
            lines.push(line);
        }
    }
}

#[cfg(test)]
impl StoreNotes for Said {
    fn cannot_store(&self, records: usize, attempts: u32, disk_full: bool, error: &anyhow::Error) {
        self.say(format!(
            "cannot store {records} records: {error:#}; trying again attempts={attempts} disk_full={disk_full}"
        ));
    }
    fn stored_after(&self, attempts: u32) {
        self.say(format!("stored after {attempts} failed attempts"));
    }
    fn run_statistics(&self, phase: &'static str, worst_append_ms: u64) {
        self.say(format!(
            "run statistics phase={phase} worst_append_ms={worst_append_ms}"
        ));
    }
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
