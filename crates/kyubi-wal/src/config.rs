//! WAL configuration, built with [`WalConfig::builder`] (ADR 0003 defaults).

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use kyubi_core::{AlarmSink, LogId, TimestampMs};

use crate::manifest::LogMode;
use crate::storage::{OsStorage, Storage};

/// A source of wall-clock time, for alarm timestamps and quarantine names.
pub type Clock = Arc<dyn Fn() -> TimestampMs + Send + Sync>;

/// The system clock.
pub fn system_clock() -> Clock {
    Arc::new(|| {
        let ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
        TimestampMs::new(ms)
    })
}

/// Everything a WAL needs to open a directory.
#[derive(Clone)]
pub struct WalConfig {
    pub(crate) dir: PathBuf,
    pub(crate) log: LogId,
    pub(crate) site: Option<kyubi_core::EdgeId>,
    pub(crate) mode: LogMode,
    pub(crate) max_segment_bytes: u64,
    pub(crate) compression_level: Option<i32>,
    pub(crate) max_batch_records: usize,
    pub(crate) max_batch_bytes: usize,
    pub(crate) max_batch_wait: Duration,
    pub(crate) index_stride: usize,
    pub(crate) acked_every_batches: u32,
    pub(crate) acked_interval: Duration,
    pub(crate) allow_unsafe_storage: bool,
    pub(crate) storage: Arc<dyn Storage>,
    pub(crate) alarms: Arc<dyn AlarmSink>,
    pub(crate) clock: Clock,
    pub(crate) read_policy: kyubi_adapter_contract::configuration::StoragePolicy,
    /// Owners of kinds the core does not open, for frames sealed before open records.
    pub(crate) owners: kyubi_core::KindOwners,
    /// Encryption at rest: records are encrypted, then sealed; read records are opened.
    pub(crate) cipher: Option<Arc<dyn RecordCipher>>,
    /// How records are kept at rest, chosen by whoever builds the configuration. There is no
    /// default: a configuration built without a choice is refused (it fails closed, never
    /// silently plaintext).
    pub(crate) at_rest: Option<AtRest>,
    /// What this process has verified of its logs, shared by every open given the same one
    /// (audit N11); none: every open verifies in full.
    pub(crate) verified: Option<Arc<crate::verified::Verified>>,
}

/// How a log keeps its records at rest: the choice every configuration names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AtRest {
    /// Encrypted with the configuration's cipher.
    Encrypted,
    /// Plaintext on purpose, with why (a site that does not encrypt, a fixture).
    Plaintext(&'static str),
    /// The bytes as sealed, never opened: to verify, copy or replicate a log.
    Sealed,
}

/// Encryption at rest, as the log sees it (kyubi-security's key ring implements it). The writer
/// encrypts each record before it is sealed; a reader given one opens each record after the
/// chain is verified. A reader without one returns records as sealed (to verify or copy).
pub trait RecordCipher: Send + Sync {
    /// `record` encrypted for `log`.
    ///
    /// # Errors
    /// Why it was not encrypted.
    fn encrypt(
        &self,
        log: &LogId,
        record: &kyubi_core::Record,
    ) -> Result<kyubi_core::Record, String>;
    /// `record` opened when it is encrypted; any other record as it is.
    ///
    /// # Errors
    /// A missing or wrong key, or changed bytes: never a guess.
    fn decrypt(
        &self,
        log: &LogId,
        record: &kyubi_core::Record,
    ) -> Result<kyubi_core::Record, String>;
}

impl fmt::Debug for WalConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WalConfig")
            .field("dir", &self.dir)
            .field("log", &self.log)
            .field("mode", &self.mode)
            .field("max_segment_bytes", &self.max_segment_bytes)
            .field("max_batch_records", &self.max_batch_records)
            .field("max_batch_bytes", &self.max_batch_bytes)
            .field("max_batch_wait", &self.max_batch_wait)
            .field("index_stride", &self.index_stride)
            .field("acked_every_batches", &self.acked_every_batches)
            .field("acked_interval", &self.acked_interval)
            .field("allow_unsafe_storage", &self.allow_unsafe_storage)
            .finish_non_exhaustive()
    }
}

