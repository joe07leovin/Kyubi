//! Step 8 wiring tests (ADR 0018): isolation from ingest, bounded shutdown,
//! offline publishes, disabled means nothing runs, independent faces, and
//! the start-up rename clears.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use kyubi_core::{
    AlarmSink, BatchRole, BrokerAddr, ChannelAddress, DeviceId, Isa95Path, Isa95Segment,
    KokonoeTransportError, LogReplay, LogStore, MonoNs, Payload, PublishToken, RawReading, Record,
    RunId, SeqId, TimestampMs,
};
use kyubi_mqtt::PositionLoad;
use kyubi_wal::{LogMode, Sealing, WalConfig, WalWriter};

use super::*;
use crate::kokonoe_config::PathPrefix;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Ok,
    FailConnect,
    FailPublish,
    Panic,
}

#[derive(Debug, Default)]
struct Wire {
    sent: Vec<(String, Vec<u8>, bool)>,
    acks: VecDeque<PublishToken>,
    will: Option<(String, Vec<u8>)>,
}

#[derive(Debug, Clone)]
struct Fake {
    wire: Arc<Mutex<Wire>>,
    mode: Mode,
    connected: bool,
    next: u64,
}

impl Fake {
    fn new(mode: Mode) -> Self {
        Self {
            wire: Arc::default(),
            mode,
            connected: false,
            next: 0,
        }
    }
    fn sent(&self) -> Vec<(String, Vec<u8>, bool)> {
        self.wire.lock().unwrap().sent.clone()
    }
    fn has(&self, f: impl Fn(&str, &[u8]) -> bool) -> bool {
        self.sent().iter().any(|(t, p, _)| f(t, p))
    }
}

#[async_trait]
impl KokonoeTransport for Fake {
    async fn connect(&mut self) -> Result<(), KokonoeTransportError> {
        tokio::task::yield_now().await;
        match self.mode {
            Mode::Panic => panic!("kokonoe face panic (test)"),
            Mode::FailConnect => Err(KokonoeTransportError::AllBrokersUnreachable),
            Mode::Ok | Mode::FailPublish => {
                self.connected = true;
                Ok(())
            }
        }
    }
    fn set_will(&mut self, topic: &str, payload: Vec<u8>) {
        self.wire.lock().unwrap().will = Some((topic.to_owned(), payload));
    }
    fn try_next_session(&mut self) -> Option<bool> {
        None
    }
    async fn disconnect(&mut self) -> Result<(), KokonoeTransportError> {
        self.connected = false;
        Ok(())
    }
    async fn publish(
        &mut self,
        topic: &str,
        payload: Vec<u8>,
        retain: bool,
    ) -> Result<PublishToken, KokonoeTransportError> {
        tokio::task::yield_now().await;
        if !self.connected || self.mode == Mode::FailPublish {
            return Err(KokonoeTransportError::NotConnected);
        }
        let token = PublishToken(self.next);
        self.next += 1;
        let mut w = self.wire.lock().unwrap();
        w.sent.push((topic.to_owned(), payload, retain));
        w.acks.push_back(token);
        Ok(token)
    }
    fn try_next_ack(&mut self) -> Option<PublishToken> {
        self.wire.lock().unwrap().acks.pop_front()
    }
    async fn next_ack(&mut self) -> Option<PublishToken> {
        let ack = self.try_next_ack();
        if ack.is_none() {
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        ack
    }
    fn session_present(&self) -> Option<bool> {
        Some(false)
    }
}

fn edge() -> EdgeId {
    EdgeId::new("e").unwrap()
}

fn raw_log() -> LogId {
    LogId::raw(edge())
}

fn quiet() -> Arc<dyn AlarmSink> {
    Arc::new(kyubi_core::testing::RecordingAlarms::new())
}

fn channel(tag: &str) -> SourceChannel {
    SourceChannel {
        device: DeviceId::new("plc").unwrap(),
        adapter: "fixture".into(),
        address: ChannelAddress::new(format!("ns=2;s={tag}")).unwrap(),
        encoding: PayloadEncoding::U8,
    }
}

fn mapping(c: &SourceChannel, equipment: &str, signal: &str) -> ChannelMapping {
    let s = |v: &str| Isa95Segment::new(v).unwrap();
    ChannelMapping {
        device: c.device.clone(),
        address: c.address.clone(),
        path: Some(Isa95Path::new(
            s("gis"),
            s("pbg"),
            s("salts"),
            s("u200"),
            s(equipment),
            s(signal),
        )),
        display_name: None,
        uom: None,
        uom_ucum: None,
        range: None,
        batch_role: BatchRole::None,
    }
}

fn reading(c: &SourceChannel, t: i64) -> Record {
    Record::RawPayload(RawReading {
        channel: c.clone(),
        payload: Payload::from(vec![u8::try_from(t % 200).unwrap()]),
        run: RunId::new(1),
        t_wall: TimestampMs::new(t),
        t_mono: MonoNs::new(u64::try_from(t).unwrap()),
        t_origin: Some(TimestampMs::new(t)),
        source_id: None,
        source_quality: None,
        late: None,
    })
}

async fn open_log(dir: &Path) -> WalWriter<Sealing> {
    let config = WalConfig::builder(dir, raw_log(), LogMode::Sealing, quiet())
        .build()
        .unwrap();
    WalWriter::<Sealing>::open(config).await.unwrap()
}

fn timing() -> FaceTiming {
    FaceTiming {
        retry: Duration::from_millis(20),
        clear_timeout: Duration::from_secs(2),
        shutdown_timeout: Duration::from_millis(500),
    }
}

fn config() -> PublisherConfig {
    PublisherConfig {
        window: 32,
        poll: Duration::from_millis(10),
        ack_timeout: Duration::from_secs(1),
    }
}

fn mapped_points() -> Vec<ChannelPoint> {
    let a = channel("A");
    points(std::slice::from_ref(&a), &[mapping(&a, "tk-201", "level")])
}

fn json_launch<T: KokonoeTransport + 'static>(t: T, dir: &Path, start: JsonStart) -> Launch {
    let map = json_map(&mapped_points(), Some(&Selection::default())).unwrap();
    let status = map.tree().status(&edge()).as_str().to_owned();
    json_face(
        t,
        KokonoeProjection::new(raw_log(), map, Some(MappingVersion::new(1))),
        status,
        PositionFile::new(dir.join("json.position")),
        raw_log(),
        config(),
        start,
        timing(),
        Default::default(),
    )
    .unwrap()
}

