//! Kokonoe step 7: Sparkplug B beside JSON (ADR 0018). Protobuf checked against
//! the vendored `sparkplug_b.proto`; pinned payload bytes in
//! `fixtures/sparkplug/*.hex` (a change is a change to the published format);
//! birth, seq, rebirth after reconnect, will bdSeq, bdSeq across restarts.
#![allow(clippy::unwrap_used)] // Test-only file: fixtures are valid by construction.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;

use kyubi_core::testing::{InMemoryLogStore, sample_log};
use kyubi_core::{
    ChannelAddress, DataGap, DeviceId, Envelope, GapCause, LateDelivery, LogStore, MonoNs,
    Payload as Bytes, PayloadEncoding, RawReading, Record, RecordRef, RunId, SeqId, SourceChannel,
    TimestampMs, UnitOfMeasure,
};
use kyubi_mqtt::kokonoe_sparkplug::Payload;
use kyubi_mqtt::sparkplug_proto::{self, metric};
use kyubi_mqtt::{
    BdSeq, KokonoeTransport, KokonoeTransportError, MappingVersion, PointPath, PublishToken,
    SparkplugFace, SparkplugId, SparkplugMap, SparkplugPoint,
};
use kyubi_mqtt::{BdSeqFile, PositionFile, PublisherConfig, SparkplugPublisher};
use prost::Message;
use prost_reflect::{DescriptorPool, DynamicMessage, Value};

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sparkplug")
}

fn pool() -> DescriptorPool {
    protox::Compiler::new([fixtures()])
        .unwrap()
        .include_imports(true)
        .open_file("sparkplug_b.proto")
        .unwrap()
        .descriptor_pool()
}

fn ch(address: &str, encoding: PayloadEncoding) -> SourceChannel {
    SourceChannel {
        device: DeviceId::new("plc").unwrap(),
        adapter: "fixture-a".into(),
        address: ChannelAddress::new(address).unwrap(),
        encoding,
    }
}

fn level() -> SourceChannel {
    ch("ns=2;s=Level", PayloadEncoding::F64Be)
}
fn temp() -> SourceChannel {
    ch("ns=2;s=Temp", PayloadEncoding::I16Be)
}
fn pump() -> SourceChannel {
    ch("ns=2;s=Run", PayloadEncoding::Bool)
}
fn stray() -> SourceChannel {
    ch("ns=2;s=Stray", PayloadEncoding::U8)
}

fn path(equipment: &str, signal: &str) -> PointPath {
    let s = |v: &str| v.to_owned();
    PointPath::mapped(schema_fixture::resolved([
        s("gis"),
        s("pbg"),
        s("salts"),
        s("u200"),
        s(equipment),
        s(signal),
    ]))
}

fn face() -> SparkplugFace {
    let p = |c: SourceChannel, point, unit: Option<&str>| SparkplugPoint {
        channel: c.id(),
        point,
        encoding: c.encoding,
        unit: unit.map(|u| UnitOfMeasure::new(u).unwrap()),
    };
    let s = stray();
    let map = SparkplugMap::build(
        SparkplugId::new("gis").unwrap(),
        SparkplugId::new("edge01").unwrap(),
        [
            p(level(), path("tk-201", "level"), Some("m")),
            p(temp(), path("tk-201", "temp"), Some("degC")),
            p(pump(), path("p-101", "run"), None),
            p(
                s.clone(),
                PointPath::unmapped(&s.device, &s.address).unwrap(),
                None,
            ),
        ],
    )
    .unwrap();
    SparkplugFace::new(sample_log(), map, Some(MappingVersion::new(2)))
}

fn reading(c: &SourceChannel, ms: i64, bytes: Vec<u8>, late: Option<LateDelivery>) -> Record {
    Record::RawPayload(RawReading {
        channel: c.clone(),
        payload: Bytes::from(bytes),
        run: RunId::new(1),
        t_wall: TimestampMs::new(ms + 5),
        t_mono: MonoNs::new(0),
        t_origin: Some(TimestampMs::new(ms)),
        source_id: None,
        source_quality: None,
        late,
    })
}

fn gap(c: &SourceChannel, ms: i64) -> Record {
    Record::DataGap(DataGap {
        channel: c.id(),
        cause: GapCause::Disconnected,
        last_seen: TimestampMs::new(ms - 500),
        detected_at: TimestampMs::new(ms),
    })
}

fn at(n: u64) -> RecordRef {
    RecordRef {
        log: sample_log(),
        seq: SeqId::new(n).unwrap(),
    }
}