impl WalConfig {
    /// Starts a configuration for `log` in `dir`, written in `mode`, raising
    /// alarms to `alarms`. Everything else has the ADR 0003 default.
    pub fn builder(
        dir: impl Into<PathBuf>,
        log: LogId,
        mode: LogMode,
        alarms: Arc<dyn AlarmSink>,
    ) -> WalConfigBuilder {
        let policy = kyubi_adapter_contract::configuration::StoragePolicy::default();
        WalConfigBuilder(WalConfig {
            dir: dir.into(),
            log,
            site: None,
            mode,
            max_segment_bytes: policy.segment_bytes.get() as u64,
            compression_level: None,
            max_batch_records: policy.batch_records.get(),
            max_batch_bytes: kyubi_adapter_contract::configuration::RuntimePolicy::default()
                .telemetry_batch_bytes
                .get(),
            max_batch_wait: Duration::from_millis(policy.batch_wait_ms.get()),
            index_stride: policy.index_stride.get(),
            acked_every_batches: policy.acked_every_batches.get() as u32,
            acked_interval: Duration::from_millis(policy.acked_interval_ms.get()),
            allow_unsafe_storage: false,
            storage: Arc::new(OsStorage),
            alarms,
            clock: system_clock(),
            read_policy: policy,
            owners: kyubi_core::KindOwners::default(),
            cipher: None,
            verified: None,
            at_rest: None,
        })
    }

    /// How the log keeps its records at rest.
    pub fn at_rest(&self) -> Option<AtRest> {
        self.at_rest
    }

    /// The WAL directory.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The log the directory holds.
    pub fn log(&self) -> &LogId {
        &self.log
    }

    /// How the log is written.
    pub fn mode(&self) -> LogMode {
        self.mode
    }

    /// Largest batch, in framed bytes. Also the largest torn tail recovery accepts.
    pub fn max_batch_bytes(&self) -> usize {
        self.max_batch_bytes
    }
}

/// Builds a [`WalConfig`].
pub struct WalConfigBuilder(WalConfig);

