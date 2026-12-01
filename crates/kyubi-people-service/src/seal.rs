//! The access log as the service sees it: a port, so this crate never depends on the collector
//! or on how the log is stored (at rest, encrypted or not).

use kyubi_security::people::PeopleChange;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("the access log could not seal the record: {0}")]
pub struct SealError(pub String);

pub trait Seal: Send + Sync {
    /// Seal one record and return once it is durable: its position in the log.
    ///
    /// # Errors
    /// The record could not be sealed; the change it describes is then not made.
    fn seal(&self, change: &PeopleChange) -> Result<u64, SealError>;

    /// The newest people record sealed, if any.
    ///
    /// # Errors
    /// The log cannot be read.
    fn last(&self) -> Result<Option<PeopleChange>, SealError>;
}

/// The newest people record of a log, read through `reader`.
///
/// Give it the reader of the log's writer (`WalWriter::reader`): its head is the verified tail
/// the writer's open recovered, so a record sealed just before a crash is seen. A detached
/// reader stops at the lazily written `ACKED` head and would miss it.
///
/// # Errors
/// The log cannot be read.
pub fn last_in(reader: &kyubi_wal::WalReader) -> Result<Option<PeopleChange>, SealError> {
    let mut last = None;
    reader
        .visit_since_blocking(None, |row| {
            if let Some(Ok(change)) = row.open::<PeopleChange>() {
                last = Some(change);
            }
            true
        })
        .map_err(|e| SealError(e.to_string()))?;
    Ok(last)
}

/// A log in memory, for tests of this crate and of crates that need a service.
#[derive(Default)]
pub struct MemorySeal {
    records: std::sync::Mutex<Vec<PeopleChange>>,
    /// Test only: refuse every seal.
    pub failing: std::sync::atomic::AtomicBool,
}

impl MemorySeal {
    pub fn records(&self) -> Vec<PeopleChange> {
        self.records.lock().map(|r| r.clone()).unwrap_or_default()
    }
}

impl Seal for MemorySeal {
    fn seal(&self, change: &PeopleChange) -> Result<u64, SealError> {
        if self.failing.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(SealError("injected".into()));
        }
        let mut records = self
            .records
            .lock()
            .map_err(|_| SealError("poisoned".into()))?;
        records.push(change.clone());
        Ok(records.len() as u64)
    }

    fn last(&self) -> Result<Option<PeopleChange>, SealError> {
        Ok(self
            .records
            .lock()
            .map_err(|_| SealError("poisoned".into()))?
            .last()
            .cloned())
    }
}