fn spb_launch<T: KokonoeTransport + 'static>(t: T, dir: &Path) -> Launch {
    let map = sparkplug_map(
        &mapped_points(),
        &Selection::default(),
        SparkplugId::new("g").unwrap(),
        SparkplugId::new("n").unwrap(),
    )
    .unwrap();
    sparkplug_face(
        t,
        SparkplugFace::new(raw_log(), map, Some(MappingVersion::new(1))),
        PositionFile::new(dir.join("sparkplug.position")),
        raw_log(),
        config(),
        timing(),
        Default::default(),
    )
    .unwrap()
}

fn prepared(faces: Vec<(&'static str, Launch)>) -> Prepared {
    Prepared {
        sizes: Arc::default(),
        faces,
        bound: bound(timing().shutdown_timeout),
    }
}

/// Waits (bounded) until `ready` holds; a condition, not a fixed sleep.
async fn until(what: &str, ready: impl Fn() -> bool) {
    let start = Instant::now();
    while !ready() {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "timed out waiting for {what}"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// Appends `n` single-record batches; returns each append's latency.
async fn append_timed(
    wal: &mut WalWriter<Sealing>,
    c: &SourceChannel,
    from: i64,
    n: i64,
) -> Vec<Duration> {
    let mut times = Vec::new();
    for t in from..from + n {
        let start = Instant::now();
        wal.append(vec![reading(c, t)]).await.unwrap();
        times.push(start.elapsed());
    }
    times
}

fn median(mut v: Vec<Duration>) -> Duration {
    v.sort();
    v[v.len() / 2]
}

fn head(wal: &WalWriter<Sealing>) -> Option<SeqId> {
    wal.head().map(|h| h.id())
}

/// Both production face launchers consume the same read port, with byte-identical
/// output from sealing and import storage. Only birth wall-clock time is fixed
/// by the transport fixture; the sealed source times and evidence are unchanged.
async fn publish_snapshot(
    reader: &dyn kyubi_core::LogReplaySource,
    last: SeqId,
) -> Vec<Vec<(String, Vec<u8>, bool)>> {
    let state = tempfile::tempdir().unwrap();
    let json = Fake::new(Mode::Ok);
    let spb = Fake::new(Mode::Ok);
    let tasks = KokonoeTasks::spawn(
        prepared(vec![
            (
                "json",
                json_launch(json.clone(), state.path(), JsonStart::default()),
            ),
            ("sparkplug", spb_launch(spb.clone(), state.path())),
        ]),
        reader,
    );
    until("both faces persist the snapshot", || {
        ["json.position", "sparkplug.position"].iter().all(|name| {
            matches!(PositionFile::new(state.path().join(name)).load(&raw_log()), PositionLoad::Restored(Some(p)) if p == last)
        })
    }).await;
    let reports = tasks.finish().await;
    assert_eq!(reports.len(), 2);
    for (_, report) in reports {
        let report = report.unwrap();
        assert!(report.drained && report.offline_acked);
        assert_eq!(report.position, Some(last));
    }
    vec![json.sent(), spb.sent()]
}

#[tokio::test]
async fn live_and_imported_replica_publish_identical_json_and_sparkplug_messages() {
    let source = tempfile::tempdir().unwrap();
    let replica = tempfile::tempdir().unwrap();
    let mut wal = open_log(source.path()).await;
    let envelopes = wal
        .append(vec![
            reading(&channel("A"), 1),
            reading(&channel("A"), 2),
            reading(&channel("A"), 3),
        ])
        .await
        .unwrap();
    wal.record_acked_head().await.unwrap();
    let policy = crate::settings::bootstrap();
    let imported = crate::replica::import(source.path(), replica.path(), policy, quiet())
        .await
        .unwrap();
    assert_eq!(imported.imported, envelopes.len());
    let repeated = crate::replica::import(source.path(), replica.path(), policy, quiet())
        .await
        .unwrap();
    assert_eq!(repeated.imported, 0);
    assert_eq!(repeated.already_present, envelopes.len());
    let reader = crate::replica::open(replica.path(), policy).unwrap();
    let last = envelopes.last().unwrap().id();
    let live_messages = publish_snapshot(&wal.reader(), last).await;
    let replica_messages = publish_snapshot(&reader, last).await;
    assert_eq!(live_messages, replica_messages);
    assert!(
        live_messages[0]
            .iter()
            .any(|(t, _, _)| t.ends_with("/state"))
    );
    assert!(
        live_messages[1]
            .iter()
            .any(|(t, _, _)| t.contains("/DDATA/"))
    );
    wal.close().await.unwrap();
}

#[tokio::test]
async fn replica_publish_and_import_stop_at_the_acknowledged_head() {
    use kyubi_core::LogImport as _;
    let source = tempfile::tempdir().unwrap();
    let replica = tempfile::tempdir().unwrap();
    let mut wal = open_log(source.path()).await;
    let first = wal.append(vec![reading(&channel("A"), 1)]).await.unwrap();
    wal.record_acked_head().await.unwrap();
    let acked = std::fs::read(source.path().join(kyubi_wal::names::ACKED_FILE)).unwrap();
    let tail = wal.append(vec![reading(&channel("A"), 99)]).await.unwrap();
    wal.close().await.unwrap();
    std::fs::write(source.path().join(kyubi_wal::names::ACKED_FILE), &acked).unwrap();
    let policy = crate::settings::bootstrap();
    assert_eq!(
        crate::replica::import(source.path(), replica.path(), policy, quiet())
            .await
            .unwrap()
            .imported,
        1
    );
    let mut imported = kyubi_wal::WalWriter::<kyubi_wal::Importing>::open(
        WalConfig::builder(replica.path(), raw_log(), LogMode::Import, quiet())
            .build()
            .unwrap(),
    )
    .await
    .unwrap();
    imported.import(tail).await.unwrap();
    imported.close().await.unwrap();
    std::fs::write(replica.path().join(kyubi_wal::names::ACKED_FILE), acked).unwrap();
    let reader = crate::replica::open(replica.path(), policy).unwrap();
    let messages = publish_snapshot(&reader, first[0].id()).await;
    assert_eq!(reader.head().unwrap().id(), first[0].id());
    let baseline_dir = tempfile::tempdir().unwrap();
    let mut baseline = open_log(baseline_dir.path()).await;
    baseline
        .append(vec![reading(&channel("A"), 1)])
        .await
        .unwrap();
    assert_eq!(
        messages,
        publish_snapshot(&baseline.reader(), first[0].id()).await
    );
    baseline.close().await.unwrap();
}

const NDEATH: &str = "spBv1.0/g/NDEATH/n";
const NBIRTH: &str = "spBv1.0/g/NBIRTH/n";
const STATUS: &str = "kokonoe-meta/e/_status";

#[tokio::test]
async fn replica_startup_refuses_missing_acked_and_damaged_segments_without_repair() {
    let source = tempfile::tempdir().unwrap();
    let mut wal = open_log(source.path()).await;
    wal.append(vec![reading(&channel("A"), 1)]).await.unwrap();
    wal.close().await.unwrap();
    let policy = crate::settings::bootstrap();
    for damage in ["missing ACKED", "tampered segment", "incomplete tail"] {
        let destination = tempfile::tempdir().unwrap();
        crate::replica::import(source.path(), destination.path(), policy, quiet())
            .await
            .unwrap();
        let acked = destination.path().join(kyubi_wal::names::ACKED_FILE);
        let segment = destination
            .path()
            .join(kyubi_wal::names::segment_file_name(SeqId::FIRST));
        match damage {
            "missing ACKED" => std::fs::remove_file(acked).unwrap(),
            "tampered segment" => {
                let mut bytes = std::fs::read(&segment).unwrap();
                *bytes.last_mut().unwrap() ^= 1;
                std::fs::write(&segment, bytes).unwrap();
            }
            _ => {
                use std::io::Write as _;
                std::fs::OpenOptions::new()
                    .append(true)
                    .open(&segment)
                    .unwrap()
                    .write_all(b"incomplete")
                    .unwrap();
            }
        }
        let snapshot = || -> std::collections::BTreeMap<_, _> {
            std::fs::read_dir(destination.path())
                .unwrap()
                .map(|entry| {
                    let path = entry.unwrap().path();
                    (path.clone(), std::fs::read(path).unwrap())
                })
                .collect()
        };
        let before = snapshot();
        assert!(
            crate::replica::open(destination.path(), policy).is_err(),
            "{damage}"
        );
        assert_eq!(before, snapshot(), "read-only startup repaired {damage}");
    }
}

#[tokio::test]
async fn local_replica_import_refuses_and_alarms_a_fork() {
    let destination = tempfile::tempdir().unwrap();
    let policy = crate::settings::bootstrap();
    let alarms = Arc::new(kyubi_core::testing::RecordingAlarms::new());
    for value in [1, 2] {
        let source = tempfile::tempdir().unwrap();
        let mut wal = open_log(source.path()).await;
        wal.append(vec![reading(&channel("A"), value)])
            .await
            .unwrap();
        wal.close().await.unwrap();
        let result =
            crate::replica::import(source.path(), destination.path(), policy, alarms.clone()).await;
        if value == 1 {
            assert_eq!(result.unwrap().imported, 1);
        } else {
            assert!(result.is_err());
            assert!(
                alarms
                    .alarms()
                    .iter()
                    .any(|a| matches!(a.kind, kyubi_core::AlarmKind::Fork { .. }))
            );
        }
    }
    assert_eq!(
        crate::replica::open(destination.path(), policy)
            .unwrap()
            .head()
            .unwrap()
            .id(),
        SeqId::FIRST
    );
}

/// Mandatory 1: a face that panics stops alone; ingest keeps its pace and
/// the other face keeps publishing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_kokonoe_face_panic_does_not_stop_or_slow_ingest() {
    let dir = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let mut wal = open_log(dir.path()).await;
    let a = channel("A");
    let baseline = median(append_timed(&mut wal, &a, 1, 50).await);

    let reader = crate::log_view::open(dir.path()).unwrap();
    let spb = Fake::new(Mode::Ok);
    let tasks = KokonoeTasks::spawn(
        prepared(vec![
            (
                "json",
                json_launch(Fake::new(Mode::Panic), state.path(), JsonStart::default()),
            ),
            ("sparkplug", spb_launch(spb.clone(), state.path())),
        ]),
        &reader,
    );
    let with_panic = append_timed(&mut wal, &a, 100, 200).await;
    let max = with_panic.iter().max().copied().unwrap();
    let med = median(with_panic);
    assert!(
        med <= baseline * 3 + Duration::from_millis(20),
        "median {med:?} vs {baseline:?}"
    );
    assert!(max < Duration::from_secs(1), "max append {max:?}");
    until("sparkplug birth", || spb.has(|t, _| t == NBIRTH)).await;

    let reports = tasks.finish().await;
    assert_eq!(
        reports[0],
        ("json", None),
        "the panicked face reports nothing"
    );
    let spb_report = reports[1].1.clone().unwrap();
    assert!(spb_report.drained);
    assert_eq!(spb_report.position, head(&wal));
    wal.close().await.unwrap();
}

/// Mandatory 2: a dead broker (nothing listening) and a hung one (accepts,
/// never answers) neither slow ingest nor hold shutdown past the bound.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hung_or_dead_broker_never_blocks_ingest_or_shutdown() {
    let dead = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let hung = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let hung_port = hung.local_addr().unwrap().port();
    tokio::spawn(async move {
        let mut held = Vec::new();
        while let Ok((s, _)) = hung.accept().await {
            held.push(s);
        }
    });
    let transport = |port: u16, id: &str| {
        MqttKokonoeTransportBuilder::new(id)
            .broker(BrokerAddr::new("127.0.0.1", port, false).unwrap())
            .connect_timeout(Duration::from_millis(200))
            .build()
            .unwrap()
    };
    let dir = tempfile::tempdir().unwrap();
    let mut wal = open_log(dir.path()).await;
    let a = channel("A");
    let baseline = median(append_timed(&mut wal, &a, 1, 30).await);
    let reader = crate::log_view::open(dir.path()).unwrap();
    for (json_port, spb_port) in [(hung_port, dead), (dead, hung_port)] {
        let state = tempfile::tempdir().unwrap();
        let tasks = KokonoeTasks::spawn(
            prepared(vec![
                (
                    "json",
                    json_launch(
                        transport(json_port, "j"),
                        state.path(),
                        JsonStart::default(),
                    ),
                ),
                (
                    "sparkplug",
                    spb_launch(transport(spb_port, "s"), state.path()),
                ),
            ]),
            &reader,
        );
        let times = append_timed(&mut wal, &a, 1_000, 100).await;
        let med = median(times.clone());
        assert!(
            med <= baseline * 3 + Duration::from_millis(20),
            "median {med:?} vs {baseline:?}"
        );
        assert!(times.iter().max().unwrap() < &Duration::from_secs(1));
        let start = Instant::now();
        let reports = tasks.finish().await;
        let took = start.elapsed();
        assert!(
            took <= bound(timing().shutdown_timeout) + Duration::from_millis(500),
            "shutdown took {took:?}"
        );
        for (name, r) in reports {
            let r = r.unwrap_or_else(|| panic!("{name} face abandoned or panicked"));
            assert!(!r.drained && !r.offline_acked, "{name}: {r:?}");
        }
    }
    wal.close().await.unwrap();
}

/// Mandatory 3: clean shutdown drains to the head, persists both
/// positions, and each face publishes its offline message: JSON a retained
/// `_status` offline, Sparkplug NDEATH (not retained) on its will topic.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn clean_shutdown_drains_persists_both_positions_and_publishes_both_offline_messages() {
    let dir = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let mut wal = open_log(dir.path()).await;
    let a = channel("A");
    append_timed(&mut wal, &a, 1, 20).await;
    let reader = crate::log_view::open(dir.path()).unwrap();
    let (json, spb) = (Fake::new(Mode::Ok), Fake::new(Mode::Ok));
    let tasks = KokonoeTasks::spawn(
        prepared(vec![
            (
                "json",
                json_launch(json.clone(), state.path(), JsonStart::default()),
            ),
            ("sparkplug", spb_launch(spb.clone(), state.path())),
        ]),
        &reader,
    );
    until("both births", || {
        json.has(|t, p| t == STATUS && p == status_online().as_slice())
            && spb.has(|t, _| t == NBIRTH)
    })
    .await;
    // Sealed just before shutdown: the drain must still publish them.
    append_timed(&mut wal, &a, 100, 50).await;
    wal.close().await.unwrap();
    let head = crate::log_view::open(dir.path())
        .unwrap()
        .durable_head()
        .unwrap()
        .map(|h| h.id());

    let reports = tasks.finish().await;
    for (name, r) in &reports {
        let r = r.as_ref().unwrap();
        assert!(r.drained && r.offline_acked, "{name}: {r:?}");
        assert_eq!(r.position, head, "{name}");
    }
    for file in ["json.position", "sparkplug.position"] {
        assert_eq!(
            PositionFile::new(state.path().join(file)).load(&raw_log()),
            PositionLoad::Restored(head),
            "{file}"
        );
    }
    let (topic, payload, retain) = json.sent().last().cloned().unwrap();
    assert_eq!((topic.as_str(), retain), (STATUS, true));
    assert_eq!(payload, kyubi_core::status_json(false).into_bytes());
    let (topic, _, retain) = spb.sent().last().cloned().unwrap();
    assert_eq!((topic.as_str(), retain), (NDEATH, false));
    assert_eq!(spb.wire.lock().unwrap().will.as_ref().unwrap().0, NDEATH);
}

