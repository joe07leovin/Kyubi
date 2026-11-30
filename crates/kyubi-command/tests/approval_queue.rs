//! Approval is separate from sending: one request waits per point, an approver can refuse,
//! an approved command is sent only before its expiry with its point free, and an approval
//! never survives a restart as a permit. Every cancellation is sealed.
#![allow(clippy::unwrap_used)]
use kyubi_command::*;
use kyubi_command_contract::command::{CommandRefusal, CommandReview};
use kyubi_command_contract::command_execution::{
    CancelReason, CommandExecutionRecord, CommandState, ExecutionEvent,
};
use kyubi_command_contract::testing as f;
use kyubi_command_contract::write::*;
use kyubi_core::testing::{InMemoryLogStore, RecordingAlarms};
use kyubi_core::{ActorId, LogReplay, LogStore, SeqId, TimestampMs, verify};
use kyubi_wal::{LogMode, Sealing, WalConfig, WalWriter};
use std::sync::Arc;
use tokio::sync::{Barrier, Mutex};

fn gateway() -> ActorId {
    ActorId::new("gateway").unwrap()
}
fn approver() -> ActorId {
    ActorId::new("operator-b").unwrap()
}
fn timeout() -> WriteTimeout {
    WriteTimeout::from_millis(50).unwrap()
}
fn limits() -> LedgerLimits {
    LedgerLimits::new(100).unwrap()
}
fn state_at(ms: i64) -> CommandReview {
    CommandReview {
        now: TimestampMs::new(f::ISSUED + ms),
        ..f::state()
    }
}
async fn memory() -> CommandCoordinator<InMemoryLogStore> {
    CommandCoordinator::open(InMemoryLogStore::new(f::log()), limits())
        .await
        .unwrap()
}
async fn requested_and_approved<L: LogStore>(c: &mut CommandCoordinator<L>, id: &str) {
    let r = c
        .submit_one(f::request(id), false, gateway())
        .await
        .unwrap();
    assert_eq!(r.state, CommandState::Pending);
    let r = c
        .review(
            f::request(id).id(),
            Some(&f::policy()),
            &f::state(),
            gateway(),
        )
        .await
        .unwrap();
    assert_eq!(r.state, CommandState::Approved);
}
fn state<L: LogStore>(c: &CommandCoordinator<L>, id: &str) -> CommandState {
    c.lookup(f::request(id).id()).unwrap().state
}
async fn dispatch<L: LogStore>(
    c: &mut CommandCoordinator<L>,
    id: &str,
    at: CommandReview,
) -> Dispatch {
    c.dispatch(
        f::request(id).id(),
        Some(&f::policy()),
        &at,
        gateway(),
        timeout(),
    )
    .await
    .unwrap()
}
async fn events<L: LogStore + LogReplay>(store: &L) -> Vec<ExecutionEvent> {
    let mut stream = store.replay(SeqId::FIRST);
    let mut rows = Vec::new();
    while let Some(row) = std::future::poll_fn(|cx| stream.as_mut().poll_next(cx)).await {
        rows.push(row.unwrap());
    }
    drop(stream);
    assert!(verify(&f::log(), rows.clone()).unwrap().is_some());
    rows.iter()
        .filter_map(|r| r.record().open::<CommandExecutionRecord>())
        .map(|e| e.unwrap().event().clone())
        .collect()
}

