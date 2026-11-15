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
    settings: kyubi_core::connection_setup::SetupDraft,
    credentials: kyubi_core::credentials::CredentialValues,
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
    let kyubi_core::adapter::EntryPoint::Native { arguments, .. } = &fixture.package.manifest.entry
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
        kyubi_core::adapter_source::DATA_DIRECTORY_ENV.into(),
        directory.into_os_string(),
    );
    crate::Host::new(
        crate::Configuration {
            package: fixture.package.clone(),
            process: kyubi_process::ProcessSpec {
                executable: fixture.artifact.clone(),
                arguments: arguments.iter().map(Into::into).collect(),
                environment,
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
    )
}
use kyubi_core::{
    Envelope, LogImport, LogStore, SeqId, Sink,
    adapter_sink::{DeliveryPolicy, PositionStore},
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
    policy: DeliveryPolicy,
    confirmed: Arc<Mutex<Vec<SeqId>>>,
}
/// Record only completed confirmations from a genuine child-process session.
pub struct RecordedDelivery {
    session: Box<dyn Delivery>,
    policy: DeliveryPolicy,
    confirmed: Arc<Mutex<Vec<SeqId>>>,
}
impl RecordedDelivery {
    /// Keep the real session intact; add test observations after its confirmation.
    pub fn new(
        session: Box<dyn Delivery>,
        policy: DeliveryPolicy,
        confirmed: Arc<Mutex<Vec<SeqId>>>,
    ) -> Self {
        Self {
            session,
            policy,
            confirmed,
        }
    }
}
#[async_trait]
impl Delivery for RecordedDelivery {
    async fn deliver(&mut self, envelopes: Vec<Vec<u8>>) -> Result<SeqId, Error> {
        let ids: Vec<_> = kyubi_core::adapter_sink::decode_batch(&envelopes, &self.policy)
            .map_err(|_| Error::Protocol)?
            .iter()
            .map(Envelope::id)
            .collect();
        let ack = self.session.deliver(envelopes).await?;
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
        Self {
            backend,
            policy,
            confirmed,
        }
    }
}
#[async_trait]
impl Delivery for BackendSession {
    async fn deliver(&mut self, envelopes: Vec<Vec<u8>>) -> Result<SeqId, Error> {
        let envelopes = kyubi_core::adapter_sink::decode_batch(&envelopes, &self.policy)
            .map_err(|_| Error::Protocol)?;
        let expected = envelopes.last().ok_or(Error::Protocol)?.id();
        let ids: Vec<_> = envelopes.iter().map(Envelope::id).collect();
        let ack = self.backend.deliver(envelopes).await?;
        if ack != expected {
            return Err(Error::Protocol);
        }
        self.confirmed.lock().unwrap().extend(ids);
        Ok(ack)
    }
    async fn maintain(&mut self) -> Result<(), Error> {
        self.backend.maintain().await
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
pub fn mappings() -> Vec<kyubi_core::adapter_sink::MappingRow> {
    let context = kyubi_core::context::ResolvedContext {
        path: kyubi_core::context::Path::Levels(vec![
            kyubi_core::context::Level {
                id: "owner".into(),
                segment: "company".into(),
            },
            kyubi_core::context::Level {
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
    vec![kyubi_core::adapter_sink::MappingRow {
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
    WalConfig::builder(
        path,
        sample_log(),
        mode,
        Arc::new(RecordingAlarms::default()),
    )
    .build()
    .unwrap()
}
fn sink<F: Fixture + 'static>(
    fixture: Arc<F>,
    destination: &str,
    positions: Arc<dyn PositionStore>,
) -> ProcessSink {
    ProcessSink::new(destination.into(), fixture.policy(), fixture, positions).unwrap()
}

/// Fault, restart, order, independent progress, concurrent ingestion and replica scenarios.
/// This function is called unchanged by each package and by the fake installed implementation.
pub async fn contract<F: Fixture + 'static>(
    fixture: Arc<F>,
    healthy: Arc<F>,
    replica_fixture: Arc<F>,
) {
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
    let pending = tokio::time::timeout(
        Duration::from_millis(40),
        blocked.turn(&mut log, &mut *session),
    )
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
    let _ = tokio::time::timeout(
        Duration::from_millis(200),
        stopping.turn(&mut log, &mut *session),
    )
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
            assert!(
                !String::from_utf8_lossy(&std::fs::read(entry.path()).unwrap())
                    .contains("PRIVATE-CREDENTIAL-CANARY")
            );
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
    let rows: Vec<_> = kyubi_core::testing::context::evidence()
        .into_iter()
        .map(|e| chain.append(e.record().clone()).unwrap())
        .collect();
    for _ in 0..2 {
        let mut session = factory.open(&log).await.unwrap();
        for chunk in rows.chunks(policy.batch_records.get()) {
            assert_eq!(
                session
                    .deliver(chunk.iter().map(Envelope::to_bytes).collect())
                    .await
                    .unwrap(),
                chunk.last().unwrap().id()
            );
        }
        session.close().await.unwrap();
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