fn status_online() -> Vec<u8> {
    kyubi_core::status_json(true).into_bytes()
}

/// Mandatory 4: no `[kokonoe]`, or `enabled = false`, gives no Kokonoe config,
/// so `run` prepares nothing and spawns no task.
#[tokio::test]
async fn kokonoe_disabled_means_no_kokonoe_task_and_no_behaviour_change() {
    let device = "";
    let without = Channels::parse_for_tests(&format!("[edge]\nid = \"e\"\n{device}"));
    assert!(without.kokonoe.is_none());
    let off = Channels::parse_for_tests(&format!(
        "[edge]\nid = \"e\"\n{device}[kokonoe]\nenabled = false\n[[kokonoe.broker]]\nhost = \"h\"\n"
    ));
    assert!(off.kokonoe.is_none());
    let dir = tempfile::tempdir().unwrap();
    let wal = open_log(dir.path()).await;
    let reader = crate::log_view::open(dir.path()).unwrap();
    let tasks = KokonoeTasks::spawn(prepared(Vec::new()), &reader);
    assert_eq!(tasks.len(), 0);
    assert!(tasks.finish().await.is_empty());
    wal.close().await.unwrap();
}

/// Mandatory 5: one face failing (never connects, or every publish fails)
/// does not stop the other from reaching the head.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_face_failing_does_not_stop_the_other() {
    let dir = tempfile::tempdir().unwrap();
    let mut wal = open_log(dir.path()).await;
    let a = channel("A");
    append_timed(&mut wal, &a, 1, 30).await;
    let reader = crate::log_view::open(dir.path()).unwrap();
    let head = head(&wal);
    for (json_mode, spb_mode) in [(Mode::FailConnect, Mode::Ok), (Mode::Ok, Mode::FailPublish)] {
        let state = tempfile::tempdir().unwrap();
        let (json, spb) = (Fake::new(json_mode), Fake::new(spb_mode));
        let tasks = KokonoeTasks::spawn(
            prepared(vec![
                (
                    "json",
                    json_launch(json.clone(), state.path(), JsonStart::default()),
                ),
                ("sparkplug", spb_launch(spb.clone(), state.path())),
            ]),
            &reader,
        );
        let healthy_is_json = json_mode == Mode::Ok;
        until("the healthy face to publish", || {
            if healthy_is_json {
                json.has(|t, _| t == STATUS)
            } else {
                spb.has(|t, _| t == NBIRTH)
            }
        })
        .await;
        let reports = tasks.finish().await;
        let (good, bad) = if healthy_is_json {
            (&reports[0], &reports[1])
        } else {
            (&reports[1], &reports[0])
        };
        let good = good.1.as_ref().unwrap();
        assert!(good.drained, "{good:?}");
        assert_eq!(good.position, head);
        let bad = bad.1.as_ref().unwrap();
        assert!(!bad.drained && bad.position.is_none(), "{bad:?}");
    }
    wal.close().await.unwrap();
}