#[tokio::test]
async fn a_second_request_for_a_point_is_busy_or_replaces_the_first() {
    let mut c = memory().await;
    c.submit_one(f::request("a"), false, gateway())
        .await
        .unwrap();
    let busy = c
        .submit_one(f::request("b"), false, gateway())
        .await
        .unwrap();
    assert_eq!(
        busy.state,
        CommandState::Refused(CommandRefusal::TargetBusy)
    );
    assert_eq!(state(&c, "a"), CommandState::Pending);
    let fresh = c
        .submit_one(f::request("c"), true, gateway())
        .await
        .unwrap();
    assert_eq!(fresh.state, CommandState::Pending);
    assert_eq!(
        state(&c, "a"),
        CommandState::Cancelled(CancelReason::Replaced)
    );
    assert_eq!(
        c.waiting(&f::target().id()),
        Some(f::request("c").id().clone())
    );
    // The replaced request can no longer be approved or sent.
    let r = c
        .review(
            f::request("a").id(),
            Some(&f::policy()),
            &f::state(),
            gateway(),
        )
        .await
        .unwrap();
    assert!(r.duplicate);
    assert!(matches!(
        dispatch(&mut c, "a", f::state()).await,
        Dispatch::Done(_)
    ));
    // A delivery retry is the same request, not a new one.
    assert!(
        c.submit_one(f::request("c"), false, gateway())
            .await
            .unwrap()
            .duplicate
    );
}

#[tokio::test]
async fn an_approver_refuses_and_the_refusal_is_final() {
    let mut c = memory().await;
    c.submit_one(f::request("a"), false, gateway())
        .await
        .unwrap();
    let r = c
        .refuse(
            f::request("a").id(),
            approver(),
            TimestampMs::new(f::ISSUED + 20),
        )
        .await
        .unwrap();
    assert_eq!(
        r.state,
        CommandState::Refused(CommandRefusal::RefusedByApprover)
    );
    let again = c
        .review(
            f::request("a").id(),
            Some(&f::policy()),
            &f::state(),
            gateway(),
        )
        .await
        .unwrap();
    assert!(again.duplicate);
    assert!(matches!(
        dispatch(&mut c, "a", f::state()).await,
        Dispatch::Done(_)
    ));
    // The point is free for the next request.
    assert_eq!(c.waiting(&f::target().id()), None);
    assert_eq!(
        c.submit_one(f::request("b"), false, gateway())
            .await
            .unwrap()
            .state,
        CommandState::Pending
    );
    let unknown = c
        .refuse(
            f::request("zz").id(),
            approver(),
            TimestampMs::new(f::ISSUED),
        )
        .await;
    assert!(matches!(unknown, Err(CoordinatorError::UnknownRequest)));
}

#[tokio::test]
async fn an_approval_not_sent_in_time_is_cancelled_never_sent_late() {
    let mut c = memory().await;
    requested_and_approved(&mut c, "a").await;
    // The request expires at ISSUED + 30 000.
    let late = dispatch(&mut c, "a", state_at(30_000)).await;
    let Dispatch::Done(receipt) = late else {
        panic!("a late approval was sent")
    };
    assert_eq!(
        receipt.state,
        CommandState::Cancelled(CancelReason::Expired)
    );
    assert!(matches!(
        dispatch(&mut c, "a", f::state()).await,
        Dispatch::Done(_)
    ));
    // The sweep seals expiry for waiting requests and approvals alike.
    let mut c = memory().await;
    requested_and_approved(&mut c, "a").await;
    c.submit_one(f::request("b"), false, gateway())
        .await
        .unwrap();
    assert!(
        c.cancel_expired(TimestampMs::new(f::ISSUED + 29_999), gateway())
            .await
            .unwrap()
            .is_empty()
    );
    let swept = c
        .cancel_expired(TimestampMs::new(f::ISSUED + 30_000), gateway())
        .await
        .unwrap();
    assert_eq!(swept.len(), 2);
    assert_eq!(
        state(&c, "a"),
        CommandState::Cancelled(CancelReason::Expired)
    );
    assert_eq!(
        state(&c, "b"),
        CommandState::Cancelled(CancelReason::Expired)
    );
}

