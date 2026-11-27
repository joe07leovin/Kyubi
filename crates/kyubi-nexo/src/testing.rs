//! Controlled copies for the shared destination suites. This does not exercise disk durability.
use crate::{Copies, error::Error};
use async_trait::async_trait;
use kyubi_core::testing::{InMemoryImportLog, RecordingAlarms};
use kyubi_core::{ChainHead, Envelope, ImportReceipt, LogId, LogImport, LogReplay};
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicI64, Ordering},
    },
};
/// Injectable fixture clock shared by central-role and transport tests.
#[derive(Debug)]
pub struct TestClock(pub AtomicI64);
impl crate::settings::Clock for TestClock {
    fn now_ms(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}
/// Shared verified import fixture, with controlled destination availability.
#[derive(Clone)]
pub struct MemoryCopies {
    /// Existing shared in-memory import implementation, observable by integrity tests.
    pub logs: Arc<tokio::sync::Mutex<BTreeMap<LogId, InMemoryImportLog>>>,
    available: Arc<AtomicBool>,
    changed: Arc<tokio::sync::Notify>,
}
impl Default for MemoryCopies {
    fn default() -> Self {
        Self {
            logs: Arc::default(),
            available: Arc::new(AtomicBool::new(true)),
            changed: Arc::default(),
        }
    }
}
impl std::fmt::Debug for MemoryCopies {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MemoryCopies")
            .field("available", &self.available.load(Ordering::Acquire))
            .finish_non_exhaustive()
    }
}
impl MemoryCopies {
    /// Hold or release confirmations without blocking an async runtime worker.
    pub fn available(&self, value: bool) {
        self.available.store(value, Ordering::Release);
        self.changed.notify_waiters();
    }
}
#[async_trait]
impl Copies for MemoryCopies {
    async fn head(&mut self, log: &LogId) -> Result<Option<ChainHead>, Error> {
        Ok(self.logs.lock().await.get(log).and_then(LogReplay::head))
    }
    async fn import(&mut self, log: &LogId, rows: Vec<Envelope>) -> Result<ImportReceipt, Error> {
        loop {
            let changed = self.changed.notified();
            if self.available.load(Ordering::Acquire) {
                break;
            }
            changed.await;
        }
        let mut logs = self.logs.lock().await;
        let copy = logs.entry(log.clone()).or_insert_with(|| {
            InMemoryImportLog::new(log.clone(), Arc::new(RecordingAlarms::new()))
        });
        Ok(copy.import(rows).await?)
    }
    async fn health(&mut self, _: u64) -> Result<(), Error> {
        if self.available.load(Ordering::Acquire) {
            Ok(())
        } else {
            Err(Error::Refused("copy storage is unavailable"))
        }
    }
    async fn close(&mut self) -> Result<(), Error> {
        Ok(())
    }
}
