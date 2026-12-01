//! Business retry/review contract on memory and real WAL; no vendor mutations.
#![allow(clippy::unwrap_used)]
use kyubi_adapter_contract::submission::*;
use kyubi_business::business::*;
use kyubi_business::business_action::*;
use kyubi_business::business_action_audit::BusinessActionAudit;
use kyubi_command::{BusinessCoordinator, CoordinatorError, LedgerLimits};
use kyubi_command_contract::command::CommandId;
use kyubi_command_contract::command_execution::CommandState;
use kyubi_command_contract::testing as f;
use kyubi_core::testing::{InMemoryLogStore, RecordingAlarms};
use kyubi_core::{
    ActorId, BoxStream, ChainHead, Envelope, Hash32, LogId, LogReplay, LogStore, LogStoreError,
    Record, SeqId, TimestampMs,
};
use kyubi_wal::testing::{Fault, FaultyStorage};
use kyubi_wal::{LogMode, Sealing, WalConfig, WalWriter};
use std::{num::NonZeroU32, sync::Arc};

fn part(value: &str) -> IdentityPart {
    IdentityPart::new(value).unwrap()
}
fn request(id: &str) -> BusinessActionRequest {
    BusinessActionRequest::new(
        CommandId::new(id).unwrap(),
        BusinessTarget {
            scope: part("site-a"),
            instance: part("cmms-a"),
            entity_kind: part("work-order"),
            external_id: part("17"),
        },
        Revision::Native(part("r1")),
        part("reschedule"),
        b"{}".to_vec(),
        f::request(id).context().clone(),
    )
    .unwrap()
}
fn retry(request: &BusinessActionRequest) -> BusinessActionRequest {
    let mut context = request.context().clone();
    context.received_at = TimestampMs::new(context.received_at.get() + 1);
    BusinessActionRequest::new(
        request.id().clone(),
        request.target().clone(),
        request.expected().clone(),
        request.action().clone(),
        request.parameters().to_vec(),
        context,
    )
    .unwrap()
}
fn policy() -> BusinessActionPolicy {
    BusinessActionPolicy {
        target: request("one").target().clone(),
        action: part("reschedule"),
        digest: request("one").context().policy,
        connection_digest: Hash32::from_bytes([2; 32]),
        requesters: vec![request("one").context().by.clone()],
        approvers: vec![f::state().approver.unwrap()],
        max_ttl_ms: NonZeroU32::new(30_000).unwrap(),
        max_observation_age_ms: NonZeroU32::new(5_000).unwrap(),
    }
}
fn state() -> BusinessActionReview {
    BusinessActionReview {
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
                    scope: part("site-a"),
                    instance: part("cmms-a"),
                    entity_kind: part("work-order"),
                    external_id: part("17"),
                    revision: Revision::Native(part("r1")),
                },
                config_digest: policy().connection_digest,
                source_updated_at_ms: None,
                received_at: TimestampMs::new(f::ISSUED + 10),
                operation: Operation::Upsert,
                payload_kind: PayloadKind::Json,
                payload: b"{}".to_vec(),
                content_digest: content_digest(Operation::Upsert, PayloadKind::Json, b"{}")
                    .unwrap(),
            },
        }),
    }
}
fn limits() -> LedgerLimits {
    LedgerLimits::new(4).unwrap()
}
fn gateway() -> ActorId {
    ActorId::new("gateway").unwrap()
}
async fn contract<L: LogStore>(store: L) -> L {
    let mut coordinator = BusinessCoordinator::open(store, limits()).await.unwrap();
    let first = coordinator.submit(request("one")).await.unwrap();
    assert_eq!(first.state, CommandState::Pending);
    assert!(!first.duplicate);
    let duplicate = coordinator.submit(retry(&request("one"))).await.unwrap();
    assert!(duplicate.duplicate);
    assert_eq!(duplicate.request, first.request);
    assert_eq!(duplicate.latest, first.latest);
    let reviewed = coordinator
        .review(request("one").id(), Some(&policy()), &state(), gateway())
        .await
        .unwrap();
    assert_eq!(reviewed.state, CommandState::Approved);
    let duplicate = coordinator
        .review(request("one").id(), None, &state(), gateway())
        .await
        .unwrap();
    assert!(duplicate.duplicate);
    assert_eq!(duplicate.latest, reviewed.latest);
    let mut reopened = BusinessCoordinator::open(coordinator.into_store(), limits())
        .await
        .unwrap();
    let duplicate = reopened.submit(retry(&request("one"))).await.unwrap();
    assert_eq!(duplicate.state, CommandState::Approved);
    assert!(duplicate.duplicate);
    assert_eq!(duplicate.latest, reviewed.latest);
    assert_eq!(
        reopened.request(request("one").id()).unwrap(),
        &request("one")
    );
    reopened.into_store()
}
#[tokio::test]
async fn business_receipts_and_review_survive_memory_and_real_wal_replay() {
    contract(InMemoryLogStore::new(f::log())).await;
    let dir = tempfile::tempdir().unwrap();
    let storage = FaultyStorage::new();
    storage.set_filesystem("ext4");
    let config = || {
        WalConfig::builder(
            dir.path(),
            f::log(),
            LogMode::Sealing,
            Arc::new(RecordingAlarms::new()),
        )
        .storage(Arc::new(storage.clone()))
        .plaintext("test fixture")
        .build()
        .unwrap()
    };
    let store = contract(WalWriter::<Sealing>::open(config()).await.unwrap()).await;
    let head = store.head();
    store.close().await.unwrap();
    let reopened = BusinessCoordinator::open(
        WalWriter::<Sealing>::open(config()).await.unwrap(),
        limits(),
    )
    .await
    .unwrap();
    assert_eq!(
        reopened.lookup(request("one").id()).unwrap().state,
        CommandState::Approved
    );
    let store = reopened.into_store();
    assert_eq!(store.head(), head);
    store.close().await.unwrap();
}
#[tokio::test]
async fn conflicting_retry_and_capacity_never_forget_retained_identities() {
    let mut coordinator = BusinessCoordinator::open(
        InMemoryLogStore::new(f::log()),
        LedgerLimits::new(1).unwrap(),
    )
    .await
    .unwrap();
    coordinator.submit(request("one")).await.unwrap();
    let original = request("one");
    let changed = BusinessActionRequest::new(
        original.id().clone(),
        original.target().clone(),
        original.expected().clone(),
        part("cancel"),
        original.parameters().to_vec(),
        original.context().clone(),
    )
    .unwrap();
    assert!(matches!(
        coordinator.submit(changed).await,
        Err(CoordinatorError::Conflict)
    ));
    assert!(matches!(
        coordinator.submit(request("two")).await,
        Err(CoordinatorError::Capacity)
    ));
    assert!(
        coordinator
            .submit(retry(&original))
            .await
            .unwrap()
            .duplicate
    );
    assert_eq!(coordinator.into_store().head().unwrap().id().get(), 1);
}
#[tokio::test]
async fn malformed_review_duplicate_request_and_scalar_history_are_refused() {
    let mut store = InMemoryLogStore::new(f::log());
    let requested = Record::of(&BusinessActionAudit::requested(request("one"))).unwrap();
    store
        .append(vec![requested.clone(), requested])
        .await
        .unwrap();
    assert!(matches!(
        BusinessCoordinator::open(store, limits()).await,
        Err(CoordinatorError::InvalidHistory(_))
    ));
    let mut store = InMemoryLogStore::new(f::log());
    store.append(f::records()).await.unwrap();
    assert!(matches!(
        BusinessCoordinator::open(store, limits()).await,
        Err(CoordinatorError::InvalidHistory(_))
    ));
    let mut store = InMemoryLogStore::new(f::log());
    let orphan = BusinessActionAudit::reviewed(
        f::at(1),
        &request("one"),
        Some(&policy()),
        &state(),
        gateway(),
    )
    .unwrap();
    store
        .append(vec![Record::of(&orphan).unwrap()])
        .await
        .unwrap();
    assert!(matches!(
        BusinessCoordinator::open(store, limits()).await,
        Err(CoordinatorError::InvalidHistory(_))
    ));
    let mut store = InMemoryLogStore::new(f::log());
    store
        .append(vec![
            Record::of(&BusinessActionAudit::requested(request("one"))).unwrap(),
            Record::of(&BusinessActionAudit::requested(request("two"))).unwrap(),
        ])
        .await
        .unwrap();
    assert!(matches!(
        BusinessCoordinator::open(store, LedgerLimits::new(1).unwrap()).await,
        Err(CoordinatorError::Capacity)
    ));
}
#[tokio::test]
async fn failed_review_sync_stops_new_actions_and_preserves_pending_receipt() {
    let dir = tempfile::tempdir().unwrap();
    let storage = FaultyStorage::new();
    storage.set_filesystem("ext4");
    let config = WalConfig::builder(
        dir.path(),
        f::log(),
        LogMode::Sealing,
        Arc::new(RecordingAlarms::new()),
    )
    .storage(Arc::new(storage.clone()))
    .plaintext("test fixture")
    .build()
    .unwrap();
    let mut coordinator =
        BusinessCoordinator::open(WalWriter::<Sealing>::open(config).await.unwrap(), limits())
            .await
            .unwrap();
    coordinator.submit(request("one")).await.unwrap();
    storage.inject(Fault::SyncFail);
    assert!(
        coordinator
            .review(request("one").id(), Some(&policy()), &state(), gateway())
            .await
            .is_err()
    );
    assert_eq!(
        coordinator.lookup(request("one").id()).unwrap().state,
        CommandState::Pending
    );
    assert!(matches!(
        coordinator.submit(request("two")).await,
        Err(CoordinatorError::Stopped)
    ));
}
struct PausedStore(InMemoryLogStore);
impl LogReplay for PausedStore {
    fn log(&self) -> &LogId {
        self.0.log()
    }
    fn head(&self) -> Option<ChainHead> {
        self.0.head()
    }
    fn replay(&self, from: SeqId) -> BoxStream<'_, Result<Envelope, LogStoreError>> {
        self.0.replay(from)
    }
}
#[async_trait::async_trait]
impl LogStore for PausedStore {
    async fn append(&mut self, _: Vec<Record>) -> Result<Vec<Envelope>, LogStoreError> {
        std::future::pending().await
    }
}
#[tokio::test]
async fn cancelled_append_stops_business_admission_until_reopen() {
    use std::future::Future;
    let mut coordinator =
        BusinessCoordinator::open(PausedStore(InMemoryLogStore::new(f::log())), limits())
            .await
            .unwrap();
    {
        let mut future = std::pin::pin!(coordinator.submit(request("one")));
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(future.as_mut().poll(&mut cx).is_pending());
    }
    assert!(matches!(
        coordinator.submit(request("two")).await,
        Err(CoordinatorError::Stopped)
    ));
    assert!(coordinator.lookup(request("one").id()).is_none());
}

