//! One unchanged sealed-delivery contract for every installed destination implementation.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use crate::{Delivery, DeliveryFactory, Error, FilePositions, ProcessSink, server::Backend};
use async_trait::async_trait;
/// One artifact-copy/review/install path for every reference package.
pub use kyubi_config::packages::qualification::{
    InstalledFixture, install_candidate, install_native,
};

/// Native fixture host through the real installed process path. Transport fault
/// injection remains in each package's simulator, not in this helper.
pub fn installed_host(
    fixture: &InstalledFixture,
    settings: kyubi_adapter_contract::connection_setup::SetupDraft,
    credentials: kyubi_credentials::CredentialValues,
) -> Result<crate::Host, Error> {
    let policy = kyubi_config::bootstrap_policy().map_err(|e| Error::Detail(e.to_string()))?;
    let delivery = fixture
        .package
        .manifest
        .sink
        .as_ref()
        .ok_or(Error::Protocol)?
        .policy
        .clone();
    let kyubi_adapter_contract::adapter::EntryPoint::Native { arguments, .. } =
        &fixture.package.manifest.entry
    else {
        return Err(Error::Protocol);
    };
    let directory = fixture.state.join("adapter-data");
    let mut environment =
        kyubi_config::installed_sources::environment(&directory.join("temporary"))
            .map_err(Error::Detail)?;
    environment.extend(
        kyubi_config::installed_sources::data_environment(&fixture.package, &fixture.artifact)
            .map_err(Error::Detail)?,
    );
    environment.insert(
        kyubi_adapter_contract::adapter_source::DATA_DIRECTORY_ENV.into(),
        directory.into_os_string(),
    );
    crate::Host::new(
        crate::Configuration {
            package: fixture.package.clone(),
            process: kyubi_process::ProcessSpec {
                executable: fixture.artifact.clone(),
                arguments: arguments.iter().map(Into::into).collect(),
                environment,
                checked: Vec::new(),
            },
            policy: delivery.clone(),
            settings,
            mappings: mappings(),
            credentials,
        },
        &delivery,
        Arc::new(
            kyubi_process::Admission::new(policy.runtime.max_source_workers)
                .map_err(|e| Error::Detail(e.to_string()))?,
        ),
        &owners(),
    )
}
/// The owners of the evidence kinds a qualified destination may be handed, as the program
/// passes them to the host.
pub fn owners() -> kyubi_core::KindOwners {
    Arc::new(
        kyubi_context_contract::owners()
            .into_iter()
            .chain(kyubi_rules_contract::owners())
            .collect(),
    )
}
use kyubi_adapter_contract::adapter_sink::{DeliveryPolicy, KeptInForce, PositionStore};
use kyubi_core::{
    Envelope, LogImport, LogStore, SeqId, Sink,
    testing::{RecordingAlarms, sample_log},
};
use kyubi_wal::{Importing, LogMode, Sealing, WalConfig, WalWriter};
use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

/// The implementation supplies only a real session factory and destination fault injection.
pub trait Fixture: DeliveryFactory {
    /// Real installed reference package; legacy synthetic sessions may have no representations.
    fn installation(&self) -> Option<&InstalledFixture> {
        None
    }
    /// Same declaration used when opening package sessions.
    fn policy(&self) -> DeliveryPolicy;
    /// Destination confirmation availability, independently from host/ingestion state.
    fn available(&self, available: bool);
    /// Ordered input sequences whose destination confirmation actually completed.
    fn confirmed(&self) -> Vec<SeqId>;
    /// Package-owned state root, inspected for the private credential canary.
    fn directory(&self) -> &Path;
    /// Everything the far side received, in arrival order, per topic or key. `None` only
    /// for a far side that keeps no arrival order (a table holding one row per record);
    /// the restart scenario then checks completeness through [`Self::confirmed`].
    fn received(&self) -> Option<Vec<Received>> {
        None
    }
    /// The same destination with sessions at the package's shipped batch size, for the load
    /// scenario: a turn costs a replay start, a package round trip and a bookmark save per
    /// confirmed batch, so a test package run at a small batch would measure the test, not
    /// the product. `None`: this fixture already runs at the shipped size.
    fn shipped(&self) -> Option<Arc<Self>>
    where
        Self: Sized,
    {
        None
    }
}
/// One message as the far side received it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Received {
    /// The topic or key it arrived on.
    pub key: String,
    /// The log sequence it carries.
    pub sequence: u64,
    /// What must be identical when the same record arrives again.
    pub evidence: Vec<u8>,
}
/// The order rule for every destination: on one topic or key, a record arrives for the
/// first time only after every record before it in the log, and a record that arrives
/// again is byte-identical to its first copy (an at-least-once repeat, never a change).
/// Every `expected` sequence arrives. Returns a cause instead of panicking so callers
/// can test the rule itself.
pub fn forward_only(received: &[Received], expected: &[u64]) -> Result<(), String> {
    let mut seen: std::collections::BTreeMap<&str, std::collections::BTreeMap<u64, &[u8]>> =
        Default::default();
    for message in received {
        let key = seen.entry(&message.key).or_default();
        match key.get(&message.sequence) {
            Some(first) if *first != message.evidence.as_slice() => {
                return Err(format!(
                    "{} sequence {} arrived again changed",
                    message.key, message.sequence
                ));
            }
            Some(_) => {}
            None => {
                if let Some((newest, _)) = key.last_key_value()
                    && *newest > message.sequence
                {
                    return Err(format!(
                        "{} sequence {} arrived after {}",
                        message.key, message.sequence, newest
                    ));
                }
                key.insert(message.sequence, &message.evidence);
            }
        }
    }
    let arrived: std::collections::BTreeSet<u64> =
        seen.values().flat_map(|k| k.keys().copied()).collect();
    match expected.iter().find(|s| !arrived.contains(s)) {
        Some(missing) => Err(format!("sequence {missing} never arrived")),
        None => Ok(()),
    }
}
/// Direct backend session exercises exactly the same decode/confirmation contract as server dispatch.
pub struct BackendSession {
    backend: Box<dyn Backend>,
    applied: Option<std::num::NonZeroUsize>,
    confirmed: Arc<Mutex<Vec<SeqId>>>,
    /// What the last confirmed delivery was written without, as the package server hands it on.
    lost: Option<kyubi_adapter_contract::adapter_sink::Lost>,
}
/// Record only completed confirmations from a genuine child-process session.
pub struct RecordedDelivery {
    session: Box<dyn Delivery>,
    confirmed: Arc<Mutex<Vec<SeqId>>>,
}
impl RecordedDelivery {
    /// Keep the real session intact; add test observations after its confirmation.
    pub fn new(
        session: Box<dyn Delivery>,
        policy: DeliveryPolicy,
        confirmed: Arc<Mutex<Vec<SeqId>>>,
    ) -> Self {
        // The host adjusts the batch; the policy no longer bounds what is recorded.
        let _ = policy;
        Self { session, confirmed }
    }
}
#[async_trait]
impl Delivery for RecordedDelivery {
    fn window(&mut self, in_flight: std::num::NonZeroUsize) -> bool {
        self.session.window(in_flight)
    }
    fn applied_window(&self) -> Option<std::num::NonZeroUsize> {
        self.session.applied_window()
    }
    fn lost(&mut self) -> Option<kyubi_adapter_contract::adapter_sink::Lost> {
        self.session.lost()
    }
    async fn deliver(&mut self, envelopes: Vec<Vec<u8>>) -> Result<SeqId, Error> {
        // The host adjusts the batch; the package's request bytes bound it.
        let ids: Vec<_> = kyubi_adapter_contract::adapter_sink::decode_chain(&envelopes)
            .map_err(|_| Error::Protocol)?
            .iter()
            .map(Envelope::id)
            .collect();
        let ack = match self.session.deliver(envelopes).await {
            Ok(ack) => ack,
            // A refusal confirms the records before it, as the host takes them (it moves past
            // them and sets only the refused one aside).
            Err(Error::Refused { at, reason }) => {
                self.confirmed
                    .lock()
                    .unwrap()
                    .extend(ids.iter().copied().take_while(|id| *id < at));
                return Err(Error::Refused { at, reason });
            }
            Err(error) => return Err(error),
        };
        if ids.last() != Some(&ack) {
            return Err(Error::Protocol);
        }
        self.confirmed.lock().unwrap().extend(ids);
        Ok(ack)
    }
    async fn maintain(&mut self) -> Result<(), Error> {
        self.session.maintain().await
    }
    async fn close(&mut self) -> Result<(), Error> {
        self.session.close().await
    }
}
impl BackendSession {
    /// Wrap an already opened backend without changing its delivery behavior.
    pub fn new(
        backend: Box<dyn Backend>,
        policy: DeliveryPolicy,
        confirmed: Arc<Mutex<Vec<SeqId>>>,
    ) -> Self {
        let _ = policy;
        Self {
            backend,
            applied: None,
            confirmed,
            lost: None,
        }
    }
}
#[async_trait]
impl Delivery for BackendSession {
    /// In process the backend takes the window directly, as the package server gives it.
    fn window(&mut self, in_flight: std::num::NonZeroUsize) -> bool {
        self.applied = Some(self.backend.window(in_flight));
        true
    }
    fn applied_window(&self) -> Option<std::num::NonZeroUsize> {
        self.applied
    }
    async fn deliver(&mut self, envelopes: Vec<Vec<u8>>) -> Result<SeqId, Error> {
        let envelopes = kyubi_adapter_contract::adapter_sink::decode_chain(&envelopes)
            .map_err(|_| Error::Protocol)?;
        let expected = envelopes.last().ok_or(Error::Protocol)?.id();
        let ids: Vec<_> = envelopes.iter().map(Envelope::id).collect();
        // As the package server does: taken after every delivery, kept only with a confirmation.
        let delivered = self.backend.deliver(envelopes).await;
        let lost = self.backend.lost();
        let ack = delivered?;
        if ack != expected {
            return Err(Error::Protocol);
        }
        self.lost = lost;
        self.confirmed.lock().unwrap().extend(ids);
        Ok(ack)
    }
    fn lost(&mut self) -> Option<kyubi_adapter_contract::adapter_sink::Lost> {
        self.lost.take()
    }
    async fn maintain(&mut self) -> Result<(), Error> {
        self.backend.maintain().await
    }
    /// In process the backend takes the record in force as the package server gives it.
    fn resume(&mut self, in_force: Vec<u8>) {
        if let Ok(envelope) = kyubi_adapter_contract::adapter_sink::decode_in_force(&in_force) {
            self.backend.resume(envelope);
        }
    }
    async fn close(&mut self) -> Result<(), Error> {
        self.backend.close().await
    }
}
/// A stable channel/reading fixture shared unchanged by every backend qualification.
pub fn channel() -> kyubi_core::SourceChannel {
    kyubi_core::SourceChannel {
        device: kyubi_core::DeviceId::new("device").unwrap(),
        adapter: "fixture".into(),
        address: kyubi_core::ChannelAddress::new("temperature").unwrap(),
        encoding: kyubi_core::PayloadEncoding::F64Be,
    }
}
/// Approved neutral context; the same identity is used for per-key ordering assertions.
pub fn mappings() -> Vec<kyubi_adapter_contract::adapter_sink::MappingRow> {
    let context = kyubi_context_contract::context::ResolvedContext {
        path: kyubi_context_contract::context::Path::Levels(vec![
            kyubi_context_contract::context::Level {
                id: "owner".into(),
                segment: "company".into(),
            },
            kyubi_context_contract::context::Level {
                id: "member".into(),
                segment: "temperature".into(),
            },
        ]),
        topic: "company/temperature".into(),
        owner: Some("company".into()),
        name: Some("temperature".into()),
        role: None,
        edition: None,
    };
    vec![kyubi_adapter_contract::adapter_sink::MappingRow {
        channel: channel().id().to_string(),
        fields: [
            ("device".into(), "device".into()),
            ("address".into(), "temperature".into()),
            ("encoding".into(), "f64be".into()),
            ("context".into(), serde_json::to_string(&context).unwrap()),
        ]
        .into_iter()
        .collect(),
    }]
}
fn record(number: u64) -> kyubi_core::Record {
    kyubi_core::Record::RawPayload(kyubi_core::RawReading {
        channel: channel(),
        payload: kyubi_core::Payload::from((number as f64).to_be_bytes().to_vec()),
        t_wall: kyubi_core::TimestampMs::new(number as i64),
        t_origin: Some(kyubi_core::TimestampMs::new(number as i64)),
        t_mono: kyubi_core::MonoNs::new(number),
        run: kyubi_core::RunId::new(1),
        source_quality: Some(kyubi_core::SourceQuality {
            class: kyubi_core::QualityClass::Good,
            native: None,
        }),
        source_id: None,
        late: None,
    })
}
fn config(path: &Path, mode: LogMode) -> WalConfig {
    config_for(path, sample_log(), mode)
}
fn config_for(path: &Path, log: kyubi_core::LogId, mode: LogMode) -> WalConfig {
    // A dense index: every turn starts a replay at the bookmark, and the scenarios run
    // packages at batches of two, so the default stride would rescan up to a megabyte
    // per two records. The log and its format are the shipped ones.
    WalConfig::builder(path, log, mode, Arc::new(RecordingAlarms::default()))
        .index_stride(16)
        .plaintext("test fixture")
        .build()
        .unwrap()
}
/// The shipped host settings, with waits shortened so the scenarios finish quickly.
pub fn host() -> kyubi_adapter_contract::adapter_sink::HostPolicy {
    let mut host = kyubi_config::installed_sinks::destination_host(None, "contract").unwrap();
    host.wait_initial_ms = 1.try_into().unwrap();
    host.wait_max_ms = 20.try_into().unwrap();
    host
}
fn sink<F: Fixture + 'static>(
    fixture: Arc<F>,
    destination: &str,
    positions: Arc<dyn PositionStore>,
) -> ProcessSink {
    ProcessSink::new(
        destination.into(),
        fixture.policy(),
        host(),
        fixture,
        positions,
    )
    .unwrap()
}