/// value, value, gap, backfill (of the gap), value on the unmapped channel.
fn records() -> Vec<Record> {
    vec![
        reading(
            &level(),
            1_700_000_000_000,
            2.5f64.to_be_bytes().to_vec(),
            None,
        ),
        reading(
            &temp(),
            1_700_000_000_100,
            (-3i16).to_be_bytes().to_vec(),
            None,
        ),
        gap(&level(), 1_700_000_003_000),
        reading(
            &level(),
            1_700_000_002_000,
            1.25f64.to_be_bytes().to_vec(),
            Some(LateDelivery::Backfill { gap: at(3) }),
        ),
        reading(&stray(), 1_700_000_004_000, vec![9], None),
    ]
}

async fn sealed_log(records: Vec<Record>) -> (InMemoryLogStore, Vec<Envelope>) {
    let mut store = InMemoryLogStore::new(sample_log());
    let envs = store.append(records).await.unwrap();
    (store, envs)
}

/// Birth then every record's DDATA, as (topic, payload).
async fn transcript() -> Vec<(String, Payload)> {
    let mut f = face();
    let (_store, envs) = sealed_log(records()).await;
    let mut out: Vec<_> = f
        .birth(BdSeq::new(7), TimestampMs::new(1_700_000_000_000))
        .into_iter()
        .map(|m| (m.topic, m.payload))
        .collect();
    out.extend(
        envs.iter()
            .filter_map(|e| f.data(e))
            .map(|m| (m.topic, m.payload)),
    );
    out
}

fn field(msg: &DynamicMessage, name: &str) -> Value {
    msg.get_field_by_name(name).unwrap().into_owned()
}

#[tokio::test]
async fn protobuf_round_trips_against_the_sparkplug_b_proto() {
    let desc = pool()
        .get_message_by_name("org.eclipse.tahu.protobuf.Payload")
        .unwrap();
    for (topic, payload) in transcript().await {
        let ours = sparkplug_proto::to_proto(&payload);
        let bytes = ours.encode_to_vec();
        let dynamic = DynamicMessage::decode(desc.clone(), bytes.as_slice()).unwrap();
        assert_eq!(
            field(&dynamic, "seq"),
            Value::U64(payload.seq.unwrap()),
            "{topic}"
        );
        let Value::List(metrics) = field(&dynamic, "metrics") else {
            panic!("metrics")
        };
        assert_eq!(metrics.len(), payload.metrics.len());
        for (m, want) in metrics.iter().zip(&payload.metrics) {
            let m = m.as_message().unwrap();
            assert_eq!(field(m, "datatype"), Value::U32(want.datatype.code()));
            assert_eq!(m.has_field_by_name("is_null"), want.value.is_none());
            if !want.properties.is_empty() {
                let props = field(m, "properties");
                let Value::List(keys) = field(props.as_message().unwrap(), "keys") else {
                    panic!("keys")
                };
                let keys: Vec<_> = keys
                    .iter()
                    .map(|k| k.as_str().unwrap().to_owned())
                    .collect();
                let want: Vec<_> = want.properties.iter().map(|p| p.key.as_str()).collect();
                assert_eq!(keys, want);
            }
        }
        // And back: the proto's own encoding decodes to the same value.
        let again = sparkplug_proto::decode(&dynamic.encode_to_vec()).unwrap();
        assert_eq!(again, ours, "{topic}");
    }
}

#[tokio::test]
async fn payloads_are_pinned() {
    let names = [
        "nbirth",
        "dbirth_p101",
        "dbirth_tk201",
        "ddata_value",
        "ddata_signed",
        "ddata_gap",
        "ddata_backfill",
    ];
    let got = transcript().await;
    assert_eq!(got.len(), names.len(), "unmapped channel not published");
    for ((topic, payload), name) in got.iter().zip(names) {
        let hex: String = sparkplug_proto::encode(payload)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let want = std::fs::read_to_string(fixtures().join(format!("{name}.hex"))).unwrap();
        let (want_topic, want_hex) = want.trim().split_once(' ').unwrap();
        assert_eq!(
            (topic.as_str(), hex.as_str()),
            (want_topic, want_hex),
            "{name}"
        );
    }
}

#[tokio::test]
async fn birth_contains_every_published_metric_and_gap_is_bad_null() {
    let got = transcript().await;
    let births: Vec<_> = got.iter().filter(|(t, _)| t.contains("BIRTH")).collect();
    assert_eq!(births[0].0, "spBv1.0/gis/NBIRTH/edge01");
    let names: Vec<_> = births[0]
        .1
        .metrics
        .iter()
        .map(|m| m.name.clone().unwrap())
        .collect();
    assert_eq!(names, ["bdSeq", "Node Control/Rebirth"]);
    let mut metrics: Vec<(String, u64)> = births[1..]
        .iter()
        .flat_map(|(_, p)| p.metrics.iter())
        .map(|m| (m.name.clone().unwrap(), m.alias.unwrap()))
        .collect();
    metrics.sort();
    assert_eq!(
        metrics,
        [("level".into(), 2), ("run".into(), 1), ("temp".into(), 3)]
    );
    let gap = got
        .iter()
        .find(|(t, p)| t.contains("DDATA") && p.metrics[0].value.is_none());
    let props = &gap.unwrap().1.metrics[0].properties;
    assert_eq!(props[0].key, "quality");
    assert_eq!(
        props[0].value,
        kyubi_mqtt::kokonoe_sparkplug::PropertyValue::String(Some("bad".into()))
    );
}

