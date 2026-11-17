//! Test support: fakes for the ports, proptest strategies, the sawtooth
//! integrity oracle, and the shared
//! `LogStore` and `LogImport` contract suites.
//!
//! Enabled by the `test-support` feature. Adapter crates enable it as a
//! dev-dependency only; production builds never include it.

// Test-only module: fixtures and assertions panic by design.
#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "Test fixtures and contract assertions deliberately panic on failure"
)]

mod alarms;
pub mod command;
/// Shared context fixtures for every destination.
pub mod context;
mod import;
pub mod sawtooth;
pub mod strategies;

pub use alarms::RecordingAlarms;
pub use import::{InMemoryImportFixture, InMemoryImportLog, LogImportFixture, log_import_contract};

use std::collections::VecDeque;
use std::future::poll_fn;
use std::pin::Pin;
use std::task::{Context, Poll};

use async_trait::async_trait;
use futures_core::Stream;

use crate::chain::{Chain, ChainHead, verify};
use crate::channel::SourceChannel;
use crate::envelope::Envelope;
use crate::error::{LogStoreError, ReadError, SourceError};
use crate::event::SourceEvent;
use crate::gap::DataGap;
use crate::id::{Limit, SeqId};
use crate::log::{EdgeId, LogId, RecordRef};
use crate::ports::{BoxFuture, BoxStream, LogReplay, LogStore, RowReader, Source};
use crate::reading::RawReading;
use crate::record::{CheckId, CheckOutcome, Record};

/// A stream over an iterator; always ready.
pub(crate) struct IterStream<I>(pub(crate) I);

impl<I: Iterator + Unpin> Stream for IterStream<I> {
    type Item = I::Item;

    fn poll_next(mut self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        Poll::Ready(self.0.next())
    }
}

/// Collects a stream into a vector, without needing a stream utility crate.
pub async fn collect<T>(mut stream: BoxStream<'_, T>) -> Vec<T> {
    let mut items = Vec::new();
    while let Some(item) = poll_fn(|cx| stream.as_mut().poll_next(cx)).await {
        items.push(item);
    }
    items
}

/// One scripted event of a [`FakeSource`].
#[derive(Debug, Clone)]
pub enum FakeEvent {
    /// Yield a host lifecycle observation.
    Lifecycle(crate::source_lifecycle::SourceLifecycle),
    /// Yield this reading.
    Reading(RawReading),
    /// Yield this gap.
    Gap(DataGap),
    /// Yield a [`SourceError::Receive`] with this message (retryable).
    Fail(String),
    /// Yield a terminal [`SourceError::Configuration`] with this message: a
    /// failure a human must fix, not something retrying can clear.
    FailTerminal(String),
    /// Wait until the shutdown future completes, as a source waiting for
    /// data does, then close the session. The events after this one stand
    /// for what the source had already received: they are still yielded,
    /// then the stream ends.
    AwaitShutdown,
}

/// A source that replays a script instead of talking to a device.
///
/// Shutdown is observed only at [`FakeEvent::AwaitShutdown`]. A script
/// without one ends on its own, as if the source had ended.
#[derive(Debug, Clone, Default)]
pub struct FakeSource {
    channels: Vec<SourceChannel>,
    events: VecDeque<FakeEvent>,
    connect_error: Option<String>,
    connect_terminal: bool,
    connected: bool,
    closed: bool,
}

impl FakeSource {
    /// A source exposing `channels` that will yield `events` in order, then end.
    pub fn new(channels: Vec<SourceChannel>, events: Vec<FakeEvent>) -> Self {
        Self {
            channels,
            events: events.into(),
            ..Self::default()
        }
    }

    /// Makes `connect` fail with this message (a retryable
    /// [`SourceError::Connect`]).
    pub fn failing_connect(mut self, message: impl Into<String>) -> Self {
        self.connect_error = Some(message.into());
        self
    }

    /// Makes `connect` fail terminally with this message (a
    /// [`SourceError::Configuration`] a human must fix).
    pub fn failing_connect_terminal(mut self, message: impl Into<String>) -> Self {
        self.connect_error = Some(message.into());
        self.connect_terminal = true;
        self
    }

    /// Whether `connect` has succeeded.
    pub fn is_connected(&self) -> bool {
        self.connected
    }

    /// Whether a shutdown closed the session.
    pub fn is_closed(&self) -> bool {
        self.closed
    }
}

/// The stream of one [`FakeSource::run`].
struct FakeRun<'a> {
    events: VecDeque<FakeEvent>,
    shutdown: BoxFuture<'static, ()>,
    closed: &'a mut bool,
}