#[test]
fn a_rename_plans_clears_of_the_vacated_topics_in_both_trees_only() {
    let (a, b) = (channel("A"), channel("B"));
    let configured = [a.clone(), b.clone()];
    let new = json_map(
        &points(
            &configured,
            &[
                mapping(&a, "tk-202", "level"),
                mapping(&b, "tk-201", "temp"),
            ],
        ),
        Some(&Selection::default()),
    )
    .unwrap();
    let old = vec![
        mapping(&a, "tk-201", "level"),
        mapping(&b, "tk-201", "temp"),
    ];
    let clears = plan_clears(&StoredVersion::At(1), Some(2), &new, &configured, |v| {
        assert_eq!(v, 1);
        Ok(old)
    });
    assert!(
        clears.contains(&"kokonoe/gis/pbg/salts/u200/tk-201/level/state".to_owned()),
        "{clears:?}"
    );
    assert!(clears.contains(&"kokonoe-meta/gis/pbg/salts/u200/tk-201/level/_recovery".to_owned()));
    assert!(clears.iter().all(|t| !t.contains("/temp/")), "{clears:?}");
    assert!(clears.iter().all(|t| !t.contains("tk-202")));
    // Same bundle, no stored version, or no bundle at all: nothing to clear.
    let no = |_| -> anyhow::Result<Vec<ChannelMapping>> { panic!("not consulted") };
    assert!(plan_clears(&StoredVersion::At(2), Some(2), &new, &configured, no).is_empty());
    assert!(plan_clears(&StoredVersion::Missing, Some(2), &new, &configured, no).is_empty());
    assert!(plan_clears(&StoredVersion::At(1), None, &new, &configured, no).is_empty());
    // History missing: warn and publish with the current map.
    let gone = plan_clears(&StoredVersion::At(1), Some(2), &new, &configured, |_| {
        Err(anyhow!("bundle 0001 is missing"))
    });
    assert!(gone.is_empty());
}