/// Fault, restart, order, independent progress, concurrent ingestion and replica scenarios.
/// This function is called unchanged by each package and by the fake installed implementation.
pub async fn contract<F: Fixture + 'static>(
    fixture: Arc<F>,
    healthy: Arc<F>,
    replica_fixture: Arc<F>,
) {
    contract_on(
        ContractClock::for_this_platform(),
        fixture,
        healthy,
        replica_fixture,
    )
    .await;
}

pub use crate::contract_clock::ContractClock;
use crate::contract_clock::{advances, timed};

/// Run the full installed delivery suite with the selected clock.
pub async fn contract_on<F: Fixture + 'static>(
    clock: ContractClock,
    fixture: Arc<F>,
    healthy: Arc<F>,
    replica_fixture: Arc<F>,
) {
    clock.run(cases(fixture, healthy, replica_fixture)).await;
}

async fn cases<F: Fixture + 'static>(fixture: Arc<F>, healthy: Arc<F>, replica_fixture: Arc<F>) {
    if let Some(package) = fixture.installation() {
        kyubi_config::packages::qualification::rejects_dropped_shape(package).unwrap();
    }
    let directory = tempfile::tempdir().unwrap();
    let mut wal =
        WalWriter::<Sealing>::open(config(&directory.path().join("local"), LogMode::Sealing))
            .await
            .unwrap();
    wal.append((1..=4).map(record).collect()).await.unwrap();
    let mut log = wal.reader();
    let positions: Arc<dyn PositionStore> =
        Arc::new(FilePositions::new(directory.path().join("positions")));
    let mut blocked = sink(fixture.clone(), "first", positions.clone());
    let mut session = fixture.open(log.log()).await.unwrap();
    fixture.available(false);
    let pending = timed(tokio::time::timeout(
        Duration::from_millis(40),
        blocked.turn(&mut log, &mut *session),
    ))
    .await;
    assert!(
        !matches!(pending, Ok(Ok(_))),
        "no acknowledgement while destination confirmations are unavailable"
    );
    assert_eq!(positions.load("first", log.log()).unwrap(), None);
    // Ingestion seals more evidence while one destination is unavailable.
    tokio::time::timeout(
        Duration::from_secs(2),
        wal.append(vec![record(5), record(6)]),
    )
    .await
    .unwrap()
    .unwrap();
    let mut second = sink(healthy.clone(), "second", positions.clone());
    let mut healthy_session = healthy.open(log.log()).await.unwrap();
    while second.position().map_or(0, SeqId::get) < 6 {
        assert!(second.turn(&mut log, &mut *healthy_session).await.unwrap());
    }
    assert_eq!(positions.load("first", log.log()).unwrap(), None);
    assert_eq!(
        positions.load("second", log.log()).unwrap().unwrap().get(),
        6
    );
    fixture.available(true);
    let _ = session.close().await;
    let mut session = fixture.open(log.log()).await.unwrap();
    assert!(blocked.turn(&mut log, &mut *session).await.unwrap());
    let confirmed = blocked.position().unwrap();
    drop(blocked);
    // New host object restores the saved prefix; replay cannot skip the next sealed sequence.
    let mut restarted = sink(fixture.clone(), "first", positions.clone());
    while restarted.position().map_or(0, SeqId::get) < 6 {
        if !restarted.turn(&mut log, &mut *session).await.unwrap() {
            break;
        }
    }
    assert!(confirmed.get() <= 6);
    assert_eq!(restarted.position().unwrap().get(), 6);
    assert_eq!(
        fixture
            .confirmed()
            .iter()
            .map(|s| s.get())
            .collect::<Vec<_>>(),
        (1..=6).collect::<Vec<_>>(),
        "successful delivery keeps the complete source-key sequence in order"
    );
    session.close().await.unwrap();
    healthy_session.close().await.unwrap();
    // The identical package works from an independently imported, sealed replica.
    let envelopes = kyubi_core::testing::replay_all(&log, SeqId::FIRST).await;
    let mut replica =
        WalWriter::<Importing>::open(config(&directory.path().join("replica"), LogMode::Import))
            .await
            .unwrap();
    replica.import(envelopes).await.unwrap();
    let mut replica_reader = replica.reader();
    let replica_positions: Arc<dyn PositionStore> = Arc::new(FilePositions::new(
        directory.path().join("replica-positions"),
    ));
    let mut replay = sink(
        replica_fixture.clone(),
        "replica",
        replica_positions.clone(),
    );
    let mut session = replica_fixture.open(replica_reader.log()).await.unwrap();
    while replay.position().map_or(0, SeqId::get) < 6 {
        assert!(
            replay
                .turn(&mut replica_reader, &mut *session)
                .await
                .unwrap()
        );
    }
    assert_eq!(
        replica_positions
            .load("replica", replica_reader.log())
            .unwrap()
            .unwrap()
            .get(),
        6
    );
    assert_eq!(
        positions.load("first", log.log()).unwrap().unwrap().get(),
        6
    );
    session.close().await.unwrap();
    assert_eq!(
        replica_fixture
            .confirmed()
            .iter()
            .map(|seq| seq.get())
            .collect::<Vec<_>>(),
        (1..=6).collect::<Vec<_>>()
    );
    restart_with_backlog(&fixture, &mut wal, &positions).await;
    assert_private(replica_fixture.directory());
    assert_private(fixture.directory());
    assert_private(healthy.directory());
    wal.close().await.unwrap();
    replica.close().await.unwrap();
    refusals(fixture.clone()).await;
    bookmarks(fixture.clone()).await;
    slow(fixture.clone()).await;
    adaptive(fixture.clone()).await;
    slow_disk(fixture.clone()).await;
    outage(fixture.clone()).await;
    together(fixture.clone()).await;
    restarts(fixture.clone()).await;
    month(fixture.clone());
    load(fixture).await;
}

/// A month of running: at one try per ceiling wait a month of outage is 43,200 tries; this
/// runs more than that, then pushes every counter to its end. Nothing grows without a limit.
pub fn month<F: Fixture + 'static>(fixture: Arc<F>) {
    let directory = tempfile::tempdir().unwrap();
    let host = host();
    let positions = Arc::new(FilePositions::new(directory.path().join("positions")));
    let mut sink = ProcessSink::new(
        "month".into(),
        fixture.policy(),
        host.clone(),
        fixture,
        positions.clone(),
    )
    .unwrap();
    let highest = Duration::from_millis(host.wait_max_ms.get())
        .mul_f64(1.0 + f64::from(host.wait_spread_percent) / 100.0);
    for _ in 0..50_000 {
        assert!(sink.next_wait(&Error::Timeout) <= highest);
    }
    assert_eq!(sink.failures(), 50_000);
    // Counters saturate instead of wrapping into "healthy" or panicking.
    sink.failures = u32::MAX;
    assert!(sink.next_wait(&Error::Timeout) <= highest);
    assert_eq!(sink.failures(), u32::MAX);
    // A month of steady confirmations: the sizes stay at their ceiling, never past it.
    for _ in 0..100_000 {
        let batch = sink.batch_size();
        sink.sizes
            .confirmed(batch, Duration::from_millis(1), crate::adapt::Filled::Full);
    }
    assert!(sink.batch_size() <= sink.policy.batch_records.get());
    // A cause of any size is kept at the setting's size.
    let kept = host.kept_output_bytes.get();
    let cause = crate::supervise::bounded("x".repeat(10 << 20), kept);
    assert!(cause.len() <= kept + '…'.len_utf8());
    // The bookmark stays one small file however often it is saved.
    let log = sample_log();
    for at in 1..=500 {
        positions
            .set("month", &log, Some(SeqId::new(at).unwrap()))
            .unwrap();
    }
    let files: Vec<_> = walk(directory.path());
    assert_eq!(files.len(), 1, "{files:?}");
    assert!(std::fs::metadata(&files[0]).unwrap().len() < 4096);
}
fn walk(path: &Path) -> Vec<std::path::PathBuf> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(path).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files.extend(walk(&path));
        } else {
            files.push(path);
        }
    }
    files
}

/// A factory whose every open panics: the destination task dies at every start.
struct Panicking;
#[async_trait]
impl DeliveryFactory for Panicking {
    async fn open(&self, _log: &kyubi_core::LogId) -> Result<Box<dyn Delivery>, Error> {
        panic!("package task panicked on purpose");
    }
}

