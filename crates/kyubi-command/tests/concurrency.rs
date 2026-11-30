//! Concurrent callers against one coordinator. This covers durable admission and
//! review, not MQTT authentication or physical execution/target leases.
#![allow(clippy::unwrap_used)]
use kyubi_command::{CommandCoordinator, CoordinatorError, LedgerLimits, Receipt};
use kyubi_command_contract::command::{
    CommandContext, CommandId, CommandLimits, CommandPolicy, CommandRequest,
};
use kyubi_command_contract::command_execution::CommandState;
use kyubi_command_contract::testing as f;
use kyubi_core::testing::{InMemoryLogStore, RecordingAlarms};
use kyubi_core::{
    ActorId, BoxStream, ChainHead, Envelope, Limit, LogId, LogReplay, LogStore, LogStoreError,
    Record, RowReader, SeqId, TimestampMs, verify,
};
use kyubi_wal::testing::FaultyStorage;
use kyubi_wal::{LogMode, Sealing, WalConfig, WalWriter};
use std::sync::Arc;
use tokio::sync::{Barrier, Mutex, oneshot};

type Shared = Arc<Mutex<CommandCoordinator<WalWriter<Sealing>>>>;
fn user_request(id: &str, user: &str, value: i16) -> CommandRequest {
    let context = CommandContext {
        by: ActorId::new(user).unwrap(),
        ..f::request(id).context().clone()
    };
    CommandRequest::new(
        CommandId::new(id).unwrap(),
        f::target(),
        i64::from(value),
        context,
    )
    .unwrap()
}
async fn coordinator(path: &std::path::Path) -> (Shared, kyubi_wal::WalReader) {
    let storage = FaultyStorage::new();
    storage.set_filesystem("ext4");
    let config = WalConfig::builder(
        path,
        f::log(),
        LogMode::Sealing,
        Arc::new(RecordingAlarms::new()),
    )
    .storage(Arc::new(storage))
    .plaintext("test fixture")
    .build()
    .unwrap();
    let store = WalWriter::<Sealing>::open(config).await.unwrap();
    let reader = store.reader();
    let coordinator = CommandCoordinator::open(store, LedgerLimits::new(20).unwrap())
        .await
        .unwrap();
    (Arc::new(Mutex::new(coordinator)), reader)
}
async fn simultaneous_submissions(
    shared: &Shared,
    requests: Vec<CommandRequest>,
) -> Vec<Result<Receipt, CoordinatorError>> {
    let barrier = Arc::new(Barrier::new(requests.len() + 1));
    let mut workers = Vec::new();
    for request in requests {
        let coordinator = shared.clone();
        let ready = barrier.clone();
        workers.push(tokio::spawn(async move {
            ready.wait().await;
            coordinator.lock().await.submit(request).await
        }));
    }
    barrier.wait().await;
    let mut results = Vec::new();
    for worker in workers {
        results.push(worker.await.unwrap());
    }
    results
}
async fn close(shared: Shared) {
    Arc::try_unwrap(shared)
        .ok()
        .unwrap()
        .into_inner()
        .into_store()
        .close()
        .await
        .unwrap();
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_users_same_target_keep_both_intents_in_one_verified_wal() {
    let dir = tempfile::tempdir().unwrap();
    let (shared, reader) = coordinator(dir.path()).await;
    let requests = vec![
        user_request("user-a-1", "user-a", 20_847),
        user_request("user-b-1", "user-b", 20_848),
    ];
    let results = simultaneous_submissions(&shared, requests.clone()).await;
    let mut positions = results
        .into_iter()
        .map(|r| r.unwrap().request.seq.get())
        .collect::<Vec<_>>();
    positions.sort();
    assert_eq!(positions, [1, 2]);
    let rows = reader
        .rows_since(None, Limit::new(10).unwrap())
        .await
        .unwrap();
    assert_eq!(rows.len(), 2);
    for request in &requests {
        assert!(rows.iter().any(|row| {
            row.record()
                .open::<kyubi_command_contract::command::CommandAudit>()
                .is_some_and(|a| a.is_ok_and(|a| a.request() == Some(request)))
        }));
    }
    assert!(verify(&f::log(), rows).unwrap().is_some());
    // Keeping both intents is not permission to execute them together. Physical
    // execution must add a per-target durable lease and explicit Busy response.
    close(shared).await;
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn simultaneous_redelivery_appends_once_even_when_receive_time_changes() {
    let dir = tempfile::tempdir().unwrap();
    let (shared, reader) = coordinator(dir.path()).await;
    let first = f::request("same-id");
    let mut context = first.context().clone();
    context.received_at = TimestampMs::new(context.received_at.get() + 1);
    let second = CommandRequest::new(
        first.id().clone(),
        first.target().clone(),
        first.value(),
        context,
    )
    .unwrap();
    let receipts = simultaneous_submissions(&shared, vec![first, second])
        .await
        .into_iter()
        .map(Result::unwrap)
        .collect::<Vec<_>>();
    assert_eq!(receipts.iter().filter(|r| !r.duplicate).count(), 1);
    assert_eq!(receipts[0].request, receipts[1].request);
    assert_eq!(
        reader
            .rows_since(None, Limit::new(10).unwrap())
            .await
            .unwrap()
            .len(),
        1
    );
    close(shared).await;
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_changed_intent_with_same_id_has_one_winner_and_one_conflict() {
    let dir = tempfile::tempdir().unwrap();
    let (shared, reader) = coordinator(dir.path()).await;
    let requests = vec![
        user_request("collision", "user-a", 20_847),
        user_request("collision", "user-b", 20_848),
    ];
    let results = simultaneous_submissions(&shared, requests.clone()).await;
    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
    assert_eq!(
        results
            .iter()
            .filter(|r| matches!(r, Err(CoordinatorError::Conflict)))
            .count(),
        1
    );
    let winner = results.iter().position(Result::is_ok).unwrap();
    let rows = reader
        .rows_since(None, Limit::new(10).unwrap())
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert!(
        rows[0]
            .record()
            .open::<kyubi_command_contract::command::CommandAudit>()
            .is_some_and(|a| a.is_ok_and(|a| a.request() == Some(&requests[winner])))
    );
    close(shared).await;
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_approvers_do_not_overwrite_or_duplicate_the_first_sealed_review() {
    let dir = tempfile::tempdir().unwrap();
    let (shared, reader) = coordinator(dir.path()).await;
    let request = f::request("review-race");
    shared.lock().await.submit(request.clone()).await.unwrap();
    let policy = Arc::new(
        CommandPolicy::new(
            f::target(),
            CommandLimits {
                minimum: -32_768.0,
                maximum: 32_767.0,
                max_step: 100.0,
                max_ttl_ms: 30_000,
                max_observation_age_ms: 5_000,
            },
            request.context().policy,
            vec![request.context().by.clone()],
            vec![
                ActorId::new("operator-a").unwrap(),
                ActorId::new("operator-b").unwrap(),
            ],
        )
        .unwrap(),
    );
    let barrier = Arc::new(Barrier::new(3));
    let mut workers = Vec::new();
    for name in ["operator-a", "operator-b"] {
        let coordinator = shared.clone();
        let ready = barrier.clone();
        let policy = policy.clone();
        let id = request.id().clone();
        workers.push(tokio::spawn(async move {
            let mut state = f::state();
            state.approver = Some(ActorId::new(name).unwrap());
            ready.wait().await;
            coordinator
                .lock()
                .await
                .review(&id, Some(&policy), &state, ActorId::new("gateway").unwrap())
                .await
        }));
    }
    barrier.wait().await;
    let mut receipts = Vec::new();
    for worker in workers {
        receipts.push(worker.await.unwrap().unwrap());
    }
    assert_eq!(receipts.iter().filter(|r| !r.duplicate).count(), 1);
    assert!(receipts.iter().all(|r| r.state == CommandState::Approved));
    assert_eq!(receipts[0].latest, receipts[1].latest);
    let rows = reader
        .rows_since(None, Limit::new(10).unwrap())
        .await
        .unwrap();
    assert_eq!(rows.len(), 2);
    assert!(
        rows[1]
            .record()
            .open::<kyubi_command_contract::command::CommandAudit>()
            .is_some_and(|a| a
                .is_ok_and(|a| a.is_approved()
                    && ["operator-a", "operator-b"].contains(&a.actor().as_str())))
    );
    assert!(verify(&f::log(), rows).unwrap().is_some());
    close(shared).await;
}
struct PausedStore {
    inner: InMemoryLogStore,
    started: Option<oneshot::Sender<()>>,
}
impl LogReplay for PausedStore {
    fn log(&self) -> &LogId {
        self.inner.log()
    }
    fn replay(&self, from: SeqId) -> BoxStream<'_, Result<Envelope, LogStoreError>> {
        self.inner.replay(from)
    }
    fn head(&self) -> Option<ChainHead> {
        LogReplay::head(&self.inner)
    }
}
#[async_trait::async_trait]
impl LogStore for PausedStore {
    async fn append(&mut self, _records: Vec<Record>) -> Result<Vec<Envelope>, LogStoreError> {
        if let Some(started) = self.started.take() {
            let _ = started.send(());
        }
        std::future::pending().await
    }
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancelling_an_uncertain_append_cannot_let_another_waiting_user_mutate_audit() {
    let (started, waiting) = oneshot::channel();
    let coordinator = CommandCoordinator::open(
        PausedStore {
            inner: InMemoryLogStore::new(f::log()),
            started: Some(started),
        },
        LedgerLimits::new(20).unwrap(),
    )
    .await
    .unwrap();
    let shared = Arc::new(Mutex::new(coordinator));
    let first = shared.clone();
    let task = tokio::spawn(async move { first.lock().await.submit(f::request("one")).await });
    tokio::time::timeout(std::time::Duration::from_secs(3), waiting)
        .await
        .unwrap()
        .unwrap();
    let second = shared.clone();
    let queued = tokio::spawn(async move { second.lock().await.submit(f::request("two")).await });
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    assert!(matches!(
        tokio::time::timeout(std::time::Duration::from_secs(3), queued)
            .await
            .unwrap()
            .unwrap(),
        Err(CoordinatorError::Stopped)
    ));
}
