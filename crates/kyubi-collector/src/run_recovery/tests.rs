use super::*;
use kyubi_core::{
    ChannelAddress, DeviceId, EdgeId, GapCause, LogId, MonoNs, PayloadEncoding, SeqId,
};
use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
};

struct TestClock;
impl Clock for TestClock {
    fn wall(&self) -> TimestampMs {
        TimestampMs::new(10_000)
    }
    fn mono(&self) -> MonoNs {
        MonoNs::new(1)
    }
}
struct Script {
    answers: VecDeque<Result<RawHistory, HistoryError>>,
    closed: Arc<AtomicBool>,
}
impl HistoryReader for Script {
    async fn read(
        &mut self,
        _: &SourceChannel,
        _: TimeSpan,
        _: &CancellationToken,
    ) -> Result<RawHistory, HistoryError> {
        self.answers
            .pop_front()
            .unwrap_or(Err(HistoryError::Unknown))
    }
    async fn close(&mut self) {
        self.closed.store(true, Ordering::SeqCst);
    }
}
#[derive(Clone, Default)]
struct Stored(Arc<Mutex<HashSet<(ChannelId, DedupeKey)>>>);
impl StoredReadings for Stored {
    async fn keys_in(&self, channel: &ChannelId, span: TimeSpan) -> HashSet<DedupeKey> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .filter(|(c, k)| c == channel && k.t_origin() >= span.start && k.t_origin() < span.end)
            .map(|(_, k)| k.clone())
            .collect()
    }
    async fn confirmed_keys(
        &self,
        candidates: &HashSet<(ChannelId, DedupeKey)>,
    ) -> HashSet<(ChannelId, DedupeKey)> {
        self.0
            .lock()
            .unwrap()
            .intersection(candidates)
            .cloned()
            .collect()
    }
}
struct Idle;
impl LiveLoad for Idle {
    fn busy(&self) -> bool {
        false
    }
}
fn channel() -> SourceChannel {
    SourceChannel {
        adapter: "fixture".into(),
        device: DeviceId::new("source-a").unwrap(),
        address: ChannelAddress::new("temperature").unwrap(),
        encoding: PayloadEncoding::U32Be,
    }
}
fn reading(at: i64, value: u32) -> RawReading {
    RawReading {
        channel: channel(),
        payload: value.to_be_bytes().to_vec().into(),
        run: RunId::new(1),
        t_wall: TimestampMs::new(10_000),
        t_mono: MonoNs::new(1),
        t_origin: Some(TimestampMs::new(at)),
        source_id: None,
        source_quality: None,
        late: None,
    }
}
fn job() -> BackfillJob {
    BackfillJob {
        at: RecordRef {
            log: LogId::raw(EdgeId::new("test").unwrap()),
            seq: SeqId::FIRST,
        },
        gap: DataGap {
            channel: channel().id(),
            cause: GapCause::Disconnected,
            last_seen: TimestampMs::new(1000),
            detected_at: TimestampMs::new(2000),
            lost: None,
        },
    }
}
fn worker(
    answers: Vec<Result<RawHistory, HistoryError>>,
    stored: Stored,
    capacity: usize,
) -> (
    BackfillWorker<Script, Stored, Idle>,
    mpsc::Receiver<BackfillOutput>,
    Arc<AtomicBool>,
) {
    let closed = Arc::new(AtomicBool::new(false));
    let (out, rx) = mpsc::channel(8);
    let worker = BackfillWorker::new(
        Script {
            answers: answers.into(),
            closed: closed.clone(),
        },
        stored,
        Idle,
        [channel()],
        Arc::new(TestClock),
        RunId::new(2),
        BackfillSettings {
            plan: BackfillConfig {
                max_age: Duration::from_secs(60),
                skew_margin: Duration::ZERO,
                chunk_span: Duration::from_secs(5),
            },
            max_requests_per_s: NonZeroU32::new(10).unwrap(),
            retry_after: Duration::from_millis(100),
            pause_poll: Duration::from_millis(10),
            dedupe_skew: Duration::ZERO,
            emitted_key_capacity: NonZeroUsize::new(capacity).unwrap(),
        },
        out,
        NonZeroU32::MIN,
    )
    .with_plan_capacity(NonZeroUsize::new(8).unwrap());
    (worker, rx, closed)
}
fn complete(values: Vec<RawReading>) -> Result<RawHistory, HistoryError> {
    Ok(RawHistory {
        values,
        end: HistoryEnd::Complete,
    })
}