/// A destination task that panics at every start: restarts stop at the hourly limit with
/// one alarm and a stop that waits for a person; another destination is not affected.
pub async fn restarts<F: Fixture + 'static>(fixture: Arc<F>) {
    use kyubi_adapter_contract::adapter_sink::SetAsideStore;
    let directory = tempfile::tempdir().unwrap();
    let records = 30;
    let wal = sealed(&directory.path().join("log"), "restarts", records).await;
    let mut host = host();
    host.restarts_per_hour = 3.try_into().unwrap();
    let store = Arc::new(FilePositions::new(directory.path().join("positions")));
    let alarms = RecordingAlarms::default();
    let watched = Arc::new(Watched::default());
    let (stop, stopped) = tokio::sync::watch::channel(false);
    let shutdown = move || -> kyubi_core::BoxFuture<'static, ()> {
        let mut stopped = stopped.clone();
        Box::pin(async move {
            let _ = stopped.wait_for(|stop| *stop).await;
        })
    };
    let mut broken =
        crate::Supervisor::new("broken".into(), wal.reader().log().clone(), host.clone())
            .stopping(store.clone())
            .alarmed(Arc::new(alarms.clone()))
            .observed(watched.clone());
    let healthy_watched = Arc::new(Watched::default());
    let mut healthy =
        crate::Supervisor::new("healthy".into(), wal.reader().log().clone(), host.clone())
            .stopping(store.clone())
            .alarmed(Arc::new(alarms.clone()));
    let before = fixture.confirmed().len();
    let log_id = wal.reader().log().clone();
    let (broken_store, broken_host, broken_policy) =
        (store.clone(), host.clone(), fixture.policy());
    let start_broken = move || {
        ProcessSink::new(
            "broken".into(),
            broken_policy.clone(),
            broken_host.clone(),
            Arc::new(Panicking),
            broken_store.clone(),
        )
    };
    let (healthy_store, healthy_host, healthy_fixture, healthy_seen) = (
        store.clone(),
        host.clone(),
        fixture.clone(),
        healthy_watched.clone(),
    );
    let start_healthy = move || {
        ProcessSink::new(
            "healthy".into(),
            healthy_fixture.policy(),
            healthy_host.clone(),
            healthy_fixture.clone(),
            healthy_store.clone(),
        )
        .map(|sink| sink.observed(healthy_seen.clone()))
    };
    let mut broken_log = wal.reader();
    let mut healthy_log = wal.reader();
    let watch = async {
        let started = tokio::time::Instant::now();
        while !(fixture.confirmed().len() >= before + records as usize
            && store.summary("broken", &log_id).unwrap().stopped.is_some())
        {
            assert!(
                started.elapsed() < Duration::from_secs(60),
                "restarts never settled"
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        // Keep running a while: a stopped destination is not started again.
        timed(tokio::time::sleep(Duration::from_millis(200))).await;
        stop.send(true).unwrap();
    };
    let (broken_end, healthy_end, ()) = tokio::join!(
        broken.run(start_broken, &mut broken_log, shutdown.clone()),
        healthy.run(start_healthy, &mut healthy_log, shutdown.clone()),
        watch,
    );
    assert_eq!(
        broken.starts(),
        4,
        "the first start and three restarts, then no more"
    );
    assert_eq!(alarms.alarms().len(), 1, "one alarm");
    let cause = store
        .summary("broken", broken_log.log())
        .unwrap()
        .stopped
        .unwrap();
    assert!(cause.contains("restarted 3 times"), "{cause}");
    assert!(cause.contains("panicked on purpose"), "{cause}");
    assert!(matches!(
        watched.states.lock().unwrap().last(),
        Some(kyubi_adapter_contract::operations::DestinationState::Stopped { .. })
    ));
    assert_eq!(broken_end.and_then(|end| end.position), None);
    assert_eq!(
        healthy.starts(),
        1,
        "the other destination was never restarted"
    );
    // A destination that never failed says it is delivering, once (not "not known").
    assert!(matches!(
        healthy_watched.states.lock().unwrap().as_slice(),
        [kyubi_adapter_contract::operations::DestinationState::Delivering]
    ));
    let healthy_end = healthy_end.unwrap();
    assert!(healthy_end.clean);
    assert_eq!(healthy_end.position.map(SeqId::get), Some(records));
    let sent: Vec<u64> = fixture.confirmed()[before..]
        .iter()
        .map(|s| s.get())
        .collect();
    assert_eq!(sent, (1..=records).collect::<Vec<_>>());
    drop((broken_log, healthy_log));
    wal.close().await.unwrap();
}

/// The package's real factory behind a far side that can be switched off. While it is off,
/// every open is refused without reaching the package; each open is one try (one child).
struct Outage<F> {
    fixture: Arc<F>,
    down: std::sync::atomic::AtomicBool,
    opens: std::sync::atomic::AtomicU64,
    /// Fires inside the open that reaches this count, so a run stops on that exact try
    /// rather than whenever a poller next looks.
    stop_at: Mutex<Option<(u64, tokio::sync::oneshot::Sender<()>)>>,
}
impl<F> Outage<F> {
    fn new(fixture: Arc<F>, down: bool) -> Arc<Self> {
        Arc::new(Self {
            fixture,
            down: down.into(),
            opens: 0.into(),
            stop_at: Mutex::new(None),
        })
    }
    fn stop_at(&self, opens: u64) -> tokio::sync::oneshot::Receiver<()> {
        let (send, receive) = tokio::sync::oneshot::channel();
        *self.stop_at.lock().unwrap() = Some((opens, send));
        receive
    }
    fn set_down(&self, down: bool) {
        self.down.store(down, std::sync::atomic::Ordering::SeqCst);
    }
    fn opens(&self) -> u64 {
        self.opens.load(std::sync::atomic::Ordering::SeqCst)
    }
}
#[async_trait]
impl<F: Fixture> DeliveryFactory for Outage<F> {
    async fn open(&self, log: &kyubi_core::LogId) -> Result<Box<dyn Delivery>, Error> {
        let opens = self.opens.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        let stop = {
            let mut stop_at = self.stop_at.lock().unwrap();
            if stop_at.as_ref().is_some_and(|(at, _)| *at == opens) {
                stop_at.take()
            } else {
                None
            }
        };
        if let Some((_, stop)) = stop {
            let _ = stop.send(());
        }
        if self.down.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(Error::Detail("far side is not answering".into()));
        }
        self.fixture.open(log).await
    }
}
/// What `status` would be told: states, outage and recovery records, confirmed progress.
#[derive(Debug, Default)]
struct Watched {
    states: Mutex<Vec<kyubi_adapter_contract::operations::DestinationState>>,
    outages: std::sync::atomic::AtomicU32,
    recoveries: std::sync::atomic::AtomicU32,
    through: std::sync::atomic::AtomicU64,
}
impl kyubi_adapter_contract::operations::LinkObserver for Watched {
    fn link(&self, _state: kyubi_adapter_contract::operations::LinkState) {}
}
impl kyubi_adapter_contract::operations::PublishObserver for Watched {
    fn delivered(&self, through: Option<SeqId>) {
        self.through.store(
            through.map_or(0, SeqId::get),
            std::sync::atomic::Ordering::SeqCst,
        );
    }
    fn state(&self, state: &kyubi_adapter_contract::operations::DestinationState) {
        self.states.lock().unwrap().push(state.clone());
    }
    fn outage(&self, _cause: &str) {
        self.outages
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
    fn recovered(&self) {
        self.recoveries
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
    fn acknowledged(&self, _elapsed: Duration) {}
}
impl Watched {
    fn through(&self) -> u64 {
        self.through.load(std::sync::atomic::Ordering::SeqCst)
    }
    /// The waits chosen so far, in order.
    fn waits(&self) -> Vec<Duration> {
        use kyubi_adapter_contract::operations::DestinationState::{Down, Waiting};
        self.states
            .lock()
            .unwrap()
            .iter()
            .filter_map(|state| match state {
                Waiting { next_try, .. } | Down { next_try, .. } => Some(*next_try),
                _ => None,
            })
            .collect()
    }
}
/// Run a destination until `done` holds (checked every few milliseconds), then shut it down.
async fn run_until(
    sink: &mut ProcessSink,
    log: &mut dyn kyubi_core::LogReplay,
    limit: Duration,
    mut done: impl FnMut() -> bool,
) {
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let shutdown: kyubi_core::BoxFuture<'static, ()> = Box::pin(async move {
        let _ = stopped.await;
    });
    let watch = async move {
        let started = tokio::time::Instant::now();
        while !done() {
            assert!(started.elapsed() < limit, "not done within {limit:?}");
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        let _ = stop.send(());
    };
    let (result, ()) = tokio::join!(sink.run(log, shutdown), watch);
    result.unwrap();
}

/// Far side down for 500 tries: the waits grow to the ceiling, every try is one open (no
/// extra child), the outage and the recovery are recorded once each, and nothing is lost.
pub async fn outage<F: Fixture + 'static>(fixture: Arc<F>) {
    let directory = tempfile::tempdir().unwrap();
    let wal = sealed(&directory.path().join("log"), "outage", 20).await;
    let mut log = wal.reader();
    let outage = Outage::new(fixture.clone(), true);
    let watched = Arc::new(Watched::default());
    let host = host();
    let mut sink = ProcessSink::new(
        "outage".into(),
        fixture.policy(),
        host.clone(),
        outage.clone(),
        Arc::new(FilePositions::new(directory.path().join("positions"))),
    )
    .unwrap()
    .observed(watched.clone());
    let before = fixture.confirmed().len();
    let tries = 500;
    let stopped = outage.stop_at(tries);
    let shutdown: kyubi_core::BoxFuture<'static, ()> = Box::pin(async move {
        let _ = stopped.await;
    });
    timed(tokio::time::timeout(
        Duration::from_secs(120),
        sink.run(&mut log, shutdown),
    ))
    .await
    .expect("500 tries within 120 s")
    .unwrap();
    assert_eq!(outage.opens(), tries, "one open per try, nothing else");
    let waits = watched.waits();
    assert_eq!(waits.len() as u64, tries, "one wait per try");
    // The shared piece adds its spread on top of the base wait, which stops at the ceiling.
    let ceiling = Duration::from_millis(host.wait_max_ms.get());
    let highest = ceiling.mul_f64(1.0 + f64::from(host.wait_spread_percent) / 100.0);
    assert!(waits.iter().all(|wait| *wait <= highest));
    assert!(
        waits[waits.len() - 100..]
            .iter()
            .all(|wait| *wait >= ceiling),
        "the waits reached the ceiling"
    );
    assert_eq!(watched.outages.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert_eq!(
        watched.recoveries.load(std::sync::atomic::Ordering::SeqCst),
        0
    );
    outage.set_down(false);
    let seen = watched.clone();
    run_until(&mut sink, &mut log, Duration::from_secs(60), || {
        seen.through() >= 20
    })
    .await;
    assert_eq!(watched.outages.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert_eq!(
        watched.recoveries.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "one recovery record"
    );
    let sent: Vec<u64> = fixture.confirmed()[before..]
        .iter()
        .map(|s| s.get())
        .collect();
    assert_eq!(sent, (1..=20).collect::<Vec<_>>());
    drop(log);
    wal.close().await.unwrap();
}

/// Three destinations fail at the same moment: their first tries are spread, not together.
pub async fn together<F: Fixture + 'static>(fixture: Arc<F>) {
    let directory = tempfile::tempdir().unwrap();
    let wal = sealed(&directory.path().join("log"), "together", 2).await;
    let mut host = host();
    host.wait_initial_ms = 200.try_into().unwrap();
    host.wait_max_ms = 400.try_into().unwrap();
    host.wait_spread_percent = 100;
    let mut first = Vec::new();
    for name in ["one", "two", "three"] {
        let mut log = wal.reader();
        let outage = Outage::new(fixture.clone(), true);
        let watched = Arc::new(Watched::default());
        let mut sink = ProcessSink::new(
            name.into(),
            fixture.policy(),
            host.clone(),
            outage.clone(),
            Arc::new(FilePositions::new(directory.path().join(name))),
        )
        .unwrap()
        .observed(watched.clone());
        let seen = watched.clone();
        timed(run_until(
            &mut sink,
            &mut log,
            Duration::from_secs(10),
            || !seen.waits().is_empty(),
        ))
        .await;
        first.push(watched.waits()[0]);
    }
    assert!(
        first[0] != first[1] || first[1] != first[2],
        "first tries are spread: {first:?}"
    );
    assert!(first.iter().all(|wait| *wait <= Duration::from_millis(400)));
    wal.close().await.unwrap();
}

/// How large a backlog the load scenario seals and how long its catch-up may take.
#[derive(Clone, Copy, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoadCase {
    /// Records sealed behind the outage.
    pub records: u64,
    /// Most seconds the catch-up may take once the far side is back.
    pub seconds: u64,
}
/// The load cases, from `conformance-load.toml`.
#[derive(Clone, Copy, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoadCases {
    /// At the package's shipped batch size.
    pub shipped_batch: LoadCase,
    /// At the test package's own small batch.
    pub small_batch: LoadCase,
    /// The refusal load: every hundredth record is refused and set aside.
    pub refusals: RefusalLoad,
}
/// How many records the refusal load seals.
#[derive(Clone, Copy, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RefusalLoad {
    /// Records sealed; a whole number of hundreds, since every hundredth is refused.
    pub records: u64,
}
/// One record in this many is refused in the refusal load.
const REFUSED_EVERY: u64 = 100;
/// The named load profiles in `conformance-load.toml` and the one a run uses by default.
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct LoadProfiles {
    default: String,
    profiles: std::collections::BTreeMap<String, LoadCases>,
}
impl LoadProfiles {
    fn shipped() -> Self {
        toml::from_str(include_str!("conformance-load.toml")).expect("conformance-load.toml")
    }
    /// The profile named `name`, else the default. An unknown name is refused.
    fn select(&self, name: Option<&str>) -> Result<LoadCases, String> {
        let name = name.unwrap_or(&self.default);
        let cases = self.profiles.get(name).copied().ok_or_else(|| {
            let known: Vec<&str> = self.profiles.keys().map(String::as_str).collect();
            format!("unknown load profile {name:?}; known: {known:?}")
        })?;
        let refusals = cases.refusals.records;
        if refusals == 0 || refusals % REFUSED_EVERY != 0 {
            return Err(format!(
                "load profile {name:?}: refusals.records must be a whole number of {REFUSED_EVERY}s"
            ));
        }
        Ok(cases)
    }
}
impl LoadCases {
    /// Names the load profile a run uses; without it, the file's default.
    pub const PROFILE_VARIABLE: &str = "KYUBI_CONTRACT_LOAD";
    /// The cases the shared contract runs, from the profile this run selects.
    pub fn shipped() -> Self {
        let name = std::env::var(Self::PROFILE_VARIABLE).ok();
        LoadProfiles::shipped()
            .select(name.as_deref())
            .unwrap_or_else(|refused| panic!("{}: {refused}", Self::PROFILE_VARIABLE))
    }
}