#[tokio::test]
async fn approved_writes_wait_for_a_busy_point_and_go_in_approval_order() {
    let mut c = memory().await;
    requested_and_approved(&mut c, "a").await;
    let Dispatch::Send(_, op) = dispatch(&mut c, "a", f::state()).await else {
        panic!("a fresh approval was not sent")
    };
    assert_eq!(op.id().as_str(), "a");
    requested_and_approved(&mut c, "b").await;
    requested_and_approved(&mut c, "c").await;
    assert_eq!(
        c.approved().iter().map(|i| i.as_str()).collect::<Vec<_>>(),
        ["b", "c"]
    );
    assert!(matches!(
        dispatch(&mut c, "b", f::state()).await,
        Dispatch::Wait
    ));
    assert_eq!(state(&c, "b"), CommandState::Approved);
    c.finish(
        f::request("a").id(),
        WriteOutcome::Rejected(NativeStatus::new(1)),
        "refused by the device",
        gateway(),
        TimestampMs::new(f::ISSUED + 25),
    )
    .await
    .unwrap();
    assert!(matches!(
        dispatch(&mut c, "b", f::state()).await,
        Dispatch::Send(..)
    ));
    assert!(matches!(
        dispatch(&mut c, "c", f::state()).await,
        Dispatch::Wait
    ));
}

#[tokio::test]
async fn an_approval_that_fails_its_last_check_is_cancelled_with_the_reason() {
    let mut c = memory().await;
    requested_and_approved(&mut c, "a").await;
    let mut killed = f::state();
    killed.kill_switch = Some(true);
    let Dispatch::Done(r) = dispatch(&mut c, "a", killed).await else {
        panic!("sent with the kill switch on")
    };
    assert_eq!(
        r.state,
        CommandState::Cancelled(CancelReason::Rechecked(CommandRefusal::KillSwitch))
    );
    let mut c = memory().await;
    requested_and_approved(&mut c, "b").await;
    let mut stale = f::state();
    stale.observation = None;
    assert!(matches!(
        dispatch(&mut c, "b", stale).await,
        Dispatch::Done(_)
    ));
    assert_eq!(
        state(&c, "b"),
        CommandState::Cancelled(CancelReason::Rechecked(
            CommandRefusal::ObservationUnavailable
        ))
    );
}

#[tokio::test]
async fn after_a_restart_an_unsent_approval_is_cancelled_and_nothing_is_sent_twice() {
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
    let open = || async {
        CommandCoordinator::open(
            WalWriter::<Sealing>::open(config()).await.unwrap(),
            limits(),
        )
        .await
        .unwrap()
    };
    let mut c = open().await;
    requested_and_approved(&mut c, "sent").await;
    assert!(matches!(
        dispatch(&mut c, "sent", f::state()).await,
        Dispatch::Send(..)
    ));
    // Another point's approval is never sent before the restart.
    let other = {
        let mut r = f::request("unsent");
        let mut target = f::target();
        target.address = kyubi_core::ChannelAddress::new("ns=3;s=Other").unwrap();
        r = kyubi_command_contract::command::CommandRequest::new(
            r.id().clone(),
            target,
            r.value(),
            r.context().clone(),
        )
        .unwrap();
        r
    };
    c.submit_one(other.clone(), false, gateway()).await.unwrap();
    let mut policy_other = f::state();
    let mut seen = f::observation();
    seen.channel = other.target().id();
    policy_other.observation = Some(seen);
    let other_policy = kyubi_command_contract::command::CommandPolicy::new(
        other.target().clone(),
        kyubi_command_contract::command::CommandLimits {
            minimum: -32_768.0,
            maximum: 32_767.0,
            max_step: 100.0,
            max_ttl_ms: 30_000,
            max_observation_age_ms: 5_000,
        },
        kyubi_core::Hash32::from_bytes([0x11; 32]),
        vec![ActorId::new("consumer-a").unwrap()],
        vec![approver()],
    )
    .unwrap();
    assert_eq!(
        c.review(other.id(), Some(&other_policy), &policy_other, gateway())
            .await
            .unwrap()
            .state,
        CommandState::Approved
    );
    c.submit_one(f::request("waiting"), false, gateway())
        .await
        .unwrap();
    c.into_store().close().await.unwrap();

    let mut c = open().await;
    let cancelled = c
        .cancel_unsent(TimestampMs::new(f::ISSUED + 40), gateway())
        .await
        .unwrap();
    assert_eq!(cancelled.len(), 1);
    assert_eq!(
        state(&c, "unsent"),
        CommandState::Cancelled(CancelReason::Restarted)
    );
    assert_eq!(state(&c, "sent"), CommandState::Uncertain);
    // A request still waiting for approval keeps waiting.
    assert_eq!(state(&c, "waiting"), CommandState::Pending);
    assert!(matches!(
        dispatch(&mut c, "unsent", policy_other.clone()).await,
        Dispatch::Done(_)
    ));
    assert!(matches!(
        dispatch(&mut c, "sent", f::state()).await,
        Dispatch::Done(_)
    ));
    // The same ids again, after the restart, are duplicates: exactly once.
    assert!(
        c.submit_one(f::request("sent"), false, gateway())
            .await
            .unwrap()
            .duplicate
    );
    c.into_store().close().await.unwrap();

    let c = open().await;
    assert_eq!(
        state(&c, "unsent"),
        CommandState::Cancelled(CancelReason::Restarted)
    );
    let store = c.into_store();
    let all = events(&store).await;
    let attempts = all
        .iter()
        .filter(|e| matches!(e, ExecutionEvent::Attempt { .. }))
        .count();
    assert_eq!(attempts, 1);
    store.close().await.unwrap();
}