/// Clear-on-start after a rename: the clears go out (empty, retained) and
/// are acknowledged before the birth; the new version is written only
/// after the birth.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn clear_on_start_after_a_rename_clears_then_births_then_records_the_version() {
    let dir = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let mut wal = open_log(dir.path()).await;
    let a = channel("A");
    append_timed(&mut wal, &a, 1, 3).await;
    let reader = crate::log_view::open(dir.path()).unwrap();
    let version_file = state.path().join(VERSION_FILE);
    write_version(&version_file, 1).unwrap();
    let new = json_map(&mapped_points(), Some(&Selection::default())).unwrap();
    let old = vec![mapping(&a, "tk-old", "level")];
    let clears = plan_clears(
        &read_version(&version_file),
        Some(2),
        &new,
        std::slice::from_ref(&a),
        |_| Ok(old),
    );
    assert_eq!(
        clears.len(),
        3,
        "state, _recovery and the equipment _meta: {clears:?}"
    );
    let json = Fake::new(Mode::Ok);
    let tasks = KokonoeTasks::spawn(
        prepared(vec![(
            "json",
            json_launch(
                json.clone(),
                state.path(),
                JsonStart {
                    sizes: None,
                    clears: clears.clone(),
                    on_born: Some(on_born(
                        Some((version_file.clone(), 2)),
                        (state.path().join(SET_FILE), Vec::new()),
                    )),
                },
            ),
        )]),
        &reader,
    );
    until("version recorded", || {
        read_version(&version_file) == StoredVersion::At(2)
    })
    .await;
    let sent = json.sent();
    for (i, topic) in clears.iter().enumerate() {
        assert_eq!(&sent[i], &(topic.clone(), Vec::new(), true), "clears first");
    }
    let birth_at = sent
        .iter()
        .position(|(t, p, _)| t == STATUS && *p == status_online())
        .unwrap();
    assert!(birth_at >= clears.len());
    tasks.finish().await;
    wal.close().await.unwrap();
}

