//! Execution ownership and replay safety, with the actual shared WAL engine.
#![allow(clippy::unwrap_used)]
use kyubi_command::*;
use kyubi_core::command::{CommandRefusal, CommandRequest};
use kyubi_core::command_execution::ExecutionEvent;
use kyubi_core::testing::{InMemoryLogStore, RecordingAlarms, command as f};
use kyubi_core::{ActorId, LogReplay, Record, SeqId, TimestampMs, verify};
use kyubi_wal::{LogMode, Sealing, WalConfig, WalWriter};
use std::sync::Arc;
fn actor() -> ActorId {
    ActorId::new("gateway").unwrap()
}
fn timeout() -> WriteTimeout {
    WriteTimeout::within(50, 30_000).unwrap()
}
fn limits() -> LedgerLimits {
    LedgerLimits::within(20, 10_000).unwrap()
}
async fn begin<L: kyubi_core::LogStore>(
    c: &mut CommandCoordinator<L>,
    id: &str,
) -> (Receipt, Option<NativeWrite>) {
    let req = f::request(id);
    c.submit(req.clone()).await.unwrap();
    c.begin(
        req.id(),
        Some(&f::policy()),
        &f::state(),
        actor(),
        timeout(),
    )
    .await
    .unwrap()
}
#[tokio::test]
async fn acceptance_is_not_confirmation_and_duplicate_does_not_dispatch() {
    let mut c = CommandCoordinator::open(InMemoryLogStore::new(f::log()), limits())
        .await
        .unwrap();
    let (_, op) = begin(&mut c, "one").await;
    assert!(op.is_some());
    let id = f::request("one").id().clone();
    assert!(begin(&mut c, "one").await.1.is_none());
    c.finish(
        &id,
        WriteOutcome::Accepted(NativeStatus::new(0)),
        "accepted",
        actor(),
        TimestampMs::new(f::ISSUED + 30),
    )
    .await
    .unwrap();
    assert_eq!(c.lookup(&id).unwrap().state, CommandState::AwaitingReadback);
    assert_eq!(
        begin(&mut c, "two").await.0.state,
        CommandState::Refused(CommandRefusal::TargetBusy)
    );
    let mut obs = f::observation();
    obs.value = 20_847;
    assert!(
        c.confirm(
            &id,
            obs.clone(),
            actor(),
            TimestampMs::new(f::ISSUED + 40),
            5000
        )
        .await
        .unwrap()
        .is_none()
    );
    obs.record.seq = SeqId::new(13).unwrap();
    obs.at = TimestampMs::new(f::ISSUED + 35);
    let mut bad = obs.clone();
    bad.quality = Some(kyubi_core::QualityClass::Bad);
    assert!(
        c.confirm(&id, bad, actor(), TimestampMs::new(f::ISSUED + 40), 5000)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        c.confirm(&id, obs, actor(), TimestampMs::new(f::ISSUED + 40), 5000)
            .await
            .unwrap()
            .is_some()
    );
    assert_eq!(c.lookup(&id).unwrap().state, CommandState::Confirmed);
    assert!(c.active().is_empty());
    assert!(begin(&mut c, "three").await.1.is_some());
}

