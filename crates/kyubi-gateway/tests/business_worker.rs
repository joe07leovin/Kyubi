//! Business worker containment on native Tokio, without vendor mutations.
#![allow(clippy::unwrap_used)]
use kyubi_adapter_contract::submission::{IdentityPart, Revision};
use kyubi_business::business_action::BusinessTarget;
use kyubi_command::business::*;
use kyubi_command_contract::command::CommandId;
use kyubi_command_contract::write::{NotSentReason, WriteTimeout};
use kyubi_core::BoxFuture;
use kyubi_core::TimestampMs;
use kyubi_gateway::business_worker::BusinessWorker;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
fn part(value: &str) -> IdentityPart {
    IdentityPart::new(value).unwrap()
}
fn command(timeout: u32) -> BusinessWrite {
    BusinessWrite::new(
        CommandId::new("one").unwrap(),
        BusinessTarget {
            scope: part("site"),
            instance: part("cmms"),
            entity_kind: part("order"),
            external_id: part("17"),
        },
        Revision::Native(part("r1")),
        part("reschedule"),
        b"{}".to_vec(),
        WriteTimeout::from_millis(timeout).unwrap(),
    )
    .unwrap()
}
enum Behavior {
    Accept,
    Pending,
    Panic,
    Uncertain,
}
struct Driver {
    behavior: Behavior,
    calls: Arc<AtomicUsize>,
    dropped: Arc<AtomicUsize>,
}
impl Drop for Driver {
    fn drop(&mut self) {
        self.dropped.fetch_add(1, Ordering::SeqCst);
    }
}
impl BusinessWriteDriver for Driver {
    fn write<'a>(&'a mut self, _: &'a BusinessWrite) -> BoxFuture<'a, BusinessWriteOutcome> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            match self.behavior {
                Behavior::Accept => BusinessWriteOutcome::Accepted { receipt: None },
                Behavior::Uncertain => BusinessWriteOutcome::Uncertain,
                Behavior::Pending => std::future::pending().await,
                Behavior::Panic => panic!("fixture driver panic"),
            }
        })
    }
}
fn worker(behavior: Behavior) -> (BusinessWorker<Driver>, Arc<AtomicUsize>, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let dropped = Arc::new(AtomicUsize::new(0));
    (
        BusinessWorker::new(Driver {
            behavior,
            calls: calls.clone(),
            dropped: dropped.clone(),
        }),
        calls,
        dropped,
    )
}
#[tokio::test]
async fn expiry_refuses_before_dispatch_and_preserves_a_healthy_driver() {
    let (mut worker, calls, _) = worker(Behavior::Accept);
    assert_eq!(
        worker
            .attempt(command(500), TimestampMs::new(100), TimestampMs::new(100))
            .await,
        BusinessWriteOutcome::NotSent(NotSentReason::DeadlineExpired)
    );
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    assert!(worker.available());
    assert_eq!(
        worker
            .attempt(command(500), TimestampMs::new(1000), TimestampMs::new(100))
            .await,
        BusinessWriteOutcome::Accepted { receipt: None }
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert!(worker.available());
}
#[tokio::test]
async fn timeout_panic_and_uncertainty_quarantine_without_retry() {
    for behavior in [Behavior::Pending, Behavior::Panic, Behavior::Uncertain] {
        let (mut worker, calls, _) = worker(behavior);
        assert_eq!(
            worker
                .attempt(command(20), TimestampMs::new(1000), TimestampMs::new(100))
                .await,
            BusinessWriteOutcome::Uncertain
        );
        assert!(!worker.available());
        assert_eq!(
            worker
                .attempt(command(20), TimestampMs::new(1000), TimestampMs::new(100))
                .await,
            BusinessWriteOutcome::NotSent(NotSentReason::NotConnected)
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }
}
#[tokio::test]
async fn stalled_instance_does_not_block_an_independent_worker() {
    let (mut stalled, _, _) = worker(Behavior::Pending);
    let (mut healthy, calls, _) = worker(Behavior::Accept);
    let (slow, fast) = tokio::join!(
        stalled.attempt(command(50), TimestampMs::new(1000), TimestampMs::new(100)),
        healthy.attempt(command(50), TimestampMs::new(1000), TimestampMs::new(100)),
    );
    assert_eq!(slow, BusinessWriteOutcome::Uncertain);
    assert_eq!(fast, BusinessWriteOutcome::Accepted { receipt: None });
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert!(healthy.available());
}
#[tokio::test]
async fn cancelled_supervision_aborts_the_task_and_quarantines_the_instance() {
    let (mut worker, calls, dropped) = worker(Behavior::Pending);
    {
        let mut attempt = std::pin::pin!(worker.attempt(
            command(500),
            TimestampMs::new(1000),
            TimestampMs::new(100)
        ));
        tokio::select! {
            _ = &mut attempt => panic!("fixture should remain pending"),
            _ = async { while calls.load(Ordering::SeqCst)==0 { tokio::task::yield_now().await; } } => {}
        }
    }
    assert!(!worker.available());
    tokio::time::timeout(std::time::Duration::from_secs(1), async {
        while dropped.load(Ordering::SeqCst) == 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn scheduler_delay_cannot_start_a_vendor_call_after_its_deadline() {
    use std::future::Future;
    let (mut worker, calls, _) = worker(Behavior::Accept);
    let mut attempt =
        std::pin::pin!(worker.attempt(command(1), TimestampMs::new(1000), TimestampMs::new(100)));
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    assert!(attempt.as_mut().poll(&mut cx).is_pending());
    // Deliberately starve this single-thread runtime past the dispatch deadline.
    std::thread::sleep(std::time::Duration::from_millis(5));
    let result = attempt.await;
    assert!(matches!(
        result,
        BusinessWriteOutcome::Uncertain
            | BusinessWriteOutcome::NotSent(NotSentReason::DeadlineExpired)
    ));
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn supervised_timeout_is_sealed_and_retains_ownership_after_wal_reopen() {
    use kyubi_adapter_contract::submission::*;
    use kyubi_business::business::*;
    use kyubi_business::business_action::*;
    use kyubi_command::{BusinessCoordinator, LedgerLimits};
    use kyubi_command_contract::command_execution::CommandState;
    use kyubi_command_contract::testing as f;
    use kyubi_core::testing::RecordingAlarms;
    use kyubi_core::{Hash32, LogReplay};
    use kyubi_wal::{LogMode, Sealing, WalConfig, WalWriter};
    use std::num::NonZeroU32;
    let temp = tempfile::tempdir().unwrap();
    let config = || {
        WalConfig::builder(
            temp.path(),
            f::log(),
            LogMode::Sealing,
            Arc::new(RecordingAlarms::new()),
        )
        .plaintext("test fixture")
        .build()
        .unwrap()
    };
    let operation = command(20);
    let request = BusinessActionRequest::new(
        operation.id().clone(),
        operation.target().clone(),
        operation.expected().clone(),
        operation.action().clone(),
        operation.parameters().to_vec(),
        f::request("context").context().clone(),
    )
    .unwrap();
    let policy = BusinessActionPolicy {
        target: request.target().clone(),
        action: request.action().clone(),
        digest: request.context().policy,
        connection_digest: Hash32::from_bytes([2; 32]),
        requesters: vec![request.context().by.clone()],
        approvers: vec![f::state().approver.unwrap()],
        max_ttl_ms: NonZeroU32::new(30_000).unwrap(),
        max_observation_age_ms: NonZeroU32::new(5000).unwrap(),
    };
    let state = BusinessActionReview {
        now: f::state().now,
        requester: f::state().authenticated_requester,
        approver: f::state().approver,
        kill_switch: Some(false),
        retained: false,
        rate_limit_ok: true,
        ownership_ok: true,
        observation: Some(BusinessActionObservation {
            record: f::observation().record,
            observation: BusinessObservation {
                identity: ObservationIdentity {
                    scope: request.target().scope.clone(),
                    instance: request.target().instance.clone(),
                    entity_kind: request.target().entity_kind.clone(),
                    external_id: request.target().external_id.clone(),
                    revision: request.expected().clone(),
                },
                config_digest: policy.connection_digest,
                source_updated_at_ms: None,
                received_at: TimestampMs::new(f::ISSUED + 10),
                operation: Operation::Upsert,
                payload_kind: PayloadKind::Json,
                payload: b"{}".to_vec(),
                content_digest: content_digest(Operation::Upsert, PayloadKind::Json, b"{}")
                    .unwrap(),
            },
        }),
    };
    let limits = LedgerLimits::new(4).unwrap();
    let mut coordinator =
        BusinessCoordinator::open(WalWriter::<Sealing>::open(config()).await.unwrap(), limits)
            .await
            .unwrap();
    coordinator.submit(request.clone()).await.unwrap();
    let (receipt, operation) = coordinator
        .begin(
            request.id(),
            Some(&policy),
            &state,
            kyubi_core::ActorId::new("gateway").unwrap(),
            WriteTimeout::from_millis(20).unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(receipt.state, CommandState::Executing);
    let (mut worker, calls, _) = worker(Behavior::Pending);
    let outcome = worker
        .attempt(operation.unwrap(), request.context().expires_at, state.now)
        .await;
    assert_eq!(outcome, BusinessWriteOutcome::Uncertain);
    coordinator
        .finish(
            request.id(),
            outcome,
            kyubi_core::ActorId::new("gateway").unwrap(),
            TimestampMs::new(f::ISSUED + 50),
        )
        .await
        .unwrap();
    let store = coordinator.into_store();
    assert_eq!(store.head().unwrap().id().get(), 4);
    store.close().await.unwrap();
    let mut reopened =
        BusinessCoordinator::open(WalWriter::<Sealing>::open(config()).await.unwrap(), limits)
            .await
            .unwrap();
    assert_eq!(
        reopened.lookup(request.id()).unwrap().state,
        CommandState::Uncertain
    );
    assert_eq!(reopened.active().len(), 1);
    assert!(
        reopened
            .begin(
                request.id(),
                Some(&policy),
                &state,
                kyubi_core::ActorId::new("gateway").unwrap(),
                WriteTimeout::from_millis(20).unwrap()
            )
            .await
            .unwrap()
            .1
            .is_none()
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    reopened.into_store().close().await.unwrap();
}