/// A backlog behind an outage: after the far side returns all arrive once, in order, and
/// the catch-up stays at or under the records-per-second ceiling. Run at the package's
/// shipped batch size, and again at the fixture's own batch with a smaller backlog.
pub async fn load<F: Fixture + 'static>(fixture: Arc<F>) {
    let cases = LoadCases::shipped();
    let factory = fixture.clone();
    let shipped = tokio::task::spawn_blocking(move || factory.shipped())
        .await
        .unwrap()
        .unwrap_or_else(|| fixture.clone());
    load_case(shipped, cases.shipped_batch).await;
    load_case(fixture, cases.small_batch).await;
}
/// One load case: `case.records` behind an outage, caught up within `case.seconds`.
pub async fn load_case<F: Fixture + 'static>(fixture: Arc<F>, case: LoadCase) {
    let directory = tempfile::tempdir().unwrap();
    let records = case.records;
    let wal = sealed(&directory.path().join("log"), "load", records).await;
    let mut log = wal.reader();
    let outage = Outage::new(fixture.clone(), true);
    let watched = Arc::new(Watched::default());
    let mut host = host();
    host.records_per_second = 50_000.try_into().unwrap();
    let mut sink = ProcessSink::new(
        "load".into(),
        fixture.policy(),
        host.clone(),
        outage.clone(),
        Arc::new(FilePositions::new(directory.path().join("positions"))),
    )
    .unwrap()
    .observed(watched.clone());
    let before = fixture.confirmed().len();
    let probe = outage.clone();
    timed(run_until(
        &mut sink,
        &mut log,
        Duration::from_secs(30),
        || probe.opens() >= 10,
    ))
    .await;
    outage.set_down(false);
    let started = tokio::time::Instant::now();
    let seen = watched.clone();
    run_until(
        &mut sink,
        &mut log,
        Duration::from_secs(case.seconds),
        || seen.through() >= records,
    )
    .await;
    let elapsed = started.elapsed();
    let batch = fixture.policy().batch_records.get() as u64;
    let least =
        Duration::from_secs_f64((records - batch) as f64 / host.records_per_second.get() as f64);
    assert!(elapsed >= least, "paced: {elapsed:?} < {least:?}");
    let sent = fixture.confirmed();
    let sent = &sent[before..];
    assert_eq!(sent.len() as u64, records, "each record once");
    assert!(sent.iter().map(|s| s.get()).eq(1..=records), "in order");
    drop(log);
    wal.close().await.unwrap();
}

/// The package's real session behind a far side that takes `per_record` for each record
/// before it confirms the batch. A batch cut off by the deadline reached nobody.
/// With `answers_within` set, a far side whose time fits inside it receives the batch at
/// once and holds the confirmation until its time has passed, as a real far side works
/// while the package finishes its own round trip; one that cannot fit never receives it.
struct Slow {
    session: Box<dyn Delivery>,
    per_record: Duration,
    answers_within: Option<Duration>,
}
#[async_trait]
impl Delivery for Slow {
    fn window(&mut self, in_flight: std::num::NonZeroUsize) -> bool {
        self.session.window(in_flight)
    }
    fn applied_window(&self) -> Option<std::num::NonZeroUsize> {
        self.session.applied_window()
    }
    fn lost(&mut self) -> Option<kyubi_adapter_contract::adapter_sink::Lost> {
        self.session.lost()
    }
    async fn deliver(&mut self, envelopes: Vec<Vec<u8>>) -> Result<SeqId, Error> {
        let records = u32::try_from(envelopes.len()).unwrap();
        let far_side = self.per_record * records;
        if self
            .answers_within
            .is_some_and(|deadline| far_side < deadline)
        {
            let sent = tokio::time::Instant::now();
            let answer = self.session.deliver(envelopes).await;
            timed(tokio::time::sleep_until(sent + far_side)).await;
            return answer;
        }
        timed(tokio::time::sleep(far_side)).await;
        self.session.deliver(envelopes).await
    }
    async fn maintain(&mut self) -> Result<(), Error> {
        self.session.maintain().await
    }
    async fn close(&mut self) -> Result<(), Error> {
        self.session.close().await
    }
}

/// Far side slow: batches shrink, progress never stops, nothing is resent, and a batch that
/// already takes more than the latency target does not grow into the next timeout. One record that
/// can never finish in time stops the destination with one alarm and is not set aside.
pub async fn slow<F: Fixture + 'static>(fixture: Arc<F>) {
    use kyubi_adapter_contract::adapter_sink::SetAsideStore;
    let directory = tempfile::tempdir().unwrap();
    let records = 12;
    let wal = sealed(&directory.path().join("log"), "slow-far-side", records).await;
    let mut log = wal.reader();
    // Long enough for a package's own round trip on top of the far side's time.
    let deadline = 1000;
    let mut policy = fixture.policy();
    policy.ack_timeout_ms = deadline.try_into().unwrap();
    let store = Arc::new(FilePositions::new(directory.path().join("slow")));
    let alarms = RecordingAlarms::default();
    let mut sink = ProcessSink::new(
        "slow".into(),
        policy.clone(),
        host(),
        fixture.clone(),
        store.clone(),
    )
    .unwrap()
    .setting_aside(store.clone(), aside_policy(10, 1 << 20))
    .alarmed(Arc::new(alarms.clone()));
    let before = fixture.confirmed().len();
    // Each record takes just under the deadline: only a batch of one finishes in time.
    let per_record = Duration::from_millis(deadline * 3 / 5);
    let mut smallest = usize::MAX;
    let mut grew = false;
    let mut timeouts = 0;
    while sink.position().map_or(0, SeqId::get) < records {
        let mut session = Slow {
            session: fixture.open(log.log()).await.unwrap(),
            per_record,
            answers_within: Some(Duration::from_millis(deadline)),
        };
        loop {
            match sink.turn(&mut log, &mut session).await {
                Ok(true) => {
                    smallest = smallest.min(sink.batch_size());
                    grew |= smallest == 1 && sink.batch_size() > 1;
                }
                Ok(false) => break,
                Err(Error::Timeout) => {
                    timeouts += 1;
                    break;
                }
                Err(error) => panic!("progress stopped: {error}"),
            }
        }
        let _ = session.close().await;
    }
    assert_eq!(smallest, 1, "batches shrank to one record");
    assert!(
        !grew,
        "one record already takes past the latency target: no growth"
    );
    assert!(timeouts >= 1);
    let sent: Vec<u64> = fixture.confirmed()[before..]
        .iter()
        .map(|s| s.get())
        .collect();
    assert_eq!(sent, (1..=records).collect::<Vec<_>>(), "nothing resent");
    assert!(alarms.alarms().is_empty() && sink.stopped().is_none());

    // One record that can never finish in time: stop after the stated tries, one alarm.
    let wal_stuck = sealed(&directory.path().join("stuck-log"), "slow-stuck", 3).await;
    let mut stuck_log = wal_stuck.reader();
    let store = Arc::new(FilePositions::new(directory.path().join("stuck")));
    let alarms = RecordingAlarms::default();
    let mut sink = ProcessSink::new(
        "stuck".into(),
        policy,
        host(),
        fixture.clone(),
        store.clone(),
    )
    .unwrap()
    .setting_aside(store.clone(), aside_policy(10, 1 << 20))
    .alarmed(Arc::new(alarms.clone()));
    let tries = host().slow_tries.get();
    let mut stopped = false;
    for _ in 0..(tries + 10) {
        let mut session = Slow {
            session: fixture.open(stuck_log.log()).await.unwrap(),
            per_record: Duration::from_millis(deadline * 2),
            answers_within: Some(Duration::from_millis(deadline)),
        };
        let result = sink.turn(&mut stuck_log, &mut session).await;
        let _ = session.close().await;
        match result {
            Err(Error::Timeout) => {}
            Err(Error::Stopped(cause)) => {
                assert!(cause.contains("record 1"), "{cause}");
                stopped = true;
                break;
            }
            other => panic!("{other:?}"),
        }
    }
    assert!(stopped, "stops after the stated tries");
    assert_eq!(sink.position(), None);
    assert_eq!(alarms.alarms().len(), 1);
    assert_eq!(
        store.summary("stuck", stuck_log.log()).unwrap().count,
        0,
        "not set aside"
    );
    drop(stuck_log);
    wal_stuck.close().await.unwrap();
    drop(log);
    wal.close().await.unwrap();
}

/// Sizes adjust themselves, nothing is lost, every guarantee holds:
/// - another destination holds most of the host's memory: batches stay within what is left;
/// - the far side is fast: sizes grow, one step at a time, never past the host's ceilings;
/// - the far side slows mid-run: sizes come down;
/// - the far side flaps between fast and slow: cuts stay within the stated bound;
/// - restart: a new destination task starts again from the package's starting point.
pub async fn adaptive<F: Fixture + 'static>(fixture: Arc<F>) {
    let directory = tempfile::tempdir().unwrap();
    let records = 4000;
    let wal = sealed(&directory.path().join("log"), "adaptive", records).await;
    let mut log = wal.reader();
    let mut policy = fixture.policy();
    policy.ack_timeout_ms = 4000.try_into().unwrap();
    let mut ceiling = policy.clone();
    ceiling.batch_records = 256.try_into().unwrap();
    ceiling.in_flight = 64.try_into().unwrap();
    let mut host = host();
    host.grow_after = 1.try_into().unwrap();
    host.grow_batch_records = 64.try_into().unwrap();
    host.grow_in_flight = 16.try_into().unwrap();
    let memory = crate::MemoryBudget::new(policy.request_bytes);
    let store = Arc::new(FilePositions::new(directory.path().join("adaptive")));
    let open = |host: kyubi_adapter_contract::adapter_sink::HostPolicy| {
        ProcessSink::new(
            "adaptive".into(),
            policy.clone(),
            host,
            fixture.clone(),
            store.clone(),
        )
        .unwrap()
        .bounded(&ceiling)
        .unwrap()
        .sharing(memory.clone())
        .unwrap()
    };
    let mut sink = open(host.clone());
    let start = sink.batch_size();
    assert_eq!(start, policy.batch_records.get().min(256));
    let before = fixture.confirmed().len();
    // One turn after another at `per_record(turn)` until `until` is delivered; the batch
    // size after each confirmed turn, and the records each turn actually delivered.
    async fn drive(
        sink: &mut ProcessSink,
        log: &mut kyubi_wal::WalReader,
        fixture: &dyn DeliveryFactory,
        per_record: impl Fn(usize) -> Duration,
        until: u64,
    ) -> (Vec<usize>, Vec<u64>) {
        let (mut sizes, mut sent) = (Vec::new(), Vec::new());
        let mut session = Slow {
            session: fixture.open(log.log()).await.unwrap(),
            per_record: Duration::ZERO,
            answers_within: None,
        };
        while sink.position().map_or(0, SeqId::get) < until {
            let at = sink.position().map_or(0, SeqId::get);
            session.per_record = per_record(sizes.len());
            match sink.turn(log, &mut session).await {
                Ok(true) => {
                    sizes.push(sink.batch_size());
                    sent.push(sink.position().map_or(0, SeqId::get) - at);
                }
                Ok(false) => break,
                // A confirmation timeout is the far side being too slow for this batch: the
                // sink has already cut the size; the host reopens the session and tries again.
                Err(crate::Error::Timeout) => {
                    sizes.push(sink.batch_size());
                    sent.push(0);
                    let _ = session.session.close().await;
                    session.session = fixture.open(log.log()).await.unwrap();
                }
                Err(error) => panic!(
                    "progress stopped at {:?} with batch {}: {error}",
                    sink.position(),
                    sink.batch_size()
                ),
            }
        }
        let _ = session.close().await;
        (sizes, sent)
    }
    // Another destination holds all but about twenty records' worth of the memory.
    let mut replay = kyubi_core::LogReplay::replay(&log, SeqId::FIRST);
    let first = futures_util::StreamExt::next(&mut replay)
        .await
        .unwrap()
        .unwrap();
    drop(replay);
    let one = kyubi_process::encode_bounded(&first.to_bytes(), usize::MAX)
        .unwrap()
        .len()
        + 1;
    let room = 20 * one + 512;
    let held = memory
        .take(memory.bytes().saturating_sub(room))
        .await
        .unwrap();
    let (_, sent) = drive(&mut sink, &mut log, &*fixture, |_| Duration::ZERO, 200).await;
    assert!(
        sent.iter().skip(1).all(|&n| n as usize * one <= room),
        "within the memory left: {sent:?}"
    );
    drop(held);
    // Fast far side: sizes grow, one step at a time, up to the ceilings and not past them.
    let (sizes, _) = drive(&mut sink, &mut log, &*fixture, |_| Duration::ZERO, 1500).await;
    assert!(sizes.iter().all(|&size| size <= 256), "{sizes:?}");
    assert!(sizes.windows(2).all(|w| w[1] <= w[0] + 64), "{sizes:?}");
    let grown = *sizes.iter().max().unwrap();
    assert!(grown > 20, "sizes grew once memory was free: {sizes:?}");
    let shown = sink.sizes();
    assert!(
        shown
            .in_flight
            .is_none_or(|window| window <= 64 && window <= shown.batch_records)
    );
    // The far side slows mid-run: each record now takes four times what it measured (at
    // least 2 ms) on top, and sizes come down.
    let fast = sink.batch_size();
    let measured = shown
        .latency
        .checked_div(u32::try_from(shown.batch_records.max(1)).unwrap())
        .unwrap_or_default();
    let slower = (measured * 4).max(Duration::from_millis(2));
    let (sizes, _) = drive(&mut sink, &mut log, &*fixture, |_| slower, 2300).await;
    assert!(
        sizes.iter().min().unwrap() < &fast,
        "sizes came down from {fast} ({shown:?}, {slower:?} more per record): {sizes:?}"
    );
    // Flapping: every other batch is slow. Cuts for latency are at most one per
    // `grow_after` + 1 confirmations.
    let (sizes, _) = drive(
        &mut sink,
        &mut log,
        &*fixture,
        |turn| Duration::from_micros(if turn % 2 == 0 { 0 } else { 500 }),
        3500,
    )
    .await;
    assert!(sizes.len() >= 4, "flapping over several batches: {sizes:?}");
    let cuts = sizes.windows(2).filter(|w| w[1] < w[0]).count();
    assert!(
        cuts <= sizes.len() / (host.grow_after.get() as usize + 1) + 1,
        "{cuts} cuts in {sizes:?}"
    );
    // Restart: a new destination task starts again from the package's starting point.
    drop(sink);
    let mut sink = open(host);
    assert_eq!(sink.batch_size(), start);
    drive(&mut sink, &mut log, &*fixture, |_| Duration::ZERO, records).await;
    let sent: Vec<u64> = fixture.confirmed()[before..]
        .iter()
        .map(|s| s.get())
        .collect();
    assert_eq!(
        sent,
        (1..=records).collect::<Vec<_>>(),
        "nothing lost or resent"
    );
    drop(log);
    wal.close().await.unwrap();
}

