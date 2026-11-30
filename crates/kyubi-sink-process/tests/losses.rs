//! Values a delivery writes as no value are counted when the destination confirms them (hole 60,
//! piece L): durably beside the position, once per record even when a restart redelivers a batch
//! whose position was never saved, and shown to status as one count and one plain first cause.
#![allow(clippy::unwrap_used)]
use async_trait::async_trait;
use kyubi_adapter_contract::adapter_sink::{
    DeliveryPolicy, KeptInForce, LossStore, LossSummary, Lost, PositionStore,
};
use kyubi_core::{LogId, LogReplay, LogStore, SeqId, testing::InMemoryLogStore};
use kyubi_sink_process::{Delivery, DeliveryFactory, Error, FilePositions, ProcessSink};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

/// What the fake package says each confirmed record lost: one value, with this reason.
struct Target {
    reason: String,
    delivered: Mutex<Vec<u64>>,
    /// Answer the next batch with a failure (nothing confirmed).
    fail_next: AtomicBool,
}
struct Session {
    target: Arc<Target>,
    lost: Option<Lost>,
}
#[async_trait]
impl Delivery for Session {
    async fn deliver(&mut self, envelopes: Vec<Vec<u8>>) -> Result<SeqId, Error> {
        let batch = kyubi_adapter_contract::adapter_sink::decode_chain(&envelopes)
            .map_err(|_| Error::Protocol)?;
        if self.target.fail_next.swap(false, Ordering::SeqCst) {
            return Err(Error::Destination);
        }
        let first = batch.first().ok_or(Error::Protocol)?.id();
        let last = batch.last().ok_or(Error::Protocol)?.id();
        self.target
            .delivered
            .lock()
            .unwrap()
            .extend(batch.iter().map(|e| e.id().get()));
        let mut lost = Lost::one(first, "readable.value", &self.target.reason);
        lost.values = batch.len() as u64;
        self.lost = Some(lost);
        Ok(last)
    }
    fn lost(&mut self) -> Option<Lost> {
        self.lost.take()
    }
    async fn close(&mut self) -> Result<(), Error> {
        Ok(())
    }
}
struct Factory(Arc<Target>);
#[async_trait]
impl DeliveryFactory for Factory {
    async fn open(&self, _: &LogId) -> Result<Box<dyn Delivery>, Error> {
        Ok(Box::new(Session {
            target: self.0.clone(),
            lost: None,
        }))
    }
}

/// A position store whose next save is lost, as a crash between counting and saving loses it.
struct Crashing {
    inner: FilePositions,
    crash: AtomicBool,
}
impl PositionStore for Crashing {
    fn kept_in_force(
        &self,
        destination: &str,
        log: &LogId,
    ) -> Result<Option<KeptInForce>, kyubi_core::AdapterError> {
        self.inner.kept_in_force(destination, log)
    }
    fn keep_in_force(
        &self,
        destination: &str,
        log: &LogId,
        kept: &KeptInForce,
    ) -> Result<(), kyubi_core::AdapterError> {
        self.inner.keep_in_force(destination, log, kept)
    }
    fn load(
        &self,
        destination: &str,
        log: &LogId,
    ) -> Result<Option<SeqId>, kyubi_core::AdapterError> {
        self.inner.load(destination, log)
    }
    fn save(
        &self,
        destination: &str,
        log: &LogId,
        through: SeqId,
    ) -> Result<(), kyubi_core::AdapterError> {
        if self.crash.swap(false, Ordering::SeqCst) {
            return Err("the box lost power before the position was saved".into());
        }
        self.inner.save(destination, log, through)
    }
}

#[derive(Default, Debug)]
struct Shown(Mutex<Vec<LossSummary>>);
impl kyubi_adapter_contract::operations::LinkObserver for Shown {
    fn link(&self, _: kyubi_adapter_contract::operations::LinkState) {}
}
impl kyubi_adapter_contract::operations::PublishObserver for Shown {
    fn lost(&self, summary: &LossSummary) {
        self.0.lock().unwrap().push(summary.clone());
    }
    fn acknowledged(&self, _: std::time::Duration) {}
}

fn sink(
    target: &Arc<Target>,
    dir: &std::path::Path,
    crash: bool,
    shown: &Arc<Shown>,
) -> ProcessSink {
    let policy: DeliveryPolicy = toml::from_str(kyubi_config::installed_sinks::DEFAULTS).unwrap();
    let host = kyubi_config::installed_sinks::destination_host(None, "out").unwrap();
    let positions = Arc::new(Crashing {
        inner: FilePositions::new(dir.to_owned()),
        crash: AtomicBool::new(crash),
    });
    let losses: Arc<dyn LossStore> = Arc::new(FilePositions::new(dir.to_owned()));
    ProcessSink::new(
        "out".into(),
        policy,
        host,
        Arc::new(Factory(target.clone())),
        positions,
    )
    .unwrap()
    .counting_losses(losses)
    .observed(shown.clone())
}

