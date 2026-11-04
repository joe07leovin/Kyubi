//! Protocol-neutral owned source workers. Native construction stays in run.rs.
use anyhow::{Result, anyhow, ensure};
#[cfg(test)]
use selvedge_core::SourceEvent;
use selvedge_core::source_lifecycle::{SourceHistory, SourceLifecycle, SourceTransition};
use selvedge_core::{ActorId, BoxFuture, DeviceId, Hash32, Record, RecordRef, RunId};
use std::{
    collections::HashMap,
    sync::{
        Arc, RwLock,
        atomic::{AtomicBool, AtomicU8, Ordering},
    },
    time::Duration,
};
use tokio::{
    sync::{mpsc, oneshot},
    task::JoinHandle,
};
use tokio_util::sync::CancellationToken;

#[derive(Debug)]
pub(crate) enum FeedOutcome {
    Done,
    Terminal(String),
}
#[derive(Debug)]
pub(crate) struct DeviceState {
    pub id: DeviceId,
    pub metrics: crate::ops_metrics::LinkMetrics,
    pub epoch: std::sync::atomic::AtomicU64,
    pub received: std::sync::atomic::AtomicU64,
    pub payload_bytes: std::sync::atomic::AtomicU64,
    pub last_received: std::sync::atomic::AtomicI64,
    link: AtomicU8,
    pub reconfiguring: AtomicBool,
    reading: AtomicBool,
    expected: std::collections::HashSet<selvedge_core::ChannelId>,
    seen: std::sync::Mutex<std::collections::HashSet<selvedge_core::ChannelId>>,
}
impl DeviceState {
    pub fn new(id: DeviceId) -> Self {
        Self {
            id,
            metrics: Default::default(),
            epoch: Default::default(),
            received: Default::default(),
            payload_bytes: Default::default(),
            last_received: std::sync::atomic::AtomicI64::new(i64::MIN),
            link: AtomicU8::new(0),
            reconfiguring: AtomicBool::new(false),
            reading: AtomicBool::new(false),
            expected: std::collections::HashSet::new(),
            seen: std::sync::Mutex::new(std::collections::HashSet::new()),
        }
    }
    pub fn with_channels(
        id: DeviceId,
        channels: impl IntoIterator<Item = selvedge_core::ChannelId>,
    ) -> Self {
        let mut state = Self::new(id);
        state.expected = channels.into_iter().collect();
        state
    }
    #[cfg(test)]
    pub fn observe(&self, event: &SourceEvent) {
        self.note(
            match event {
                SourceEvent::Reading(_) => 1,
                SourceEvent::Gap(g) if g.cause == selvedge_core::GapCause::Disconnected => 2,
                _ => 0,
            },
            match event {
                SourceEvent::Reading(r) => Some(r.channel.id()),
                _ => None,
            },
        );
    }
    pub fn needs_readiness(&self) -> bool {
        !self.reading.load(Ordering::Acquire)
    }
    pub fn note(&self, hint: u8, channel: Option<selvedge_core::ChannelId>) {
        if hint != 0 {
            self.link.store(hint, Ordering::Relaxed);
        }
        if hint == 1 && !self.reading.load(Ordering::Acquire) {
            if self.expected.is_empty() {
                self.reading.store(true, Ordering::Release);
            } else if let Some(channel) = channel
                && let Ok(mut seen) = self.seen.lock()
            {
                if self.expected.contains(&channel) {
                    seen.insert(channel);
                }
                if seen.len() == self.expected.len() {
                    self.reading.store(true, Ordering::Release);
                }
            }
        }
    }
    pub fn fail(&self) {
        selvedge_core::operations::LinkObserver::link(
            &self.metrics,
            selvedge_core::operations::LinkState::Failed,
        );
        self.link.store(3, Ordering::Release);
    }
    pub fn word(&self) -> &'static str {
        match self.link.load(Ordering::Acquire) {
            1 => "connected",
            2 => "down",
            3 => "failed",
            _ => "connecting",
        }
    }
}
pub(crate) type States = Arc<RwLock<Vec<Arc<DeviceState>>>>;
type Launch = Box<
    dyn FnOnce(
            CancellationToken,
            RunId,
            Option<selvedge_core::SeqId>,
        ) -> BoxFuture<'static, FeedOutcome>
        + Send,