/// A log whose head cannot be read until told otherwise; replay is the real log's.
struct Unreadable<'a> {
    log: &'a mut dyn kyubi_core::LogReplay,
    broken: bool,
}
impl kyubi_core::LogReplay for Unreadable<'_> {
    fn log(&self) -> &kyubi_core::LogId {
        self.log.log()
    }
    fn replay(
        &self,
        from: SeqId,
    ) -> futures_util::stream::BoxStream<'_, Result<Envelope, kyubi_core::LogStoreError>> {
        self.log.replay(from)
    }
    fn head(&self) -> Option<kyubi_core::ChainHead> {
        self.checked_head().ok().flatten()
    }
    fn checked_head(&self) -> Result<Option<kyubi_core::ChainHead>, kyubi_core::LogStoreError> {
        if self.broken {
            return Err(kyubi_core::LogStoreError::Storage(
                "disk read failed".into(),
            ));
        }
        self.log.checked_head()
    }
}

/// A bookmark that exists but cannot be trusted never means "start again": the destination
/// stops and waits; a person chooses where it continues. A missing one follows the setting.
pub async fn bookmarks<F: Fixture + 'static>(fixture: Arc<F>) {
    use kyubi_adapter_contract::adapter_sink::{SetAsideStore, StartPoint};
    let directory = tempfile::tempdir().unwrap();
    let wal = sealed(&directory.path().join("log"), "bookmark-faults", 6).await;
    let mut log = wal.reader();
    let other = kyubi_core::LogId::raw(kyubi_core::EdgeId::new("another-log").unwrap());
    let foreign =
        kyubi_adapter_contract::KokonoePosition::new(&other, Some(SeqId::new(2).unwrap()));
    let ahead =
        kyubi_adapter_contract::KokonoePosition::new(log.log(), Some(SeqId::new(99).unwrap()));
    let random: Vec<u8> = (0..ahead.to_bytes().len())
        .map(|i| (i as u8).wrapping_mul(97).wrapping_add(13))
        .collect();
    let cases: Vec<(&str, Option<Vec<u8>>)> = vec![
        ("truncated", Some(ahead.to_bytes()[..10].to_vec())),
        ("random bytes", Some(random)),
        ("1 MB", Some(vec![7; 1 << 20])),
        ("another log", Some(foreign.to_bytes().to_vec())),
        ("ahead of the log", Some(ahead.to_bytes().to_vec())),
        ("unreadable", None),
    ];
    let ordered = fixture.policy().ordered;
    for (index, (case, bytes)) in cases.into_iter().enumerate() {
        let store = Arc::new(FilePositions::new(directory.path().join(case)));
        let path = store.bookmark_path("bookmarked", log.log());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        match bytes {
            Some(bytes) => std::fs::write(&path, bytes).unwrap(),
            // A folder where the file should be cannot be read as a bookmark.
            None => std::fs::create_dir(&path).unwrap(),
        }
        let alarms = RecordingAlarms::default();
        let make = || {
            ProcessSink::new(
                "bookmarked".into(),
                fixture.policy(),
                host(),
                fixture.clone(),
                store.clone(),
            )
            .unwrap()
            .setting_aside(store.clone(), aside_policy(10, 1 << 20))
            .alarmed(Arc::new(alarms.clone()))
        };
        let before = fixture.confirmed().len();
        let mut session = fixture.open(log.log()).await.unwrap();
        for _ in 0..2 {
            let mut sink = make();
            let result = sink.turn(&mut log, &mut *session).await;
            assert!(
                matches!(&result, Err(Error::Stopped(cause)) if cause.contains("bookmark")),
                "{case}: {result:?}"
            );
        }
        assert_eq!(fixture.confirmed().len(), before, "{case}: nothing resent");
        assert_eq!(alarms.alarms().len(), 1, "{case}: one alarm");
        assert!(
            store
                .summary("bookmarked", log.log())
                .unwrap()
                .stopped
                .is_some()
        );
        // The person chooses: continue after record 4.
        if path.is_dir() {
            std::fs::remove_dir(&path).unwrap();
        }
        store
            .set("bookmarked", log.log(), Some(SeqId::new(4).unwrap()))
            .unwrap();
        store.resume("bookmarked", log.log()).unwrap();
        let mut expected = vec![5, 6];
        if ordered && index == 0 {
            // An ordered far side holds nothing of this log yet: skipping 1 to 4 would leave
            // a hole, so record 5 is refused, the destination stops with one more alarm and
            // nothing is confirmed. The person then chooses the start of the log instead.
            let mut sink = make();
            assert!(matches!(
                sink.turn(&mut log, &mut *session).await,
                Err(Error::Stopped(_))
            ));
            assert_eq!(
                fixture.confirmed().len(),
                before,
                "{case}: nothing after a hole"
            );
            let raised = alarms.alarms();
            assert_eq!(raised.len(), 2, "{case}: one alarm for the refusal");
            assert!(matches!(
                &raised[1].location,
                kyubi_core::AlarmSite::Record(at) if at.seq.get() == 5
            ));
            store.set("bookmarked", log.log(), None).unwrap();
            store.resume("bookmarked", log.log()).unwrap();
            expected = (1..=6).collect();
        }
        let mut sink = make();
        while sink.turn(&mut log, &mut *session).await.unwrap() {}
        let _ = session.close().await;
        drop(session);
        let sent: Vec<u64> = fixture.confirmed()[before..]
            .iter()
            .map(|s| s.get())
            .collect();
        assert_eq!(sent, expected, "{case}: only what the person chose");
    }

    // A missing bookmark is a new destination; with `start = now` it begins after the head.
    let store = Arc::new(FilePositions::new(directory.path().join("new")));
    let mut now = host();
    now.start = StartPoint::Now;
    let before = fixture.confirmed().len();
    let mut sink = ProcessSink::new(
        "new".into(),
        fixture.policy(),
        now,
        fixture.clone(),
        store.clone(),
    )
    .unwrap();
    let mut session = fixture.open(log.log()).await.unwrap();
    assert!(!sink.turn(&mut log, &mut *session).await.unwrap());
    assert_eq!(
        store.load("new", log.log()).unwrap().map(SeqId::get),
        Some(6)
    );
    assert_eq!(fixture.confirmed().len(), before);
    let _ = session.close().await;
    drop(session);

    // A head that cannot be read is retried, never taken as an empty log.
    let store = Arc::new(FilePositions::new(directory.path().join("head")));
    let before = fixture.confirmed().len();
    let mut sink = ProcessSink::new(
        "head".into(),
        fixture.policy(),
        host(),
        fixture.clone(),
        store.clone(),
    )
    .unwrap();
    let mut session = fixture.open(log.log()).await.unwrap();
    let mut broken = Unreadable {
        log: &mut log,
        broken: true,
    };
    for _ in 0..3 {
        assert!(matches!(
            sink.turn(&mut broken, &mut *session).await,
            Err(Error::Detail(cause)) if cause.contains("head")
        ));
    }
    assert!(sink.stopped().is_none());
    assert_eq!(fixture.confirmed().len(), before);
    broken.broken = false;
    while sink.turn(&mut broken, &mut *session).await.unwrap() {}
    assert_eq!(sink.position().map(SeqId::get), Some(6));
    let _ = session.close().await;
    drop(session);

    // Killed during a save: a reader only ever sees the old or the new bookmark.
    let store = Arc::new(FilePositions::new(directory.path().join("kill")));
    let path = store.bookmark_path("kill", log.log());
    store.save("kill", log.log(), SeqId::FIRST).unwrap();
    // What a save interrupted before its rename leaves behind: a partial temporary file.
    std::fs::write(path.with_file_name(".tmpKILLED"), &ahead.to_bytes()[..9]).unwrap();
    assert_eq!(store.load("kill", log.log()).unwrap(), Some(SeqId::FIRST));
    let writer = {
        let store = store.clone();
        let log = log.log().clone();
        std::thread::spawn(move || {
            for n in 1..=300 {
                store.save("kill", &log, SeqId::new(n).unwrap()).unwrap();
            }
        })
    };
    let mut last = 0;
    while !writer.is_finished() {
        let seen = store.load("kill", log.log()).unwrap().unwrap().get();
        assert!(seen >= last, "old or new, never broken or backwards");
        last = seen;
    }
    writer.join().unwrap();
    assert_eq!(
        store.load("kill", log.log()).unwrap().map(SeqId::get),
        Some(300)
    );
    drop(log);
    wal.close().await.unwrap();
}