impl Stream for FakeRun<'_> {
    type Item = Result<SourceEvent, SourceError>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        loop {
            let item = match self.events.front() {
                None => return Poll::Ready(None),
                Some(FakeEvent::AwaitShutdown) => {
                    if !*self.closed {
                        if self.shutdown.as_mut().poll(cx).is_pending() {
                            return Poll::Pending;
                        }
                        *self.closed = true;
                    }
                    self.events.pop_front();
                    continue;
                }
                Some(FakeEvent::Lifecycle(event)) => Ok(SourceEvent::Lifecycle(event.clone())),
                Some(FakeEvent::Reading(reading)) => Ok(SourceEvent::Reading(reading.clone())),
                Some(FakeEvent::Gap(gap)) => Ok(SourceEvent::Gap(gap.clone())),
                Some(FakeEvent::Fail(message)) => Err(SourceError::Receive(message.clone().into())),
                Some(FakeEvent::FailTerminal(message)) => {
                    Err(SourceError::Configuration(message.clone().into()))
                }
            };
            self.events.pop_front();
            return Poll::Ready(Some(item));
        }
    }
}

impl FakeSource {
    /// Discover this fixture's declared channels.
    ///
    /// # Errors
    /// This fixture always returns its declared channels and never returns an error.
    pub async fn browse(&mut self) -> Result<Vec<SourceChannel>, SourceError> {
        Ok(self.channels.clone())
    }
}

#[async_trait]
impl Source for FakeSource {
    async fn connect(&mut self) -> Result<(), SourceError> {
        match &self.connect_error {
            Some(message) if self.connect_terminal => {
                Err(SourceError::Configuration(message.clone().into()))
            }
            Some(message) => Err(SourceError::Connect(message.clone().into())),
            None => {
                self.connected = true;
                Ok(())
            }
        }
    }

    fn run(
        &mut self,
        shutdown: BoxFuture<'static, ()>,
    ) -> BoxStream<'_, Result<SourceEvent, SourceError>> {
        Box::pin(FakeRun {
            events: std::mem::take(&mut self.events),
            shutdown,
            closed: &mut self.closed,
        })
    }
}

/// An in-memory log: implements [`LogStore`] and [`RowReader`] with no I/O.
///
/// "Durable" means "in this vector". Failures can be injected to test
/// all-or-nothing appends.
#[derive(Debug, Clone)]
pub struct InMemoryLogStore {
    envelopes: Vec<Envelope>,
    chain: Chain,
    fail_after: Option<usize>,
}

impl InMemoryLogStore {
    /// An empty log for `log`.
    pub fn new(log: LogId) -> Self {
        Self {
            envelopes: Vec::new(),
            chain: Chain::new(log),
            fail_after: None,
        }
    }

    /// Makes the next `append` fail with a storage error after sealing
    /// `records` records of its batch. The failure fires once.
    pub fn fail_next_append_after(&mut self, records: usize) {
        self.fail_after = Some(records);
    }
}

impl LogReplay for InMemoryLogStore {
    fn log(&self) -> &LogId {
        self.chain.log()
    }

    fn replay(&self, from: SeqId) -> BoxStream<'_, Result<Envelope, LogStoreError>> {
        let start = self.envelopes.partition_point(|e| e.id() < from);
        Box::pin(IterStream(self.envelopes[start..].iter().cloned().map(Ok)))
    }

    fn head(&self) -> Option<ChainHead> {
        self.chain.head()
    }
}

#[async_trait]
impl LogStore for InMemoryLogStore {
    async fn append(&mut self, records: Vec<Record>) -> Result<Vec<Envelope>, LogStoreError> {
        if records.is_empty() {
            return Ok(Vec::new());
        }
        // Seal on a copy of the chain and commit only if the whole batch succeeds.
        let mut chain = self.chain.clone();
        let fail_after = self.fail_after.take();
        let mut sealed = Vec::with_capacity(records.len());
        for (i, record) in records.into_iter().enumerate() {
            if fail_after == Some(i) {
                return Err(LogStoreError::Storage("injected failure".into()));
            }
            sealed.push(chain.append(record)?);
        }
        self.chain = chain;
        self.envelopes.extend(sealed.iter().cloned());
        Ok(sealed)
    }
}

#[async_trait]
impl RowReader for InMemoryLogStore {
    async fn rows_since(
        &self,
        since: Option<SeqId>,
        limit: Limit,
    ) -> Result<Vec<Envelope>, ReadError> {
        let start = since.map_or(0, |since| {
            self.envelopes.partition_point(|e| e.id() <= since)
        });
        Ok(self.envelopes[start..]
            .iter()
            .take(limit.get() as usize)
            .cloned()
            .collect())
    }

    async fn head(&self) -> Result<Option<ChainHead>, ReadError> {
        Ok(self.chain.head())
    }
}

/// What the [`LogStore`] contract suite needs from an implementation under test.
pub trait LogStoreFixture {
    /// The store being tested.
    type Store: LogStore;

    /// Creates an empty store for `log`.
    fn empty(&mut self, log: LogId) -> Self::Store;

    /// Makes the next `append` on `store` fail after `records` records of its
    /// batch have been processed, as a storage failure would (disk full, I/O error).
    fn fail_next_append_after(&mut self, store: &mut Self::Store, records: usize);
}

/// The log used by contract tests and samples: `pbg-salts-edge01/raw`.
///
/// # Panics
/// The supplied store violates the shared log contract or fixture construction fails.
pub fn sample_log() -> LogId {
    LogId::raw(EdgeId::new("pbg-salts-edge01").unwrap())
}