>;
pub(crate) struct Worker {
    pub id: DeviceId,
    pub origin: Hash32,
    pub selected: Hash32,
    pub state: Arc<DeviceState>,
    pub launch: Launch,
}
struct Running {
    origin: Hash32,
    selected: Hash32,
    opened: RecordRef,
    history: SourceHistory,
    state: Arc<DeviceState>,
    stop: CancellationToken,
    task: Option<JoinHandle<FeedOutcome>>,
}
enum Change {
    Stop(Vec<DeviceId>, oneshot::Sender<()>),
    Start(Vec<Worker>, oneshot::Sender<()>),
}
#[derive(Clone)]
pub(crate) struct Handle {
    commands: mpsc::Sender<Change>,
    pub states: States,
    stop: CancellationToken,
}
impl Handle {
    async fn request(&self, change: Change, done: oneshot::Receiver<()>) -> Result<()> {
        tokio::select! {biased;()=self.stop.cancelled()=>return Err(anyhow!("run is stopping")),sent=self.commands.send(change)=>sent.map_err(|_|anyhow!("source supervisor stopped"))?};
        done.await
            .map_err(|_| anyhow!("source handover was not completed"))
    }
    pub async fn stop_devices(&self, ids: Vec<DeviceId>) -> Result<()> {
        let (tx, rx) = oneshot::channel();
        self.request(Change::Stop(ids, tx), rx).await
    }
    pub async fn start(&self, workers: Vec<Worker>) -> Result<()> {
        let (tx, rx) = oneshot::channel();
        self.request(Change::Start(workers, tx), rx).await
    }
    pub async fn ready(&self, ids: &[DeviceId], within: Duration) -> Result<()> {
        let wait = async {
            loop {
                {
                    let states = self
                        .states
                        .read()
                        .map_err(|_| anyhow!("source state lock poisoned"))?;
                    ensure!(
                        !ids.iter()
                            .any(|id| states.iter().any(|s| &s.id == id && s.word() == "failed")),
                        "replacement source failed"
                    );
                    if ids.iter().all(|id| {
                        states.iter().any(|s| {
                            &s.id == id
                                && s.reading.load(Ordering::Acquire)
                                && s.word() == "connected"
                        })
                    }) {
                        return Ok(());
                    }
                }
                tokio::select! {biased;()=self.stop.cancelled()=>return Err(anyhow!("run is stopping")),()=tokio::time::sleep(Duration::from_millis(20))=>{}}
            }
        };
        tokio::time::timeout(within, wait)
            .await
            .map_err(|_| anyhow!("replacement source readiness timed out"))?
    }
}
pub(crate) fn channel(stop: CancellationToken) -> (Handle, Supervisor) {
    let (commands, receiver) = mpsc::channel(4);
    let states = Arc::new(RwLock::new(Vec::new()));
    (
        Handle {
            commands,
            states: states.clone(),
            stop: stop.clone(),
        },
        Supervisor {
            receiver,
            states,
            stop,
            workers: HashMap::new(),
            failures: HashMap::new(),
        },
    )
}
pub(crate) struct Supervisor {
    receiver: mpsc::Receiver<Change>,
    states: States,
    stop: CancellationToken,
    workers: HashMap<DeviceId, Running>,
    failures: HashMap<DeviceId, String>,
}
impl Supervisor {
    async fn event(
        &self,
        id: &DeviceId,
        worker: &Running,
        transition: SourceTransition,
        audit: &mpsc::Sender<crate::run_reload::AuditRequest>,
    ) -> Result<RecordRef> {
        crate::run_reload::seal_record(
            audit,
            Record::SourceLifecycle(SourceLifecycle {
                by: ActorId::new("run")?,
                device: id.clone(),
                origin: worker.origin,
                selected: worker.selected,
                history: worker.history.clone(),
                at: crate::log_view::now(),
                transition,
            }),
            None,
        )
        .await
    }
    fn publish_states(&self) -> Result<()> {
        let mut states = self
            .states
            .write()
            .map_err(|_| anyhow!("source state lock poisoned"))?;
        *states = self.workers.values().map(|w| w.state.clone()).collect();
        states.sort_by(|a, b| a.id.as_str().cmp(b.id.as_str()));
        Ok(())
    }
    async fn start_workers(
        &mut self,
        workers: Vec<Worker>,
        audit: &mpsc::Sender<crate::run_reload::AuditRequest>,
        reader: &(impl selvedge_core::LogReplay + Sync),
    ) -> Result<()> {
        ensure!(
            self.workers.len() + workers.len() <= 256,
            "at most 256 source workers supported"
        );
        for worker in workers {
            ensure!(
                !self.workers.contains_key(&worker.id),
                "source worker already running"
            );
            if self.stop.is_cancelled() {
                break;
            }
            let previous = tokio::select! {biased;()=self.stop.cancelled()=>break,result=previous_source(reader,&worker.id)=>result?};
            let history = match previous {
                Some((at, event)) if event.origin == worker.origin => match event.history {
                    SourceHistory::Legacy => SourceHistory::Legacy,
                    SourceHistory::ThisEpoch => SourceHistory::Since(at),
                    SourceHistory::Since(at) => SourceHistory::Since(at),
                },
                Some(_) => SourceHistory::ThisEpoch,
                None => SourceHistory::Legacy,
            };
            let opened = crate::run_reload::seal_record(
                audit,
                Record::SourceLifecycle(SourceLifecycle {
                    by: ActorId::new("run")?,
                    device: worker.id.clone(),
                    origin: worker.origin,
                    selected: worker.selected,
                    history: history.clone(),
                    at: crate::log_view::now(),
                    transition: SourceTransition::Opened,
                }),
                None,
            )
            .await?;
            worker
                .state
                .epoch
                .store(opened.seq.get(), Ordering::Release);
            let stop = self.stop.child_token();
            let floor = match &history {
                SourceHistory::Legacy => None,
                SourceHistory::ThisEpoch => Some(opened.seq),
                SourceHistory::Since(at) => Some(at.seq),
            };
            let task = tokio::spawn((worker.launch)(
                stop.clone(),
                RunId::new(opened.seq.get()),
                floor,
            ));
            self.failures.remove(&worker.id);
            self.workers.insert(
                worker.id,
                Running {
                    origin: worker.origin,
                    selected: worker.selected,
                    opened,
                    history,
                    state: worker.state,
                    stop,
                    task: Some(task),
                },
            );
        }
        self.publish_states()
    }
    async fn stop_workers(
        &mut self,
        ids: Vec<DeviceId>,
        reconfiguration: bool,
        audit: &mpsc::Sender<crate::run_reload::AuditRequest>,
    ) -> Result<()> {
        // Cancel all affected sources together; each closes within its own adapter bound.
        let mut retiring = Vec::new();
        for id in ids {
            if let Some(worker) = self.workers.remove(&id) {
                worker
                    .state
                    .reconfiguring
                    .store(reconfiguration, Ordering::Release);
                worker.stop.cancel();
                retiring.push((id, worker));
            }
        }
        for (id, mut worker) in retiring {
            if let Some(task) = worker.task.take() {
                if let Some(reason) = failure(task.await) {
                    self.failures.insert(id.clone(), reason);
                }
                self.event(
                    &id,
                    &worker,
                    SourceTransition::Closed(worker.opened.clone()),
                    audit,
                )
                .await?;
            }
            if reconfiguration {
                self.failures.remove(&id);
            }
        }
        self.publish_states()
    }
    async fn reap(&mut self, audit: &mpsc::Sender<crate::run_reload::AuditRequest>) -> Result<()> {
        let ids: Vec<_> = self
            .workers
            .iter()
            .filter(|(_, w)| w.task.as_ref().is_some_and(JoinHandle::is_finished))
            .map(|(id, _)| id.clone())
            .collect();
        for id in ids {
            let Some(mut worker) = self.workers.remove(&id) else {
                continue;
            };
            let Some(task) = worker.task.take() else {
                continue;
            };
            let reason = failure(task.await).unwrap_or_else(|| "source stream ended".into());
            worker.state.fail();
            self.failures.insert(id.clone(), reason);
            self.event(
                &id,
                &worker,
                SourceTransition::Failed(worker.opened.clone()),
                audit,
            )
            .await?;
            self.workers.insert(id, worker);
        }
        Ok(())
    }
    pub async fn run(
        mut self,
        initial: Vec<Worker>,
        audit: mpsc::Sender<crate::run_reload::AuditRequest>,
        keep_ingest: impl Send,
        keep_backfill: impl Send,
        reader: impl selvedge_core::LogReplay + Sync,
    ) -> Result<Vec<String>> {
        // These senders keep empty/failed collections editable until global shutdown.
        let (_ingest, _backfill) = (keep_ingest, keep_backfill);
        let result:Result<()>=async {
            self.start_workers(initial,&audit,&reader).await?;
            let mut tick=tokio::time::interval(Duration::from_millis(100));
            loop {tokio::select! {biased;()=self.stop.cancelled()=>break,
                change=self.receiver.recv()=>match change {
                    Some(Change::Stop(ids,done))=>{self.stop_workers(ids,true,&audit).await?;let _=done.send(());},
                    Some(Change::Start(workers,done))=>{self.start_workers(workers,&audit,&reader).await?;let _=done.send(());},
                    None=>break,
                },_=tick.tick()=>self.reap(&audit).await?,
            }}
            Ok(())
        }.await;
        if result.is_err() {
            self.stop.cancel();
        }
        let ids = self.workers.keys().cloned().collect();
        let stopped = self.stop_workers(ids, false, &audit).await;
        result?;
        stopped?;
        Ok(self.failures.into_values().collect())
    }
}