/// The package's real session; the far side's answer for chosen records becomes "never
/// accepted". Earlier records of the batch reach the package first, as the contract says.
struct Refusing {
    session: Box<dyn Delivery>,
    policy: DeliveryPolicy,
    refuse: Arc<dyn Fn(u64) -> bool + Send + Sync>,
}
#[async_trait]
impl Delivery for Refusing {
    fn lost(&mut self) -> Option<kyubi_adapter_contract::adapter_sink::Lost> {
        self.session.lost()
    }
    async fn deliver(&mut self, envelopes: Vec<Vec<u8>>) -> Result<SeqId, Error> {
        let ids: Vec<_> =
            kyubi_adapter_contract::adapter_sink::decode_batch(&envelopes, &self.policy)
                .map_err(|_| Error::Protocol)?
                .iter()
                .map(Envelope::id)
                .collect();
        let Some(index) = ids.iter().position(|id| (self.refuse)(id.get())) else {
            return self.session.deliver(envelopes).await;
        };
        if index > 0 {
            let mut envelopes = envelopes;
            envelopes.truncate(index);
            self.session.deliver(envelopes).await?;
        }
        Err(Error::Refused {
            at: ids[index],
            reason: "far side never accepts this record".into(),
        })
    }
    async fn maintain(&mut self) -> Result<(), Error> {
        self.session.maintain().await
    }
    async fn close(&mut self) -> Result<(), Error> {
        self.session.close().await
    }
}
/// Wrap every session the package opens; the host sees only the contract.
struct RefusingFactory<F> {
    fixture: Arc<F>,
    refuse: Mutex<Arc<dyn Fn(u64) -> bool + Send + Sync>>,
}
impl<F> RefusingFactory<F> {
    fn new(fixture: Arc<F>, refuse: impl Fn(u64) -> bool + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self {
            fixture,
            refuse: Mutex::new(Arc::new(refuse)),
        })
    }
    fn refuse(&self, refuse: impl Fn(u64) -> bool + Send + Sync + 'static) {
        *self.refuse.lock().unwrap() = Arc::new(refuse);
    }
}
#[async_trait]
impl<F: Fixture + 'static> DeliveryFactory for RefusingFactory<F> {
    async fn open(&self, log: &kyubi_core::LogId) -> Result<Box<dyn Delivery>, Error> {
        Ok(Box::new(Refusing {
            session: self.fixture.open(log).await?,
            policy: self.fixture.policy(),
            refuse: self.refuse.lock().unwrap().clone(),
        }))
    }
}
/// Position store that loses power once, right after a chosen record was set aside.
struct CrashOnce {
    inner: FilePositions,
    at: u64,
    crashed: Mutex<bool>,
}
impl PositionStore for CrashOnce {
    fn kept_in_force(
        &self,
        destination: &str,
        log: &kyubi_core::LogId,
    ) -> Result<Option<KeptInForce>, kyubi_core::AdapterError> {
        self.inner.kept_in_force(destination, log)
    }
    fn keep_in_force(
        &self,
        destination: &str,
        log: &kyubi_core::LogId,
        kept: &KeptInForce,
    ) -> Result<(), kyubi_core::AdapterError> {
        self.inner.keep_in_force(destination, log, kept)
    }
    fn load(
        &self,
        destination: &str,
        log: &kyubi_core::LogId,
    ) -> Result<Option<SeqId>, kyubi_core::AdapterError> {
        self.inner.load(destination, log)
    }
    fn save(
        &self,
        destination: &str,
        log: &kyubi_core::LogId,
        through: SeqId,
    ) -> Result<(), kyubi_core::AdapterError> {
        let mut crashed = self.crashed.lock().unwrap();
        if through.get() == self.at && !*crashed {
            *crashed = true;
            return Err("power lost before the position moved".into());
        }
        self.inner.save(destination, log, through)
    }
}
/// Position store on a slow disk: each save takes `pause`, and `saving` is set meanwhile.
struct SlowDisk {
    inner: FilePositions,
    pause: Duration,
    saving: std::sync::atomic::AtomicBool,
}
impl SlowDisk {
    // Tokio suspends automatic clock advancement while a blocking worker is running.
    // Advance only during the injected disk delay, leaving the package's real I/O live.
    async fn simulate_latency<T>(&self, operation: impl Future<Output = T>) -> T {
        if !advances() {
            return operation.await;
        }
        let driver = async {
            loop {
                if self.saving.load(std::sync::atomic::Ordering::SeqCst) {
                    let step = Duration::from_millis(5);
                    // Tokio rounds timer deadlines up to the next millisecond.
                    let tick = tokio::time::sleep(step - Duration::from_millis(1));
                    timed(async { tokio::time::advance(step).await }).await;
                    tick.await;
                } else {
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
            }
        };
        tokio::select! {
            result = operation => result,
            () = driver => unreachable!(),
        }
    }
}
impl PositionStore for SlowDisk {
    fn kept_in_force(
        &self,
        destination: &str,
        log: &kyubi_core::LogId,
    ) -> Result<Option<KeptInForce>, kyubi_core::AdapterError> {
        self.inner.kept_in_force(destination, log)
    }
    fn keep_in_force(
        &self,
        destination: &str,
        log: &kyubi_core::LogId,
        kept: &KeptInForce,
    ) -> Result<(), kyubi_core::AdapterError> {
        self.inner.keep_in_force(destination, log, kept)
    }
    fn load(
        &self,
        destination: &str,
        log: &kyubi_core::LogId,
    ) -> Result<Option<SeqId>, kyubi_core::AdapterError> {
        self.inner.load(destination, log)
    }
    fn save(
        &self,
        destination: &str,
        log: &kyubi_core::LogId,
        through: SeqId,
    ) -> Result<(), kyubi_core::AdapterError> {
        use std::sync::atomic::Ordering;
        self.saving.store(true, Ordering::SeqCst);
        tokio::runtime::Handle::current().block_on(async { tokio::time::sleep(self.pause).await });
        let saved = self.inner.save(destination, log, through);
        self.saving.store(false, Ordering::SeqCst);
        saved
    }
}

/// Slow disk: a bookmark save that takes long holds no async worker (other work runs
/// meanwhile), the position moves only once the save is on disk, and a turn cut off during
/// its save leaves the save to finish first on the next turn: nothing resent, never backwards.
pub async fn slow_disk<F: Fixture + 'static>(fixture: Arc<F>) {
    use std::sync::atomic::{AtomicU32, Ordering};
    let directory = tempfile::tempdir().unwrap();
    let records = 4;
    let wal = sealed(&directory.path().join("log"), "slow-disk", records).await;
    let mut log = wal.reader();
    let disk = Arc::new(SlowDisk {
        inner: FilePositions::new(directory.path().join("positions")),
        pause: Duration::from_secs(2),
        saving: false.into(),
    });
    let mut sink = sink(fixture.clone(), "slow-disk", disk.clone());
    let mut session = fixture.open(log.log()).await.unwrap();
    let before = fixture.confirmed().len();
    let ticks = AtomicU32::new(0);
    let exercise = async {
        let ticker = async {
            loop {
                tokio::time::sleep(Duration::from_millis(5)).await;
                if disk.saving.load(Ordering::SeqCst) {
                    ticks.fetch_add(1, Ordering::SeqCst);
                }
            }
        };
        // Cut the turn off while its save is still on the disk.
        let cut = Duration::from_millis(1500);
        let turned = tokio::select! {
            turned = tokio::time::timeout(cut, sink.turn(&mut log, &mut *session)) => turned,
            () = ticker => unreachable!(),
        };
        assert!(turned.is_err(), "the save outlasts the cut");
        assert!(disk.saving.load(Ordering::SeqCst), "cut during the save");
        let ticked = ticks.load(Ordering::SeqCst);
        assert!(
            ticked >= 20,
            "other work ran during the save: {ticked} ticks"
        );
        assert_eq!(sink.position(), None, "the position waits for the save");
        let confirmed = fixture.confirmed()[before..].to_vec();
        assert!(
            !confirmed.is_empty(),
            "the batch was confirmed before the save"
        );
        // The next turn finishes that save first, then goes on from it.
        drive(&mut sink, &mut log, &mut *session).await.unwrap();
        assert_eq!(sink.position().map(SeqId::get), Some(records));
        let sent = fixture.confirmed();
        assert!(
            sent[before..].iter().map(|s| s.get()).eq(1..=records),
            "each record once, in order: {:?}",
            &sent[before..]
        );
        assert_eq!(
            disk.load("slow-disk", log.log()).unwrap().map(SeqId::get),
            Some(records)
        );
        let _ = session.close().await;
    };
    disk.simulate_latency(exercise).await;
    drop(log);
    wal.close().await.unwrap();
}
async fn sealed(path: &Path, name: &str, count: u64) -> WalWriter<Sealing> {
    let log = kyubi_core::LogId::raw(kyubi_core::EdgeId::new(name).unwrap());
    let mut wal = WalWriter::<Sealing>::open(config_for(path, log, LogMode::Sealing))
        .await
        .unwrap();
    let numbers: Vec<u64> = (1..=count).collect();
    for chunk in numbers.chunks(500) {
        wal.append(chunk.iter().copied().map(record).collect())
            .await
            .unwrap();
    }
    wal
}
fn aside_policy(
    refusals_in_row: u32,
    store_bytes: u64,
) -> kyubi_adapter_contract::adapter_sink::SetAsidePolicy {
    kyubi_adapter_contract::adapter_sink::SetAsidePolicy {
        refusals_in_row: refusals_in_row.try_into().unwrap(),
        store_bytes: store_bytes.try_into().unwrap(),
    }
}
fn refusing_sink<F: Fixture + 'static>(
    factory: Arc<RefusingFactory<F>>,
    positions: Arc<dyn PositionStore>,
    store: Arc<FilePositions>,
    policy: kyubi_adapter_contract::adapter_sink::SetAsidePolicy,
    alarms: &RecordingAlarms,
) -> ProcessSink {
    let delivery = factory.fixture.policy();
    ProcessSink::new("refusing".into(), delivery, host(), factory, positions)
        .unwrap()
        .setting_aside(store, policy)
        .alarmed(Arc::new(alarms.clone()))
}
/// Drive turns until the head, a stop, or a failure; return the last result.
async fn drive(
    sink: &mut ProcessSink,
    log: &mut dyn kyubi_core::LogReplay,
    session: &mut dyn Delivery,
) -> Result<(), Error> {
    while sink.turn(log, session).await? {}
    Ok(())
}

/// A package that declares itself ordered keeps an exact copy of the chain, so it can never
/// skip a record: the first refusal stops it with one alarm naming the record and the cause,
/// nothing after it is sent, and once it is accepted delivery continues exactly from it.
async fn ordered_refusal<F: Fixture + 'static>(fixture: Arc<F>) {
    use kyubi_adapter_contract::adapter_sink::SetAsideStore;
    const RECORDS: u64 = 1_000;
    const REFUSED: u64 = 500;
    let directory = tempfile::tempdir().unwrap();
    let store = Arc::new(FilePositions::new(
        directory.path().join("ordered-positions"),
    ));
    let before = fixture.confirmed().len();
    let wal = sealed(
        &directory.path().join("ordered"),
        "refusal-ordered",
        RECORDS,
    )
    .await;
    let mut log = wal.reader();
    let factory = RefusingFactory::new(fixture.clone(), |seq| seq == REFUSED);
    let alarms = RecordingAlarms::default();
    // The set-aside setting allows skipping; an ordered destination ignores it and stops.
    let sink = |alarms: &RecordingAlarms| {
        refusing_sink(
            factory.clone(),
            store.clone(),
            store.clone(),
            aside_policy(5, 64 << 20),
            alarms,
        )
    };
    let mut ordered = sink(&alarms);
    let mut session = factory.open(log.log()).await.unwrap();
    assert!(matches!(
        drive(&mut ordered, &mut log, &mut *session).await,
        Err(Error::Stopped(_))
    ));
    assert!(matches!(
        ordered.turn(&mut log, &mut *session).await,
        Err(Error::Stopped(_))
    ));
    let _ = session.close().await;
    drop(session);
    drop(ordered);
    assert_eq!(
        store.load("refusing", log.log()).unwrap().map(SeqId::get),
        Some(REFUSED - 1)
    );
    let sent = |fixture: &F| -> Vec<u64> {
        fixture.confirmed()[before..]
            .iter()
            .map(|s| s.get())
            .collect()
    };
    assert_eq!(
        sent(&fixture),
        (1..REFUSED).collect::<Vec<_>>(),
        "nothing after the refused record is sent"
    );
    let summary = store.summary("refusing", log.log()).unwrap();
    assert_eq!(
        summary.count, 0,
        "an ordered destination sets nothing aside"
    );
    assert!(summary.stopped.is_some());
    // After a restart it still waits for a person: no delivery, no second alarm.
    let mut restarted = sink(&alarms);
    let mut session = factory.open(log.log()).await.unwrap();
    assert!(matches!(
        restarted.turn(&mut log, &mut *session).await,
        Err(Error::Stopped(_))
    ));
    let _ = session.close().await;
    drop(session);
    drop(restarted);
    let raised = alarms.alarms();
    assert_eq!(raised.len(), 1, "one alarm");
    assert!(matches!(
        &raised[0].location,
        kyubi_core::AlarmSite::Record(at) if at.seq.get() == REFUSED
    ));
    assert!(matches!(
        &raised[0].kind,
        kyubi_core::AlarmKind::DeliveryStopped { destination, reason }
            if destination == "refusing"
                && reason.contains(&format!("record {REFUSED}"))
                && reason.contains("far side never accepts this record")
    ));
    // A person fixed the cause and resumes: delivery continues exactly from the refused record.
    factory.refuse(|_| false);
    let report = crate::resend(&*factory, &*store, "refusing", log.log())
        .await
        .unwrap();
    assert_eq!((report.delivered, report.resumed), (0, true));
    let mut resumed = sink(&alarms);
    let mut session = factory.open(log.log()).await.unwrap();
    drive(&mut resumed, &mut log, &mut *session).await.unwrap();
    session.close().await.unwrap();
    drop(session);
    assert_eq!(resumed.position().map(SeqId::get), Some(RECORDS));
    assert_eq!(
        sent(&fixture),
        (1..=RECORDS).collect::<Vec<_>>(),
        "nothing lost, doubled or reordered"
    );
    assert_eq!(alarms.alarms().len(), 1);
    drop(log);
    wal.close().await.unwrap();
}

