//! Execution ownership and replay safety, with the actual shared WAL engine.
#![allow(clippy::unwrap_used)]
use kyubi_command::*;
use kyubi_command_contract::command::{CommandRefusal, CommandRequest};
use kyubi_command_contract::command_execution::{CommandState, ExecutionEvent};
use kyubi_command_contract::testing as f;
use kyubi_command_contract::write::*;
use kyubi_core::testing::{InMemoryLogStore, RecordingAlarms};
use kyubi_core::{ActorId, LogReplay, SeqId, TimestampMs, verify};
use kyubi_wal::{LogMode, Sealing, WalConfig, WalWriter};
use std::sync::Arc;
fn actor() -> ActorId {
    ActorId::new("gateway").unwrap()
}
fn timeout() -> WriteTimeout {
    WriteTimeout::from_millis(50).unwrap()
}
fn limits() -> LedgerLimits {
    LedgerLimits::new(20).unwrap()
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
        .plaintext("test fixture")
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
        .plaintext("test fixture")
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
    assert_eq!(
        rows.iter()
            .filter(|r| r
                .record()
                .open::<kyubi_command_contract::command_execution::CommandExecutionRecord>()
                .is_some_and(
                    |e| e.is_ok_and(|e| matches!(e.event(), ExecutionEvent::Attempt { .. }))
                ))
            .count(),
        1
    );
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
    let policy = kyubi_command_contract::command::CommandPolicy::new(
        target.clone(),
        kyubi_command_contract::command::CommandLimits {
            minimum: f64::from(i16::MIN),
            maximum: f64::from(i16::MAX),
            max_step: 100.0,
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

#[tokio::test]
async fn uncertain_timeout_releases_once_but_retains_identity_across_replay() {
    let mut c = CommandCoordinator::open(InMemoryLogStore::new(f::log()), limits())
        .await
        .unwrap();
    let (_, op) = begin(&mut c, "unclear").await;
    assert!(op.is_some());
    let id = f::request("unclear").id().clone();
    let at = c.active()[0].2;
    c.finish(&id, WriteOutcome::Uncertain, "reply lost", actor(), at)
        .await
        .unwrap();
    let timeout = std::num::NonZeroU64::new(100).unwrap();
    assert!(
        c.release_uncertain(TimestampMs::new(at.get() + 99), timeout, actor())
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(c.active().len(), 1);
    // Restart in the middle of uncertainty must preserve the original deadline.
    let mut c = CommandCoordinator::open(c.into_store(), limits())
        .await
        .unwrap();
    let released = c
        .release_uncertain(TimestampMs::new(at.get() + 100), timeout, actor())
        .await
        .unwrap();
    assert_eq!(released.len(), 1);
    assert_eq!(released[0].state, CommandState::Uncertain);
    assert!(c.active().is_empty());
    assert!(
        c.release_uncertain(TimestampMs::new(at.get() + 1000), timeout, actor())
            .await
            .unwrap()
            .is_empty()
    );
    assert!(begin(&mut c, "unclear").await.1.is_none());
    assert!(begin(&mut c, "another").await.1.is_some());
    let store = c.into_store();
    let mut stream = store.replay(SeqId::FIRST);
    let mut rows = Vec::new();
    while let Some(row) = std::future::poll_fn(|cx| stream.as_mut().poll_next(cx)).await {
        rows.push(row);
    }
    let manual: Vec<_> = rows
        .iter()
        .filter_map(|r| {
            let e = r
                .as_ref()
                .unwrap()
                .record()
                .open::<kyubi_command_contract::command_execution::CommandExecutionRecord>()?;
            let e = e.unwrap();
            matches!(e.event(), ExecutionEvent::ManualCheckRequired { .. }).then_some(e)
        })
        .collect();
    assert_eq!(manual.len(), 1);
    assert!(
        manual[0]
            .to_string()
            .contains("a person must check the machine")
    );
}

#[tokio::test]
async fn released_uncertainty_does_not_reclaim_the_target_on_restart_or_late_confirmation() {
    let mut c = CommandCoordinator::open(InMemoryLogStore::new(f::log()), limits())
        .await
        .unwrap();
    begin(&mut c, "unclear").await;
    let id = f::request("unclear").id().clone();
    let at = c.active()[0].2;
    c.finish(&id, WriteOutcome::Uncertain, "reply lost", actor(), at)
        .await
        .unwrap();
    c.release_uncertain(
        TimestampMs::new(at.get() + 100),
        std::num::NonZeroU64::new(100).unwrap(),
        actor(),
    )
    .await
    .unwrap();
    let mut c = CommandCoordinator::open(c.into_store(), limits())
        .await
        .unwrap();
    assert!(c.active().is_empty());
    assert_eq!(c.lookup(&id).unwrap().state, CommandState::Uncertain);
    let mut obs = f::observation();
    obs.value = f::request("unclear").value();
    obs.record.seq = SeqId::new(obs.record.seq.get() + 1).unwrap();
    obs.at = TimestampMs::new(at.get() + 110);
    assert!(
        c.confirm(&id, obs, actor(), TimestampMs::new(at.get() + 110), 1000)
            .await
            .unwrap()
            .is_none()
    );
    assert!(begin(&mut c, "unclear").await.1.is_none());
    assert!(begin(&mut c, "next").await.1.is_some());
}

#[tokio::test]
async fn awaiting_readback_timeout_frees_target_and_late_outcomes_cannot_extend_or_resend() {
    let mut c = CommandCoordinator::open(InMemoryLogStore::new(f::log()), limits())
        .await
        .unwrap();
    begin(&mut c, "no-readback").await;
    let at = c.active()[0].2;
    let id = f::request("no-readback").id().clone();
    c.finish(
        &id,
        WriteOutcome::Accepted(NativeStatus::new(0)),
        "accepted",
        actor(),
        TimestampMs::new(at.get() + 50),
    )
    .await
    .unwrap();
    let timeout = std::num::NonZeroU64::new(100).unwrap();
    assert!(
        c.release_uncertain(TimestampMs::new(at.get() + 99), timeout, actor())
            .await
            .unwrap()
            .is_empty()
    );
    let mut c = CommandCoordinator::open(c.into_store(), limits())
        .await
        .unwrap();
    let released = c
        .release_uncertain(TimestampMs::new(at.get() + 100), timeout, actor())
        .await
        .unwrap();
    assert_eq!(released.len(), 1);
    assert_eq!(released[0].state, CommandState::Uncertain);
    assert!(c.active().is_empty());
    assert!(
        c.finish(
            &id,
            WriteOutcome::Accepted(NativeStatus::new(0)),
            "late",
            actor(),
            TimestampMs::new(at.get() + 101)
        )
        .await
        .unwrap()
        .duplicate
    );
    assert!(begin(&mut c, "no-readback").await.1.is_none());
    assert!(begin(&mut c, "fresh").await.1.is_some());
}

#[tokio::test]
async fn orphaned_attempt_release_after_replay_preserves_the_original_timeout() {
    let mut c = CommandCoordinator::open(InMemoryLogStore::new(f::log()), limits())
        .await
        .unwrap();
    assert!(begin(&mut c, "orphan").await.1.is_some());
    let at = c.active()[0].2;
    let mut c = CommandCoordinator::open(c.into_store(), limits())
        .await
        .unwrap();
    assert_eq!(c.active()[0].1, CommandState::Uncertain);
    let timeout = std::num::NonZeroU64::new(100).unwrap();
    assert!(
        c.release_uncertain(TimestampMs::new(at.get() + 99), timeout, actor())
            .await
            .unwrap()
            .is_empty()
    );
    assert!(begin(&mut c, "orphan").await.1.is_none());
    assert_eq!(
        c.release_uncertain(TimestampMs::new(at.get() + 100), timeout, actor())
            .await
            .unwrap()
            .len(),
        1
    );
    let mut c = CommandCoordinator::open(c.into_store(), limits())
        .await
        .unwrap();
    assert!(c.active().is_empty());
    assert!(begin(&mut c, "orphan").await.1.is_none());
    assert!(begin(&mut c, "fresh").await.1.is_some());
}

#[tokio::test]
async fn failed_release_append_keeps_the_target_claimed_and_stops_dispatch() {
    let mut c = CommandCoordinator::open(InMemoryLogStore::new(f::log()), limits())
        .await
        .unwrap();
    begin(&mut c, "unclear").await;
    let at = c.active()[0].2;
    let id = f::request("unclear").id().clone();
    c.finish(&id, WriteOutcome::Uncertain, "lost reply", actor(), at)
        .await
        .unwrap();
    let mut store = c.into_store();
    store.fail_next_append_after(0);
    let mut c = CommandCoordinator::open(store, limits()).await.unwrap();
    assert!(
        c.release_uncertain(
            TimestampMs::new(at.get() + 100),
            std::num::NonZeroU64::new(100).unwrap(),
            actor()
        )
        .await
        .is_err()
    );
    assert_eq!(c.active().len(), 1);
    assert_eq!(c.lookup(&id).unwrap().state, CommandState::Uncertain);
    assert!(matches!(
        c.submit(f::request("fresh")).await,
        Err(CoordinatorError::Stopped)
    ));
}

#[tokio::test]
async fn timed_release_survives_real_wal_restart_without_redispatch() {
    let dir = tempfile::tempdir().unwrap();
    let config = || {
        WalConfig::builder(
            dir.path(),
            f::log(),
            LogMode::Sealing,
            Arc::new(RecordingAlarms::new()),
        )
        .plaintext("test fixture")
        .build()
        .unwrap()
    };
    let mut c = CommandCoordinator::open(
        WalWriter::<Sealing>::open(config()).await.unwrap(),
        limits(),
    )
    .await
    .unwrap();
    assert!(begin(&mut c, "orphan").await.1.is_some());
    let at = c.active()[0].2;
    c.into_store().close().await.unwrap();
    let mut c = CommandCoordinator::open(
        WalWriter::<Sealing>::open(config()).await.unwrap(),
        limits(),
    )
    .await
    .unwrap();
    assert_eq!(
        c.release_uncertain(
            TimestampMs::new(at.get() + 100),
            std::num::NonZeroU64::new(100).unwrap(),
            actor()
        )
        .await
        .unwrap()
        .len(),
        1
    );
    c.into_store().close().await.unwrap();
    let mut c = CommandCoordinator::open(
        WalWriter::<Sealing>::open(config()).await.unwrap(),
        limits(),
    )
    .await
    .unwrap();
    assert!(c.active().is_empty());
    assert!(begin(&mut c, "orphan").await.1.is_none());
    assert!(begin(&mut c, "fresh").await.1.is_some());
    c.into_store().close().await.unwrap();
}

// Invoked by the owned-process crash test, not a second dispatch/retry harness.
#[tokio::test]
async fn uncertainty_child() {
    use std::io::Write as _;
    let Some(dir) = std::env::var_os("KYUBI_UNCERTAINTY_CHILD_DIR") else {
        return;
    };
    let config = WalConfig::builder(
        &dir,
        f::log(),
        LogMode::Sealing,
        Arc::new(RecordingAlarms::new()),
    )
    .plaintext("test fixture")
    .build()
    .unwrap();
    let writer = match WalWriter::<Sealing>::open(config).await {
        Ok(writer) => writer,
        Err(error) => {
            println!("WAL_REFUSED {error:?}");
            std::io::stdout().flush().unwrap();
            return;
        }
    };
    let mut c = CommandCoordinator::open(writer, limits()).await.unwrap();
    assert!(begin(&mut c, "orphan").await.1.is_some());
    // Stand-in for exactly one device dispatch, after its durable execution intent.
    std::fs::write(std::path::Path::new(&dir).join("dispatches"), "1").unwrap();
    if std::env::var_os("KYUBI_UNCERTAINTY_CHILD_ACCEPTED").is_some() {
        c.finish(
            f::request("orphan").id(),
            WriteOutcome::Accepted(NativeStatus::new(0)),
            "accepted",
            actor(),
            c.active()[0].2,
        )
        .await
        .unwrap();
    }
    println!("INTENT_SEALED");
    std::io::stdout().flush().unwrap();
    std::future::pending::<()>().await;
}

#[tokio::test]
async fn kill_and_restart_mid_write_does_not_resend_and_releases_only_after_timeout() {
    use kyubi_process::{Admission, ManagedChild, ProcessSpec};
    use tokio::io::AsyncBufReadExt;
    for accepted in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let mut environment = std::collections::BTreeMap::from([(
            "KYUBI_UNCERTAINTY_CHILD_DIR".into(),
            dir.path().as_os_str().to_owned(),
        )]);
        if accepted {
            environment.insert("KYUBI_UNCERTAINTY_CHILD_ACCEPTED".into(), "1".into());
        }
        let spec = ProcessSpec {
            executable: std::env::current_exe().unwrap(),
            arguments: vec![
                "--exact".into(),
                own_test!("uncertainty_child").into(),
                "--nocapture".into(),
                "--test-threads=1".into(),
            ],
            environment,
            checked: Vec::new(),
        };
        let admission = Admission::new(std::num::NonZeroUsize::MIN).unwrap();
        let mut child = ManagedChild::spawn(&spec, admission.acquire().unwrap()).unwrap();
        let stdout = child.get().unwrap().stdout.take().unwrap();
        let mut lines = tokio::io::BufReader::new(stdout).lines();
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            loop {
                let line = lines
                    .next_line()
                    .await
                    .unwrap()
                    .expect("child exited before sealing intent");
                assert!(!line.contains("WAL_REFUSED"), "{line}");
                if line.ends_with("INTENT_SEALED") {
                    break;
                }
            }
        })
        .await
        .unwrap();
        child.get().unwrap().kill().await.unwrap(); // Actual SIGKILL/TerminateProcess, not Close.
        let config = || {
            WalConfig::builder(
                dir.path(),
                f::log(),
                LogMode::Sealing,
                Arc::new(RecordingAlarms::new()),
            )
            .plaintext("test fixture")
            .build()
            .unwrap()
        };
        let mut c = CommandCoordinator::open(
            WalWriter::<Sealing>::open(config()).await.unwrap(),
            limits(),
        )
        .await
        .unwrap();
        let at = c.active()[0].2;
        let timeout = std::num::NonZeroU64::new(100).unwrap();
        assert!(
            c.release_uncertain(TimestampMs::new(at.get() + 99), timeout, actor())
                .await
                .unwrap()
                .is_empty()
        );
        assert!(begin(&mut c, "orphan").await.1.is_none());
        assert_eq!(
            c.release_uncertain(TimestampMs::new(at.get() + 100), timeout, actor())
                .await
                .unwrap()
                .len(),
            1
        );
        assert!(c.active().is_empty());
        assert_eq!(
            c.lookup(f::request("orphan").id()).unwrap().state,
            CommandState::Uncertain
        );
        c.into_store().close().await.unwrap();
        let mut c = CommandCoordinator::open(
            WalWriter::<Sealing>::open(config()).await.unwrap(),
            limits(),
        )
        .await
        .unwrap();
        assert!(c.active().is_empty());
        assert!(begin(&mut c, "orphan").await.1.is_none());
        assert_eq!(
            std::fs::read_to_string(dir.path().join("dispatches")).unwrap(),
            "1"
        );
        assert!(begin(&mut c, "fresh").await.1.is_some());
        c.into_store().close().await.unwrap();
    }
}

#[tokio::test]
async fn a_rounded_read_back_confirms_within_the_one_tolerance_and_replays_the_same() {
    let mut c = CommandCoordinator::open(InMemoryLogStore::new(f::log()), limits())
        .await
        .unwrap();
    let (_, op) = begin(&mut c, "one").await;
    let op = op.unwrap();
    let id = op.id().clone();
    c.finish(
        &id,
        WriteOutcome::Accepted(NativeStatus::new(0)),
        "accepted",
        actor(),
        TimestampMs::new(f::ISSUED + 30),
    )
    .await
    .unwrap();
    assert_eq!(
        c.last_written().get(&op.target().id()),
        Some(&None),
        "on its way: Kyubi's value is not known yet"
    );
    // The device kept one count less than it was sent.
    let mut obs = f::observation();
    obs.value = op.value() - 1;
    obs.record.seq = SeqId::new(13).unwrap();
    obs.at = TimestampMs::new(f::ISSUED + 35);
    let now = TimestampMs::new(f::ISSUED + 40);
    assert!(
        c.confirm(&id, obs.clone(), actor(), now, 5000)
            .await
            .unwrap()
            .is_none(),
        "an exact read-back is not a rounded one"
    );
    assert!(
        c.confirm_within(&id, obs.clone(), actor(), now, 5000, 0.5)
            .await
            .unwrap()
            .is_none(),
        "outside the tolerance"
    );
    assert!(
        c.confirm_within(&id, obs, actor(), now, 5000, 1.0)
            .await
            .unwrap()
            .is_some()
    );
    assert_eq!(c.lookup(&id).unwrap().state, CommandState::Confirmed);
    assert_eq!(
        c.last_written().get(&op.target().id()),
        Some(&Some(op.value()))
    );
    // The tolerance is sealed with the confirmation: replay checks the same rule.
    let store = c.into_store();
    let rows: Vec<_> = {
        let mut replay = store.replay(SeqId::FIRST);
        let mut rows = Vec::new();
        while let Some(row) = std::future::poll_fn(|cx| replay.as_mut().poll_next(cx)).await {
            rows.push(row.unwrap());
        }
        rows
    };
    assert!(rows.iter().any(|row| matches!(
        row.open::<kyubi_command_contract::command_execution::CommandExecutionRecord>(),
        Some(Ok(r)) if matches!(r.event(), ExecutionEvent::ConfirmedWithin { tolerance, .. } if f64::from_bits(*tolerance) == 1.0)
    )));
    let c = CommandCoordinator::open(store, limits()).await.unwrap();
    assert_eq!(c.lookup(&id).unwrap().state, CommandState::Confirmed);
}

/// Hole 31 review, item 5: what Kyubi last wrote on a point is kept as each record is applied,
/// so the read every judging tick makes looks at no command, and one change costs the same with a
/// ledger of 300 commands as with one; the newest command that may have changed the point wins.
#[tokio::test]
async fn the_last_written_index_costs_one_step_per_change_not_per_command() {
    let mut c = CommandCoordinator::open(
        InMemoryLogStore::new(f::log()),
        LedgerLimits::new(400).unwrap(),
    )
    .await
    .unwrap();
    let at = TimestampMs::new(f::ISSUED + 30);
    // 300 writes the controller rejected: sent, and definitely not applied.
    for n in 0..300 {
        let (_, op) = begin(&mut c, &format!("rejected-{n}")).await;
        let id = op.unwrap().id().clone();
        c.finish(
            &id,
            WriteOutcome::Rejected(NativeStatus::new(2)),
            "rejected",
            actor(),
            at,
        )
        .await
        .unwrap();
    }
    assert_eq!(c.last_written_work(), 600, "one step per change");
    assert!(c.last_written().is_empty(), "nothing was applied");
    // Reading it, as every tick does, looks at no command: one step a read, with 300 commands
    // in the ledger as with none.
    for _ in 0..1_000 {
        assert!(c.last_written().is_empty());
    }
    assert_eq!(c.last_written_work(), 1_601, "one step per read");
    // One write accepted and read back: three changes, three steps.
    let (_, op) = begin(&mut c, "written").await;
    let op = op.unwrap();
    c.finish(
        op.id(),
        WriteOutcome::Accepted(NativeStatus::new(0)),
        "accepted",
        actor(),
        at,
    )
    .await
    .unwrap();
    assert_eq!(c.last_written().get(&op.target().id()), Some(&None));
    let mut obs = f::observation();
    obs.value = op.value();
    obs.record.seq = SeqId::new(13).unwrap();
    obs.at = TimestampMs::new(f::ISSUED + 35);
    c.confirm(
        op.id(),
        obs,
        actor(),
        TimestampMs::new(f::ISSUED + 40),
        5000,
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(c.last_written_work(), 1_605, "three changes, one read");
    assert_eq!(
        c.last_written().get(&op.target().id()),
        Some(&Some(op.value()))
    );
    // A later write rejected changed nothing: the read-back value is still Kyubi's.
    let (_, later) = begin(&mut c, "later").await;
    c.finish(
        later.unwrap().id(),
        WriteOutcome::Rejected(NativeStatus::new(2)),
        "rejected",
        actor(),
        at,
    )
    .await
    .unwrap();
    assert_eq!(
        c.last_written().get(&op.target().id()),
        Some(&Some(op.value()))
    );
    assert_eq!(c.last_written_work(), 1_609, "two changes, two reads");
}