/// A corrupt version file: warn, no clears, publish with the current map,
/// and the file is rewritten after the birth.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_corrupt_version_file_means_no_clears_and_is_rewritten_after_birth() {
    let dir = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let mut wal = open_log(dir.path()).await;
    append_timed(&mut wal, &channel("A"), 1, 3).await;
    let reader = crate::log_view::open(dir.path()).unwrap();
    let version_file = state.path().join(VERSION_FILE);
    std::fs::write(&version_file, b"\x00garbage").unwrap();
    let stored = read_version(&version_file);
    assert!(matches!(stored, StoredVersion::Corrupt(_)), "{stored:?}");
    let new = json_map(&mapped_points(), Some(&Selection::default())).unwrap();
    let clears = plan_clears(&stored, Some(2), &new, &[channel("A")], |_| {
        panic!("a corrupt file is not guessed from")
    });
    assert!(clears.is_empty());
    let json = Fake::new(Mode::Ok);
    let tasks = KokonoeTasks::spawn(
        prepared(vec![(
            "json",
            json_launch(
                json.clone(),
                state.path(),
                JsonStart {
                    sizes: None,
                    clears,
                    on_born: Some(on_born(
                        Some((version_file.clone(), 2)),
                        (state.path().join(SET_FILE), Vec::new()),
                    )),
                },
            ),
        )]),
        &reader,
    );
    until("version rewritten", || {
        read_version(&version_file) == StoredVersion::At(2)
    })
    .await;
    assert!(
        json.sent().iter().all(|(_, p, _)| !p.is_empty()),
        "no clears published"
    );
    tasks.finish().await;
    wal.close().await.unwrap();
}