#[tokio::test(start_paused = true)]
async fn interrupted_values_survive_retry_without_duplicate_and_link_follows_values() {
    let first = reading(1100, 1);
    let second = reading(1200, 2);
    let (worker, mut rx, closed) = worker(
        vec![
            Ok(RawHistory {
                values: vec![first.clone()],
                end: HistoryEnd::Interrupted,
            }),
            complete(vec![first, second]),
        ],
        Stored::default(),
        8,
    );
    let (tx, jobs) = mpsc::channel(1);
    tx.send(job()).await.unwrap();
    drop(tx);
    worker.run(jobs, CancellationToken::new()).await;
    let mut rows = Vec::new();
    while let Some(row) = rx.recv().await {
        rows.push(row);
    }
    assert_eq!(rows.len(), 3);
    for row in &rows[..2] {
        assert!(
            matches!(row,BackfillOutput::Value(r) if r.late == Some(LateDelivery::Backfill {gap:job().at}))
        );
    }
    let BackfillOutput::Link(link) = &rows[2] else {
        panic!("values must precede recovery evidence")
    };
    assert_eq!(link.outcome, RecoveryOutcome::Full);
    assert_eq!(link.recovered.unwrap().count.get(), 2);
    assert!(closed.load(Ordering::SeqCst));
}

#[tokio::test(start_paused = true)]
async fn admission_waits_for_durable_membership_instead_of_evicting_pending_keys() {
    let stored = Stored::default();
    let (worker, mut rx, closed) = worker(
        vec![complete(vec![reading(1100, 1), reading(1200, 2)])],
        stored.clone(),
        1,
    );
    let (tx, jobs) = mpsc::channel(1);
    tx.send(job()).await.unwrap();
    drop(tx);
    let stop = CancellationToken::new();
    let task = tokio::spawn(worker.run(jobs, stop.clone()));
    let Some(BackfillOutput::Value(first)) = rx.recv().await else {
        panic!("first value missing")
    };
    tokio::time::advance(Duration::from_secs(1)).await;
    tokio::task::yield_now().await;
    assert!(
        rx.try_recv().is_err(),
        "unconfirmed key must block the next value/link"
    );
    stored
        .0
        .lock()
        .unwrap()
        .insert((first.channel.id(), DedupeKey::of(&first).unwrap()));
    assert!(matches!(rx.recv().await, Some(BackfillOutput::Value(_))));
    assert!(matches!(rx.recv().await, Some(BackfillOutput::Link(_))));
    task.await.unwrap();
    assert!(closed.load(Ordering::SeqCst));
}

#[tokio::test(start_paused = true)]
async fn cancelling_a_durable_admission_wait_leaves_the_gap_pending_and_closes_session() {
    let (worker, mut rx, closed) = worker(
        vec![complete(vec![reading(1100, 1), reading(1200, 2)])],
        Stored::default(),
        1,
    );
    let (tx, jobs) = mpsc::channel(1);
    tx.send(job()).await.unwrap();
    drop(tx);
    let stop = CancellationToken::new();
    let task = tokio::spawn(worker.run(jobs, stop.clone()));
    assert!(matches!(rx.recv().await, Some(BackfillOutput::Value(_))));
    stop.cancel();
    task.await.unwrap();
    assert!(
        rx.recv().await.is_none(),
        "cancelled partial recovery must not close its gap"
    );
    assert!(closed.load(Ordering::SeqCst));
}

#[tokio::test(start_paused = true)]
async fn unknown_history_never_becomes_no_history_or_full() {
    let (worker, mut rx, closed) = worker(vec![Err(HistoryError::Unknown)], Stored::default(), 8);
    let (tx, jobs) = mpsc::channel(1);
    tx.send(job()).await.unwrap();
    drop(tx);
    let stop = CancellationToken::new();
    let task = tokio::spawn(worker.run(jobs, stop.clone()));
    tokio::time::advance(Duration::from_secs(1)).await;
    tokio::task::yield_now().await;
    assert!(rx.try_recv().is_err());
    stop.cancel();
    task.await.unwrap();
    assert!(rx.recv().await.is_none());
    assert!(closed.load(Ordering::SeqCst));
}

#[tokio::test(start_paused = true)]
async fn explicitly_unsupported_history_closes_with_no_history() {
    let (worker, mut rx, _) = worker(vec![Err(HistoryError::NotSupported)], Stored::default(), 8);
    let (tx, jobs) = mpsc::channel(1);
    tx.send(job()).await.unwrap();
    drop(tx);
    worker.run(jobs, CancellationToken::new()).await;
    let Some(BackfillOutput::Link(link)) = rx.recv().await else {
        panic!("explicit unsupported evidence missing")
    };
    assert_eq!(
        link.outcome,
        RecoveryOutcome::NotRecoverable(NotRecoverableReason::NoHistory)
    );
    assert!(link.recovered.is_none());
    assert!(rx.recv().await.is_none());
}