struct WrongHeadStore(InMemoryLogStore);
impl LogReplay for WrongHeadStore {
    fn log(&self) -> &LogId {
        self.0.log()
    }
    fn head(&self) -> Option<ChainHead> {
        None
    }
    fn replay(&self, from: SeqId) -> BoxStream<'_, Result<Envelope, LogStoreError>> {
        self.0.replay(from)
    }
}
#[async_trait::async_trait]
impl LogStore for WrongHeadStore {
    async fn append(&mut self, records: Vec<Record>) -> Result<Vec<Envelope>, LogStoreError> {
        self.0.append(records).await
    }
}
#[tokio::test]
async fn inconsistent_durable_head_cannot_create_a_receipt_in_either_coordinator() {
    let mut business =
        BusinessCoordinator::open(WrongHeadStore(InMemoryLogStore::new(f::log())), limits())
            .await
            .unwrap();
    assert!(matches!(
        business.submit(request("one")).await,
        Err(CoordinatorError::InvalidHistory(_))
    ));
    assert!(business.lookup(request("one").id()).is_none());
    assert!(matches!(
        business.submit(request("two")).await,
        Err(CoordinatorError::Stopped)
    ));
    let mut scalar = kyubi_command::CommandCoordinator::open(
        WrongHeadStore(InMemoryLogStore::new(f::log())),
        limits(),
    )
    .await
    .unwrap();
    assert!(matches!(
        scalar.submit(f::request("one")).await,
        Err(CoordinatorError::InvalidHistory(_))
    ));
    assert!(scalar.lookup(f::request("one").id()).is_none());
    assert!(matches!(
        scalar.submit(f::request("two")).await,
        Err(CoordinatorError::Stopped)
    ));
}

