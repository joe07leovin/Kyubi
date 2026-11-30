//! The host checks an output's mapping contract against its target before every batch: a
//! broken contract pauses only that output, in order, and it resumes from its bookmark.
#![allow(clippy::unwrap_used)]
use async_trait::async_trait;
use kyubi_adapter_contract::adapter_sink::{
    DeliveryPolicy, DescribedField, MappedLine, PositionStore,
};
use kyubi_core::{LogId, LogReplay, LogStore, SeqId, Sink, testing::InMemoryLogStore};
use kyubi_sink_process::{
    ContractCheck, Delivery, DeliveryFactory, Error, FilePositions, ProcessSink,
};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

/// What the fake target holds and what reached it.
#[derive(Default)]
struct Target {
    fields: Mutex<Vec<DescribedField>>,
    delivered: Mutex<Vec<u64>>,
    cited: Mutex<Vec<Option<String>>>,
    lines: Mutex<Vec<Vec<MappedLine>>>,
    /// The target does not answer "describe yourself".
    silent: Mutex<bool>,
    /// The target never answers "describe yourself" at all: the question hangs.
    hangs: Mutex<bool>,
}
struct Session {
    target: Arc<Target>,
    cite: Option<String>,
}
#[async_trait]
impl Delivery for Session {
    async fn deliver(&mut self, envelopes: Vec<Vec<u8>>) -> Result<SeqId, Error> {
        let batch = kyubi_adapter_contract::adapter_sink::decode_chain(&envelopes)
            .map_err(|_| Error::Protocol)?;
        let last = batch.last().ok_or(Error::Protocol)?.id();
        let mut delivered = self.target.delivered.lock().unwrap();
        delivered.extend(batch.iter().map(|e| e.id().get()));
        self.target.cited.lock().unwrap().push(self.cite.clone());
        Ok(last)
    }
    async fn describe(&mut self, only: Vec<String>) -> Result<Option<Vec<DescribedField>>, Error> {
        assert_eq!(
            only,
            vec!["reading".to_owned()],
            "the target is asked only what the contract maps"
        );
        if *self.target.silent.lock().unwrap() {
            return Err(Error::Detail("the target did not answer".into()));
        }
        let hangs = *self.target.hangs.lock().unwrap();
        if hangs {
            std::future::pending::<()>().await;
        }
        Ok(Some(self.target.fields.lock().unwrap().clone()))
    }
    fn cite(&mut self, contract: Option<String>, lines: Vec<MappedLine>) {
        self.target.lines.lock().unwrap().push(lines);
        self.cite = contract;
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
            cite: None,
        }))
    }
}
/// How long the test's silent target is retried before its output pauses.
const PATIENCE: Duration = Duration::from_secs(60);
/// A contract that maps `reading.value`; the target must still have it.
struct Maps(&'static str, u32);
impl ContractCheck for Maps {
    fn cite(&self) -> String {
        format!("{}@{}", self.0, self.1)
    }
    fn lines(&self) -> Vec<MappedLine> {
        let mut lines = vec![MappedLine {
            part: "value".into(),
            field: "reading.value".into(),
            layout_column: false,
        }];
        if self.1 == 2 {
            lines.push(MappedLine {
                part: "kind".into(),
                field: "template.name".into(),
                layout_column: false,
            });
        }
        lines
    }
    fn describe_every(&self) -> Duration {
        // Described before every batch, so the test sees each change at once.
        Duration::ZERO
    }
    fn describe_patience(&self) -> Duration {
        PATIENCE
    }
    fn containers(&self) -> Vec<String> {
        vec!["reading".into()]
    }
    fn check(&self, fields: &[DescribedField]) -> Result<(), String> {
        if fields.iter().any(|f| f.name == "reading.value") {
            Ok(())
        } else {
            Err("contract broken: `reading.value` is gone".into())
        }
    }
}
fn field(name: &str) -> DescribedField {
    DescribedField::target(name, "double precision")
}
fn sink(name: &'static str, target: &Arc<Target>, dir: &std::path::Path) -> ProcessSink {
    let policy: DeliveryPolicy = toml::from_str(kyubi_config::installed_sinks::DEFAULTS).unwrap();
    let host = kyubi_config::installed_sinks::destination_host(None, name).unwrap();
    let positions: Arc<dyn PositionStore> = Arc::new(FilePositions::new(dir.join(name)));
    ProcessSink::new(
        name.into(),
        policy,
        host,
        Arc::new(Factory(target.clone())),
        positions,
    )
    .unwrap()
    .contracted(Arc::new(Maps(name, 2)))
}

#[tokio::test]
async fn a_broken_contract_pauses_only_that_output_and_it_resumes_in_order_from_its_bookmark() {
    let dir = tempfile::tempdir().unwrap();
    let mut log = InMemoryLogStore::new(kyubi_core::testing::sample_log());
    log.append(kyubi_core::testing::sample_records(1..4))
        .await
        .unwrap();
    let (broken, healthy) = (Arc::new(Target::default()), Arc::new(Target::default()));
    for t in [&broken, &healthy] {
        t.fields.lock().unwrap().push(field("reading.value"));
    }
    let (mut a, mut b) = (
        sink("db-a", &broken, dir.path()),
        sink("db-b", &healthy, dir.path()),
    );
    let mut sa = Factory(broken.clone()).open(log.log()).await.unwrap();
    let mut sb = Factory(healthy.clone()).open(log.log()).await.unwrap();
    // Contract matches: delivered, each batch citing the contract.
    assert!(a.turn(&mut log, &mut *sa).await.unwrap());
    assert_eq!(*broken.delivered.lock().unwrap(), [1, 2, 3]);
    assert_eq!(*broken.cited.lock().unwrap(), [Some("db-a@2".to_owned())]);
    // The column is dropped on db-a's target; more records arrive.
    broken.fields.lock().unwrap().clear();
    log.append(kyubi_core::testing::sample_records(4..7))
        .await
        .unwrap();
    let paused = a.turn(&mut log, &mut *sa).await.unwrap_err();
    assert!(
        matches!(&paused, Error::Paused(why) if why == "contract broken: `reading.value` is gone"),
        "{paused}"
    );
    assert_eq!(
        *broken.delivered.lock().unwrap(),
        [1, 2, 3],
        "nothing sent in a wrong shape"
    );
    assert_eq!(
        a.position().map(SeqId::get),
        Some(3),
        "the bookmark does not move"
    );
    // The other output keeps delivering everything.
    while b.turn(&mut log, &mut *sb).await.unwrap() {}
    assert_eq!(*healthy.delivered.lock().unwrap(), [1, 2, 3, 4, 5, 6]);
    // Fixed: db-a resumes from its bookmark, in order, nothing skipped or repeated.
    broken.fields.lock().unwrap().push(field("reading.value"));
    while a.turn(&mut log, &mut *sa).await.unwrap() {}
    assert_eq!(*broken.delivered.lock().unwrap(), [1, 2, 3, 4, 5, 6]);
}

#[tokio::test]
async fn an_output_whose_target_cannot_be_described_is_held_not_sent_unchecked() {
    struct Mute;
    #[async_trait]
    impl Delivery for Mute {
        async fn deliver(&mut self, _: Vec<Vec<u8>>) -> Result<SeqId, Error> {
            panic!("an unchecked shape was sent")
        }
        async fn close(&mut self) -> Result<(), Error> {
            Ok(())
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let mut log = InMemoryLogStore::new(kyubi_core::testing::sample_log());
    log.append(kyubi_core::testing::sample_records(1..3))
        .await
        .unwrap();
    let target = Arc::new(Target::default());
    let mut a = sink("db-c", &target, dir.path());
    let held = a.turn(&mut log, &mut Mute).await.unwrap_err();
    assert!(matches!(held, Error::Paused(why) if why.contains("does not describe its target")));
    assert_eq!(a.position(), None);
}

#[tokio::test]
async fn a_running_package_receives_the_new_revision_without_the_removed_line() {
    let dir = tempfile::tempdir().unwrap();
    let target = Arc::new(Target::default());
    target.fields.lock().unwrap().push(field("reading.value"));
    let revision = Arc::new(Mutex::new(2));
    let published = revision.clone();
    let mut sink =
        sink("output", &target, dir.path()).following_contract(Arc::new(move |current| {
            let check = Maps("output", *published.lock().unwrap());
            Ok((Some(check.cite().as_str()) != current)
                .then(|| Arc::new(check) as Arc<dyn ContractCheck>))
        }));
    let mut log = InMemoryLogStore::new(kyubi_core::testing::sample_log());
    let mut session = Factory(target.clone()).open(log.log()).await.unwrap();
    for version in 2..=3 {
        *revision.lock().unwrap() = version;
        let seq = u64::from(version - 1);
        log.append(kyubi_core::testing::sample_records(seq..seq + 1))
            .await
            .unwrap();
        assert!(sink.turn(&mut log, &mut *session).await.unwrap());
    }
    assert_eq!(
        *target.cited.lock().unwrap(),
        [Some("output@2".into()), Some("output@3".into())]
    );
    let maps = target.lines.lock().unwrap();
    assert!(maps[0].iter().any(|line| line.part == "kind"));
    assert_eq!(
        maps[1],
        [MappedLine {
            part: "value".into(),
            field: "reading.value".into(),
            layout_column: false,
        }]
    );
}

/// A target that does not answer "describe yourself" is retried like a failed delivery (a
/// short blip needs no person); once it has stayed silent for the patience window its output
/// pauses with the reason, and an answer clears it. The clock is the test's own.
#[tokio::test(start_paused = true)]
async fn a_silent_target_is_retried_then_pauses_with_the_reason_and_an_answer_clears_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut log = InMemoryLogStore::new(kyubi_core::testing::sample_log());
    log.append(kyubi_core::testing::sample_records(1..4))
        .await
        .unwrap();
    let target = Arc::new(Target::default());
    target.fields.lock().unwrap().push(field("reading.value"));
    *target.silent.lock().unwrap() = true;
    let mut a = sink("db-s", &target, dir.path());
    let mut session = Factory(target.clone()).open(log.log()).await.unwrap();
    // A blip: an ordinary failure, retried; not a pause, nothing sent.
    let first = a.turn(&mut log, &mut *session).await.unwrap_err();
    assert!(matches!(first, Error::Detail(_)), "{first:?}");
    tokio::time::advance(PATIENCE / 2).await;
    let still = a.turn(&mut log, &mut *session).await.unwrap_err();
    assert!(matches!(still, Error::Detail(_)), "{still:?}");
    // Silent for the whole window: paused, saying why.
    tokio::time::advance(PATIENCE).await;
    let paused = a.turn(&mut log, &mut *session).await.unwrap_err();
    assert!(
        matches!(&paused, Error::Paused(why) if why.starts_with("contract cannot be checked") && why.contains("did not answer")),
        "{paused:?}"
    );
    assert!(target.delivered.lock().unwrap().is_empty());
    // It answers again: delivered, in order, and the window starts afresh.
    *target.silent.lock().unwrap() = false;
    assert!(a.turn(&mut log, &mut *session).await.unwrap());
    assert_eq!(*target.delivered.lock().unwrap(), [1, 2, 3]);
}

/// A field Kyubi's own writer makes (the target cannot describe itself) or the first write
/// creates passes the check, and the host reports it as unchecked: never "takes everything";
/// once the contract is removed, that report is cleared.
#[tokio::test]
async fn self_made_and_created_fields_pass_and_are_reported_as_unchecked() {
    #[derive(Debug, Default)]
    struct Seen(Mutex<Vec<Vec<kyubi_adapter_contract::operations::UncheckedField>>>);
    impl kyubi_adapter_contract::operations::LinkObserver for Seen {
        fn link(&self, _: kyubi_adapter_contract::operations::LinkState) {}
    }
    impl kyubi_adapter_contract::operations::PublishObserver for Seen {
        fn acknowledged(&self, _: Duration) {}
        fn unchecked(&self, fields: &[kyubi_adapter_contract::operations::UncheckedField]) {
            self.0.lock().unwrap().push(fields.to_vec());
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let mut log = InMemoryLogStore::new(kyubi_core::testing::sample_log());
    log.append(kyubi_core::testing::sample_records(1..3))
        .await
        .unwrap();
    let target = Arc::new(Target::default());
    target.fields.lock().unwrap().extend([
        DescribedField::self_made("reading.value"),
        DescribedField::created("reading.unit"),
    ]);
    let seen = Arc::new(Seen::default());
    let gone = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let removed = gone.clone();
    let mut a = sink("db-u", &target, dir.path())
        .observed(seen.clone())
        .following_contract(Arc::new(move |_| {
            if removed.load(std::sync::atomic::Ordering::SeqCst) {
                Err("contract of db-u is missing".into())
            } else {
                Ok(None)
            }
        }));
    let mut session = Factory(target.clone()).open(log.log()).await.unwrap();
    assert!(a.turn(&mut log, &mut *session).await.unwrap());
    assert_eq!(*target.delivered.lock().unwrap(), [1, 2]);
    let reported = seen.0.lock().unwrap().last().cloned().unwrap();
    assert_eq!(
        reported,
        [
            kyubi_adapter_contract::operations::UncheckedField {
                name: "reading.value".into(),
                source: kyubi_adapter_contract::adapter_sink::DescribedSource::SelfMade,
            },
            kyubi_adapter_contract::operations::UncheckedField {
                name: "reading.unit".into(),
                source: kyubi_adapter_contract::adapter_sink::DescribedSource::Created,
            },
        ]
    );
    // The signed contract is removed: delivery holds, and the unchecked list is cleared.
    gone.store(true, std::sync::atomic::Ordering::SeqCst);
    let held = a.turn(&mut log, &mut *session).await.unwrap_err();
    assert!(
        matches!(held, Error::Paused(ref why) if why.contains("missing")),
        "{held:?}"
    );
    assert_eq!(seen.0.lock().unwrap().last().cloned().unwrap(), []);
}

/// A target that never answers "describe yourself" (the question hangs) under the running
/// supervisor ends as a pause with its reason once the patience window has passed: each
/// question is bounded by the delivery deadline and counted towards the window, the session is
/// opened again inside the one task, and the restart budget is never spent. The clock is the
/// test's own.
#[tokio::test(start_paused = true)]
async fn a_target_silent_for_the_patience_window_pauses_with_its_reason_not_by_restarts() {
    #[derive(Debug, Default)]
    struct States(Mutex<Vec<kyubi_adapter_contract::operations::DestinationState>>);
    impl kyubi_adapter_contract::operations::LinkObserver for States {
        fn link(&self, _: kyubi_adapter_contract::operations::LinkState) {}
    }
    impl kyubi_adapter_contract::operations::PublishObserver for States {
        fn acknowledged(&self, _: Duration) {}
        fn state(&self, state: &kyubi_adapter_contract::operations::DestinationState) {
            self.0.lock().unwrap().push(state.clone());
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let mut log = InMemoryLogStore::new(kyubi_core::testing::sample_log());
    log.append(kyubi_core::testing::sample_records(1..4))
        .await
        .unwrap();
    let target = Arc::new(Target::default());
    target.fields.lock().unwrap().push(field("reading.value"));
    *target.hangs.lock().unwrap() = true;
    let mut host = kyubi_config::installed_sinks::destination_host(None, "db-h").unwrap();
    host.restarts_per_hour = 1.try_into().unwrap();
    let states = Arc::new(States::default());
    let (stop, stopped) = tokio::sync::watch::channel(false);
    let shutdown = move || -> kyubi_core::BoxFuture<'static, ()> {
        let mut stopped = stopped.clone();
        Box::pin(async move {
            let _ = stopped.wait_for(|stop| *stop).await;
        })
    };
    let mut supervisor =
        kyubi_sink_process::Supervisor::new("db-h".into(), log.log().clone(), host.clone());
    let (started_target, started_states, path) =
        (target.clone(), states.clone(), dir.path().to_owned());
    let start = move || Ok(sink("db-h", &started_target, &path).observed(started_states.clone()));
    let paused = |states: &States| {
        states.0.lock().unwrap().iter().any(|state| {
            matches!(state, kyubi_adapter_contract::operations::DestinationState::Waiting { cause, .. }
                if cause.starts_with("contract cannot be checked: the target has not described itself"))
        })
    };
    let watch = async {
        let started = tokio::time::Instant::now();
        while !paused(&states) && started.elapsed() < PATIENCE * 20 {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        stop.send(true).unwrap();
    };
    let (_, ()) = tokio::join!(supervisor.run(start, &mut log, shutdown), watch);
    assert!(
        paused(&states),
        "never paused with its reason: {:?}",
        states.0.lock().unwrap()
    );
    assert_eq!(supervisor.starts(), 1, "the restart budget is not spent");
    assert!(
        target.delivered.lock().unwrap().is_empty(),
        "nothing sent unchecked"
    );
    assert!(
        !states.0.lock().unwrap().iter().any(|state| matches!(
            state,
            kyubi_adapter_contract::operations::DestinationState::Stopped { .. }
        )),
        "not stopped for a person"
    );
}