fn two_point_map(selection: &Selection) -> TopicMap {
    let (a, b) = (channel("A"), channel("B"));
    let pts = points(
        &[a.clone(), b.clone()],
        &[
            mapping(&a, "tk-201", "level"),
            mapping(&b, "tk-202", "temp"),
        ],
    );
    json_map(&pts, Some(selection)).unwrap()
}

fn selection(allow: &[&str], deny: &[&str]) -> Selection {
    let p = |v: &[&str]| v.iter().map(|s| PathPrefix::parse(s).unwrap()).collect();
    Selection {
        allow: p(allow),
        deny: p(deny),
        publish_unmapped: false,
    }
}

const TK201: &str = "gis/pbg/salts/u200/tk-201";
const TK202: &str = "gis/pbg/salts/u200/tk-202";

/// The three topics tk-202's point owns, in both trees.
fn tk202_topics() -> Vec<String> {
    vec![
        "kokonoe-meta/gis/pbg/salts/u200/tk-202/_meta".to_owned(),
        "kokonoe-meta/gis/pbg/salts/u200/tk-202/temp/_recovery".to_owned(),
        "kokonoe/gis/pbg/salts/u200/tk-202/temp/state".to_owned(),
    ]
}

fn stored_full() -> StoredSet {
    StoredSet::Topics(
        owned_topics(&two_point_map(&Selection::default()))
            .into_iter()
            .collect(),
    )
}

#[test]
fn a_narrowed_allow_list_clears_the_points_that_left_in_both_trees() {
    let new = two_point_map(&selection(&[TK201], &[]));
    assert_eq!(plan_set_clears(&stored_full(), &new), tk202_topics());
}

#[test]
fn a_new_deny_entry_clears_the_denied_point() {
    let new = two_point_map(&selection(&[], &[TK202]));
    assert_eq!(plan_set_clears(&stored_full(), &new), tk202_topics());
}

#[test]
fn a_point_still_published_is_not_cleared() {
    let same = two_point_map(&Selection::default());
    assert!(plan_set_clears(&stored_full(), &same).is_empty());
    // Widening clears nothing either.
    let narrow = StoredSet::Topics(
        owned_topics(&two_point_map(&selection(&[TK201], &[])))
            .into_iter()
            .collect(),
    );
    assert!(plan_set_clears(&narrow, &same).is_empty());
    // Narrowing keeps tk-201's topics out of the clears.
    let new = two_point_map(&selection(&[TK201], &[]));
    assert!(
        plan_set_clears(&stored_full(), &new)
            .iter()
            .all(|t| !t.contains("tk-201"))
    );
}