#[tokio::test]
async fn concurrent_requests_leave_one_waiting_and_one_send() {
    let c = Arc::new(Mutex::new(memory().await));
    let n = 32;
    let barrier = Arc::new(Barrier::new(n));
    let mut tasks = Vec::new();
    for i in 0..n {
        let (c, barrier) = (c.clone(), barrier.clone());
        tasks.push(tokio::spawn(async move {
            barrier.wait().await;
            c.lock()
                .await
                .submit_one(f::request(&format!("r{i}")), false, gateway())
                .await
                .unwrap()
                .state
        }));
    }
    let mut states = Vec::new();
    for t in tasks {
        states.push(t.await.unwrap());
    }
    assert_eq!(
        states
            .iter()
            .filter(|s| **s == CommandState::Pending)
            .count(),
        1
    );
    assert_eq!(
        states
            .iter()
            .filter(|s| **s == CommandState::Refused(CommandRefusal::TargetBusy))
            .count(),
        n - 1
    );
    let id = c.lock().await.waiting(&f::target().id()).unwrap();
    c.lock()
        .await
        .review(&id, Some(&f::policy()), &f::state(), gateway())
        .await
        .unwrap();
    let barrier = Arc::new(Barrier::new(n));
    let mut tasks = Vec::new();
    for _ in 0..n {
        let (c, barrier, id) = (c.clone(), barrier.clone(), id.clone());
        tasks.push(tokio::spawn(async move {
            barrier.wait().await;
            matches!(
                c.lock()
                    .await
                    .dispatch(&id, Some(&f::policy()), &f::state(), gateway(), timeout())
                    .await
                    .unwrap(),
                Dispatch::Send(..)
            )
        }));
    }
    let mut sent = 0;
    for t in tasks {
        sent += usize::from(t.await.unwrap());
    }
    assert_eq!(sent, 1);
}

async fn confirmed(c: &mut CommandCoordinator<InMemoryLogStore>, id: &str) {
    let id = f::request(id).id().clone();
    let mut back = f::observation();
    back.value = 20_847;
    back.record.seq = kyubi_core::SeqId::new(13).unwrap();
    back.at = TimestampMs::new(f::ISSUED + 30);
    c.finish(
        &id,
        WriteOutcome::Accepted(NativeStatus::new(0)),
        "accepted",
        gateway(),
        TimestampMs::new(f::ISSUED + 25),
    )
    .await
    .unwrap();
    c.confirm(&id, back, gateway(), TimestampMs::new(f::ISSUED + 40), 5000)
        .await
        .unwrap()
        .unwrap();
}

