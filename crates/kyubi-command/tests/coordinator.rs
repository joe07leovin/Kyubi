//! Shared orchestration against both memory and actual WAL ports; no protocol I/O.
#![allow(clippy::unwrap_used)]
use kyubi_command::{CommandCoordinator, CoordinatorError, LedgerLimits};
use kyubi_command_contract::command::{CommandId, CommandRequest};
use kyubi_command_contract::command_execution::CommandState;
use kyubi_command_contract::testing as f;
use kyubi_core::testing::{InMemoryLogStore, RecordingAlarms};
use kyubi_core::{
    ActorId, BoxStream, ChainHead, Envelope, LogId, LogReplay, LogStore, LogStoreError, Record,
    SeqId, TimestampMs,
};
use kyubi_wal::testing::{Fault, FaultyStorage};
use kyubi_wal::{LogMode, Sealing, WalConfig, WalWriter};
use std::sync::Arc;
fn limits() -> LedgerLimits {
    LedgerLimits::new(20).unwrap()
}
fn gateway() -> ActorId {
    ActorId::new("gateway").unwrap()
}
fn retried(request: &CommandRequest) -> CommandRequest {
    let mut context = request.context().clone();
    context.received_at = TimestampMs::new(context.received_at.get() + 1);
    CommandRequest::new(
        request.id().clone(),
        request.target().clone(),
        request.value(),
        context,
    )
    .unwrap()
}
async fn contract<L: LogStore>(store: L) -> L {
    let mut coordinator = CommandCoordinator::open(store, limits()).await.unwrap();
    let request = f::request("id-1");
    let first = coordinator.submit(request.clone()).await.unwrap();
    assert_eq!(first.state, CommandState::Pending);
    let duplicate = coordinator.submit(retried(&request)).await.unwrap();
    assert!(duplicate.duplicate);
    assert_eq!(duplicate.latest, first.latest);
    let approved = coordinator
        .review(request.id(), Some(&f::policy()), &f::state(), gateway())
        .await
        .unwrap();
    assert_eq!(approved.state, CommandState::Approved);
    assert!(!approved.duplicate);
    let duplicate = coordinator
        .review(request.id(), Some(&f::policy()), &f::state(), gateway())
        .await
        .unwrap();
    assert!(duplicate.duplicate);
    assert_eq!(duplicate.latest, approved.latest);
    let store = coordinator.into_store();
    assert_eq!(store.head().unwrap().id().get(), 2);
    let mut reopened = CommandCoordinator::open(store, limits()).await.unwrap();
    let duplicate = reopened.submit(retried(&request)).await.unwrap();
    assert!(duplicate.duplicate);
    assert_eq!(duplicate.state, CommandState::Approved);
    reopened.into_store()
}
#[tokio::test]
async fn shared_contract_works_with_memory_and_real_wal_without_adapter_changes() {
    contract(InMemoryLogStore::new(f::log())).await;
    let dir = tempfile::tempdir().unwrap();
    let faults = FaultyStorage::new();
    faults.set_filesystem("ext4");
    let config = || {
        WalConfig::builder(
            dir.path(),
            f::log(),
            LogMode::Sealing,
            Arc::new(RecordingAlarms::new()),
        )
        .storage(Arc::new(faults.clone()))
        .plaintext("test fixture")
        .build()
        .unwrap()
    };
    let store = WalWriter::<Sealing>::open(config()).await.unwrap();
    contract(store).await.close().await.unwrap();
    let store = WalWriter::<Sealing>::open(config()).await.unwrap();
    let mut coordinator = CommandCoordinator::open(store, limits()).await.unwrap();
    assert!(
        coordinator
            .submit(retried(&f::request("id-1")))
            .await
            .unwrap()
            .duplicate
    );
    coordinator.into_store().close().await.unwrap();
}
#[tokio::test]
async fn conflicting_id_or_one_refusal_does_not_mutate_another_command() {
    let mut coordinator = CommandCoordinator::open(InMemoryLogStore::new(f::log()), limits())
        .await
        .unwrap();
    let request = f::request("one");
    let first = coordinator.submit(request.clone()).await.unwrap();
    let altered = CommandRequest::new(
        request.id().clone(),
        request.target().clone(),
        request.value() + 1,
        request.context().clone(),
    )
    .unwrap();
    assert!(matches!(
        coordinator.submit(altered).await,
        Err(CoordinatorError::Conflict)
    ));
    assert_eq!(
        coordinator.lookup(request.id()).unwrap().latest,
        first.latest
    );
    let second = f::request("two");
    coordinator.submit(second.clone()).await.unwrap();
    let mut blocked = f::state();
    blocked.kill_switch = Some(true);
    let refused = coordinator
        .review(request.id(), Some(&f::policy()), &blocked, gateway())
        .await
        .unwrap();
    assert!(matches!(refused.state, CommandState::Refused(_)));
    assert_eq!(
        coordinator
            .review(second.id(), Some(&f::policy()), &f::state(), gateway())
            .await
            .unwrap()
            .state,
        CommandState::Approved
    );
}
#[tokio::test]
async fn capacity_refuses_new_ids_without_evicting_existing_decisions() {
    let mut coordinator = CommandCoordinator::open(
        InMemoryLogStore::new(f::log()),
        LedgerLimits::new(1).unwrap(),
    )
    .await
    .unwrap();
    coordinator.submit(f::request("one")).await.unwrap();
    assert!(matches!(
        coordinator.submit(f::request("two")).await,
        Err(CoordinatorError::Capacity)
    ));
    assert!(
        coordinator
            .submit(f::request("one"))
            .await
            .unwrap()
            .duplicate
    );
    assert!(
        coordinator
            .lookup(&CommandId::new("two").unwrap())
            .is_none()
    );
    assert!(LedgerLimits::new(0).is_none());
    assert!(LedgerLimits::new(10_001).is_none());
}
#[tokio::test]
async fn replay_checks_lifecycle_not_only_hashes() {
    let mut store = InMemoryLogStore::new(f::log());
    let records = f::records();
    store
        .append(vec![
            records[0].clone(),
            records[1].clone(),
            records[1].clone(),
        ])
        .await
        .unwrap();
    assert!(matches!(
        CommandCoordinator::open(store, limits()).await,
        Err(CoordinatorError::InvalidHistory(_))
    ));
    let mut store = InMemoryLogStore::new(f::log());
    store
        .append(vec![records[0].clone(), records[3].clone()])
        .await
        .unwrap();
    assert!(matches!(
        CommandCoordinator::open(store, limits()).await,
        Err(CoordinatorError::InvalidHistory(_))
    ));
    assert!(
        CommandCoordinator::open(InMemoryLogStore::new(LogId::raw(f::log().edge)), limits())
            .await
            .is_err()
    );
}
#[tokio::test]
async fn failed_approval_append_stops_writes_and_preserves_the_last_receipt() {
    let dir = tempfile::tempdir().unwrap();
    let faults = FaultyStorage::new();
    faults.set_filesystem("ext4");
    let config = WalConfig::builder(
        dir.path(),
        f::log(),
        LogMode::Sealing,
        Arc::new(RecordingAlarms::new()),
    )
    .storage(Arc::new(faults.clone()))
    .plaintext("test fixture")
    .build()
    .unwrap();
    let store = WalWriter::<Sealing>::open(config).await.unwrap();
    let mut coordinator = CommandCoordinator::open(store, limits()).await.unwrap();
    let request = f::request("one");
    coordinator.submit(request.clone()).await.unwrap();
    faults.inject(Fault::SyncFail);
    assert!(
        coordinator
            .review(request.id(), Some(&f::policy()), &f::state(), gateway())
            .await
            .is_err()
    );
    assert_eq!(
        coordinator.lookup(request.id()).unwrap().state,
        CommandState::Pending
    );
    assert!(matches!(
        coordinator.submit(f::request("two")).await,
        Err(CoordinatorError::Stopped)
    ));
}
struct PausedStore(InMemoryLogStore);
impl LogReplay for PausedStore {
    fn log(&self) -> &LogId {
        self.0.log()
    }
    fn replay(&self, from: SeqId) -> BoxStream<'_, Result<Envelope, LogStoreError>> {
        self.0.replay(from)
    }
    fn head(&self) -> Option<ChainHead> {
        self.0.head()
    }
}
#[async_trait::async_trait]
impl LogStore for PausedStore {
    async fn append(&mut self, _records: Vec<Record>) -> Result<Vec<Envelope>, LogStoreError> {
        std::future::pending().await
    }
}
#[tokio::test]
async fn cancelling_an_in_progress_audit_append_requires_reopen() {
    use std::future::Future;
    let mut coordinator =
        CommandCoordinator::open(PausedStore(InMemoryLogStore::new(f::log())), limits())
            .await
            .unwrap();
    {
        let mut pending = std::pin::pin!(coordinator.submit(f::request("one")));
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(pending.as_mut().poll(&mut cx).is_pending());
    }
    assert!(matches!(
        coordinator.submit(f::request("two")).await,
        Err(CoordinatorError::Stopped)
    ));
}

#[tokio::test]
async fn replay_refuses_over_capacity_history_instead_of_forgetting_old_ids() {
    let mut store = InMemoryLogStore::new(f::log());
    store.append(f::records()).await.unwrap();
    assert!(matches!(
        CommandCoordinator::open(store, LedgerLimits::new(1).unwrap()).await,
        Err(CoordinatorError::Capacity)
    ));
}
