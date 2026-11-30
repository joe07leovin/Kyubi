//! A destination that resumes mid-log (a restart, a new session) is handed the record in force
//! where it resumes: the newest context set sealed before its next record, read from the sealed
//! log, so the package writes from there as it would have in one pass (hole 60, F3).
#![allow(clippy::unwrap_used)]
use async_trait::async_trait;
use kyubi_adapter_contract::adapter_sink::{DeliveryPolicy, PositionStore};
use kyubi_context_contract::context_rows::Snapshot;
use kyubi_core::{
    Kind, LogId, LogReplay, LogStore, Record, RecordKind, SeqId, testing::InMemoryLogStore,
};
use kyubi_sink_process::{Delivery, DeliveryFactory, Error, FilePositions, ProcessSink};
use std::sync::{Arc, Mutex};

/// What reached the fake package: the records delivered and each record in force it was
/// handed, by position, in order.
#[derive(Default)]
struct Target {
    delivered: Mutex<Vec<u64>>,
    resumed: Mutex<Vec<u64>>,
}
struct Session(Arc<Target>);
#[async_trait]
impl Delivery for Session {
    async fn deliver(&mut self, envelopes: Vec<Vec<u8>>) -> Result<SeqId, Error> {
        let batch = kyubi_adapter_contract::adapter_sink::decode_chain(&envelopes)
            .map_err(|_| Error::Protocol)?;
        let last = batch.last().ok_or(Error::Protocol)?.id();
        self.0
            .delivered
            .lock()
            .unwrap()
            .extend(batch.iter().map(|e| e.id().get()));
        Ok(last)
    }
    fn resume(&mut self, in_force: Vec<u8>) {
        let record = kyubi_adapter_contract::adapter_sink::decode_in_force(&in_force).unwrap();
        assert!(
            Snapshot::is(&record.kind()),
            "only a record in force is handed"
        );
        self.0.resumed.lock().unwrap().push(record.id().get());
    }
    async fn close(&mut self) -> Result<(), Error> {
        Ok(())
    }
}
/// The factory says which kinds stay in force from their owners, as the host does.
struct Factory(Arc<Target>);
#[async_trait]
impl DeliveryFactory for Factory {
    async fn open(&self, _: &LogId) -> Result<Box<dyn Delivery>, Error> {
        Ok(Box::new(Session(self.0.clone())))
    }
    fn in_force(&self, kind: &Kind) -> bool {
        let owner = kyubi_core::kinds::owner::<Snapshot>();
        owner.owns(kind) && owner.in_force()
    }
}

fn sink(target: &Arc<Target>, dir: &std::path::Path) -> ProcessSink {
    let policy: DeliveryPolicy = toml::from_str(kyubi_config::installed_sinks::DEFAULTS).unwrap();
    let host = kyubi_config::installed_sinks::destination_host(None, "out").unwrap();
    let positions: Arc<dyn PositionStore> = Arc::new(FilePositions::new(dir.join("out")));
    ProcessSink::new(
        "out".into(),
        policy,
        host,
        Arc::new(Factory(target.clone())),
        positions,
    )
    .unwrap()
}

/// The context sets of the shared evidence fixture, as records to seal.
fn contexts() -> Vec<Record> {
    kyubi_context_contract::testing::evidence()
        .iter()
        .filter(|e| Snapshot::is(&e.record().kind()))
        .map(|e| e.record().clone())
        .collect()
}