/// A source chain of `len` envelopes sealed in `log`, as an edge would produce.
///
/// # Panics
/// The supplied store violates the shared log contract or fixture construction fails.
pub fn sealed_chain(log: &LogId, len: u64) -> Vec<Envelope> {
    let mut chain = Chain::new(log.clone());
    sample_records(1..len + 1)
        .into_iter()
        .map(|r| chain.append(r).unwrap())
        .collect()
}

/// Distinct records for contract tests: check results whose subject is
/// record `n` of [`sample_log`].
///
/// # Panics
/// The supplied store violates the shared log contract or fixture construction fails.
pub fn sample_records(range: std::ops::Range<u64>) -> Vec<Record> {
    range
        .map(|n| Record::CheckResult {
            subject: RecordRef {
                log: sample_log(),
                seq: SeqId::new(n.max(1)).unwrap(),
            },
            check: CheckId::new(format!("check-{n}")).unwrap(),
            outcome: CheckOutcome::Pass,
        })
        .collect()
}

/// Replays `store` from `from`, panicking on any error.
///
/// # Panics
/// The supplied store violates the shared log contract or fixture construction fails.
pub async fn replay_all<S: LogReplay + ?Sized>(store: &S, from: SeqId) -> Vec<Envelope> {
    collect(store.replay(from))
        .await
        .into_iter()
        .map(|e| e.expect("replay yielded an error"))
        .collect()
}

fn records_of(envelopes: &[Envelope]) -> Vec<Record> {
    envelopes.iter().map(|e| e.record().clone()).collect()
}

/// Runs the behaviour every [`LogStore`] must have. Panics on the first violation.
///
/// Call it from an async test in the adapter crate, with a fixture that builds
/// that adapter.
///
/// # Panics
/// The supplied store violates the shared log contract or fixture construction fails.
pub async fn log_store_contract<F: LogStoreFixture>(mut fixture: F) {
    let log = sample_log();

    // An empty store has no head and replays nothing.
    let store = fixture.empty(log.clone());
    assert_eq!(store.log(), &log, "store must report its log");
    assert_eq!(store.head(), None, "empty store must have no head");
    assert!(replay_all(&store, SeqId::FIRST).await.is_empty());

    // An empty batch is a no-op, on an empty and on a non-empty store.
    let mut store = fixture.empty(log.clone());
    assert!(store.append(Vec::new()).await.unwrap().is_empty());
    assert_eq!(store.head(), None, "empty batch must not create a head");
    store.append(sample_records(1..3)).await.unwrap();
    let head = store.head();
    assert!(store.append(Vec::new()).await.unwrap().is_empty());
    assert_eq!(store.head(), head, "empty batch must not move the head");

    // Appends assign consecutive ids from 1, link them, and keep the records.
    let mut store = fixture.empty(log.clone());
    let first = store.append(sample_records(1..4)).await.unwrap();
    assert_eq!(
        *first[0].prev_hash(),
        log.genesis(),
        "the first envelope must link to the log's genesis"
    );
    let second = store.append(sample_records(4..6)).await.unwrap();
    let ids: Vec<u64> = first.iter().chain(&second).map(|e| e.id().get()).collect();
    assert_eq!(
        ids,
        [1, 2, 3, 4, 5],
        "ids must be consecutive from 1 across batches"
    );
    assert_eq!(store.head(), second.last().map(ChainHead::of));

    // Replay returns everything from `from`, in order, as a valid chain.
    let all = replay_all(&store, SeqId::FIRST).await;
    assert_eq!(all, [first.clone(), second.clone()].concat());
    assert_eq!(records_of(&all), sample_records(1..6));
    assert_eq!(verify(&log, &all).unwrap(), store.head());
    let from_three = replay_all(&store, SeqId::new(3).unwrap()).await;
    assert_eq!(from_three, all[2..]);
    assert!(replay_all(&store, SeqId::new(6).unwrap()).await.is_empty());

    // All or nothing: a batch failing midway stores nothing and leaves the head alone.
    let mut store = fixture.empty(log.clone());
    store.append(sample_records(1..3)).await.unwrap();
    let head = store.head();
    fixture.fail_next_append_after(&mut store, 1);
    let result = store.append(sample_records(3..6)).await;
    assert!(result.is_err(), "injected failure must surface as an error");
    assert_eq!(store.head(), head, "failed batch must not move the head");
    assert_eq!(replay_all(&store, SeqId::FIRST).await.len(), 2);

    // After a failed batch the store continues where it was.
    let next = store.append(sample_records(6..7)).await.unwrap();
    assert_eq!(next[0].id().get(), 3);
    let all = replay_all(&store, SeqId::FIRST).await;
    assert_eq!(verify(&log, &all).unwrap(), store.head());
}

/// Fixture running the contract against [`InMemoryLogStore`].
#[derive(Debug, Default)]
pub struct InMemoryFixture;

impl LogStoreFixture for InMemoryFixture {
    type Store = InMemoryLogStore;

    fn empty(&mut self, log: LogId) -> InMemoryLogStore {
        InMemoryLogStore::new(log)
    }

    fn fail_next_append_after(&mut self, store: &mut InMemoryLogStore, records: usize) {
        store.fail_next_append_after(records);
    }
}