fn timeout() -> kyubi_command_contract::write::WriteTimeout {
    kyubi_command_contract::write::WriteTimeout::from_millis(500).unwrap()
}
fn now() -> TimestampMs {
    TimestampMs::new(f::ISSUED + 30)
}
fn confirmation() -> BusinessActionObservation {
    let mut value = state().observation.unwrap();
    value.record.seq = value.record.seq.next().unwrap();
    value.observation.received_at = TimestampMs::new(f::ISSUED + 25);
    value.observation.identity.revision = Revision::Native(part("r2"));
    value.observation.payload = br#"{"scheduled":true}"#.to_vec();
    value.observation.content_digest = content_digest(
        Operation::Upsert,
        PayloadKind::Json,
        &value.observation.payload,
    )
    .unwrap();
    value
}
struct Verifier;
impl kyubi_command::business::BusinessReadbackVerifier for Verifier {
    fn confirms(&self, request: &BusinessActionRequest, observation: &BusinessObservation) -> bool {
        request.action().as_str() == "reschedule" && observation.payload == br#"{"scheduled":true}"#
    }
}
#[tokio::test]
async fn one_attempt_retains_ownership_until_fresh_matching_independent_readback() {
    use kyubi_command::business::BusinessWriteOutcome as Outcome;
    let mut coordinator = BusinessCoordinator::open(InMemoryLogStore::new(f::log()), limits())
        .await
        .unwrap();
    coordinator.submit(request("one")).await.unwrap();
    let (started, operation) = coordinator
        .begin(
            request("one").id(),
            Some(&policy()),
            &state(),
            gateway(),
            timeout(),
        )
        .await
        .unwrap();
    assert_eq!(started.state, CommandState::Executing);
    assert!(operation.is_some());
    assert!(
        coordinator
            .begin(
                request("one").id(),
                Some(&policy()),
                &state(),
                gateway(),
                timeout()
            )
            .await
            .unwrap()
            .1
            .is_none()
    );
    coordinator
        .finish(
            request("one").id(),
            Outcome::Accepted {
                receipt: Some(part("vendor-receipt")),
            },
            gateway(),
            now(),
        )
        .await
        .unwrap();
    assert_eq!(coordinator.active().len(), 1);
    coordinator.submit(request("two")).await.unwrap();
    let (busy, operation) = coordinator
        .begin(
            request("two").id(),
            Some(&policy()),
            &state(),
            gateway(),
            timeout(),
        )
        .await
        .unwrap();
    assert!(operation.is_none());
    assert_eq!(
        busy.state,
        CommandState::Refused(kyubi_command_contract::command::CommandRefusal::TargetBusy)
    );
    for field in [
        "old-sequence",
        "old-time",
        "future",
        "stale",
        "source",
        "config",
        "corrupt",
        "deleted",
        "mismatch",
    ] {
        let mut invalid = confirmation();
        match field {
            "old-sequence" => invalid.record.seq = state().observation.unwrap().record.seq,
            "old-time" => invalid.observation.received_at = TimestampMs::new(f::ISSUED + 19),
            "future" => invalid.observation.received_at = TimestampMs::new(f::ISSUED + 31),
            "stale" => invalid.observation.received_at = TimestampMs::new(f::ISSUED + 20),
            "source" => invalid.observation.identity.instance = part("erp"),
            "config" => invalid.observation.config_digest = Hash32::from_bytes([9; 32]),
            "corrupt" => invalid.observation.payload.push(0),
            "deleted" => invalid.observation.operation = Operation::Deleted,
            _ => {
                invalid.observation.payload = b"{}".to_vec();
                invalid.observation.content_digest =
                    content_digest(Operation::Upsert, PayloadKind::Json, b"{}").unwrap();
            }
        }
        let max_age = NonZeroU32::new(if field == "stale" { 9 } else { 100 }).unwrap();
        assert!(
            coordinator
                .confirm(
                    request("one").id(),
                    &invalid,
                    &Verifier,
                    gateway(),
                    now(),
                    max_age
                )
                .await
                .unwrap()
                .is_none(),
            "{field}"
        );
        assert_eq!(coordinator.active().len(), 1);
    }
    let confirmed = coordinator
        .confirm(
            request("one").id(),
            &confirmation(),
            &Verifier,
            gateway(),
            now(),
            NonZeroU32::new(100).unwrap(),
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!(confirmed.state, CommandState::Confirmed);
    assert!(coordinator.active().is_empty());
    let reopened = BusinessCoordinator::open(coordinator.into_store(), limits())
        .await
        .unwrap();
    assert_eq!(
        reopened.lookup(request("one").id()).unwrap().state,
        CommandState::Confirmed
    );
}
async fn orphan_contract<L: LogStore>(store: L) -> L {
    let mut coordinator = BusinessCoordinator::open(store, limits()).await.unwrap();
    coordinator.submit(request("one")).await.unwrap();
    assert!(
        coordinator
            .begin(
                request("one").id(),
                Some(&policy()),
                &state(),
                gateway(),
                timeout()
            )
            .await
            .unwrap()
            .1
            .is_some()
    );
    let mut reopened = BusinessCoordinator::open(coordinator.into_store(), limits())
        .await
        .unwrap();
    assert_eq!(
        reopened.lookup(request("one").id()).unwrap().state,
        CommandState::Uncertain
    );
    assert_eq!(reopened.active().len(), 1);
    assert!(
        reopened
            .begin(
                request("one").id(),
                Some(&policy()),
                &state(),
                gateway(),
                timeout()
            )
            .await
            .unwrap()
            .1
            .is_none()
    );
    reopened
        .confirm(
            request("one").id(),
            &confirmation(),
            &Verifier,
            gateway(),
            now(),
            NonZeroU32::new(100).unwrap(),
        )
        .await
        .unwrap()
        .unwrap();
    // Reopening again must replay confirmation from the original orphan intent.
    let reopened = BusinessCoordinator::open(reopened.into_store(), limits())
        .await
        .unwrap();
    assert_eq!(
        reopened.lookup(request("one").id()).unwrap().state,
        CommandState::Confirmed
    );
    assert!(reopened.active().is_empty());
    reopened.into_store()
}
#[tokio::test]
async fn orphan_attempt_reconciles_and_replays_again_without_dispatch() {
    orphan_contract(InMemoryLogStore::new(f::log())).await;
    let dir = tempfile::tempdir().unwrap();
    let storage = FaultyStorage::new();
    storage.set_filesystem("ext4");
    let config = || {
        WalConfig::builder(
            dir.path(),
            f::log(),
            LogMode::Sealing,
            Arc::new(RecordingAlarms::new()),
        )
        .storage(Arc::new(storage.clone()))
        .plaintext("test fixture")
        .build()
        .unwrap()
    };
    let store = orphan_contract(WalWriter::<Sealing>::open(config()).await.unwrap()).await;
    store.close().await.unwrap();
    let reopened = BusinessCoordinator::open(
        WalWriter::<Sealing>::open(config()).await.unwrap(),
        limits(),
    )
    .await
    .unwrap();
    assert_eq!(
        reopened.lookup(request("one").id()).unwrap().state,
        CommandState::Confirmed
    );
    reopened.into_store().close().await.unwrap();
}
#[tokio::test]
async fn definite_refusal_releases_and_uncertainty_keeps_ownership() {
    use kyubi_command::business::BusinessWriteOutcome as Outcome;
    for (outcome, expected) in [
        (
            Outcome::NotSent(kyubi_command_contract::write::NotSentReason::NotConnected),
            CommandState::Failed,
        ),
        (Outcome::PreconditionFailed, CommandState::Failed),
        (
            Outcome::Rejected(part("permission-denied")),
            CommandState::Failed,
        ),
        (Outcome::Uncertain, CommandState::Uncertain),
    ] {
        let mut coordinator = BusinessCoordinator::open(InMemoryLogStore::new(f::log()), limits())
            .await
            .unwrap();
        coordinator.submit(request("one")).await.unwrap();
        coordinator
            .begin(
                request("one").id(),
                Some(&policy()),
                &state(),
                gateway(),
                timeout(),
            )
            .await
            .unwrap();
        assert_eq!(
            coordinator
                .finish(request("one").id(), outcome, gateway(), now())
                .await
                .unwrap()
                .state,
            expected
        );
        assert_eq!(
            coordinator.active().is_empty(),
            expected == CommandState::Failed
        );
        assert!(
            coordinator
                .finish(
                    request("one").id(),
                    Outcome::Accepted { receipt: None },
                    gateway(),
                    now()
                )
                .await
                .unwrap()
                .duplicate
        );
        let reopened = BusinessCoordinator::open(coordinator.into_store(), limits())
            .await
            .unwrap();
        assert_eq!(
            reopened.lookup(request("one").id()).unwrap().state,
            expected
        );
    }
}

struct FailIntentStore {
    store: InMemoryLogStore,
    appends: usize,
}
impl LogReplay for FailIntentStore {
    fn log(&self) -> &LogId {
        self.store.log()
    }
    fn head(&self) -> Option<ChainHead> {
        self.store.head()
    }
    fn replay(&self, from: SeqId) -> BoxStream<'_, Result<Envelope, LogStoreError>> {
        self.store.replay(from)
    }
}
#[async_trait::async_trait]
impl LogStore for FailIntentStore {
    async fn append(&mut self, records: Vec<Record>) -> Result<Vec<Envelope>, LogStoreError> {
        self.appends += 1;
        if self.appends == 3 {
            return Err(LogStoreError::Storage(
                std::io::Error::other("fixture intent failure").into(),
            ));
        }
        self.store.append(records).await
    }
}
#[tokio::test]
async fn failed_execution_intent_never_yields_an_operation_or_dispatches_on_reopen() {
    let store = FailIntentStore {
        store: InMemoryLogStore::new(f::log()),
        appends: 0,
    };
    let mut coordinator = BusinessCoordinator::open(store, limits()).await.unwrap();
    coordinator.submit(request("one")).await.unwrap();
    assert!(
        coordinator
            .begin(
                request("one").id(),
                Some(&policy()),
                &state(),
                gateway(),
                timeout()
            )
            .await
            .is_err()
    );
    assert_eq!(
        coordinator.lookup(request("one").id()).unwrap().state,
        CommandState::Approved
    );
    assert!(coordinator.active().is_empty());
    assert!(matches!(
        coordinator.submit(request("two")).await,
        Err(CoordinatorError::Stopped)
    ));
    let mut reopened = BusinessCoordinator::open(coordinator.into_store(), limits())
        .await
        .unwrap();
    assert!(
        reopened
            .begin(
                request("one").id(),
                Some(&policy()),
                &state(),
                gateway(),
                timeout()
            )
            .await
            .unwrap()
            .1
            .is_none()
    );
}
#[tokio::test]
async fn physical_wal_reopen_preserves_orphan_ownership_and_reconciled_confirmation() {
    let dir = tempfile::tempdir().unwrap();
    let storage = FaultyStorage::new();
    storage.set_filesystem("ext4");
    let config = || {
        WalConfig::builder(
            dir.path(),
            f::log(),
            LogMode::Sealing,
            Arc::new(RecordingAlarms::new()),
        )
        .storage(Arc::new(storage.clone()))
        .plaintext("test fixture")
        .build()
        .unwrap()
    };
    let mut coordinator = BusinessCoordinator::open(
        WalWriter::<Sealing>::open(config()).await.unwrap(),
        limits(),
    )
    .await
    .unwrap();
    coordinator.submit(request("one")).await.unwrap();
    coordinator
        .begin(
            request("one").id(),
            Some(&policy()),
            &state(),
            gateway(),
            timeout(),
        )
        .await
        .unwrap();
    coordinator.into_store().close().await.unwrap();
    let mut reopened = BusinessCoordinator::open(
        WalWriter::<Sealing>::open(config()).await.unwrap(),
        limits(),
    )
    .await
    .unwrap();
    assert_eq!(
        reopened.lookup(request("one").id()).unwrap().state,
        CommandState::Uncertain
    );
    assert_eq!(reopened.active().len(), 1);
    reopened
        .confirm(
            request("one").id(),
            &confirmation(),
            &Verifier,
            gateway(),
            now(),
            NonZeroU32::new(100).unwrap(),
        )
        .await
        .unwrap()
        .unwrap();
    reopened.into_store().close().await.unwrap();
    let reopened = BusinessCoordinator::open(
        WalWriter::<Sealing>::open(config()).await.unwrap(),
        limits(),
    )
    .await
    .unwrap();
    assert_eq!(
        reopened.lookup(request("one").id()).unwrap().state,
        CommandState::Confirmed
    );
    assert!(reopened.active().is_empty());
    reopened.into_store().close().await.unwrap();
}
#[tokio::test]
async fn simultaneous_requests_have_one_resource_owner_and_other_resources_can_start() {
    let mut coordinator = BusinessCoordinator::open(InMemoryLogStore::new(f::log()), limits())
        .await
        .unwrap();
    coordinator.submit(request("one")).await.unwrap();
    coordinator.submit(request("two")).await.unwrap();
    let shared = tokio::sync::Mutex::new(coordinator);
    let first = async {
        shared
            .lock()
            .await
            .begin(
                request("one").id(),
                Some(&policy()),
                &state(),
                gateway(),
                timeout(),
            )
            .await
            .unwrap()
    };
    let second = async {
        shared
            .lock()
            .await
            .begin(
                request("two").id(),
                Some(&policy()),
                &state(),
                gateway(),
                timeout(),
            )
            .await
            .unwrap()
    };
    let (first, second) = tokio::join!(first, second);
    assert_eq!(
        usize::from(first.1.is_some()) + usize::from(second.1.is_some()),
        1
    );
    let mut coordinator = shared.into_inner();
    let mut other_target = request("other").target().clone();
    other_target.external_id = part("other-order");
    let other = BusinessActionRequest::new(
        CommandId::new("other").unwrap(),
        other_target.clone(),
        Revision::Native(part("r1")),
        part("reschedule"),
        b"{}".to_vec(),
        request("other").context().clone(),
    )
    .unwrap();
    let mut other_policy = policy();
    other_policy.target = other_target;
    let mut other_state = state();
    other_state
        .observation
        .as_mut()
        .unwrap()
        .observation
        .identity
        .external_id = part("other-order");
    coordinator.submit(other.clone()).await.unwrap();
    assert!(
        coordinator
            .begin(
                other.id(),
                Some(&other_policy),
                &other_state,
                gateway(),
                timeout()
            )
            .await
            .unwrap()
            .1
            .is_some()
    );
    assert_eq!(coordinator.active().len(), 2);
}