// --- publisher ---------------------------------------------------------

#[derive(Debug, Default)]
struct Broker {
    sent: Vec<(String, Vec<u8>, bool)>,
    acks: VecDeque<PublishToken>,
    sessions: VecDeque<bool>,
    will: Option<(String, Vec<u8>)>,
    /// The will at each connect.
    wills: Vec<Vec<u8>>,
    disconnects: usize,
    hold_acks: bool,
}

#[derive(Clone, Default)]
struct Fake {
    broker: Arc<Mutex<Broker>>,
    next: u64,
}

impl Fake {
    fn sent(&self) -> Vec<(String, Payload, bool)> {
        self.broker
            .lock()
            .unwrap()
            .sent
            .iter()
            .map(|(t, p, r)| {
                (
                    t.clone(),
                    from_proto(&sparkplug_proto::decode(p).unwrap()),
                    *r,
                )
            })
            .collect()
    }
}

/// Just what the tests read back: seq, bdSeq (as long), historical flags.
fn from_proto(p: &sparkplug_proto::Payload) -> Payload {
    use kyubi_mqtt::kokonoe_sparkplug::{DataType, Metric, MetricValue};
    Payload {
        timestamp: p.timestamp,
        seq: p.seq,
        metrics: p
            .metrics
            .iter()
            .map(|m| Metric {
                name: m.name.clone(),
                alias: m.alias,
                timestamp: m.timestamp,
                datatype: DataType::Int64,
                is_historical: m.is_historical.unwrap_or(false),
                value: match m.value {
                    Some(metric::Value::LongValue(v)) => Some(MetricValue::Long(v)),
                    _ => None,
                },
                properties: Vec::new(),
            })
            .collect(),
    }
}

fn bd_of(p: &Payload) -> u64 {
    match p.metrics[0].value {
        Some(kyubi_mqtt::kokonoe_sparkplug::MetricValue::Long(v)) => v,
        _ => panic!("no bdSeq"),
    }
}

#[async_trait]
impl KokonoeTransport for Fake {
    async fn connect(&mut self) -> Result<(), KokonoeTransportError> {
        let mut b = self.broker.lock().unwrap();
        let will = b.will.clone().unwrap().1;
        b.wills.push(will);
        b.sessions.push_back(false);
        Ok(())
    }
    fn set_will(&mut self, topic: &str, payload: Vec<u8>) {
        self.broker.lock().unwrap().will = Some((topic.to_owned(), payload));
    }
    fn try_next_session(&mut self) -> Option<bool> {
        self.broker.lock().unwrap().sessions.pop_front()
    }
    async fn disconnect(&mut self) -> Result<(), KokonoeTransportError> {
        self.broker.lock().unwrap().disconnects += 1;
        Ok(())
    }
    async fn publish(
        &mut self,
        topic: &str,
        payload: Vec<u8>,
        retain: bool,
    ) -> Result<PublishToken, KokonoeTransportError> {
        let token = PublishToken(self.next);
        self.next += 1;
        let mut b = self.broker.lock().unwrap();
        b.sent.push((topic.to_owned(), payload, retain));
        if !b.hold_acks {
            b.acks.push_back(token);
        }
        Ok(token)
    }
    fn try_next_ack(&mut self) -> Option<PublishToken> {
        self.broker.lock().unwrap().acks.pop_front()
    }
    async fn next_ack(&mut self) -> Option<PublishToken> {
        self.try_next_ack()
    }
    fn session_present(&self) -> Option<bool> {
        Some(false)
    }
}

fn config() -> PublisherConfig {
    PublisherConfig {
        window: 32,
        poll: Duration::from_millis(1),
        ack_timeout: Duration::from_secs(10),
    }
}

fn open(fake: &Fake, dir: &tempfile::TempDir) -> SparkplugPublisher<Fake> {
    let file = PositionFile::new(dir.path().join("sparkplug.pos"));
    SparkplugPublisher::open(fake.clone(), face(), file, sample_log(), config())
        .unwrap()
        .with_clock(|| TimestampMs::new(1))
}