#[tokio::test]
async fn a_restart_is_handed_the_context_in_force_where_it_resumes() {
    let dir = tempfile::tempdir().unwrap();
    let contexts = contexts();
    assert!(!contexts.is_empty());
    let mut log = InMemoryLogStore::new(kyubi_core::testing::sample_log());
    // 1-2 checks, 3 a context set, 4-5 checks.
    log.append(kyubi_core::testing::sample_records(1..3))
        .await
        .unwrap();
    log.append(vec![contexts[0].clone()]).await.unwrap();
    log.append(kyubi_core::testing::sample_records(3..5))
        .await
        .unwrap();
    let target = Arc::new(Target::default());
    {
        let mut first = sink(&target, dir.path());
        let mut session = Factory(target.clone()).open(log.log()).await.unwrap();
        while first.turn(&mut log, &mut *session).await.unwrap() {}
    }
    assert_eq!(*target.delivered.lock().unwrap(), [1, 2, 3, 4, 5]);
    assert!(
        target.resumed.lock().unwrap().is_empty(),
        "from the log's start nothing is in force before it"
    );
    // Restarted (a new destination over the same bookmark), with more records sealed meanwhile:
    // its first batch is preceded by the context set sealed at 3, read from the log.
    log.append(kyubi_core::testing::sample_records(5..7))
        .await
        .unwrap();
    let mut restarted = sink(&target, dir.path());
    let mut session = Factory(target.clone()).open(log.log()).await.unwrap();
    while restarted.turn(&mut log, &mut *session).await.unwrap() {}
    assert_eq!(*target.delivered.lock().unwrap(), [1, 2, 3, 4, 5, 6, 7]);
    assert_eq!(
        *target.resumed.lock().unwrap(),
        [3],
        "handed once, before its first batch"
    );
    // A newer context set confirmed by this destination is what a new session gets, with no
    // second read of the log; the session it already had is not handed it again.
    log.append(vec![contexts[contexts.len() - 1].clone()])
        .await
        .unwrap();
    log.append(kyubi_core::testing::sample_records(7..8))
        .await
        .unwrap();
    while restarted.turn(&mut log, &mut *session).await.unwrap() {}
    assert_eq!(*target.resumed.lock().unwrap(), [3]);
    log.append(kyubi_core::testing::sample_records(8..9))
        .await
        .unwrap();
    let mut reopened = Factory(target.clone()).open(log.log()).await.unwrap();
    // As the run loop does on every open.
    restarted.reopened();
    while restarted.turn(&mut log, &mut *reopened).await.unwrap() {}
    assert_eq!(*target.resumed.lock().unwrap(), [3, 8]);
    assert_eq!(target.delivered.lock().unwrap().last(), Some(&10));
}

/// The log as the sink reads it, counting each record read.
struct Counted {
    inner: InMemoryLogStore,
    read: Arc<std::sync::atomic::AtomicUsize>,
}
impl LogReplay for Counted {
    fn log(&self) -> &LogId {
        self.inner.log()
    }
    fn replay(
        &self,
        from: SeqId,
    ) -> futures_util::stream::BoxStream<'_, Result<kyubi_core::Envelope, kyubi_core::LogStoreError>>
    {
        use futures_util::StreamExt as _;
        let read = self.read.clone();
        self.inner
            .replay(from)
            .inspect(move |_| {
                read.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            })
            .boxed()
    }
    fn head(&self) -> Option<kyubi_core::ChainHead> {
        self.inner.head()
    }
}

/// A package that refuses one record once (set aside, delivery moves past it).
struct Refusing(Arc<Target>, Arc<Mutex<Option<u64>>>);
#[async_trait]
impl Delivery for Refusing {
    async fn deliver(&mut self, envelopes: Vec<Vec<u8>>) -> Result<SeqId, Error> {
        let batch = kyubi_adapter_contract::adapter_sink::decode_chain(&envelopes)
            .map_err(|_| Error::Protocol)?;
        let refuse = *self.1.lock().unwrap();
        if let Some(at) = refuse.filter(|at| batch.iter().any(|e| e.id().get() == *at)) {
            self.1.lock().unwrap().take();
            self.0.delivered.lock().unwrap().extend(
                batch
                    .iter()
                    .map(|e| e.id().get())
                    .take_while(|id| *id < at),
            );
            return Err(Error::Refused {
                at: SeqId::new(at).unwrap(),
                reason: "fixture refuses it".into(),
            });
        }
        Session(self.0.clone()).deliver(envelopes).await
    }
    fn resume(&mut self, in_force: Vec<u8>) {
        Session(self.0.clone()).resume(in_force);
    }
    async fn close(&mut self) -> Result<(), Error> {
        Ok(())
    }
}