#[tokio::test]
async fn aggregate_parameter_budget_refuses_growth_without_forgetting_receipts() {
    use std::num::NonZeroUsize;
    let mut coordinator = BusinessCoordinator::open_with_parameter_budget(
        InMemoryLogStore::new(f::log()),
        limits(),
        NonZeroUsize::new(4).unwrap(),
    )
    .await
    .unwrap();
    coordinator.submit(request("one")).await.unwrap();
    coordinator.submit(request("two")).await.unwrap();
    assert_eq!(coordinator.retained_parameter_bytes(), 4);
    let head = coordinator.lookup(request("two").id()).unwrap().latest;
    assert!(matches!(
        coordinator.submit(request("three")).await,
        Err(CoordinatorError::ParameterCapacity)
    ));
    assert!(
        coordinator
            .submit(retry(&request("one")))
            .await
            .unwrap()
            .duplicate
    );
    assert_eq!(coordinator.retained_parameter_bytes(), 4);
    let store = coordinator.into_store();
    assert_eq!(store.head().unwrap().id(), head.seq);
    let mut reopened = BusinessCoordinator::open_with_parameter_budget(
        store,
        limits(),
        NonZeroUsize::new(6).unwrap(),
    )
    .await
    .unwrap();
    assert_eq!(reopened.retained_parameter_bytes(), 4);
    reopened.submit(request("three")).await.unwrap();
    assert_eq!(reopened.retained_parameter_bytes(), 6);
    assert!(matches!(
        BusinessCoordinator::open_with_parameter_budget(
            reopened.into_store(),
            limits(),
            NonZeroUsize::new(5).unwrap()
        )
        .await,
        Err(CoordinatorError::ParameterCapacity)
    ));
}
#[tokio::test]
async fn default_business_budget_does_not_multiply_payload_limit_by_command_count() {
    let original = request("large");
    let large = BusinessActionRequest::new(
        original.id().clone(),
        original.target().clone(),
        original.expected().clone(),
        original.action().clone(),
        vec![0; MAX_PAYLOAD_BYTES],
        original.context().clone(),
    )
    .unwrap();
    let mut coordinator = BusinessCoordinator::open(InMemoryLogStore::new(f::log()), limits())
        .await
        .unwrap();
    coordinator.submit(large).await.unwrap();
    assert_eq!(coordinator.retained_parameter_bytes(), MAX_PAYLOAD_BYTES);
    assert!(matches!(
        coordinator.submit(request("another")).await,
        Err(CoordinatorError::ParameterCapacity)
    ));
}