pub(crate) fn failure(joined: Result<FeedOutcome, tokio::task::JoinError>) -> Option<String> {
    match joined {
        Ok(FeedOutcome::Done) => None,
        Ok(FeedOutcome::Terminal(message)) => Some(message),
        Err(e) => Some(format!("a device task failed: {e}")),
    }
}

/// Read only the latest matching epoch, in bounded pages; no protocol syntax is interpreted.
async fn previous_source(
    reader: &(impl selvedge_core::LogReplay + Sync),
    device: &DeviceId,
) -> Result<Option<(RecordRef, SourceLifecycle)>> {
    let Some(head) = reader.head() else {
        return Ok(None);
    };
    let mut end = head.id().get();
    loop {
        let start = end.saturating_sub(4095).max(1);
        let mut found = None;
        let mut scanned = 0usize;
        let mut rows = reader.replay(selvedge_core::SeqId::new(start)?);
        while let Some(row) = std::future::poll_fn(|cx| rows.as_mut().poll_next(cx)).await {
            let row = row?;
            scanned += 1;
            if scanned.is_multiple_of(256) {
                tokio::task::yield_now().await;
            }
            if row.id().get() > end {
                break;
            }
            if let Record::SourceLifecycle(event) = row.record()
                && &event.device == device
            {
                found = Some((
                    RecordRef {
                        log: reader.log().clone(),
                        seq: row.id(),
                    },
                    event.clone(),
                ));
            }
        }
        if let Some((at, event)) = found {
            match &event.transition {
                SourceTransition::Opened => return Ok(Some((at, event))),
                SourceTransition::Closed(opened) | SourceTransition::Failed(opened) => {
                    ensure!(&opened.log == reader.log(), "foreign source epoch");
                    let mut rows = reader.replay(opened.seq);
                    let row = std::future::poll_fn(|cx| rows.as_mut().poll_next(cx))
                        .await
                        .ok_or_else(|| anyhow!("source epoch missing"))??;
                    ensure!(row.id() == opened.seq, "source epoch missing");
                    let Record::SourceLifecycle(event) = row.record() else {
                        return Err(anyhow!("invalid source epoch"));
                    };
                    ensure!(
                        &event.device == device
                            && matches!(event.transition, SourceTransition::Opened),
                        "invalid source epoch"
                    );
                    return Ok(Some((opened.clone(), event.clone())));
                }
            }
        }
        if start == 1 {
            return Ok(None);
        }
        end = start - 1;
    }
}

