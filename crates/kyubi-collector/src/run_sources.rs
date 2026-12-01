//! Protocol-neutral owned source workers. Native construction stays in run.rs.
use anyhow::{Result, anyhow, ensure};
#[cfg(test)]
use kyubi_core::SourceEvent;
use kyubi_core::source_lifecycle::{SourceHistory, SourceLifecycle, SourceTransition};
use kyubi_core::{ActorId, BoxFuture, DeviceId, Hash32, Record, RecordRef, RunId};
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
/// What a source's status says of its trouble, and when that trouble began.
#[derive(Debug, Default, Clone)]
pub(crate) struct SourceFault {
    /// The current failure cause, if any.
    pub cause: Option<String>,
    /// When the source tries again.
    pub next_try: Option<kyubi_core::TimestampMs>,
    /// When the current fault began: a cause, a link that is down, or an outage the adapter
    /// saw; none once it reads again.
    pub down_since: Option<kyubi_core::TimestampMs>,
    /// The adapter's own start of an outage (its host-observed loss), until a reading ends it.
    outage: Option<kyubi_core::TimestampMs>,
    link: Option<kyubi_adapter_contract::operations::LinkState>,
}
impl SourceFault {
    /// A fault as the screens show a source's: a cause, a link down, closed or failed, or an
    /// outage the adapter saw.
    fn faulty(&self) -> bool {
        use kyubi_adapter_contract::operations::LinkState;
        self.cause.is_some()
            || self.outage.is_some()
            || matches!(
                self.link,
                Some(LinkState::Down | LinkState::Closed | LinkState::Failed)
            )
    }
    /// The shared rule. The adapter dates an outage from when it last heard the source, which
    /// may be before the link was seen down: the fault began then at the latest.
    fn mark(&mut self, now: kyubi_core::TimestampMs) {
        let faulty = self.faulty();
        crate::ops_metrics::fault_start(&mut self.down_since, faulty, now);
        if let (Some(start), Some(outage)) = (self.down_since, self.outage) {
            self.down_since = Some(kyubi_core::TimestampMs::new(start.get().min(outage.get())));
        }
    }
}
#[derive(Debug)]
pub(crate) struct DeviceState {
    pub fault: std::sync::Mutex<SourceFault>,
    pub id: DeviceId,
    pub metrics: crate::ops_metrics::LinkMetrics,
    pub epoch: std::sync::atomic::AtomicU64,
    pub received: std::sync::atomic::AtomicU64,
    pub payload_bytes: std::sync::atomic::AtomicU64,
    pub last_received: std::sync::atomic::AtomicI64,
    pub sealed_through: std::sync::atomic::AtomicI64,
    link: AtomicU8,
    history_link: tokio::sync::watch::Sender<kyubi_adapter_contract::operations::LinkState>,
    pub reconfiguring: AtomicBool,
    reading: AtomicBool,
    expected: std::collections::HashSet<kyubi_core::ChannelId>,
    seen: std::sync::Mutex<std::collections::HashSet<kyubi_core::ChannelId>>,
    readiness: kyubi_adapter_contract::installed_sources::SourceReadiness,
}
impl DeviceState {
    pub fn new(id: DeviceId, clock: crate::engine_ports::Clock) -> Self {
        Self {
            fault: Default::default(),
            id,
            metrics: crate::ops_metrics::LinkMetrics::new(clock),
            epoch: Default::default(),
            received: Default::default(),
            payload_bytes: Default::default(),
            last_received: std::sync::atomic::AtomicI64::new(i64::MIN),
            sealed_through: std::sync::atomic::AtomicI64::new(i64::MIN),
            link: AtomicU8::new(0),
            history_link: tokio::sync::watch::channel(
                kyubi_adapter_contract::operations::LinkState::Connecting,
            )
            .0,
            reconfiguring: AtomicBool::new(false),
            reading: AtomicBool::new(false),
            expected: std::collections::HashSet::new(),
            seen: std::sync::Mutex::new(std::collections::HashSet::new()),
            readiness: Default::default(),
        }
    }
    pub fn with_channels(
        id: DeviceId,
        channels: impl IntoIterator<Item = kyubi_core::ChannelId>,
        clock: crate::engine_ports::Clock,
    ) -> Self {
        let mut state = Self::new(id, clock);
        state.expected = channels.into_iter().collect();
        state
    }
    #[cfg(test)]
    pub fn observe(&self, event: &SourceEvent) {
        self.note(
            match event {
                SourceEvent::Reading(_) => 1,
                SourceEvent::Gap(g) if g.cause == kyubi_core::GapCause::Disconnected => 2,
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
    pub fn with_readiness(
        mut self,
        readiness: kyubi_adapter_contract::installed_sources::SourceReadiness,
    ) -> Self {
        self.readiness = readiness;
        self
    }
    pub fn note(&self, hint: u8, channel: Option<kyubi_core::ChannelId>) {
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
                if self.readiness.satisfied(self.expected.len(), seen.len()) {
                    self.reading.store(true, Ordering::Release);
                }
            }
        }
    }
    pub fn fail(&self) {
        kyubi_adapter_contract::operations::LinkObserver::link(
            self,
            kyubi_adapter_contract::operations::LinkState::Failed,
        );
        self.link.store(3, Ordering::Release);
    }
    pub fn subscribe_link(
        &self,
    ) -> tokio::sync::watch::Receiver<kyubi_adapter_contract::operations::LinkState> {
        self.history_link.subscribe()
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
            Option<kyubi_core::SeqId>,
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
    readiness_poll: Duration,
    pub states: States,
    stop: CancellationToken,
}
#[derive(Debug)]
pub(crate) struct ReadinessTimeout;
impl std::fmt::Display for ReadinessTimeout {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("replacement source readiness timed out")
    }
}
impl std::error::Error for ReadinessTimeout {}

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
                tokio::select! {biased;()=self.stop.cancelled()=>return Err(anyhow!("run is stopping")),()=tokio::time::sleep(self.readiness_poll)=>{}}
            }
        };
        tokio::time::timeout(within, wait)
            .await
            .map_err(|_| anyhow::Error::new(ReadinessTimeout))?
    }
}
pub(crate) fn channel(
    stop: CancellationToken,
    policy: kyubi_adapter_contract::configuration::ConfigurationPolicy,
    clock: crate::engine_ports::Clock,
) -> Result<(Handle, Supervisor)> {
    policy.validate()?;
    let (commands, receiver) = mpsc::channel(policy.supervision.control_queue.get());
    let states = Arc::new(RwLock::new(Vec::new()));
    Ok((
        Handle {
            commands,
            readiness_poll: Duration::from_millis(policy.supervision.readiness_poll_ms.get()),
            states: states.clone(),
            stop: stop.clone(),
        },
        Supervisor {
            clock,
            receiver,
            policy,
            states,
            stop,
            workers: HashMap::new(),
            failures: HashMap::new(),
        },
    ))
}
pub(crate) struct Supervisor {
    clock: crate::engine_ports::Clock,
    policy: kyubi_adapter_contract::configuration::ConfigurationPolicy,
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
                at: self.clock.now(),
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
        reader: &(impl kyubi_core::LogReplay + Sync),
    ) -> Result<()> {
        ensure!(
            self.workers
                .len()
                .checked_add(workers.len())
                .is_some_and(|count| count <= self.policy.runtime.max_source_workers.get()),
            "source workers exceed configured runtime.max_source_workers ({})",
            self.policy.runtime.max_source_workers
        );
        for worker in workers {
            ensure!(
                !self.workers.contains_key(&worker.id),
                "source worker already running"
            );
            if self.stop.is_cancelled() {
                break;
            }
            let previous = tokio::select! {biased;()=self.stop.cancelled()=>break,result=previous_source(reader,&worker.id,self.policy.collector)=>result?};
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
                    at: self.clock.now(),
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
        reader: impl kyubi_core::LogReplay + Sync,
    ) -> Result<Vec<String>> {
        // These senders keep empty/failed collections editable until global shutdown.
        let (_ingest, _backfill) = (keep_ingest, keep_backfill);
        let result:Result<()>=async {
            self.start_workers(initial,&audit,&reader).await?;
            let mut tick=tokio::time::interval(Duration::from_millis(self.policy.supervision.reap_interval_ms.get()));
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
    reader: &(impl kyubi_core::LogReplay + Sync),
    device: &DeviceId,
    policy: kyubi_adapter_contract::configuration::CollectorPolicy,
) -> Result<Option<(RecordRef, SourceLifecycle)>> {
    let Some(head) = reader.head() else {
        return Ok(None);
    };
    let mut end = head.id().get();
    loop {
        let start = end
            .saturating_sub(u64::try_from(
                policy.lookup_window_records.get().saturating_sub(1),
            )?)
            .max(1);
        let mut found = None;
        let mut scanned = 0usize;
        let mut rows = reader.replay(kyubi_core::SeqId::new(start)?);
        while let Some(row) = std::future::poll_fn(|cx| rows.as_mut().poll_next(cx)).await {
            let row = row?;
            scanned += 1;
            if scanned.is_multiple_of(policy.lookup_yield_records.get()) {
                tokio::task::yield_now().await;
            }
            if row.id().get() > end {
                break;
            }
            if let Record::SourceLifecycle(event) = row.record()
                && &event.device == device
                && !matches!(
                    event.transition,
                    SourceTransition::ReadFailed { .. }
                        | SourceTransition::StillDown { .. }
                        | SourceTransition::Recovered { .. }
                        | SourceTransition::Revised
                )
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
                SourceTransition::ReadFailed { .. }
                | SourceTransition::StillDown { .. }
                | SourceTransition::Recovered { .. }
                | SourceTransition::Revised => {}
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

impl DeviceState {
    /// Change what the status says of this source's trouble, and keep when it began.
    fn change_fault(&self, change: impl FnOnce(&mut SourceFault)) {
        let now = self.metrics.now();
        let mut fault = self
            .fault
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        change(&mut fault);
        fault.mark(now);
    }
}
impl kyubi_adapter_contract::operations::LinkObserver for DeviceState {
    fn retry(&self, cause: Option<&str>, next_try: Option<kyubi_core::TimestampMs>) {
        self.change_fault(|fault| {
            fault.cause = cause.map(str::to_owned);
            fault.next_try = next_try;
        });
    }

    fn versions(&self, versions: &[kyubi_adapter_contract::adapter_versions::PeerVersion]) {
        kyubi_adapter_contract::operations::LinkObserver::versions(&self.metrics, versions);
    }
    fn outage_since(&self, since: Option<kyubi_core::TimestampMs>) {
        self.change_fault(|fault| fault.outage = since);
    }
    fn link(&self, state: kyubi_adapter_contract::operations::LinkState) {
        kyubi_adapter_contract::operations::LinkObserver::link(&self.metrics, state);
        self.change_fault(|fault| fault.link = Some(state));
        self.history_link.send_replace(state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kyubi_core::{EdgeId, LogId, LogStore, SeqId, TimestampMs};
    use kyubi_wal::{LogMode, Sealing, WalConfig, WalWriter};
    #[tokio::test(start_paused = true)]
    async fn readiness_timeout_has_a_typed_plain_cause_for_status() {
        let (handle, _supervisor) = channel(
            CancellationToken::new(),
            crate::settings::bootstrap(),
            crate::engine_ports::system_clock(),
        )
        .unwrap();
        let error = handle
            .ready(
                &[DeviceId::new("silent-source").unwrap()],
                Duration::from_millis(1),
            )
            .await
            .unwrap_err();
        assert!(error.is::<ReadinessTimeout>());
        assert_eq!(error.to_string(), "replacement source readiness timed out");
        assert_eq!(
            crate::run_reload::readiness_cause(&error),
            "replacement source readiness timed out"
        );
        assert!(
            !crate::run_reload::readiness_cause(&anyhow!("untrusted source payload"))
                .contains("untrusted")
        );
    }
    #[tokio::test(start_paused = true)]
    async fn captured_supervision_bounds_queue_and_observes_readiness_cadence() {
        let mut policy = crate::settings::bootstrap();
        policy.supervision.control_queue = std::num::NonZeroUsize::new(2).unwrap();
        policy.supervision.readiness_poll_ms = std::num::NonZeroU64::new(73).unwrap();
        let stop = CancellationToken::new();
        let (handle, _supervisor) =
            channel(stop.clone(), policy, crate::engine_ports::system_clock()).unwrap();
        for _ in 0..2 {
            let (done, _) = oneshot::channel();
            handle
                .commands
                .try_send(Change::Stop(Vec::new(), done))
                .unwrap();
        }
        let (done, _) = oneshot::channel();
        assert!(matches!(
            handle.commands.try_send(Change::Stop(Vec::new(), done)),
            Err(mpsc::error::TrySendError::Full(_))
        ));
        let id = DeviceId::new("readiness-test").unwrap();
        let state = Arc::new(DeviceState::new(
            id.clone(),
            crate::engine_ports::system_clock(),
        ));
        handle.states.write().unwrap().push(state.clone());
        let waiter = tokio::spawn(async move { handle.ready(&[id], Duration::from_secs(1)).await });
        tokio::task::yield_now().await;
        state.reading.store(true, Ordering::Release);
        state.link.store(1, Ordering::Release);
        tokio::time::advance(Duration::from_millis(72)).await;
        assert!(!waiter.is_finished());
        tokio::time::advance(Duration::from_millis(1)).await;
        waiter.await.unwrap().unwrap();
        stop.cancel();
    }
    /// A clock the test moves by hand.
    #[derive(Debug, Default)]
    struct Hand(std::sync::atomic::AtomicI64);
    impl crate::engine_ports::WallClock for Hand {
        fn now(&self) -> TimestampMs {
            TimestampMs::new(self.0.load(Ordering::Acquire))
        }
    }
    #[test]
    fn a_down_source_has_one_start_per_outage_and_none_once_it_reads() {
        use kyubi_adapter_contract::operations::{LinkObserver, LinkState};
        let hand = Arc::new(Hand::default());
        let state = DeviceState::new(DeviceId::new("press").unwrap(), hand.clone());
        let since = || state.fault.lock().unwrap().down_since;
        state.link(LinkState::Up);
        assert_eq!(since(), None);
        // It cannot connect: down from the first time the engine sees it so.
        hand.0.store(1_000, Ordering::Release);
        state.retry(Some("refused"), Some(TimestampMs::new(6_000)));
        assert_eq!(since(), Some(TimestampMs::new(1_000)));
        // Still the same outage: tries again, link drops, its start does not move.
        hand.0.store(2_000, Ordering::Release);
        state.link(LinkState::Down);
        state.retry(Some("refused again"), Some(TimestampMs::new(7_000)));
        assert_eq!(since(), Some(TimestampMs::new(1_000)));
        // It reads again: no start.
        hand.0.store(3_000, Ordering::Release);
        state.retry(None, None);
        state.link(LinkState::Up);
        assert_eq!(since(), None);
        // A later link loss is a new outage, from when the adapter last heard it.
        hand.0.store(9_000, Ordering::Release);
        state.link(LinkState::Down);
        assert_eq!(since(), Some(TimestampMs::new(9_000)));
        state.outage_since(Some(TimestampMs::new(8_500)));
        assert_eq!(since(), Some(TimestampMs::new(8_500)));
        state.link(LinkState::Up);
        assert_eq!(
            since(),
            Some(TimestampMs::new(8_500)),
            "an outage lasts until a reading"
        );
        state.outage_since(None);
        assert_eq!(since(), None);
    }
    struct EmptyReplay(LogId);
    impl kyubi_core::LogReplay for EmptyReplay {
        fn log(&self) -> &LogId {
            &self.0
        }
        fn replay(
            &self,
            _: SeqId,
        ) -> kyubi_core::BoxStream<'_, Result<kyubi_core::Envelope, kyubi_core::LogStoreError>>
        {
            struct Empty;
            impl futures_core::Stream for Empty {
                type Item = Result<kyubi_core::Envelope, kyubi_core::LogStoreError>;
                fn poll_next(
                    self: std::pin::Pin<&mut Self>,
                    _: &mut std::task::Context<'_>,
                ) -> std::task::Poll<Option<Self::Item>> {
                    std::task::Poll::Ready(None)
                }
            }
            Box::pin(Empty)
        }
        fn head(&self) -> Option<kyubi_core::ChainHead> {
            None
        }
    }
    #[tokio::test(start_paused = true)]
    async fn failed_worker_reap_uses_the_captured_interval() {
        let mut policy = crate::settings::bootstrap();
        policy.supervision.reap_interval_ms = std::num::NonZeroU64::new(13).unwrap();
        let stop = CancellationToken::new();
        let (_handle, supervisor) =
            channel(stop.clone(), policy, crate::engine_ports::system_clock()).unwrap();
        let log = LogId::raw(EdgeId::new("reap-fixture").unwrap());
        let replay = EmptyReplay(log.clone());
        let (audit, mut requests) = mpsc::channel::<crate::run_reload::AuditRequest>(1);
        let (failed, mut failure) = oneshot::channel();
        // Scheduler fixture receipts only; the separate admission test seals real WAL evidence.
        let writer = tokio::spawn(async move {
            let mut failed = Some(failed);
            let mut seq = 0;
            while let Some(request) = requests.recv().await {
                if matches!(&request.events[0],Record::SourceLifecycle(event) if matches!(event.transition,SourceTransition::Failed(_)))
                {
                    let _ = failed.take().unwrap().send(());
                }
                seq += 1;
                let _ = request.sealed.send(RecordRef {
                    log: log.clone(),
                    seq: SeqId::new(seq).unwrap(),
                });
            }
        });
        let (entered, starting) = oneshot::channel();
        let (finish, finished) = oneshot::channel();
        let mut initial = worker(0);
        initial.launch = Box::new(move |_, _, _| {
            Box::pin(async move {
                let _ = entered.send(());
                let _ = finished.await;
                FeedOutcome::Done
            })
        });
        let running = tokio::spawn(supervisor.run(vec![initial], audit.clone(), (), (), replay));
        starting.await.unwrap();
        tokio::task::yield_now().await;
        finish.send(()).unwrap();
        tokio::task::yield_now().await;
        tokio::task::yield_now().await;
        tokio::time::advance(Duration::from_millis(12)).await;
        assert!(matches!(
            failure.try_recv(),
            Err(oneshot::error::TryRecvError::Empty)
        ));
        tokio::time::advance(Duration::from_millis(1)).await;
        tokio::time::timeout(Duration::from_millis(1), failure)
            .await
            .unwrap()
            .unwrap();
        stop.cancel();
        running.await.unwrap().unwrap();
        drop(audit);
        writer.await.unwrap();
    }
    fn worker(id: usize) -> Worker {
        let id = DeviceId::new(format!("source-{id}")).unwrap();
        Worker {
            id: id.clone(),
            origin: Hash32::from_bytes([1; 32]),
            selected: Hash32::from_bytes([2; 32]),
            state: Arc::new(DeviceState::new(id, crate::engine_ports::system_clock())),
            launch: Box::new(|stop, _, _| {
                Box::pin(async move {
                    stop.cancelled().await;
                    FeedOutcome::Done
                })
            }),
        }
    }
    #[tokio::test]
    async fn declared_worker_budget_replaces_hidden_cap_with_sealed_lifecycle_evidence() {
        let temp = tempfile::tempdir().unwrap();
        let log = LogId::raw(EdgeId::new("worker-budget").unwrap());
        let cfg = WalConfig::builder(
            temp.path(),
            log.clone(),
            LogMode::Sealing,
            Arc::new(crate::log_view::NoAlarms),
        )
        .plaintext("test fixture")
        .build()
        .unwrap();
        let mut wal = WalWriter::<Sealing>::open(cfg).await.unwrap();
        let reader = wal.reader();
        let (audit, mut pending) = mpsc::channel::<crate::run_reload::AuditRequest>(1);
        let saved = tokio::spawn(async move {
            let mut count = 0;
            while let Some(request) = pending.recv().await {
                let rows = wal.append(request.events).await.unwrap();
                count += rows.len();
                let _ = request.sealed.send(RecordRef {
                    log: log.clone(),
                    seq: rows[0].id(),
                });
            }
            wal.close().await.unwrap();
            count
        });
        let stop = CancellationToken::new();
        let mut policy = crate::settings::bootstrap();
        policy.runtime.max_source_workers = std::num::NonZeroUsize::new(257).unwrap();
        let (_handle, mut supervisor) =
            channel(stop.clone(), policy, crate::engine_ports::system_clock()).unwrap();
        supervisor
            .start_workers((0..257).map(worker).collect(), &audit, &reader)
            .await
            .unwrap();
        assert_eq!(supervisor.workers.len(), 257);
        assert!(
            supervisor
                .start_workers(vec![worker(257)], &audit, &reader)
                .await
                .is_err()
        );
        supervisor
            .stop_workers((0..257).map(|id| worker(id).id).collect(), false, &audit)
            .await
            .unwrap();
        assert!(supervisor.workers.is_empty());
        drop(audit);
        assert_eq!(saved.await.unwrap(), 514);
        let mut rows = kyubi_core::LogReplay::replay(&reader, SeqId::FIRST);
        let mut count = 0;
        while let Some(row) = std::future::poll_fn(|cx| rows.as_mut().poll_next(cx)).await {
            assert!(matches!(row.unwrap().record(), Record::SourceLifecycle(_)));
            count += 1;
        }
        assert_eq!(count, 514);
    }
    struct ReplayProbe {
        reader: kyubi_wal::WalReader,
        starts: std::sync::Mutex<Vec<u64>>,
    }
    impl kyubi_core::LogReplay for ReplayProbe {
        fn log(&self) -> &LogId {
            kyubi_core::LogReplay::log(&self.reader)
        }
        fn replay(
            &self,
            from: SeqId,
        ) -> kyubi_core::BoxStream<'_, Result<kyubi_core::Envelope, kyubi_core::LogStoreError>>
        {
            self.starts.lock().unwrap().push(from.get());
            kyubi_core::LogReplay::replay(&self.reader, from)
        }
        fn head(&self) -> Option<kyubi_core::ChainHead> {
            kyubi_core::LogReplay::head(&self.reader)
        }
    }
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
        .plaintext("test fixture")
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
        let probe = ReplayProbe {
            reader,
            starts: Default::default(),
        };
        let mut lookup = crate::settings::bootstrap().collector;
        lookup.lookup_window_records = std::num::NonZeroUsize::new(1).unwrap();
        lookup.lookup_yield_records = std::num::NonZeroUsize::new(1).unwrap();
        let (at, previous) = previous_source(&probe, &device, lookup)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(*probe.starts.lock().unwrap(), vec![2, 1]);
        assert_eq!(at.seq, SeqId::FIRST);
        assert_eq!(previous.history, SourceHistory::ThisEpoch);
        assert_eq!(previous.transition, SourceTransition::Opened);
        let stop = CancellationToken::new();
        let (handle, _supervisor) = channel(
            stop.clone(),
            crate::settings::bootstrap(),
            crate::engine_ports::system_clock(),
        )
        .unwrap();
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