/// Records the far side never accepts: set aside, counted, limited, resent. Every package
/// runs this unchanged against its own real session; only the far side's answer is chosen.
pub async fn refusals<F: Fixture + 'static>(fixture: Arc<F>) {
    use kyubi_adapter_contract::adapter_sink::SetAsideStore;
    if fixture.policy().ordered {
        return ordered_refusal(fixture).await;
    }
    let directory = tempfile::tempdir().unwrap();
    let store_at = |name: &str| Arc::new(FilePositions::new(directory.path().join(name)));
    let skipped_before = fixture.confirmed().len();

    // Load: the profile's records, every 100th refused; the rest arrive in order, counts match.
    let records = LoadCases::shipped().refusals.records;
    let refused = records / REFUSED_EVERY;
    let wal = sealed(&directory.path().join("load"), "refusal-load", records).await;
    let mut log = wal.reader();
    let factory = RefusingFactory::new(fixture.clone(), |seq| seq % REFUSED_EVERY == 0);
    let store = store_at("load-positions");
    let alarms = RecordingAlarms::default();
    let mut load = refusing_sink(
        factory.clone(),
        store.clone(),
        store.clone(),
        aside_policy(2, 64 << 20),
        &alarms,
    );
    let mut session = factory.open(log.log()).await.unwrap();
    drive(&mut load, &mut log, &mut *session).await.unwrap();
    session.close().await.unwrap();
    drop(session);
    assert_eq!(load.position().unwrap().get(), records);
    let arrived: Vec<u64> = fixture.confirmed()[skipped_before..]
        .iter()
        .map(|s| s.get())
        .collect();
    assert_eq!(
        arrived,
        (1..=records)
            .filter(|n| n % REFUSED_EVERY != 0)
            .collect::<Vec<_>>(),
        "every accepted record arrives once, in order"
    );
    let aside = store.list("refusing", log.log()).unwrap();
    assert_eq!(
        aside.iter().map(|r| r.seq.get()).collect::<Vec<_>>(),
        (1..=refused).map(|n| n * REFUSED_EVERY).collect::<Vec<_>>()
    );
    let summary = store.summary("refusing", log.log()).unwrap();
    assert_eq!(summary.count, refused);
    assert_eq!(
        summary.first_cause.as_deref(),
        Some("far side never accepts this record")
    );
    assert!(summary.stopped.is_none() && alarms.alarms().is_empty());
    // A person fixed the cause: the set-aside records are resent and leave the store.
    factory.refuse(|_| false);
    let report = crate::resend(&*factory, &*store, "refusing", log.log())
        .await
        .unwrap();
    assert_eq!(
        (report.delivered, report.refused, report.resumed),
        (refused, 0, true)
    );
    assert_eq!(store.summary("refusing", log.log()).unwrap().count, 0);
    drop(log);
    wal.close().await.unwrap();

    // Far side refuses everything: stop at the limit, one alarm, position does not move.
    let wal = sealed(&directory.path().join("all"), "refusal-all", 20).await;
    let mut log = wal.reader();
    let factory = RefusingFactory::new(fixture.clone(), |_| true);
    let store = store_at("all-positions");
    let alarms = RecordingAlarms::default();
    let mut all = refusing_sink(
        factory.clone(),
        store.clone(),
        store.clone(),
        aside_policy(3, 64 << 20),
        &alarms,
    );
    let mut session = factory.open(log.log()).await.unwrap();
    assert!(matches!(
        drive(&mut all, &mut log, &mut *session).await,
        Err(Error::Stopped(_))
    ));
    let stopped_at = all.position();
    assert_eq!(
        stopped_at.map(SeqId::get),
        Some(2),
        "two set aside, the third stops"
    );
    assert!(matches!(
        all.turn(&mut log, &mut *session).await,
        Err(Error::Stopped(_))
    ));
    // Nothing reached the far side; a package may refuse to close an unused session.
    let _ = session.close().await;
    drop(session);
    drop(all);
    // After a restart it still waits for a person: no delivery, no second alarm.
    let mut restarted = refusing_sink(
        factory.clone(),
        store.clone(),
        store.clone(),
        aside_policy(3, 64 << 20),
        &alarms,
    );
    let mut session = factory.open(log.log()).await.unwrap();
    assert!(matches!(
        restarted.turn(&mut log, &mut *session).await,
        Err(Error::Stopped(_))
    ));
    // Nothing reached the far side; a package may refuse to close an unused session.
    let _ = session.close().await;
    drop(session);
    assert_eq!(store.load("refusing", log.log()).unwrap(), stopped_at);
    assert_eq!(alarms.alarms().len(), 1, "one alarm");
    assert!(matches!(
        &alarms.alarms()[0].kind,
        kyubi_core::AlarmKind::DeliveryStopped { destination, .. } if destination == "refusing"
    ));
    let summary = store.summary("refusing", log.log()).unwrap();
    assert_eq!(summary.count, 2, "nothing is deleted");
    assert!(summary.stopped.is_some());
    // A setting of 1 stops on the first refusal: nothing set aside, position unmoved.
    let first = store_at("first-positions");
    let alarms_first = RecordingAlarms::default();
    let mut once = refusing_sink(
        factory.clone(),
        first.clone(),
        first.clone(),
        aside_policy(1, 64 << 20),
        &alarms_first,
    );
    let mut session = factory.open(log.log()).await.unwrap();
    assert!(matches!(
        drive(&mut once, &mut log, &mut *session).await,
        Err(Error::Stopped(_))
    ));
    // Nothing reached the far side; a package may refuse to close an unused session.
    let _ = session.close().await;
    drop(session);
    assert_eq!(once.position(), None);
    assert_eq!(first.summary("refusing", log.log()).unwrap().count, 0);
    assert_eq!(alarms_first.alarms().len(), 1);
    // Cause fixed: resend clears the store and the stop; delivery continues to the head.
    factory.refuse(|_| false);
    let report = crate::resend(&*factory, &*store, "refusing", log.log())
        .await
        .unwrap();
    assert_eq!((report.delivered, report.resumed), (2, true));
    let mut resumed = refusing_sink(
        factory.clone(),
        store.clone(),
        store.clone(),
        aside_policy(3, 64 << 20),
        &alarms,
    );
    let mut session = factory.open(log.log()).await.unwrap();
    drive(&mut resumed, &mut log, &mut *session).await.unwrap();
    session.close().await.unwrap();
    drop(session);
    assert_eq!(resumed.position().map(SeqId::get), Some(20));
    assert_eq!(
        store.summary("refusing", log.log()).unwrap(),
        Default::default()
    );
    drop(log);
    wal.close().await.unwrap();

    // Far side down (not refusing): nothing confirmed, nothing set aside, retried as before.
    let wal = sealed(&directory.path().join("down"), "refusal-down", 4).await;
    let mut log = wal.reader();
    let factory = RefusingFactory::new(fixture.clone(), |_| false);
    let store = store_at("down-positions");
    let alarms = RecordingAlarms::default();
    let mut down = refusing_sink(
        factory.clone(),
        store.clone(),
        store.clone(),
        aside_policy(1, 64 << 20),
        &alarms,
    );
    let mut session = factory.open(log.log()).await.unwrap();
    fixture.available(false);
    for _ in 0..3 {
        let attempt = timed(tokio::time::timeout(
            Duration::from_millis(40),
            down.turn(&mut log, &mut *session),
        ))
        .await;
        assert!(!matches!(attempt, Ok(Ok(_))));
    }
    fixture.available(true);
    let _ = session.close().await;
    drop(session);
    assert_eq!(
        store.summary("refusing", log.log()).unwrap(),
        Default::default()
    );
    assert!(down.stopped().is_none() && alarms.alarms().is_empty());
    let mut session = factory.open(log.log()).await.unwrap();
    let mut down = refusing_sink(
        factory.clone(),
        store.clone(),
        store.clone(),
        aside_policy(1, 64 << 20),
        &alarms,
    );
    drive(&mut down, &mut log, &mut *session).await.unwrap();
    session.close().await.unwrap();
    drop(session);
    assert_eq!(down.position().map(SeqId::get), Some(4));
    drop(log);
    wal.close().await.unwrap();

    // Killed between "set aside" and "position moved": nothing lost, nothing set aside twice.
    let before = fixture.confirmed().len();
    let wal = sealed(&directory.path().join("kill"), "refusal-kill", 10).await;
    let mut log = wal.reader();
    let factory = RefusingFactory::new(fixture.clone(), |seq| seq == 5);
    let store = store_at("kill-positions");
    let crashing: Arc<dyn PositionStore> = Arc::new(CrashOnce {
        inner: FilePositions::new(directory.path().join("kill-positions")),
        at: 5,
        crashed: Mutex::new(false),
    });
    let alarms = RecordingAlarms::default();
    let mut killed = refusing_sink(
        factory.clone(),
        crashing.clone(),
        store.clone(),
        aside_policy(5, 64 << 20),
        &alarms,
    );
    let mut session = factory.open(log.log()).await.unwrap();
    assert!(drive(&mut killed, &mut log, &mut *session).await.is_err());
    let _ = session.close().await;
    drop(session);
    drop(killed);
    assert_eq!(
        store.load("refusing", log.log()).unwrap().map(SeqId::get),
        Some(4)
    );
    let mut restarted = refusing_sink(
        factory.clone(),
        crashing,
        store.clone(),
        aside_policy(5, 64 << 20),
        &alarms,
    );
    let mut session = factory.open(log.log()).await.unwrap();
    drive(&mut restarted, &mut log, &mut *session)
        .await
        .unwrap();
    session.close().await.unwrap();
    drop(session);
    assert_eq!(restarted.position().map(SeqId::get), Some(10));
    let aside = store.list("refusing", log.log()).unwrap();
    assert_eq!(
        aside.iter().map(|r| r.seq.get()).collect::<Vec<_>>(),
        vec![5]
    );
    let mut arrived: Vec<u64> = fixture.confirmed()[before..]
        .iter()
        .map(|s| s.get())
        .collect();
    arrived.dedup();
    assert_eq!(arrived, vec![1, 2, 3, 4, 6, 7, 8, 9, 10], "no record lost");
    drop(log);
    wal.close().await.unwrap();

    // A month of refusals: the store has a size limit; when full, stop and alarm.
    let wal = sealed(&directory.path().join("full"), "refusal-full", 10).await;
    let mut log = wal.reader();
    let factory = RefusingFactory::new(fixture.clone(), |_| true);
    let store = store_at("full-positions");
    let alarms = RecordingAlarms::default();
    // Room for exactly two sealed records of this size.
    let probe = store_at("probe");
    let probe_log = wal.reader();
    let envelope = {
        use futures_util::StreamExt;
        kyubi_core::LogReplay::replay(&probe_log, SeqId::FIRST)
            .next()
            .await
            .unwrap()
            .unwrap()
    };
    probe
        .put(
            "probe",
            log.log(),
            &kyubi_adapter_contract::adapter_sink::SetAsideRecord {
                seq: envelope.id(),
                envelope: envelope.to_wire(),
                cause: "far side never accepts this record".into(),
            },
            u64::MAX.try_into().unwrap(),
        )
        .unwrap();
    let one = probe.set_aside_bytes("probe", log.log());
    let mut full = refusing_sink(
        factory.clone(),
        store.clone(),
        store.clone(),
        aside_policy(1000, one * 2 + one / 2),
        &alarms,
    );
    let mut session = factory.open(log.log()).await.unwrap();
    assert!(matches!(
        drive(&mut full, &mut log, &mut *session).await,
        Err(Error::Stopped(reason)) if reason.contains("full")
    ));
    let _ = session.close().await;
    drop(session);
    assert_eq!(full.position().map(SeqId::get), Some(2));
    assert_eq!(store.summary("refusing", log.log()).unwrap().count, 2);
    assert_eq!(alarms.alarms().len(), 1);
    drop(probe_log);
    drop(log);
    wal.close().await.unwrap();
}
/// Stop with a backlog the destination took but did not confirm, start again while
/// newer readings arrive, and check what the far side received across both runs.
async fn restart_with_backlog<F: Fixture + 'static>(
    fixture: &Arc<F>,
    wal: &mut WalWriter<Sealing>,
    positions: &Arc<dyn PositionStore>,
) {
    let mut log = wal.reader();
    let before = positions.load("first", log.log()).unwrap().unwrap().get();
    wal.append((before + 1..=before + 6).map(record).collect())
        .await
        .unwrap();
    let mut stopping = sink(fixture.clone(), "first", positions.clone());
    let mut session = fixture.open(log.log()).await.unwrap();
    fixture.available(false);
    let _ = timed(tokio::time::timeout(
        Duration::from_millis(200),
        stopping.turn(&mut log, &mut *session),
    ))
    .await;
    // Stopped with readings still to send: no clean close, nothing more confirmed.
    drop(session);
    drop(stopping);
    assert_eq!(
        positions.load("first", log.log()).unwrap().unwrap().get(),
        before
    );
    fixture.available(true);
    wal.append(vec![record(before + 7), record(before + 8)])
        .await
        .unwrap();
    let head = before + 8;
    let mut started = sink(fixture.clone(), "first", positions.clone());
    let mut session = fixture.open(log.log()).await.unwrap();
    while started.position().map_or(0, SeqId::get) < head {
        assert!(started.turn(&mut log, &mut *session).await.unwrap());
    }
    session.close().await.unwrap();
    let expected: Vec<u64> = (1..=head).collect();
    match fixture.received() {
        Some(received) => forward_only(&received, &expected).unwrap(),
        None => {
            let confirmed: std::collections::BTreeSet<u64> =
                fixture.confirmed().iter().map(|s| s.get()).collect();
            assert!(expected.iter().all(|s| confirmed.contains(s)));
        }
    }
}
/// Inspect fixture-owned state, never real application state or user credentials.
pub fn assert_private(directory: &Path) {
    for entry in std::fs::read_dir(directory).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_dir() {
            assert_private(&entry.path());
        } else {
            let path = entry.path();
            match std::fs::read(&path) {
                Ok(bytes) => assert!(
                    !String::from_utf8_lossy(&bytes).contains("PRIVATE-CREDENTIAL-CANARY"),
                    "credential in {}",
                    path.display()
                ),
                // Windows locks a whole file for a live writer (ERROR_LOCK_VIOLATION).
                // A held lock file is empty, so it cannot hold a credential; a locked
                // file with content still fails, so nothing can hide behind a lock.
                Err(error) if error.raw_os_error() == Some(33) => assert_eq!(
                    entry.metadata().unwrap().len(),
                    0,
                    "locked file with content in {}",
                    path.display()
                ),
                Err(error) => panic!("cannot read {}: {error}", path.display()),
            }
        }
    }
}

