//! Shared by `selvedge-bin`'s end-to-end tests: a source's stream sealed
//! into a WAL, one event at a time, and the log replayed.

// Test-only module: a failed step should fail the test.
#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]

pub mod chaos;
pub mod process;
pub mod weft;

use std::future::poll_fn;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use selvedge_core::{BoxFuture, Envelope, LogReplay as _, LogStore as _, Record, SeqId, Source};
use selvedge_wal::{BatchPolicy, Batcher, Sealing, WalWriter};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tokio::time::Instant;

/// A source's stream appended to the log in batches (one sync each), on a
/// task: what is stored has been sealed and synced.
pub struct Pipeline {
    stored: Arc<Mutex<Vec<Record>>>,
    /// While set, the pipeline takes nothing from the source: a stalled
    /// consumer.
    paused: Arc<std::sync::atomic::AtomicBool>,
    /// Errors the source reported, when they are kept rather than failing.
    errors: Arc<Mutex<Vec<String>>>,
    stop: oneshot::Sender<()>,
    task: JoinHandle<WalWriter<Sealing>>,
}

impl Pipeline {
    /// Connects `connector` and starts sealing its events into `wal`. An
    /// error on the source's stream fails the test.
    pub async fn start(connector: impl Source + 'static, wal: WalWriter<Sealing>) -> Self {
        Self::start_with(connector, wal, false).await
    }

    /// Like [`start`](Self::start), but errors on the source's stream are
    /// kept, for [`errors`](Self::errors): a source that reports a problem
    /// a human must fix and goes on.
    pub async fn start_keeping_errors(
        connector: impl Source + 'static,
        wal: WalWriter<Sealing>,
    ) -> Self {
        Self::start_with(connector, wal, true).await
    }

    /// The errors kept so far.
    pub fn errors(&self) -> Vec<String> {
        self.errors.lock().unwrap().clone()
    }

    async fn start_with(
        mut connector: impl Source + 'static,
        mut wal: WalWriter<Sealing>,
        keep_errors: bool,
    ) -> Self {
        connector.connect().await.unwrap();
        let errors = Arc::new(Mutex::new(Vec::new()));
        let kept = errors.clone();
        let (stop, stopped) = oneshot::channel::<()>();
        let shutdown: BoxFuture<'static, ()> = Box::pin(async move {
            let _ = stopped.await;
        });
        let stored = Arc::new(Mutex::new(Vec::new()));
        let into = stored.clone();
        let paused = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let held = paused.clone();
        let task = tokio::spawn(async move {
            let mut stream = connector.run(shutdown);
            let mut batcher = Batcher::new(BATCHES);
            loop {
                while held.load(std::sync::atomic::Ordering::SeqCst) {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
                let next = poll_fn(|cx| stream.as_mut().poll_next(cx));
                let item = match batcher.deadline() {
                    Some(due) => tokio::select! {
                        item = next => item,
                        () = tokio::time::sleep_until(due) => {
                            seal(&mut wal, batcher.take(), &into).await;
                            continue;
                        }
                    },
                    None => next.await,
                };
                let Some(item) = item else { break };
                let event = match item {
                    Err(e) if keep_errors => {
                        kept.lock().unwrap().push(e.to_string());
                        continue;
                    }
                    item => item.unwrap(),
                };
                if let Some(batch) = batcher.push(Record::from(event), Instant::now()).unwrap() {
                    seal(&mut wal, batch, &into).await;
                }
            }
            seal(&mut wal, batcher.take(), &into).await;
            drop(stream);
            wal
        });
        Self {
            stored,
            paused,
            errors,
            stop,
            task,
        }
    }

    /// Stops taking from the source until [`resume`](Self::resume): the
    /// source's queue then fills, as behind a stalled consumer. Shutdown
    /// resumes it.
    pub fn pause(&self) {
        self.paused.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// Takes from the source again.
    pub fn resume(&self) {
        self.paused
            .store(false, std::sync::atomic::Ordering::SeqCst);
    }

    /// Everything stored so far.
    pub fn stored(&self) -> Vec<Record> {
        self.stored.lock().unwrap().clone()
    }

    /// Waits until `done` holds for what is stored, or panics after `limit`.
    pub async fn until(&self, limit: Duration, what: &str, done: impl Fn(&[Record]) -> bool) {
        let deadline = Instant::now() + limit;
        while !done(&self.stored()) {
            assert!(
                Instant::now() < deadline,
                "{what}: not within {limit:?}; {} records stored",
                self.stored().len()
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// Stops the connector, waits until its last event is stored, and
    /// returns the writer and everything stored.
    pub async fn shutdown(self) -> (WalWriter<Sealing>, Vec<Record>) {
        self.resume();
        let _ = self.stop.send(());
        // A source faster than the log leaves a backlog to seal first.
        let wal = tokio::time::timeout(Duration::from_secs(120), self.task)
            .await
            .expect("the stream ends after shutdown")
            .unwrap();
        let stored = self.stored.lock().unwrap().clone();
        (wal, stored)
    }
}

/// How the pipeline batches records for the log: the WAL's defaults (ADR
/// 0003), as the M4 pipeline will. One sync per batch, not per record.
pub const BATCHES: BatchPolicy = BatchPolicy {
    max_records: 1024,
    max_bytes: 1024 * 1024,
    max_wait: Duration::from_millis(100),
};

/// Seals `batch` (one append, one sync), then counts it as stored.
async fn seal(wal: &mut WalWriter<Sealing>, batch: Vec<Record>, stored: &Mutex<Vec<Record>>) {
    if batch.is_empty() {
        return;
    }
    let sealed = wal.append(batch.clone()).await.unwrap();
    assert_eq!(sealed.len(), batch.len());
    stored.lock().unwrap().extend(batch);
}

/// Every envelope of `wal`'s log, from the first, in order.
pub async fn replay_all(wal: &WalWriter<Sealing>) -> Vec<Envelope> {
    let mut replay = wal.replay(SeqId::FIRST);
    let mut envelopes = Vec::new();
    while let Some(envelope) = poll_fn(|cx| replay.as_mut().poll_next(cx)).await {
        envelopes.push(envelope.unwrap());
    }
    envelopes
}
