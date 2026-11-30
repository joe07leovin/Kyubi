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