#[tokio::test]
async fn uncertain_business_timeout_releases_once_and_never_redispatches_on_replay() {
    use kyubi_command::business::BusinessWriteOutcome;
    let mut c = BusinessCoordinator::open(InMemoryLogStore::new(f::log()), limits())
        .await
        .unwrap();
    c.submit(request("one")).await.unwrap();
    assert!(
        c.begin(
            request("one").id(),
            Some(&policy()),
            &state(),
            gateway(),
            timeout()
        )
        .await
        .unwrap()
        .1
        .is_some()
    );
    let at = c.active()[0].2;
    c.finish(
        request("one").id(),
        BusinessWriteOutcome::Uncertain,
        gateway(),
        at,
    )
    .await
    .unwrap();
    let timeout = std::num::NonZeroU64::new(100).unwrap();
    assert!(
        c.release_uncertain(TimestampMs::new(at.get() + 99), timeout, gateway())
            .await
            .unwrap()
            .is_empty()
    );
    let mut c = BusinessCoordinator::open(c.into_store(), limits())
        .await
        .unwrap();
    assert_eq!(
        c.release_uncertain(TimestampMs::new(at.get() + 100), timeout, gateway())
            .await
            .unwrap()
            .len(),
        1
    );
    assert!(c.active().is_empty());
    assert!(
        c.release_uncertain(TimestampMs::new(at.get() + 101), timeout, gateway())
            .await
            .unwrap()
            .is_empty()
    );
    let mut c = BusinessCoordinator::open(c.into_store(), limits())
        .await
        .unwrap();
    assert!(c.active().is_empty());
    assert_eq!(
        c.lookup(request("one").id()).unwrap().state,
        CommandState::Uncertain
    );
    assert!(
        c.begin(
            request("one").id(),
            Some(&policy()),
            &state(),
            gateway(),
            kyubi_command_contract::write::WriteTimeout::from_millis(50).unwrap()
        )
        .await
        .unwrap()
        .1
        .is_none()
    );
    c.submit(request("two")).await.unwrap();
    assert!(
        c.begin(
            request("two").id(),
            Some(&policy()),
            &state(),
            gateway(),
            kyubi_command_contract::write::WriteTimeout::from_millis(50).unwrap()
        )
        .await
        .unwrap()
        .1
        .is_some()
    );
}