#[tokio::test]
async fn orphan_confirmation_remains_replayable_after_a_second_wal_restart() {
    let dir = tempfile::tempdir().unwrap();
    let config = || {
        WalConfig::builder(
            dir.path(),
            f::log(),
            LogMode::Sealing,
            Arc::new(RecordingAlarms::new()),
        )
        .build()
        .unwrap()
    };
    let mut c = CommandCoordinator::open(
        WalWriter::<Sealing>::open(config()).await.unwrap(),
        limits(),
    )
    .await
    .unwrap();
    assert!(begin(&mut c, "one").await.1.is_some());
    let mut premature = f::observation();
    premature.value = f::request("one").value();
    premature.record.seq = premature.record.seq.next().unwrap();
    premature.at = TimestampMs::new(f::ISSUED + 35);
    assert!(
        c.confirm(
            f::request("one").id(),
            premature,
            actor(),
            TimestampMs::new(f::ISSUED + 40),
            5000
        )
        .await
        .unwrap()
        .is_none()
    );
    c.into_store().close().await.unwrap();
    let mut c = CommandCoordinator::open(
        WalWriter::<Sealing>::open(config()).await.unwrap(),
        limits(),
    )
    .await
    .unwrap();
    let id = f::request("one").id().clone();
    assert_eq!(c.lookup(&id).unwrap().state, CommandState::Uncertain);
    assert!(begin(&mut c, "one").await.1.is_none());
    let mut observation = f::observation();
    observation.value = f::request("one").value();
    observation.record.seq = observation.record.seq.next().unwrap();
    observation.at = TimestampMs::new(f::ISSUED + 35);
    assert!(
        c.confirm(
            &id,
            observation,
            actor(),
            TimestampMs::new(f::ISSUED + 40),
            5000
        )
        .await
        .unwrap()
        .is_some()
    );
    c.into_store().close().await.unwrap();
    let c = CommandCoordinator::open(
        WalWriter::<Sealing>::open(config()).await.unwrap(),
        limits(),
    )
    .await
    .unwrap();
    assert_eq!(c.lookup(&id).unwrap().state, CommandState::Confirmed);
    assert!(c.active().is_empty());
    c.into_store().close().await.unwrap();
}
#[tokio::test]
async fn in_flight_claim_survives_real_wal_restart_and_never_reexecutes() {
    let dir = tempfile::tempdir().unwrap();
    let config = || {
        WalConfig::builder(
            dir.path(),
            f::log(),
            LogMode::Sealing,
            Arc::new(RecordingAlarms::new()),
        )
        .build()
        .unwrap()
    };
    let writer = WalWriter::<Sealing>::open(config()).await.unwrap();
    let mut c = CommandCoordinator::open(writer, limits()).await.unwrap();
    assert!(begin(&mut c, "one").await.1.is_some());
    c.into_store().close().await.unwrap();
    let writer = WalWriter::<Sealing>::open(config()).await.unwrap();
    let mut c = CommandCoordinator::open(writer, limits()).await.unwrap();
    assert_eq!(
        c.lookup(f::request("one").id()).unwrap().state,
        CommandState::Uncertain
    );
    assert!(begin(&mut c, "one").await.1.is_none());
    assert_eq!(
        begin(&mut c, "two").await.0.state,
        CommandState::Refused(CommandRefusal::TargetBusy)
    );
    let store = c.into_store();
    let mut stream = store.replay(SeqId::FIRST);
    let mut rows = Vec::new();
    while let Some(row) = std::future::poll_fn(|cx| stream.as_mut().poll_next(cx)).await {
        rows.push(row.unwrap());
    }
    assert_eq!(rows.iter().filter(|r|matches!(r.record(),Record::CommandExecution(e) if matches!(e.event(),ExecutionEvent::Attempt{..}))).count(),1);
    assert!(verify(&f::log(), rows).unwrap().is_some());
    drop(stream);
    store.close().await.unwrap();
}
#[tokio::test]
async fn definite_not_sent_releases_but_uncertain_keeps_ownership() {
    let mut c = CommandCoordinator::open(InMemoryLogStore::new(f::log()), limits())
        .await
        .unwrap();
    begin(&mut c, "one").await;
    c.finish(
        f::request("one").id(),
        WriteOutcome::NotSent(NotSentReason::NotConnected),
        "not connected",
        actor(),
        TimestampMs::new(f::ISSUED + 30),
    )
    .await
    .unwrap();
    assert!(c.active().is_empty());
    begin(&mut c, "two").await;
    c.finish(
        f::request("two").id(),
        WriteOutcome::Uncertain,
        "timeout",
        actor(),
        TimestampMs::new(f::ISSUED + 30),
    )
    .await
    .unwrap();
    assert_eq!(
        begin(&mut c, "three").await.0.state,
        CommandState::Refused(CommandRefusal::TargetBusy)
    );
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_users_have_exactly_one_target_owner() {
    let c = Arc::new(tokio::sync::Mutex::new(
        CommandCoordinator::open(InMemoryLogStore::new(f::log()), limits())
            .await
            .unwrap(),
    ));
    let ready = Arc::new(tokio::sync::Barrier::new(3));
    let mut tasks = Vec::new();
    for id in ["one", "two"] {
        let c = c.clone();
        let ready = ready.clone();
        tasks.push(tokio::spawn(async move {
            ready.wait().await;
            begin(&mut *c.lock().await, id).await
        }));
    }
    ready.wait().await;
    let mut dispatched = 0;
    let mut busy = 0;
    for task in tasks {
        let (r, op) = task.await.unwrap();
        dispatched += usize::from(op.is_some());
        busy += usize::from(r.state == CommandState::Refused(CommandRefusal::TargetBusy));
    }
    assert_eq!((dispatched, busy), (1, 1));
}
#[tokio::test]
async fn independent_targets_do_not_share_a_global_claim() {
    let mut c = CommandCoordinator::open(InMemoryLogStore::new(f::log()), limits())
        .await
        .unwrap();
    begin(&mut c, "one").await;
    let original = f::request("two");
    let mut target = original.target().clone();
    target.device = kyubi_core::DeviceId::new("other-device").unwrap();
    let request = CommandRequest::new(
        original.id().clone(),
        target.clone(),
        original.value(),
        original.context().clone(),
    )
    .unwrap();
    let policy = kyubi_core::command::CommandPolicy::new(
        target.clone(),
        kyubi_core::command::CommandLimits {
            minimum: i16::MIN,
            maximum: i16::MAX,
            max_step: 100,
            max_ttl_ms: 30000,
            max_observation_age_ms: 5000,
        },
        request.context().policy,
        vec![request.context().by.clone()],
        vec![ActorId::new("operator-b").unwrap()],
    )
    .unwrap();
    let mut state = f::state();
    state.observation.as_mut().unwrap().channel = target.id();
    c.submit(request.clone()).await.unwrap();
    assert!(
        c.begin(request.id(), Some(&policy), &state, actor(), timeout())
            .await
            .unwrap()
            .1
            .is_some()
    );
    assert_eq!(c.active().len(), 2);
}