/// Shared confirmed/unsure/remap/restart/replay scenario. Callers independently
/// inspect destination-owned rows after this acknowledged installed delivery.
pub async fn context_contract(
    factory: &dyn DeliveryFactory,
    policy: &DeliveryPolicy,
) -> Vec<Envelope> {
    let log = kyubi_core::LogId::raw(kyubi_core::EdgeId::new("context-contract").unwrap());
    let mut chain = kyubi_core::Chain::new(log.clone());
    let rows: Vec<_> = kyubi_context_contract::testing::evidence()
        .into_iter()
        .map(|e| chain.append(e.record().clone()).unwrap())
        .collect();
    for _ in 0..2 {
        let mut session = factory.open(&log).await.unwrap();
        for chunk in rows.chunks(policy.batch_records.get()) {
            assert_eq!(
                session
                    .deliver(chunk.iter().map(Envelope::to_wire).collect())
                    .await
                    .unwrap(),
                chunk.last().unwrap().id()
            );
        }
        session.close().await.unwrap();
        drop(session);
    }
    rows
}

#[cfg(test)]
mod order_rule {
    use super::{Received, forward_only};
    fn at(key: &str, sequence: u64, evidence: &str) -> Received {
        Received {
            key: key.into(),
            sequence,
            evidence: evidence.into(),
        }
    }
    #[test]
    fn a_newer_record_ahead_of_an_older_one_is_refused() {
        let seen = [at("t", 1, "a"), at("t", 3, "c"), at("t", 2, "b")];
        assert_eq!(
            forward_only(&seen, &[1, 2, 3]).unwrap_err(),
            "t sequence 2 arrived after 3"
        );
    }
    #[test]
    fn an_identical_repeat_is_allowed_and_a_changed_one_is_not() {
        let repeat = [at("t", 1, "a"), at("t", 2, "b"), at("t", 1, "a")];
        assert!(forward_only(&repeat, &[1, 2]).is_ok());
        let changed = [at("t", 1, "a"), at("t", 1, "x")];
        assert!(
            forward_only(&changed, &[1])
                .unwrap_err()
                .contains("changed")
        );
    }
    #[test]
    fn keys_are_independent_and_a_missing_record_is_named() {
        let seen = [at("a", 2, "b"), at("b", 1, "a")];
        assert!(forward_only(&seen, &[1, 2]).is_ok());
        assert_eq!(
            forward_only(&seen, &[1, 2, 3]).unwrap_err(),
            "sequence 3 never arrived"
        );
    }
}

#[cfg(test)]
mod load_profile_tests {
    use super::*;

    #[test]
    fn affected_and_nightly_differ_only_in_their_sizes() {
        let profiles = LoadProfiles::shipped();
        let affected = profiles.select(None).unwrap();
        let nightly = profiles.select(Some("nightly")).unwrap();
        assert_eq!(profiles.default, "affected");
        assert_eq!(affected.shipped_batch.records, 10_000);
        assert_eq!(nightly.shipped_batch.records, 100_000);
        assert_eq!(
            affected.shipped_batch.seconds,
            nightly.shipped_batch.seconds
        );
        assert_eq!(affected.small_batch.records, 1_000);
        assert_eq!(nightly.small_batch.records, 4_000);
        assert_eq!(affected.small_batch.seconds, nightly.small_batch.seconds);
        assert_eq!(affected.refusals.records, 2_000);
        assert_eq!(nightly.refusals.records, 10_000);
    }

    #[test]
    fn an_unknown_or_hostile_profile_name_is_refused() {
        let profiles = LoadProfiles::shipped();
        for name in [
            "",
            "NIGHTLY",
            "../nightly",
            "nightly; rm -rf /",
            "x".repeat(1 << 16).as_str(),
        ] {
            let refused = profiles.select(Some(name)).unwrap_err();
            assert!(refused.contains("unknown load profile"), "{refused}");
        }
    }

    #[test]
    fn a_refusal_load_that_is_not_whole_hundreds_is_refused() {
        let mut profiles = LoadProfiles::shipped();
        for records in [0, 150, 10_001] {
            let mut cases = profiles.select(None).unwrap();
            cases.refusals.records = records;
            profiles.profiles.insert("odd".into(), cases);
            assert!(profiles.select(Some("odd")).is_err(), "{records}");
        }
    }
}

#[cfg(test)]
mod clock_tests {
    use super::*;

    #[tokio::test]
    async fn a_blocking_save_uses_the_same_clock_as_its_caller() {
        let directory = tempfile::tempdir().unwrap();
        let disk = Arc::new(SlowDisk {
            inner: FilePositions::new(directory.path().join("positions")),
            pause: Duration::from_secs(2),
            saving: false.into(),
        });
        let worker = disk.clone();
        let start = std::time::Instant::now();
        ContractClock::Advanced
            .run(disk.simulate_latency(async {
                let mut save = tokio::task::spawn_blocking(move || {
                    worker.save(
                        "destination",
                        &kyubi_core::testing::sample_log(),
                        SeqId::FIRST,
                    )
                });
                assert!(
                    tokio::time::timeout(Duration::from_secs(1), &mut save)
                        .await
                        .is_err()
                );
                assert!(disk.saving.load(std::sync::atomic::Ordering::SeqCst));
                save.await.unwrap().unwrap();
            }))
            .await;
        assert!(start.elapsed() < disk.pause);
        assert_eq!(
            disk.load("destination", &kyubi_core::testing::sample_log())
                .unwrap(),
            Some(SeqId::FIRST)
        );
    }
}

/// "Describe yourself" held to what the package really does (hole 49), run by every output
/// package's tests against its own (opened) backend: the manifest declares describe; the line
/// it really writes (`written`) is answered, alone. Then a second line for the same part, under
/// a field it never writes (`never`), is sent after it:
/// - a package that takes the contract's lines (`mapped` capability) writes its body through the
///   shared renderer (`kyubi_sql_sink::mapped::reshape`, the one renderer for those outputs),
///   where the last line for a part wins and the body holds the part once: it must answer
///   `never` (the field its body really holds) and must not answer `written` (overwritten);
/// - a package that does not take the lines still writes the part where it did: it must answer
///   `written` and must not answer `never`.
///
/// So a blanket "everything asked is mine" answer fails either way. Nothing is answered that was
/// not asked, and no field twice. Leaves the backend holding `written` and the never-written line.
///
/// # Panics
/// When the package claims more, or other, than it writes.
pub async fn describe_claims_only_what_is_written(
    manifest: &kyubi_adapter_contract::adapter::AdapterManifest,
    backend: &mut dyn Backend,
    written: kyubi_adapter_contract::adapter_sink::MappedLine,
    only: Vec<String>,
) {
    use kyubi_adapter_contract::adapter_sink::{Capability, MappedLine};
    let capabilities = &manifest
        .sink
        .as_ref()
        .expect("an output package declares a sink")
        .capabilities;
    assert!(
        capabilities.contains(&Capability::Describe),
        "an output package with a contract answers describe"
    );
    let takes_lines = capabilities.contains(&Capability::Mapped);
    let never = MappedLine {
        part: written.part.clone(),
        field: match written.field.split_once('.') {
            Some((container, _)) => format!("{container}.kyubi_never_written"),
            None => "kyubi_never_written".into(),
        },
        layout_column: false,
    };
    // The line it writes, alone: answered.
    backend.lines(vec![written.clone()]);
    let alone = backend
        .describe(only.clone())
        .await
        .expect("an open package answers describe");
    assert!(
        alone.iter().any(|f| f.name == written.field),
        "the line it writes is answered: {alone:?}"
    );
    // With a second line for the same part under a field it never wrote before.
    backend.lines(vec![written.clone(), never.clone()]);
    let got = backend
        .describe(only)
        .await
        .expect("an open package answers describe");
    let names: Vec<&str> = got.iter().map(|f| f.name.as_str()).collect();
    let (held, gone) = if takes_lines {
        // Reshaped by the lines: the last line for the part is where the body holds it.
        (&never.field, &written.field)
    } else {
        (&written.field, &never.field)
    };
    assert!(
        names.contains(&held.as_str()),
        "the field the body holds for the part (`{held}`) is answered (takes lines: \
         {takes_lines}): {names:?}"
    );
    assert!(
        !names.contains(&gone.as_str()),
        "a field the body does not hold for the part (`{gone}`) is not answered (takes lines: \
         {takes_lines}): {names:?}"
    );
    assert!(
        names
            .iter()
            .all(|n| *n == written.field || *n == never.field),
        "only asked lines are answered: {names:?}"
    );
    let mut unique = names.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), names.len(), "no field twice: {names:?}");
}