async fn run(
    sink: &mut ProcessSink,
    target: &Arc<Target>,
    log: &mut InMemoryLogStore,
) -> Result<(), Error> {
    let mut session = Factory(target.clone()).open(log.log()).await.unwrap();
    while sink.turn(log, &mut *session).await? {}
    Ok(())
}

#[tokio::test]
async fn a_confirmed_loss_is_counted_once_even_when_a_restart_redelivers_its_batch() {
    let dir = tempfile::tempdir().unwrap();
    let target = Arc::new(Target {
        reason: "a non-finite number written as no value".into(),
        delivered: Mutex::default(),
        fail_next: AtomicBool::new(false),
    });
    let shown = Arc::new(Shown::default());
    let mut log = InMemoryLogStore::new(kyubi_core::testing::sample_log());
    log.append(kyubi_core::testing::sample_records(1..6))
        .await
        .unwrap();
    {
        // Confirmed and counted, then the position save is lost: the box went down.
        let mut first = sink(&target, dir.path(), true, &shown);
        assert!(
            run(&mut first, &target, &mut log).await.is_err(),
            "lost save"
        );
        assert_eq!(first.lost().values, 5);
    }
    assert_eq!(*target.delivered.lock().unwrap(), [1, 2, 3, 4, 5]);
    // More records were sealed meanwhile. The restart redelivers 1..5 (the position never
    // moved), ending its first batch where the count did, so none of them is counted again.
    log.append(kyubi_core::testing::sample_records(6..8))
        .await
        .unwrap();
    let mut restarted = sink(&target, dir.path(), false, &shown);
    run(&mut restarted, &target, &mut log).await.unwrap();
    assert_eq!(
        *target.delivered.lock().unwrap(),
        [1, 2, 3, 4, 5, 1, 2, 3, 4, 5, 6, 7],
        "redelivered at least once"
    );
    let counted = FilePositions::new(dir.path().to_owned())
        .losses("out", log.log())
        .unwrap();
    assert_eq!(counted.values, 7, "each record's loss once");
    assert_eq!(counted.through, Some(SeqId::new(7).unwrap()));
    assert_eq!(
        counted.first_cause.as_deref(),
        Some("record 1, readable.value: a non-finite number written as no value")
    );
    assert_eq!(restarted.lost(), &counted);
    assert_eq!(
        shown.0.lock().unwrap().last(),
        Some(&counted),
        "status is told"
    );
    // Status reads it by name, with no engine running.
    let all = FilePositions::new(dir.path().to_owned())
        .loss_summaries()
        .unwrap();
    assert_eq!(all, vec![("out".to_owned(), counted)]);
}

#[tokio::test]
async fn a_failed_batch_counts_nothing_and_its_retry_counts_once() {
    let dir = tempfile::tempdir().unwrap();
    let target = Arc::new(Target {
        reason: "the text holds NUL, which the target's text cannot".into(),
        delivered: Mutex::default(),
        fail_next: AtomicBool::new(true),
    });
    let shown = Arc::new(Shown::default());
    let mut log = InMemoryLogStore::new(kyubi_core::testing::sample_log());
    log.append(kyubi_core::testing::sample_records(1..6))
        .await
        .unwrap();
    let mut sink = sink(&target, dir.path(), false, &shown);
    assert!(
        run(&mut sink, &target, &mut log).await.is_err(),
        "failed batch"
    );
    assert_eq!(sink.lost().values, 0, "nothing confirmed, nothing counted");
    run(&mut sink, &target, &mut log).await.unwrap();
    assert_eq!(
        sink.lost().values,
        5,
        "each record once, however the retry was cut"
    );
}

#[tokio::test]
async fn a_hostile_loss_reason_reaches_status_as_one_bounded_plain_line() {
    let dir = tempfile::tempdir().unwrap();
    let host = kyubi_config::installed_sinks::destination_host(None, "out").unwrap();
    let bound = host.kept_output_bytes.get();
    let target = Arc::new(Target {
        reason: format!("\u{1b}[31mred\r\nforged: line\0{}", "é".repeat(bound * 4)),
        delivered: Mutex::default(),
        fail_next: AtomicBool::new(false),
    });
    let shown = Arc::new(Shown::default());
    let mut log = InMemoryLogStore::new(kyubi_core::testing::sample_log());
    log.append(kyubi_core::testing::sample_records(1..3))
        .await
        .unwrap();
    let mut sink = sink(&target, dir.path(), false, &shown);
    run(&mut sink, &target, &mut log).await.unwrap();
    let cause = sink.lost().first_cause.clone().unwrap();
    assert!(cause.len() <= bound, "{} > {bound}", cause.len());
    assert!(!cause.chars().any(char::is_control), "{cause:?}");
    assert!(cause.starts_with("record 1, readable.value:"), "{cause}");
    let kept = FilePositions::new(dir.path().to_owned())
        .losses("out", log.log())
        .unwrap();
    assert_eq!(kept.first_cause, Some(cause));
}