#[tokio::test]
async fn will_carries_the_bdseq_of_its_birth_and_nothing_is_retained() {
    let (mut store, _) = sealed_log(records()).await;
    let fake = Fake::default();
    let dir = tempfile::tempdir().unwrap();
    let mut p = open(&fake, &dir);
    for _ in 0..3 {
        p.turn(&mut store).await;
    }
    let sent = fake.sent();
    assert_eq!(sent[0].0, "spBv1.0/gis/NBIRTH/edge01");
    let will = fake.broker.lock().unwrap().wills[0].clone();
    let will = from_proto(&sparkplug_proto::decode(&will).unwrap());
    assert_eq!(will.seq, None);
    assert_eq!(bd_of(&will), bd_of(&sent[0].1));
    assert_eq!(bd_of(&sent[0].1), 0);
    assert!(sent.iter().all(|(_, _, retain)| !retain));
    assert_eq!(p.persisted(), Some(SeqId::new(5).unwrap()));
}

#[tokio::test]
async fn rebirth_after_reconnect_with_next_bdseq_and_replays_historical() {
    let (mut store, _) = sealed_log(records()).await;
    let fake = Fake::default();
    let dir = tempfile::tempdir().unwrap();
    let mut p = open(&fake, &dir);
    // Connect, birth; hold acks back so the replay comes from the position.
    fake.broker.lock().unwrap().hold_acks = true;
    p.turn(&mut store).await;
    p.turn(&mut store).await;
    assert_eq!(p.persisted(), None);
    let before = fake.sent().len();
    // The transport reconnected on its own.
    fake.broker.lock().unwrap().sessions.push_back(false);
    for _ in 0..4 {
        p.turn(&mut store).await;
    }
    let b = fake.broker.lock().unwrap();
    assert_eq!(b.disconnects, 1);
    assert_eq!(b.wills.len(), 2);
    let second_will = from_proto(&sparkplug_proto::decode(&b.wills[1]).unwrap());
    drop(b);
    let after: Vec<_> = fake.sent().into_iter().skip(before).collect();
    assert_eq!(after[0].0, "spBv1.0/gis/NBIRTH/edge01");
    assert_eq!(after[0].1.seq, Some(0));
    assert_eq!(bd_of(&after[0].1), 1);
    assert_eq!(bd_of(&second_will), 1);
    let ddata: Vec<_> = after
        .iter()
        .filter(|(t, _, _)| t.contains("DDATA"))
        .collect();
    assert_eq!(ddata.len(), 4, "every mapped record replayed");
    assert!(ddata.iter().all(|(_, p, _)| p.metrics[0].is_historical));
    // seq continues after the births: NBIRTH 0, two DBIRTHs, then 3..
    assert_eq!(ddata[0].1.seq, Some(3));
}

#[tokio::test]
async fn bdseq_survives_a_restart() {
    let (mut store, _) = sealed_log(records()).await;
    let dir = tempfile::tempdir().unwrap();
    for want in [0u64, 1, 2] {
        let fake = Fake::default();
        let mut p = open(&fake, &dir);
        p.turn(&mut store).await;
        p.turn(&mut store).await;
        assert_eq!(
            p.current_bd_seq(),
            Some(BdSeq::new(u8::try_from(want).unwrap()))
        );
        assert_eq!(bd_of(&fake.sent()[0].1), want);
    }
    let file = BdSeqFile::beside(&PositionFile::new(dir.path().join("sparkplug.pos")));
    assert_eq!(file.load(), Some(BdSeq::new(2)));
    std::fs::write(file.path(), b"junk").unwrap();
    assert_eq!(file.load(), None);
}

mod common;
#[tokio::test]
async fn sparkplug_rebuild_uses_the_captured_history_batch() {
    let (store, _) = sealed_log(records()).await;
    let mut log = common::ObservedReplay {
        store,
        starts: Mutex::default(),
    };
    let fake = Fake::default();
    let dir = tempfile::tempdir().unwrap();
    let file = PositionFile::new(dir.path().join("batch.pos"));
    let head = kyubi_core::LogReplay::head(&log.store).unwrap().id();
    // The rebuild reads what the destination confirmed, in batches.
    file.save(&kyubi_core::KokonoePosition::new(&sample_log(), Some(head)))
        .unwrap();
    let settings = kyubi_mqtt::MqttSettings {
        view_rebuild_records: 2,
        ..Default::default()
    };
    let mut publisher = SparkplugPublisher::open_with_settings(
        fake.clone(),
        face(),
        file,
        sample_log(),
        config(),
        settings,
    )
    .unwrap();
    for _ in 0..3 {
        publisher.turn(&mut log).await;
    }
    assert!(log.starts.lock().unwrap().starts_with(&[1, 3, 5, 6]));
    assert!(
        fake.sent()
            .iter()
            .any(|(topic, _, _)| topic.contains("NBIRTH"))
    );
}

#[path = "../../kyubi-context/tests/support/schema.rs"]
mod schema_fixture;