fn pv(value: i64, at: i64) -> kyubi_command_contract::command::CommandObservation {
    let mut o = f::observation();
    o.value = value;
    o.at = TimestampMs::new(f::ISSUED + at);
    o.record.seq = kyubi_core::SeqId::new(20).unwrap();
    o
}

async fn settle(
    c: &mut CommandCoordinator<InMemoryLogStore>,
    o: Option<kyubi_command_contract::command::CommandObservation>,
    now: i64,
) -> Option<Receipt> {
    c.settle(
        f::request("a").id(),
        o.map(|o| (o, kyubi_core::PayloadEncoding::I16Be)),
        5.0,
        1_000,
        gateway(),
        TimestampMs::new(f::ISSUED + now),
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn after_the_read_back_the_process_value_is_reached_or_not_in_time() {
    let mut c = memory().await;
    requested_and_approved(&mut c, "a").await;
    assert!(matches!(
        dispatch(&mut c, "a", f::state()).await,
        Dispatch::Send(..)
    ));
    confirmed(&mut c, "a").await;
    assert_eq!(c.settling().len(), 1);
    // Read before the confirmation, outside tolerance, or not good: not yet.
    assert!(settle(&mut c, Some(pv(20_847, 10)), 100).await.is_none());
    assert!(settle(&mut c, Some(pv(20_800, 50)), 100).await.is_none());
    let mut bad = pv(20_847, 50);
    bad.quality = Some(kyubi_core::QualityClass::Bad);
    assert!(settle(&mut c, Some(bad), 100).await.is_none());
    // Within tolerance, after the confirmation: reached, once.
    let r = settle(&mut c, Some(pv(20_843, 60)), 100).await.unwrap();
    assert_eq!(r.state, CommandState::Reached);
    assert!(settle(&mut c, Some(pv(20_843, 70)), 2_000).await.is_none());
    assert!(c.settling().is_empty());

    // Another write whose process value never follows: not reached once the settle time ends.
    let mut c = memory().await;
    requested_and_approved(&mut c, "a").await;
    assert!(matches!(
        dispatch(&mut c, "a", f::state()).await,
        Dispatch::Send(..)
    ));
    confirmed(&mut c, "a").await;
    assert!(settle(&mut c, Some(pv(0, 60)), 1_000).await.is_none());
    let r = settle(&mut c, Some(pv(0, 60)), 1_040).await.unwrap();
    assert_eq!(r.state, CommandState::NotReached);
}

fn business_target() -> kyubi_core::SourceChannel {
    let mut target = f::target();
    target.encoding = kyubi_core::PayloadEncoding::Json;
    target.address = kyubi_core::ChannelAddress::new("open-work-order").unwrap();
    target
}
fn business_policy() -> kyubi_command_contract::command::CommandPolicy {
    kyubi_command_contract::command::CommandPolicy::new(
        business_target(),
        kyubi_command_contract::command::CommandLimits {
            minimum: 0.0,
            maximum: 0.0,
            max_step: 0.0,
            max_ttl_ms: 30_000,
            max_observation_age_ms: 5_000,
        },
        kyubi_core::Hash32::from_bytes([0x11; 32]),
        vec![ActorId::new("consumer-a").unwrap()],
        vec![approver()],
    )
    .unwrap()
}
fn work_order(id: &str) -> kyubi_command_contract::command::CommandRequest {
    kyubi_command_contract::command::CommandRequest::new(
        kyubi_command_contract::command::CommandId::new(id).unwrap(),
        business_target(),
        0,
        f::request(id).context().clone(),
    )
    .unwrap()
    .with_parameters(
        br#"{"asset":"P-101","description":"vibration high"}"#.to_vec(),
        4096,
    )
    .unwrap()
}

#[tokio::test]
async fn a_work_order_is_approved_without_a_reading_created_and_reached_once_its_id_is_read_back() {
    let mut c = memory().await;
    let id = work_order("wo").id().clone();
    c.submit_one(work_order("wo"), false, gateway())
        .await
        .unwrap();
    // No device reading at all: still approved by a second person.
    let no_reading = CommandReview {
        observation: None,
        ..f::state()
    };
    let r = c
        .review(&id, Some(&business_policy()), &no_reading, gateway())
        .await
        .unwrap();
    assert_eq!(r.state, CommandState::Approved);
    // Without the approver it is refused, as a device write.
    let mut c2 = memory().await;
    c2.submit_one(work_order("wo"), false, gateway())
        .await
        .unwrap();
    let alone = CommandReview {
        approver: None,
        ..no_reading.clone()
    };
    let r = c2
        .review(&id, Some(&business_policy()), &alone, gateway())
        .await
        .unwrap();
    assert_ne!(r.state, CommandState::Approved);

    let sent = c
        .dispatch(
            &id,
            Some(&business_policy()),
            &no_reading,
            gateway(),
            timeout(),
        )
        .await
        .unwrap();
    assert!(matches!(sent, Dispatch::Send(..)), "{sent:?}");
    assert_eq!(c.lookup(&id).unwrap().state, CommandState::Executing);
    // Sent once: a second dispatch does not send again.
    let again = c
        .dispatch(
            &id,
            Some(&business_policy()),
            &no_reading,
            gateway(),
            timeout(),
        )
        .await
        .unwrap();
    assert!(!matches!(again, Dispatch::Send(..)), "{again:?}");

    let at = |ms| TimestampMs::new(f::ISSUED + ms);
    let r = c
        .finish_created(&id, "WO-1042", gateway(), at(30))
        .await
        .unwrap();
    assert_eq!(r.state, CommandState::Confirmed);
    assert_eq!(c.awaiting_record().len(), 1);
    // Another id, or a device record, does not reach it.
    let record = f::observation().record;
    assert!(
        c.found(&id, record.clone(), "WO-9", gateway(), at(40))
            .await
            .unwrap()
            .is_none()
    );
    let r = c
        .found(&id, record.clone(), "WO-1042", gateway(), at(50))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(r.state, CommandState::Reached);
    assert!(
        c.found(&id, record, "WO-1042", gateway(), at(60))
            .await
            .unwrap()
            .is_none()
    );
    assert!(c.awaiting_record().is_empty());
    let kinds: Vec<_> = events(&c.into_store()).await;
    assert!(
        kinds
            .iter()
            .any(|e| matches!(e, ExecutionEvent::Sending { .. }))
    );
    assert!(
        kinds
            .iter()
            .any(|e| matches!(e, ExecutionEvent::Found { .. }))
    );
    assert!(
        !kinds
            .iter()
            .any(|e| matches!(e, ExecutionEvent::Attempt { .. }))
    );
}

#[tokio::test]
async fn a_work_order_whose_id_is_never_read_back_is_not_reached_after_the_settle_time() {
    let mut c = memory().await;
    let id = work_order("wo").id().clone();
    c.submit_one(work_order("wo"), false, gateway())
        .await
        .unwrap();
    let no_reading = CommandReview {
        observation: None,
        ..f::state()
    };
    c.review(&id, Some(&business_policy()), &no_reading, gateway())
        .await
        .unwrap();
    c.dispatch(
        &id,
        Some(&business_policy()),
        &no_reading,
        gateway(),
        timeout(),
    )
    .await
    .unwrap();
    let at = |ms| TimestampMs::new(f::ISSUED + ms);
    c.finish_created(&id, "WO-7", gateway(), at(30))
        .await
        .unwrap();
    assert!(
        c.settle(&id, None, 0.0, 1_000, gateway(), at(500))
            .await
            .unwrap()
            .is_none()
    );
    let r = c
        .settle(&id, None, 0.0, 1_000, gateway(), at(1_030))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(r.state, CommandState::NotReached);
}