/// A configuration value out of range.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid WAL configuration: {0}")]
pub struct ConfigError(&'static str);

impl WalConfigBuilder {
    /// The owners of kinds the core does not open, passed by the composition root: frames
    /// sealed before open records then read with their exact site.
    pub fn owners(mut self, owners: kyubi_core::KindOwners) -> Self {
        self.0.owners = owners;
        self
    }

    /// Read and write records exactly as sealed, without the process's cipher: to verify,
    /// copy or replicate a log, never to show it.
    pub fn sealed(mut self) -> Self {
        self.0.cipher = None;
        self.0.at_rest = Some(AtRest::Sealed);
        self
    }

    /// Encrypt records at rest with `cipher`, and open them when reading.
    pub fn cipher(mut self, cipher: Arc<dyn RecordCipher>) -> Self {
        self.0.cipher = Some(cipher);
        self.0.at_rest = Some(AtRest::Encrypted);
        self
    }

    /// Keep records in plaintext on purpose; `why` names the reason (shown when it matters).
    pub fn plaintext(mut self, why: &'static str) -> Self {
        self.0.cipher = None;
        self.0.at_rest = Some(AtRest::Plaintext(why));
        self
    }

    /// Site identity captured from the approved enrolment; does not rewrite earlier records.
    pub fn site(mut self, site: Option<kyubi_core::EdgeId>) -> Self {
        self.0.site = site;
        self
    }

    /// Inject captured host budgets. Explicit builder calls made afterward take precedence.
    pub fn policy(mut self, policy: kyubi_adapter_contract::configuration::StoragePolicy) -> Self {
        self.0.max_segment_bytes = policy.segment_bytes.get() as u64;
        self.0.max_batch_records = policy.batch_records.get();
        self.0.max_batch_wait = Duration::from_millis(policy.batch_wait_ms.get());
        self.0.index_stride = policy.index_stride.get();
        self.0.acked_every_batches = policy
            .acked_every_batches
            .get()
            .try_into()
            .unwrap_or(u32::MAX);
        self.0.acked_interval = Duration::from_millis(policy.acked_interval_ms.get());
        self.0.compression_level =
            Some(i32::try_from(policy.compression_level.get()).unwrap_or(i32::MAX));
        self.0.read_policy = policy;
        self
    }

    /// Explicit compression choice. Library callers keep their existing encoding unless
    /// their captured deployment policy or this builder selects a level.
    pub fn compression(mut self, level: Option<i32>) -> Self {
        self.0.compression_level = level;
        self
    }

    /// Segment size at which the writer rolls over (default 64 MiB).
    pub fn max_segment_bytes(mut self, bytes: u64) -> Self {
        self.0.max_segment_bytes = bytes;
        self
    }

    /// Most records per batch (default 1024).
    pub fn max_batch_records(mut self, records: usize) -> Self {
        self.0.max_batch_records = records;
        self
    }

    /// Most framed bytes per batch (default 1 MiB). Also bounds the torn tail
    /// recovery may discard.
    pub fn max_batch_bytes(mut self, bytes: usize) -> Self {
        self.0.max_batch_bytes = bytes;
        self
    }

    /// Longest a batch waits for more records before it is flushed (default 100 ms).
    pub fn max_batch_wait(mut self, wait: Duration) -> Self {
        self.0.max_batch_wait = wait;
        self
    }

    /// Frames between sparse index entries (default 4096).
    pub fn index_stride(mut self, frames: usize) -> Self {
        self.0.index_stride = frames;
        self
    }

    /// Write the acknowledged head after this many batches (default 10),
    /// or after [`acked_interval`](Self::acked_interval), whichever comes first.
    pub fn acked_every_batches(mut self, batches: u32) -> Self {
        self.0.acked_every_batches = batches;
        self
    }

    /// Write the acknowledged head at least this often while batches are
    /// being appended (default 1 s).
    pub fn acked_interval(mut self, interval: Duration) -> Self {
        self.0.acked_interval = interval;
        self
    }

    /// Opens even on a file system not trusted with durability, with a warning.
    pub fn allow_unsafe_storage(mut self, allow: bool) -> Self {
        self.0.allow_unsafe_storage = allow;
        self
    }

    /// What this process has verified of its logs: an open takes up what an earlier open
    /// given the same value verified, and verifies only what came after (audit N11).
    pub fn verified(mut self, verified: Arc<crate::verified::Verified>) -> Self {
        self.0.verified = Some(verified);
        self
    }

    /// The file operations to use (default: the real file system).
    pub fn storage(mut self, storage: Arc<dyn Storage>) -> Self {
        self.0.storage = storage;
        self
    }

    /// The wall clock to use (default: the system clock). Also measures
    /// `acked_interval`.
    pub fn clock(mut self, clock: Clock) -> Self {
        self.0.clock = clock;
        self
    }

    /// Checks the values and returns the configuration.
    pub fn build(self) -> Result<WalConfig, ConfigError> {
        let mut c = self.0;
        // A copy keeps the sealed bytes: an imported log is never opened or re-encrypted. The
        // rules log too: the rules engine re-derives each record's sealed bytes to find a
        // partial tail after a crash, which a random nonce would break.
        if c.mode == LogMode::Import || c.log.kind == kyubi_core::LogKind::Rules {
            c.cipher = None;
            c.compression_level = None;
            c.at_rest = Some(AtRest::Sealed);
        }
        if c.at_rest.is_none() {
            return Err(ConfigError(
                "no at-rest choice: name the cipher, plaintext with its reason, or sealed",
            ));
        }
        if c.compression_level
            .is_some_and(|level| !crate::compression::valid_level(level))
        {
            return Err(ConfigError("unsupported compression level"));
        }
        if c.max_batch_records == 0 {
            return Err(ConfigError("max_batch_records must be at least 1"));
        }
        if c.site.as_ref().is_some_and(|s| {
            (1 + 4 + s.as_str().len()).saturating_mul(c.max_batch_records) >= c.max_batch_bytes
        }) {
            return Err(ConfigError(
                "max_batch_bytes must hold the site attribution and record data",
            ));
        }
        if c.max_batch_bytes == 0 {
            return Err(ConfigError("max_batch_bytes must be at least 1"));
        }
        if c.acked_every_batches == 0 {
            return Err(ConfigError("acked_every_batches must be at least 1"));
        }
        if c.index_stride == 0 {
            return Err(ConfigError("index_stride must be at least 1"));
        }
        if c.max_segment_bytes < (crate::header::SEGMENT_HEADER_LEN + c.max_batch_bytes) as u64 {
            return Err(ConfigError(
                "max_segment_bytes must hold a header and one full batch",
            ));
        }
        Ok(c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kyubi_core::testing::{RecordingAlarms, sample_log};

    fn builder() -> WalConfigBuilder {
        WalConfig::builder(
            "/tmp/wal",
            sample_log(),
            LogMode::Sealing,
            Arc::new(RecordingAlarms::new()),
        )
        .plaintext("test fixture")
    }

    /// A configuration names how its records are kept at rest; one that does not is refused,
    /// never built as silent plaintext. Copies and the rules log are sealed by their nature.
    #[test]
    fn a_config_without_an_at_rest_choice_is_refused() {
        let dir = std::path::Path::new("unused");
        let log = kyubi_core::testing::sample_log();
        let alarms = || Arc::new(kyubi_core::testing::RecordingAlarms::new());
        let unchosen = WalConfig::builder(dir, log.clone(), LogMode::Sealing, alarms()).build();
        assert!(
            unchosen
                .unwrap_err()
                .to_string()
                .contains("no at-rest choice")
        );
        let plain = WalConfig::builder(dir, log.clone(), LogMode::Sealing, alarms())
            .plaintext("a test")
            .build()
            .unwrap();
        assert_eq!(plain.at_rest(), Some(AtRest::Plaintext("a test")));
        let copy = WalConfig::builder(dir, log, LogMode::Import, alarms())
            .plaintext("test fixture")
            .build()
            .unwrap();
        assert_eq!(copy.at_rest(), Some(AtRest::Sealed));
    }
    #[test]
    fn defaults_follow_adr_0003() {
        let c = builder().build().unwrap();
        assert_eq!(c.max_segment_bytes, 64 * 1024 * 1024);
        assert_eq!(c.max_batch_records, 1024);
        assert_eq!(c.max_batch_bytes, 1024 * 1024);
        assert_eq!(c.max_batch_wait, Duration::from_millis(100));
        assert_eq!(c.index_stride, 4096);
        assert_eq!(c.acked_every_batches, 10);
        assert_eq!(c.acked_interval, Duration::from_secs(1));
        assert!(!c.allow_unsafe_storage);
    }

    #[test]
    fn out_of_range_values_are_rejected() {
        assert!(builder().max_batch_records(0).build().is_err());
        assert!(builder().max_batch_bytes(0).build().is_err());
        assert!(builder().index_stride(0).build().is_err());
        assert!(builder().acked_every_batches(0).build().is_err());
        assert!(builder().max_segment_bytes(100).build().is_err());
    }

    #[test]
    fn system_clock_is_after_2025() {
        assert!((system_clock())().get() > 1_735_689_600_000);
    }
}