#[test]
fn the_set_file_round_trips_and_a_missing_one_is_missing() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join(SET_FILE);
    assert_eq!(read_set(&file), StoredSet::Missing);
    let topics = owned_topics(&two_point_map(&Selection::default()));
    write_set(&file, &topics).unwrap();
    assert_eq!(read_set(&file), stored_full());
    write_set(&file, &[]).unwrap();
    assert_eq!(read_set(&file), StoredSet::Topics(BTreeSet::new()));
}

/// A crash after the clears but before the file write: the file still holds
/// the old set, so the next start plans the same clears and sends them again
/// before the birth; only then the file moves on.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_crash_before_the_set_file_write_redoes_the_clears() {
    let dir = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let mut wal = open_log(dir.path()).await;
    append_timed(&mut wal, &channel("A"), 1, 3).await;
    let reader = crate::log_view::open(dir.path()).unwrap();
    let set_file = state.path().join(SET_FILE);
    let full = owned_topics(&two_point_map(&Selection::default()));
    write_set(&set_file, &full).unwrap();
    let narrowed = two_point_map(&selection(&[TK201], &[]));

    let clears = plan_set_clears(&read_set(&set_file), &narrowed);
    assert_eq!(clears, tk202_topics());
    // Start 1: the clears and the birth go out; the process dies before the
    // file is written (no `on_born`).
    let first = Fake::new(Mode::Ok);
    let tasks = KokonoeTasks::spawn(
        prepared(vec![(
            "json",
            json_launch(
                first.clone(),
                state.path(),
                JsonStart {
                    sizes: None,
                    clears: clears.clone(),
                    on_born: None,
                },
            ),
        )]),
        &reader,
    );
    until("first birth", || {
        first.has(|t, p| t == STATUS && p == status_online().as_slice())
    })
    .await;
    tasks.finish().await;
    assert_eq!(
        read_set(&set_file),
        StoredSet::Topics(full.into_iter().collect())
    );

    // Start 2: same plan, clears sent again first, then the file moves on.
    let again = plan_set_clears(&read_set(&set_file), &narrowed);
    assert_eq!(again, clears);
    let second = Fake::new(Mode::Ok);
    let tasks = KokonoeTasks::spawn(
        prepared(vec![(
            "json",
            json_launch(
                second.clone(),
                state.path(),
                JsonStart {
                    sizes: None,
                    clears: again.clone(),
                    on_born: Some(on_born(None, (set_file.clone(), owned_topics(&narrowed)))),
                },
            ),
        )]),
        &reader,
    );
    until("set recorded", || {
        read_set(&set_file) == StoredSet::Topics(owned_topics(&narrowed).into_iter().collect())
    })
    .await;
    let sent = second.sent();
    for (i, topic) in again.iter().enumerate() {
        assert_eq!(&sent[i], &(topic.clone(), Vec::new(), true), "clears first");
    }
    tasks.finish().await;
    assert!(plan_set_clears(&read_set(&set_file), &narrowed).is_empty());
    wal.close().await.unwrap();
}

/// A corrupt (or truncated) set file: warn, clear nothing from it, start
/// anyway, and rewrite it after the birth.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_corrupt_set_file_clears_nothing_does_not_block_start_and_is_rewritten() {
    let dir = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let mut wal = open_log(dir.path()).await;
    append_timed(&mut wal, &channel("A"), 1, 3).await;
    let reader = crate::log_view::open(dir.path()).unwrap();
    let set_file = state.path().join(SET_FILE);
    let narrowed = two_point_map(&selection(&[TK201], &[]));
    for bad in [
        b"\x00garbage".as_slice(),
        // Truncated: no `end` line.
        b"kyubi-kokonoe-published-set 1\nkokonoe/x/state\n".as_slice(),
    ] {
        std::fs::write(&set_file, bad).unwrap();
        let stored = read_set(&set_file);
        assert!(matches!(stored, StoredSet::Corrupt(_)), "{stored:?}");
        let clears = plan_set_clears(&stored, &narrowed);
        assert!(clears.is_empty());
        let json = Fake::new(Mode::Ok);
        let tasks = KokonoeTasks::spawn(
            prepared(vec![(
                "json",
                json_launch(
                    json.clone(),
                    state.path(),
                    JsonStart {
                        sizes: None,
                        clears,
                        on_born: Some(on_born(None, (set_file.clone(), owned_topics(&narrowed)))),
                    },
                ),
            )]),
            &reader,
        );
        until("set rewritten", || {
            matches!(read_set(&set_file), StoredSet::Topics(_))
        })
        .await;
        assert!(json.sent().iter().all(|(_, p, _)| !p.is_empty()));
        tasks.finish().await;
    }
    wal.close().await.unwrap();
}
