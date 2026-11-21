//! All operating budgets are captured deployment settings, with no ambient defaults.
use serde::{Deserialize, Serialize};
use std::{
    num::{NonZeroU64, NonZeroUsize},
    path::PathBuf,
};
/// One injected wall clock for enrolment, approval, contact and delay observations.
pub trait Clock: Send + Sync + std::fmt::Debug {
    /// Current Unix milliseconds, supplied by composition or a controlled test clock.
    fn now_ms(&self) -> i64;
}
/// Complete central-role policy. Disk quota exhaustion refuses more work without removing evidence.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// Owner-controlled root, never a peer-supplied path.
    pub directory: PathBuf,
    /// Approved boxes, including revoked identities retained to prevent reuse.
    pub sites: NonZeroUsize,
    /// Pending invitations/requests.
    pub pending: NonZeroUsize,
    /// Permanent human decision records; full means administration must stop.
    pub decisions: NonZeroUsize,
    /// Whole registry snapshot budget.
    pub registry_bytes: NonZeroUsize,
    /// SQLite database quota, including its fixed overhead.
    pub database_bytes: NonZeroU64,
    /// Segment bytes per original box copy; metadata adds the existing WAL's bounded index overhead.
    pub copy_bytes: NonZeroU64,
    /// Owned pending work, with no unbounded callers or tasks.
    pub queue: NonZeroUsize,
    /// Maximum received batch records.
    pub batch_records: NonZeroUsize,
    /// Maximum encoded link request and registry public-certificate document.
    pub request_bytes: NonZeroUsize,
    /// CSR/certificate bytes.
    pub certificate_bytes: NonZeroUsize,
    /// Minimum RSA key width accepted for requests.
    pub rsa_bits: NonZeroUsize,
    /// Invitation lifetime.
    pub invitation_ms: NonZeroU64,
    /// Issued certificate lifetime (must also fit the issuing certificate's lifetime).
    pub certificate_ms: NonZeroU64,
    /// Existing storage verification/batch/index policy.
    pub storage: kyubi_adapter_contract::configuration::StoragePolicy,
}
impl Settings {
    /// Admit internally consistent limits before opening storage.
    ///
    /// # Errors
    /// Refuses inconsistent budgets, a relative root or an invalid key/queue capacity.
    pub fn validate(&self) -> Result<(), crate::error::Error> {
        // RSA-2048 is the minimum protocol security floor, not a tunable performance limit.
        const MINIMUM_RSA_BITS: usize = 2048;
        if !self.directory.is_absolute()
            || self.rsa_bits.get() < MINIMUM_RSA_BITS
            || self.certificate_bytes > self.request_bytes
            || self.registry_bytes.get() as u64 >= self.database_bytes.get()
            || self.queue.get() > tokio::sync::Semaphore::MAX_PERMITS
            || self.batch_records > self.storage.batch_records
        {
            return Err(crate::error::Error::Refused(
                "inconsistent central-role settings",
            ));
        }
        Ok(())
    }
}