impl selvedge_core::operations::LinkObserver for DeviceState {
    fn link(&self, state: selvedge_core::operations::LinkState) {
        selvedge_core::operations::LinkObserver::link(&self.metrics, state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use selvedge_core::{EdgeId, LogId, LogStore, SeqId, TimestampMs};
    use selvedge_wal::{LogMode, Sealing, WalConfig, WalWriter};
    #[tokio::test]
    async fn previous_epoch_is_recovered_after_close_and_reopen() {
        let temp = tempfile::tempdir().unwrap();
        let log = LogId::raw(EdgeId::new("test-edge").unwrap());
        let cfg = WalConfig::builder(
            temp.path(),
            log.clone(),
            LogMode::Sealing,
            Arc::new(crate::log_view::NoAlarms),
        )
        .build()
        .unwrap();
        let mut wal = WalWriter::<Sealing>::open(cfg.clone()).await.unwrap();
        let device = DeviceId::new("a").unwrap();
        let mut event = SourceLifecycle {
            by: ActorId::new("run").unwrap(),
            device: device.clone(),
            origin: Hash32::from_bytes([1; 32]),
            selected: Hash32::from_bytes([2; 32]),
            history: SourceHistory::ThisEpoch,
            at: TimestampMs::new(1),
            transition: SourceTransition::Opened,
        };
        wal.append(vec![Record::SourceLifecycle(event.clone())])
            .await
            .unwrap();
        event.transition = SourceTransition::Closed(RecordRef {
            log: log.clone(),
            seq: SeqId::FIRST,
        });
        wal.append(vec![Record::SourceLifecycle(event.clone())])
            .await
            .unwrap();
        wal.close().await.unwrap();
        let wal = WalWriter::<Sealing>::open(cfg).await.unwrap();
        let reader = wal.reader();
        let (at, previous) = previous_source(&reader, &device).await.unwrap().unwrap();
        assert_eq!(at.seq, SeqId::FIRST);
        assert_eq!(previous.history, SourceHistory::ThisEpoch);
        assert_eq!(previous.transition, SourceTransition::Opened);
        let stop = CancellationToken::new();
        let (handle, _supervisor) = channel(stop.clone());
        assert!(
            handle
                .ready(&[device], Duration::from_millis(20))
                .await
                .unwrap_err()
                .to_string()
                .contains("timed out")
        );
        stop.cancel();
        assert!(
            handle
                .ready(&[DeviceId::new("b").unwrap()], Duration::from_secs(1))
                .await
                .unwrap_err()
                .to_string()
                .contains("stopping")
        );
        wal.close().await.unwrap();
    }
}