#[tokio::test]
async fn awaiting_business_readback_releases_as_uncertain_without_a_second_attempt() {
    use kyubi_command::business::BusinessWriteOutcome;
    let mut c = BusinessCoordinator::open(InMemoryLogStore::new(f::log()), limits())
        .await
        .unwrap();
    c.submit(request("one")).await.unwrap();
    assert!(
        c.begin(
            request("one").id(),
            Some(&policy()),
            &state(),
            gateway(),
            timeout()
        )
        .await
        .unwrap()
        .1
        .is_some()
    );
    let at = c.active()[0].2;
    c.finish(
        request("one").id(),
        BusinessWriteOutcome::Accepted { receipt: None },
        gateway(),
        TimestampMs::new(at.get() + 50),
    )
    .await
    .unwrap();
    let mut c = BusinessCoordinator::open(c.into_store(), limits())
        .await
        .unwrap();
    assert_eq!(
        c.release_uncertain(
            TimestampMs::new(at.get() + 100),
            std::num::NonZeroU64::new(100).unwrap(),
            gateway()
        )
        .await
        .unwrap()[0]
            .state,
        CommandState::Uncertain
    );
    assert!(c.active().is_empty());
    assert!(
        c.begin(
            request("one").id(),
            Some(&policy()),
            &state(),
            gateway(),
            timeout()
        )
        .await
        .unwrap()
        .1
        .is_none()
    );
    assert!(
        c.confirm(
            request("one").id(),
            &confirmation(),
            &Verifier,
            gateway(),
            TimestampMs::new(at.get() + 101),
            NonZeroU32::new(5000).unwrap()
        )
        .await
        .unwrap()
        .is_none()
    );
    c.submit(request("two")).await.unwrap();
    assert!(
        c.begin(
            request("two").id(),
            Some(&policy()),
            &state(),
            gateway(),
            timeout()
        )
        .await
        .unwrap()
        .1
        .is_some()
    );
}
