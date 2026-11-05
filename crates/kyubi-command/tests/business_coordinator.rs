//! Business retry/review contract on memory and real WAL; no vendor mutations.
#![allow(clippy::unwrap_used)]
use kyubi_command::{BusinessCoordinator, CommandState, CoordinatorError, LedgerLimits};
use kyubi_core::business::*;
use kyubi_core::business_action::*;
use kyubi_core::business_action_audit::BusinessActionAudit;
use kyubi_core::command::CommandId;
use kyubi_core::testing::{InMemoryLogStore, RecordingAlarms, command as f};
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
    let requested = Record::BusinessActionAudit(BusinessActionAudit::requested(request("one")));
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
        .append(vec![Record::BusinessActionAudit(orphan)])
        .await
        .unwrap();
    assert!(matches!(
        BusinessCoordinator::open(store, limits()).await,
        Err(CoordinatorError::InvalidHistory(_))
    ));
    let mut store = InMemoryLogStore::new(f::log());
    store
        .append(vec![
            Record::BusinessActionAudit(BusinessActionAudit::requested(request("one"))),
            Record::BusinessActionAudit(BusinessActionAudit::requested(request("two"))),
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