/// Resuming costs no read of the log before where it resumes, however long the log: the record
/// in force is kept with the checkpoint (a new session, a restart), a refused record never
/// clears it, and only a checkpoint a person moved reads the log for it, once.
#[tokio::test]
async fn resuming_reads_only_what_it_delivers_whatever_the_log_length() {
    use std::sync::atomic::Ordering;
    let dir = tempfile::tempdir().unwrap();
    let contexts = contexts();
    let read = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let mut log = Counted {
        inner: InMemoryLogStore::new(kyubi_core::testing::sample_log()),
        read: read.clone(),
    };
    // 1-2 checks, 3 a context set, then a long run of checks.
    const LONG: u64 = 500;
    log.inner
        .append(kyubi_core::testing::sample_records(1..3))
        .await
        .unwrap();
    log.inner.append(vec![contexts[0].clone()]).await.unwrap();
    log.inner
        .append(kyubi_core::testing::sample_records(3..LONG))
        .await
        .unwrap();
    let head = log.inner.head().unwrap().id().get();
    let target = Arc::new(Target::default());
    let refuse = Arc::new(Mutex::new(Some(5)));
    let store = Arc::new(FilePositions::new(dir.path().join("out")));
    let aside = |sink: ProcessSink| {
        sink.setting_aside(
            store.clone(),
            kyubi_adapter_contract::adapter_sink::SetAsidePolicy {
                refusals_in_row: 3.try_into().unwrap(),
                store_bytes: (1u64 << 20).try_into().unwrap(),
            },
        )
    };
    let mut first = aside(sink(&target, dir.path()));
    let mut session = Refusing(target.clone(), refuse.clone());
    while first.turn(&mut log, &mut session).await.unwrap() {}
    assert!(refuse.lock().unwrap().is_none(), "record 5 was refused");
    assert_eq!(target.delivered.lock().unwrap().last(), Some(&head));
    // A new session after the refusal: handed the context set, reading only the new record.
    log.inner
        .append(kyubi_core::testing::sample_records(LONG..LONG + 1))
        .await
        .unwrap();
    read.store(0, Ordering::SeqCst);
    let mut reopened = Factory(target.clone()).open(log.log()).await.unwrap();
    first.reopened();
    while first.turn(&mut log, &mut *reopened).await.unwrap() {}
    assert_eq!(*target.resumed.lock().unwrap(), [3]);
    assert_eq!(read.load(Ordering::SeqCst), 1, "only the record delivered");
    // A restart: the same, from what is kept with the checkpoint.
    log.inner
        .append(kyubi_core::testing::sample_records(LONG + 1..LONG + 2))
        .await
        .unwrap();
    read.store(0, Ordering::SeqCst);
    let mut restarted = aside(sink(&target, dir.path()));
    let mut session = Factory(target.clone()).open(log.log()).await.unwrap();
    while restarted.turn(&mut log, &mut *session).await.unwrap() {}
    assert_eq!(*target.resumed.lock().unwrap(), [3, 3]);
    assert_eq!(read.load(Ordering::SeqCst), 1, "only the record delivered");
    // A person moves the checkpoint: the log is read for the record in force once, then kept.
    let at = log.inner.head().unwrap().id();
    store.set("out", log.log(), Some(at)).unwrap();
    for n in 0..2u64 {
        log.inner
            .append(kyubi_core::testing::sample_records(
                LONG + 2 + n..LONG + 3 + n,
            ))
            .await
            .unwrap();
        read.store(0, Ordering::SeqCst);
        let mut restarted = aside(sink(&target, dir.path()));
        let mut session = Factory(target.clone()).open(log.log()).await.unwrap();
        while restarted.turn(&mut log, &mut *session).await.unwrap() {}
        // Once: every record up to where it resumes (and the one there), then the one delivered.
        let expected = if n == 0 { at.get() as usize + 2 } else { 1 };
        assert_eq!(read.load(Ordering::SeqCst), expected, "restart {n}");
    }
    assert_eq!(*target.resumed.lock().unwrap(), [3, 3, 3, 3]);
}
