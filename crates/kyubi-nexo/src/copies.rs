//! Existing WAL import and verification, behind a small injectable copy owner.
use crate::{
    error::Error,
    settings::{Clock, Settings},
};
use async_trait::async_trait;
use kyubi_core::{AlarmSink, ChainHead, Envelope, ImportReceipt, LogId, LogImport, LogReplay};
use kyubi_wal::{Importing, LogMode, WalConfig, WalWriter};
use std::{collections::BTreeMap, sync::Arc};
/// Owns independent original box chains, never reseals or repairs submitted evidence.
#[async_trait]
pub trait Copies: Send {
    /// Read the verified durable head, opening/recovering its copy if necessary.
    ///
    /// # Errors
    /// Returns storage, safety or recovery failures; no unverified head is returned.
    async fn head(&mut self, log: &LogId) -> Result<Option<ChainHead>, Error>;
    /// Verify and durably append one bounded batch through the existing import contract.
    ///
    /// # Errors
    /// Refuses gaps, changed records, forks, invalid storage or exhausted disk budget.
    async fn import(
        &mut self,
        log: &LogId,
        envelopes: Vec<Envelope>,
    ) -> Result<ImportReceipt, Error>;
    /// Observe the currently owned stores without appending or repairing evidence.
    ///
    /// # Errors
    /// Refuses unavailable, corrupt, poisoned or capacity-exhausted copy storage.
    async fn health(&mut self, reserve_bytes: u64) -> Result<(), Error>;
    /// Close owned copies durably.
    ///
    /// # Errors
    /// Returns the first storage close failure.
    async fn close(&mut self) -> Result<(), Error>;
}
/// Production copy owner. All WAL I/O uses the existing off-worker import implementation.
pub struct WalCopies {
    settings: Settings,
    clock: Arc<dyn Clock>,
    alarms: Arc<dyn AlarmSink>,
    writers: BTreeMap<LogId, WalWriter<Importing>>,
    owners: kyubi_core::KindOwners,
}
impl std::fmt::Debug for WalCopies {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WalCopies")
            .field("open_copies", &self.writers.len())
            .finish_non_exhaustive()
    }
}
impl WalCopies {
    /// Capture copy policy and injected time/alarms; opening remains fallible on first use.
    pub fn new(settings: Settings, clock: Arc<dyn Clock>, alarms: Arc<dyn AlarmSink>) -> Self {
        Self {
            settings,
            clock,
            alarms,
            writers: BTreeMap::new(),
            owners: kyubi_core::KindOwners::default(),
        }
    }

    /// The owners of record kinds the core does not open, from the composition root: copies
    /// of envelopes sealed before open records keep their exact site.
    pub fn with_owners(mut self, owners: kyubi_core::KindOwners) -> Self {
        self.owners = owners;
        self
    }
    async fn writer(&mut self, log: &LogId) -> Result<&mut WalWriter<Importing>, Error> {
        if !self.writers.contains_key(log) {
            if self.writers.len() >= self.settings.sites.get() {
                return Err(Error::Budget("open copy limit reached"));
            }
            let clock = self.clock.clone();
            let config = WalConfig::builder(
                self.settings
                    .directory
                    .join("copies")
                    .join(log.edge.as_str())
                    .join(log.kind.as_str()),
                log.clone(),
                LogMode::Import,
                self.alarms.clone(),
            )
            .sealed()
            .policy(self.settings.storage)
            .owners(self.owners.clone())
            .max_batch_bytes(self.settings.request_bytes.get())
            .max_batch_records(self.settings.batch_records.get())
            .clock(Arc::new(move || {
                kyubi_core::TimestampMs::new(clock.now_ms())
            }))
            .build()?;
            let writer = WalWriter::<Importing>::open(config).await?;
            self.writers.insert(log.clone(), writer);
        }
        self.writers.get_mut(log).ok_or(Error::Closed)
    }
}
#[async_trait]
impl Copies for WalCopies {
    async fn head(&mut self, log: &LogId) -> Result<Option<ChainHead>, Error> {
        Ok(self.writer(log).await?.head())
    }
    async fn import(
        &mut self,
        log: &LogId,
        envelopes: Vec<Envelope>,
    ) -> Result<ImportReceipt, Error> {
        let maximum = self.settings.copy_bytes.get();
        let writer = self.writer(log).await?;
        let used = writer
            .reader()
            .live_segment_bytes()
            .ok_or(Error::Refused("copy byte accounting unavailable"))?;
        let current = writer.head().map_or(0, |h| h.id().get());
        let added = envelopes
            .iter()
            .filter(|e| e.id().get() > current)
            .try_fold(0_u64, |sum, e| {
                sum.checked_add((kyubi_wal::frame::FRAME_HEADER_LEN + e.stored_size()) as u64)
                    .ok_or(Error::Budget("copy byte accounting overflow"))
            })?;
        // A batch may rotate once; reserve its segment header before admitting any bytes.
        let reserve = if added == 0 {
            0
        } else {
            kyubi_wal::header::SEGMENT_HEADER_LEN as u64
        };
        if used.saturating_add(added).saturating_add(reserve) > maximum {
            return Err(Error::Budget(
                "copy segment quota reached; evidence retained",
            ));
        }
        Ok(writer.import(envelopes).await?)
    }
    async fn health(&mut self, reserve_bytes: u64) -> Result<(), Error> {
        for writer in self.writers.values() {
            let reader = writer.reader();
            let directory = reader.directory();
            if writer.is_poisoned()
                || !std::fs::metadata(directory)?.is_dir()
                || kyubi_fs::volume_bytes(directory)?.available < reserve_bytes
                || reader
                    .live_segment_bytes()
                    .is_none_or(|bytes| bytes >= self.settings.copy_bytes.get())
            {
                return Err(Error::Refused("copy storage is unavailable or full"));
            }
            // Published metadata alone is not an I/O witness. Open and verify the last
            // sealed record through the existing reader; never reconstruct or reseal it.
            if let Some(head) = writer.head() {
                let previous = head
                    .id()
                    .get()
                    .checked_sub(1)
                    .and_then(|n| kyubi_core::SeqId::new(n).ok());
                let mut found = false;
                reader
                    .visit_since_blocking(previous, |row| {
                        found = row.id() == head.id() && row.hash() == head.hash();
                        false
                    })
                    .map_err(|error| Error::Io(std::io::Error::other(error)))?;
                if !found {
                    return Err(Error::Refused("copy sealed head is unavailable"));
                }
            }
        }
        Ok(())
    }
    async fn close(&mut self) -> Result<(), Error> {
        for (_, writer) in std::mem::take(&mut self.writers) {
            writer.close().await?;
        }
        Ok(())
    }
}
