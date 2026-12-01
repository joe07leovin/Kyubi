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
    BdSeq, KokonoeTransport, KokonoeTransportError, PointPath, PublishToken, SparkplugFace,
    SparkplugId, SparkplugMap, SparkplugPoint,
};
use kyubi_mqtt::{BdSeqFile, PositionFile, PublisherConfig, SparkplugPublisher};
use kyubi_payload::MappingVersion;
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
    SparkplugFace::new(
        sample_log(),
        map,
        Some(MappingVersion::new(2)),
        kyubi_mqtt::package::sparkplug_writer(None).unwrap(),
    )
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
        lost: None,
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
    let mut repinned = Vec::new();
    for ((topic, payload), name) in got.iter().zip(names) {
        let hex: String = sparkplug_proto::encode(payload)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let pinned = fixtures().join(format!("{name}.hex"));
        // Re-pin on purpose only (a deliberate wire change), then review the diff.
        if std::env::var_os("KYUBI_WRITE_PINS").is_some() {
            std::fs::write(&pinned, format!("{topic} {hex}\n")).unwrap();
            repinned.push(name);
            continue;
        }
        let want = std::fs::read_to_string(&pinned).unwrap();
        let (want_topic, want_hex) = want.trim().split_once(' ').unwrap();
        assert_eq!(
            (topic.as_str(), hex.as_str()),
            (want_topic, want_hex),
            "{name}"
        );
    }
    // A re-pin never passes: the run fails so the rewritten pins are reviewed before use.
    assert!(
        repinned.is_empty(),
        "re-pinned {repinned:?}: review the diff, then run again without KYUBI_WRITE_PINS"
    );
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
    // Quality as the Sparkplug language's own property and Int32 code (bad is 0), the way a
    // SCADA reads it.
    assert_eq!(props[0].key, "Quality");
    assert_eq!(
        props[0].value,
        kyubi_mqtt::kokonoe_sparkplug::PropertyValue::Int32(Some(0))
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
    /// The broker is down: connects fail.
    down: bool,
    /// What the publisher subscribed to.
    subscriptions: Vec<String>,
    /// What hosts sent it, not yet read.
    inbox: VecDeque<(String, Vec<u8>)>,
    /// When each NBIRTH was published, on the publisher's own (tokio) clock.
    births_at: Vec<tokio::time::Instant>,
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
        if b.down {
            return Err(KokonoeTransportError::Connection("broker down".into()));
        }
        let will = b.will.clone().unwrap().1;
        b.wills.push(will);
        b.sessions.push_back(false);
        Ok(())
    }
    fn set_will(&mut self, topic: &str, payload: Vec<u8>) {
        self.broker.lock().unwrap().will = Some((topic.to_owned(), payload));
    }
    fn set_subscriptions(&mut self, filters: Vec<String>) {
        self.broker.lock().unwrap().subscriptions = filters;
    }
    fn try_next_message(&mut self) -> Option<(String, Vec<u8>)> {
        self.broker.lock().unwrap().inbox.pop_front()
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
        if topic.contains("/NBIRTH/") {
            b.births_at.push(tokio::time::Instant::now());
        }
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
    file.save(&kyubi_adapter_contract::KokonoePosition::new(
        &sample_log(),
        Some(head),
    ))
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

// --- templates (shape = "templates") -------------------------------------

mod templates {
    use super::*;
    use kyubi_clr::output::{TemplateRefused, TemplateRules};
    use kyubi_context_contract::context::{Level, Path as Levels, ResolvedContext};
    use kyubi_context_contract::context_rows::{Snapshot, Thing};
    use kyubi_mqtt::kokonoe_sparkplug::{MetricValue, PropertyValue};
    use kyubi_mqtt::kokonoe_template::{Shape, TemplateError, TemplateLayout};
    use kyubi_mqtt::layout::Layout;
    use std::collections::BTreeMap;

    const TEMPLATE: u32 = 19;

    /// The shipped layout's Sparkplug section with templates on.
    pub(super) fn layout() -> TemplateLayout {
        let mut t = Layout::default().sparkplug.unwrap();
        t.shape = Shape::Templates;
        t
    }

    /// The shipped Sparkplug format's template section: where the model's facts live.
    pub(super) fn rules() -> TemplateRules {
        kyubi_mqtt::package::sparkplug_writer(None)
            .unwrap()
            .profile()
            .profile()
            .templates
            .clone()
            .unwrap()
    }

    /// `snapshot` sealed in the sample log, as the package finds it in its evidence.
    pub(super) fn sealed_context(snapshot: &Snapshot) -> Envelope {
        kyubi_core::Chain::new(sample_log())
            .append(Record::of(snapshot).unwrap())
            .unwrap()
    }

    /// One point of a site: thing, its kind, signal, its measure, encoding.
    #[derive(Clone)]
    pub(super) struct Pt {
        pub thing: String,
        pub kind: Option<String>,
        pub signal: String,
        pub measure: Option<String>,
        pub encoding: PayloadEncoding,
        pub unit: Option<String>,
    }

    pub(super) fn pt(thing: &str, kind: &str, signal: &str, enc: PayloadEncoding) -> Pt {
        Pt {
            thing: thing.into(),
            kind: (!kind.is_empty()).then(|| kind.into()),
            signal: signal.into(),
            measure: Some(signal.into()),
            encoding: enc,
            unit: None,
        }
    }

    pub(super) fn channel(p: &Pt) -> SourceChannel {
        ch(&format!("{}.{}", p.thing, p.signal), p.encoding)
    }

    fn point_path(p: &Pt) -> PointPath {
        let level = |id: &str, segment: &str| Level {
            id: id.into(),
            segment: segment.into(),
        };
        PointPath::mapped(ResolvedContext {
            path: Levels::Levels(vec![
                level("site", "gis"),
                level("equipment", &p.thing),
                level("signal", &p.signal),
            ]),
            topic: format!("gis/{}/{}", p.thing, p.signal),
            owner: Some(format!("gis/{}", p.thing)),
            name: Some(p.signal.clone()),
            role: None,
            edition: None,
        })
    }

    pub(super) fn map(points: &[Pt]) -> SparkplugMap {
        SparkplugMap::build(
            SparkplugId::new("gis").unwrap(),
            SparkplugId::new("edge01").unwrap(),
            points.iter().map(|p| SparkplugPoint {
                channel: channel(p).id(),
                point: point_path(p),
                encoding: p.encoding,
                unit: None,
            }),
        )
        .unwrap()
    }

    /// The context model as the schema pack projects it: one thing per
    /// equipment with its kind, one point per channel with its measure.
    pub(super) fn snapshot(version: &str, points: &[Pt]) -> Snapshot {
        let b = rules().model;
        let mut snap = Snapshot::new(version.into(), 1000);
        // The two types the things below use, declared as a sealed snapshot requires.
        snap.schema.insert(
            b.thing.clone(),
            kyubi_context_contract::context_rows::Definition {
                attributes: BTreeMap::from([(b.kind.clone(), "text".into())]),
                ..Default::default()
            },
        );
        snap.schema.insert(
            b.member.clone(),
            kyubi_context_contract::context_rows::Definition {
                attributes: BTreeMap::from([
                    (b.owner.clone(), "text".into()),
                    (b.measure.clone(), "text".into()),
                ]),
                references: BTreeMap::from([(b.owner.clone(), b.thing.clone())]),
                ..Default::default()
            },
        );
        let mut things = BTreeMap::new();
        for p in points {
            things.insert(
                p.thing.clone(),
                Thing {
                    entity: b.thing.clone(),
                    id: format!("thing:{}", p.thing),
                    fields: BTreeMap::from([(b.kind.clone(), p.kind.clone())]),
                },
            );
            snap.things.push(Thing {
                entity: b.member.clone(),
                id: channel(p).id().to_string(),
                fields: BTreeMap::from([
                    (b.owner.clone(), Some(format!("thing:{}", p.thing))),
                    (b.measure.clone(), p.measure.clone()),
                ]),
            });
        }
        snap.things.extend(things.into_values());
        snap
    }

    /// Each point's unit as its mapping's engineering fact.
    pub(super) fn templated(points: &[Pt], t: TemplateLayout) -> SparkplugFace {
        let facts = points
            .iter()
            .map(|p| {
                (
                    channel(p).id(),
                    p.unit
                        .iter()
                        .map(|u| (kyubi_context::engineering::UNIT_CODE.to_owned(), u.clone()))
                        .collect(),
                )
            })
            .collect();
        SparkplugFace::new(
            sample_log(),
            map(points),
            Some(MappingVersion::new(2)),
            kyubi_mqtt::package::sparkplug_writer(None).unwrap(),
        )
        .with_templates(t)
        .with_engineering(facts)
    }

    /// Two tanks (one without temp), a pump, and a thing with no kind.
    fn small_site() -> Vec<Pt> {
        use PayloadEncoding::{Bool, F64Be, I16Be};
        vec![
            Pt {
                unit: Some("m".into()),
                ..pt("tk-1", "tank", "level", F64Be)
            },
            pt("tk-1", "tank", "temp", I16Be),
            Pt {
                unit: Some("m".into()),
                ..pt("tk-2", "tank", "level", F64Be)
            },
            pt("p-1", "pump", "run", Bool),
            pt("x-1", "", "flow", F64Be),
        ]
    }

    fn dyn_payload(bytes: &[u8]) -> DynamicMessage {
        let desc = pool()
            .get_message_by_name("org.eclipse.tahu.protobuf.Payload")
            .unwrap();
        DynamicMessage::decode(desc, bytes).unwrap()
    }

    fn list(msg: &DynamicMessage, name: &str) -> Vec<DynamicMessage> {
        match field(msg, name) {
            Value::List(items) => items
                .iter()
                .map(|v| v.as_message().unwrap().clone())
                .collect(),
            other => panic!("{name}: {other:?}"),
        }
    }

    fn text(msg: &DynamicMessage, name: &str) -> Option<String> {
        msg.has_field_by_name(name)
            .then(|| field(msg, name).as_str().unwrap().to_owned())
    }

    fn u32_of(msg: &DynamicMessage, name: &str) -> u32 {
        field(msg, name).as_u32().unwrap()
    }

    /// Writes `messages` as JSON lines for `tools/kokonoe-sparkplug-check --file`
    /// when `KYUBI_SPARKPLUG_TRANSCRIPT` names a file.
    fn record_transcript(messages: &[(String, Vec<u8>)]) {
        let Some(path) = std::env::var_os("KYUBI_SPARKPLUG_TRANSCRIPT") else {
            return;
        };
        let lines: String = messages
            .iter()
            .map(|(topic, bytes)| {
                let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
                format!("{}\n", serde_json::json!({"topic": topic, "payload": hex}))
            })
            .collect();
        std::fs::write(&path, lines).unwrap();
        println!(
            "transcript of {} messages in {}",
            messages.len(),
            PathBuf::from(path).display()
        );
    }

    #[tokio::test]
    async fn templates_follow_sparkplug_b_3_against_the_tahu_proto() {
        let site = small_site();
        let mut f = templated(&site, layout());
        let (tk1_level, tk1_temp) = (channel(&site[0]), channel(&site[1]));
        let (_store, envs) = sealed_log(vec![
            Record::of(&snapshot("v1", &site)).unwrap(),
            reading(
                &tk1_level,
                1_700_000_000_000,
                2.5f64.to_be_bytes().to_vec(),
                None,
            ),
            gap(&tk1_temp, 1_700_000_001_000),
            reading(
                &tk1_level,
                1_700_000_000_500,
                1.0f64.to_be_bytes().to_vec(),
                Some(LateDelivery::Backfill { gap: at(3) }),
            ),
        ])
        .await;
        // The model arrives sealed in the log, as on a running site.
        f.rebuild(&envs[0]);
        assert!(f.rebirth_wanted().is_some());
        let mut sent: Vec<(String, Vec<u8>)> = f
            .birth(BdSeq::new(1), TimestampMs::new(1_700_000_000_000))
            .into_iter()
            .map(|m| (m.topic, sparkplug_proto::encode(&m.payload)))
            .collect();
        assert!(f.rebirth_wanted().is_none());
        sent.extend(
            envs[1..]
                .iter()
                .filter_map(|e| f.data(e))
                .map(|m| (m.topic, sparkplug_proto::encode(&m.payload))),
        );
        record_transcript(&sent);
        let topics: Vec<_> = sent.iter().map(|(t, _)| t.as_str()).collect();
        assert_eq!(
            topics,
            [
                "spBv1.0/gis/NBIRTH/edge01",
                "spBv1.0/gis/DBIRTH/edge01/gis-p-1",
                "spBv1.0/gis/DBIRTH/edge01/gis-tk-1",
                "spBv1.0/gis/DBIRTH/edge01/gis-tk-2",
                "spBv1.0/gis/DBIRTH/edge01/gis-x-1",
                "spBv1.0/gis/DDATA/edge01/gis-tk-1",
                "spBv1.0/gis/DDATA/edge01/gis-tk-1",
                "spBv1.0/gis/DDATA/edge01/gis-tk-1",
            ]
        );
        // NBIRTH: one definition per kind, before any use.
        let nbirth = dyn_payload(&sent[0].1);
        let mut definitions = BTreeMap::new();
        for m in list(&nbirth, "metrics") {
            if u32_of(&m, "datatype") != TEMPLATE {
                continue;
            }
            let t = field(&m, "template_value").as_message().unwrap().clone();
            assert!(field(&t, "is_definition").as_bool().unwrap());
            assert!(!t.has_field_by_name("template_ref"));
            let members: Vec<(String, u32)> = list(&t, "metrics")
                .iter()
                .map(|x| (text(x, "name").unwrap(), u32_of(x, "datatype")))
                .collect();
            definitions.insert(
                text(&m, "name").unwrap(),
                (text(&t, "version").unwrap(), members),
            );
        }
        assert_eq!(
            definitions.keys().collect::<Vec<_>>(),
            ["_types_/pump", "_types_/tank"]
        );
        assert_eq!(
            definitions["_types_/tank"].1,
            [("level".into(), 10), ("temp".into(), 2)],
            "Double and Int16 from the measures' encodings"
        );
        // A unit every thing of the kind agrees on is the definition's engUnit.
        let tank = list(&nbirth, "metrics")
            .into_iter()
            .find(|m| text(m, "name").as_deref() == Some("_types_/tank"))
            .unwrap();
        let level = &list(
            field(&tank, "template_value").as_message().unwrap(),
            "metrics",
        )[0];
        let props = field(level, "properties");
        let keys: Vec<_> = match field(props.as_message().unwrap(), "keys") {
            Value::List(k) => k.iter().map(|v| v.as_str().unwrap().to_owned()).collect(),
            _ => panic!(),
        };
        assert_eq!(keys, ["engUnit"]);
        // DBIRTH: instances reference a born definition; members match its types;
        // a member the thing does not have is omitted, never zero.
        let mut instance_alias = BTreeMap::new();
        for (topic, bytes) in &sent[1..5] {
            let p = dyn_payload(bytes);
            for m in list(&p, "metrics") {
                if u32_of(&m, "datatype") != TEMPLATE {
                    assert!(
                        topic.ends_with("gis-x-1"),
                        "only the kindless thing stays flat"
                    );
                    assert_eq!(text(&m, "name").as_deref(), Some("flow"));
                    continue;
                }
                let t = field(&m, "template_value").as_message().unwrap().clone();
                assert!(!field(&t, "is_definition").as_bool().unwrap());
                let kind = text(&t, "template_ref").unwrap();
                let (version, members) = &definitions[&format!("_types_/{kind}")];
                assert_eq!(text(&t, "version").as_ref(), Some(version));
                let got: Vec<(String, u32)> = list(&t, "metrics")
                    .iter()
                    .map(|x| (text(x, "name").unwrap(), u32_of(x, "datatype")))
                    .collect();
                assert!(got.iter().all(|g| members.contains(g)), "{topic}: {got:?}");
                if topic.ends_with("gis-tk-2") {
                    assert_eq!(got, [("level".into(), 10)]);
                    let level = &list(&t, "metrics")[0];
                    assert!(
                        field(level, "is_null").as_bool().unwrap(),
                        "unknown is null"
                    );
                }
                instance_alias.insert(
                    topic.rsplit('/').next().unwrap().to_owned(),
                    field(&m, "alias"),
                );
            }
        }
        assert_eq!(instance_alias.len(), 3);
        // DDATA: only the changed member, inside the instance, by its alias.
        let ours: Vec<_> = sent[5..]
            .iter()
            .map(|(_, b)| sparkplug_proto::decode(b).unwrap())
            .collect();
        for (p, (_, bytes)) in ours.iter().zip(&sent[5..]) {
            let d = dyn_payload(bytes);
            let outer = &list(&d, "metrics")[0];
            assert_eq!(field(outer, "alias"), instance_alias["gis-tk-1"]);
            assert!(!outer.has_field_by_name("name"));
            assert_eq!(p.metrics.len(), 1);
            let Some(metric::Value::TemplateValue(t)) = &p.metrics[0].value else {
                panic!("instance")
            };
            assert_eq!(t.template_ref.as_deref(), Some("tank"));
            assert_eq!(t.metrics.len(), 1);
        }
        let member = |i: usize| match &ours[i].metrics[0].value {
            Some(metric::Value::TemplateValue(t)) => t.metrics[0].clone(),
            _ => panic!(),
        };
        assert_eq!(member(0).value, Some(metric::Value::DoubleValue(2.5)));
        assert_eq!(member(1).name.as_deref(), Some("temp"));
        assert_eq!(
            member(1).is_null,
            Some(true),
            "a gap is null, never the last value"
        );
        let quality = member(1).properties.unwrap();
        assert_eq!(quality.keys[0], "Quality");
        assert_eq!(quality.values[0].r#type, Some(3), "Int32");
        assert_eq!(
            quality.values[0].value,
            Some(sparkplug_proto::property_value::Value::IntValue(0))
        );
        assert_eq!(ours[2].metrics[0].is_historical, Some(true), "backfill");
        assert_eq!(member(2).is_historical, Some(true));
        // And back through the Tahu proto's own encoding, unchanged.
        for (_, bytes) in &sent {
            let again = sparkplug_proto::decode(&dyn_payload(bytes).encode_to_vec()).unwrap();
            assert_eq!(again, sparkplug_proto::decode(bytes).unwrap());
        }
    }

    /// Each point's mapping facts for the pinned template transcript: units with and without a
    /// display name, limits that agree and disagree across things, one that does not read as a
    /// number, a role and a meaning.
    fn pinned_facts(site: &[Pt]) -> BTreeMap<kyubi_core::ChannelId, BTreeMap<String, String>> {
        use kyubi_context::engineering as e;
        let facts = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> {
            pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect()
        };
        let level = |high: &str| {
            facts(&[
                (e::SEMANTIC_ROLE, "measure"),
                (e::UNIT_CODE, "m"),
                (e::UNIT_NAME, "metre"),
                (e::RANGE_LOW, "0"),
                (e::RANGE_HIGH, high),
                (e::MEANING, "Level: How full a tank or vessel is."),
            ])
        };
        BTreeMap::from([
            (channel(&site[0]).id(), level("5")),
            (
                channel(&site[1]).id(),
                facts(&[
                    (e::UNIT_CODE, "Cel"),
                    (e::UNIT_NAME, "Cel"),
                    (e::RANGE_LOW, "not a number"),
                ]),
            ),
            (channel(&site[2]).id(), level("6")),
            (channel(&site[3]).id(), facts(&[(e::MEANING, "Running")])),
            (
                channel(&site[4]).id(),
                facts(&[(e::UNIT_NAME, "litre per second")]),
            ),
        ])
    }

    /// The templated and flat births and data of the small site, as `topic hex` lines: with the
    /// installed context's point identity and without, under every engineering fact the
    /// template model publishes.
    async fn pinned_transcript() -> Vec<String> {
        let site = small_site();
        let (tk1_level, tk1_temp) = (channel(&site[0]), channel(&site[1]));
        let (_store, envs) = sealed_log(vec![
            Record::of(&snapshot("v1", &site)).unwrap(),
            reading(
                &tk1_level,
                1_700_000_000_000,
                2.5f64.to_be_bytes().to_vec(),
                None,
            ),
            gap(&tk1_temp, 1_700_000_001_000),
            reading(
                &tk1_level,
                1_700_000_000_500,
                1.0f64.to_be_bytes().to_vec(),
                Some(LateDelivery::Backfill { gap: at(3) }),
            ),
        ])
        .await;
        let facts = pinned_facts(&site);
        let mut out = Vec::new();
        let mut line = |m: &kyubi_mqtt::kokonoe_sparkplug::SparkplugMessage| {
            let hex: String = sparkplug_proto::encode(&m.payload)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            out.push(format!("{} {hex}", m.topic));
        };
        for identified in [false, true] {
            let published = Layout {
                context_identity: identified,
                ..Layout::default()
            };
            let mut f = templated(&site, layout())
                .with_engineering(facts.clone())
                .with_layout(published.clone());
            f.rebuild(&envs[0]);
            for m in f.birth(BdSeq::new(1), TimestampMs::new(1_700_000_000_000)) {
                line(&m);
            }
            for e in &envs[1..] {
                if let Some(m) = f.data(e) {
                    line(&m);
                }
            }
            // The flat shape of the same site: every point a metric of its own.
            let mut flat = super::face().with_layout(published);
            for m in flat.birth(BdSeq::new(2), TimestampMs::new(1_700_000_000_000)) {
                line(&m);
            }
        }
        out
    }

    /// The template model's bytes are pinned (hole 60, B8 and B9): definitions, instances,
    /// engineering properties and the birth metric of a point with no record yet, written by the
    /// CLR writer, publish exactly what the face built before the move.
    #[tokio::test]
    async fn template_payloads_are_pinned() {
        let got = pinned_transcript().await;
        let pinned = fixtures().join("templates.hex");
        // Re-pin on purpose only (a deliberate wire change), then review the diff.
        if std::env::var_os("KYUBI_WRITE_PINS").is_some() {
            std::fs::write(&pinned, got.join("\n") + "\n").unwrap();
            panic!(
                "re-pinned {}: review the diff, then run again without KYUBI_WRITE_PINS",
                pinned.display()
            );
        }
        let want = std::fs::read_to_string(&pinned).unwrap();
        let want: Vec<&str> = want.lines().collect();
        assert_eq!(got.len(), want.len(), "message count");
        for (n, (got, want)) in got.iter().zip(&want).enumerate() {
            assert_eq!(got, want, "message {n}");
        }
    }

    #[tokio::test]
    async fn flat_shape_ignores_the_context_model_byte_for_byte() {
        let flat = Layout::default().sparkplug.unwrap();
        assert_eq!(flat.shape, Shape::Flat, "flat is the shipped default");
        let mut records = records();
        records.push(Record::of(&snapshot("v1", &small_site())).unwrap());
        let (_store, envs) = sealed_log(records).await;
        let run = |mut f: SparkplugFace| {
            let mut out: Vec<Vec<u8>> = f
                .birth(BdSeq::new(7), TimestampMs::new(1_700_000_000_000))
                .iter()
                .map(|m| sparkplug_proto::encode(&m.payload))
                .collect();
            out.extend(
                envs.iter()
                    .filter_map(|e| f.data(e))
                    .map(|m| sparkplug_proto::encode(&m.payload)),
            );
            out.extend(
                f.birth(BdSeq::new(8), TimestampMs::new(1_700_000_009_000))
                    .iter()
                    .map(|m| sparkplug_proto::encode(&m.payload)),
            );
            out
        };
        let with = face()
            .with_templates(flat.clone())
            .with_context(&sealed_context(&snapshot("v1", &small_site())))
            .unwrap();
        assert!(with.rebirth_wanted().is_none());
        assert_eq!(run(with), run(face()));
    }

    fn names_refused(points: &[Pt], t: TemplateLayout) -> TemplateError {
        templated(points, t)
            .with_context(&sealed_context(&snapshot("v1", points)))
            .unwrap_err()
    }

    #[test]
    fn hostile_kind_and_member_names_are_refused_at_layout_time_with_the_cause() {
        let long = "k".repeat(usize::try_from(rules().max_name_bytes).unwrap() + 1);
        for (kind, measure, cause) in [
            ("a/b", "level", "'/'"),
            ("tank+", "level", "'+'"),
            ("#", "level", "'#'"),
            ("tank", "spBv1.0/#", "'/'"),
            (long.as_str(), "level", "name limit"),
            ("---", "level", "folded"),
            ("tank", "a\nb", "control"),
        ] {
            let p = Pt {
                measure: Some(measure.into()),
                ..pt("tk-1", kind, "level", PayloadEncoding::F64Be)
            };
            let err = names_refused(&[p], layout());
            let text = err.to_string();
            assert!(
                matches!(err, TemplateError::Refused(TemplateRefused::Name { .. })),
                "{text}"
            );
            assert!(text.contains(cause), "{kind:?}/{measure:?}: {text}");
            assert!(text.len() < 300, "the name is cut in the message");
        }
    }

    #[test]
    fn ten_thousand_members_on_one_kind_are_refused_naming_the_kind() {
        let points: Vec<_> = (0..10_000)
            .map(|i| pt("tk-1", "tank", &format!("m{i}"), PayloadEncoding::F64Be))
            .collect();
        let err = names_refused(&points, layout());
        assert!(
            matches!(&err, TemplateError::Refused(TemplateRefused::TooManyMembers { kind, limit: 1000, .. }) if kind == "tank"),
            "{err}"
        );
    }

    #[test]
    fn one_member_with_two_datatypes_on_one_kind_is_refused() {
        let points = [
            pt("tk-1", "tank", "level", PayloadEncoding::F64Be),
            pt("tk-2", "tank", "level", PayloadEncoding::U16Be),
        ];
        let err = names_refused(&points, layout());
        assert_eq!(
            err.to_string(),
            r#"Sparkplug kind "tank" member "level" has two datatypes"#
        );
    }

    /// 20 kinds x 25 things x 40 measures = 20,000 points over 500 things.
    pub(super) fn plant() -> Vec<Pt> {
        let mut out = Vec::with_capacity(20_000);
        for k in 0..20 {
            for t in 0..25 {
                for m in 0..40 {
                    let enc = if m % 2 == 0 {
                        PayloadEncoding::F64Be
                    } else {
                        PayloadEncoding::I32Be
                    };
                    out.push(Pt {
                        unit: Some("Cel".into()),
                        ..pt(
                            &format!("k{k}-t{t}"),
                            &format!("kind{k}"),
                            &format!("m{m}"),
                            enc,
                        )
                    });
                }
            }
        }
        out
    }

    #[tokio::test]
    async fn load_20000_points_500_things_20_kinds_births_fit_and_ddata_keeps_the_stress_rate() {
        let plant = plant();
        let model = sealed_context(&snapshot("v1", &plant));
        let mut f = templated(&plant, layout()).with_context(&model).unwrap();
        let births = f.birth(BdSeq::new(0), TimestampMs::new(1_700_000_000_000));
        assert_eq!(births.len(), 501);
        // Whole MQTT packets: payload, topic and the PUBLISH header.
        let sizes: Vec<usize> = births
            .iter()
            .map(|m| {
                sparkplug_proto::encode(&m.payload).len()
                    + m.topic.len()
                    + kyubi_mqtt::kokonoe_template::PUBLISH_OVERHEAD
            })
            .collect();
        let dbirth = *sizes[1..].iter().max().unwrap();
        let limit = usize::try_from(layout().max_birth_bytes).unwrap();
        println!(
            "NBIRTH {} bytes (20 definitions), largest DBIRTH {dbirth} bytes, limit {limit}",
            sizes[0]
        );
        assert!(sizes.iter().all(|s| *s <= limit));
        // Below the NBIRTH: refused naming the NBIRTH and its largest kind.
        let mut tiny = layout();
        tiny.max_birth_bytes = u64::try_from(sizes[0] - 1).unwrap();
        let err = templated(&plant, tiny).with_context(&model).unwrap_err();
        assert!(
            err.to_string()
                .starts_with("Sparkplug NBIRTH for kind \"kind"),
            "{err}"
        );
        // One thing's DBIRTH (values and evidence per member) is larger than its
        // NBIRTH: a limit between the two is refused naming the DBIRTH's kind.
        let one = &plant[..40];
        let one_model = sealed_context(&snapshot("v1", one));
        let mut f1 = templated(one, layout()).with_context(&one_model).unwrap();
        let b1: Vec<usize> = f1
            .birth(BdSeq::new(0), TimestampMs::new(i64::MAX))
            .iter()
            .map(|m| {
                sparkplug_proto::encode(&m.payload).len()
                    + m.topic.len()
                    + kyubi_mqtt::kokonoe_template::PUBLISH_OVERHEAD
            })
            .collect();
        assert!(b1[1] > b1[0], "{b1:?}");
        let mut small = layout();
        small.max_birth_bytes = u64::try_from(b1[1] - 1).unwrap();
        let err = templated(one, small).with_context(&one_model).unwrap_err();
        assert!(
            matches!(&err, TemplateError::BirthTooLarge { kind, message, .. } if kind == "kind0" && message == "DBIRTH gis-k0-t0"),
            "{err}"
        );
        // DDATA: one reading per point, made and encoded at least at the stress rate.
        let readings: Vec<Record> = plant
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let bytes = match p.encoding {
                    PayloadEncoding::F64Be => 1.5f64.to_be_bytes().to_vec(),
                    _ => 7i32.to_be_bytes().to_vec(),
                };
                reading(
                    &channel(p),
                    1_700_000_000_000 + i64::try_from(i).unwrap(),
                    bytes,
                    None,
                )
            })
            .collect();
        let (_store, envs) = sealed_log(readings).await;
        // Best of three passes (a debug build, beside other tests), each on a
        // fresh copy of the born face.
        let mut rate = 0f64;
        let mut bytes = 0usize;
        for _ in 0..3 {
            let mut face = f.clone();
            let started = std::time::Instant::now();
            bytes = 0;
            for e in &envs {
                let m = face.data(e).unwrap();
                assert!(m.topic.contains("/DDATA/"));
                bytes += sparkplug_proto::encode(&m.payload).len();
            }
            rate = rate.max(envs.len() as f64 / started.elapsed().as_secs_f64());
        }
        let wanted = 20_000.0; // tools/stress/settings.toml offered_values_per_second
        println!("DDATA {rate:.0}/s ({} messages, {bytes} bytes)", envs.len());
        // A wall-clock rate only means something in an optimised build: an unoptimised
        // build beside other tests measures the machine, not the encoder. The release run
        // (`cargo test --release -p kyubi-mqtt --test kokonoe_sparkplug templates::load`)
        // holds the encoder to the stress rate; the end-to-end rate is the stress tool's.
        if !cfg!(debug_assertions) {
            assert!(
                rate >= wanted,
                "DDATA {rate:.0}/s below the stress rate {wanted}"
            );
        }
    }

    fn templated_publisher(
        fake: &Fake,
        dir: &tempfile::TempDir,
        points: &[Pt],
        t: TemplateLayout,
        sealed: Option<&Snapshot>,
    ) -> SparkplugPublisher<Fake> {
        let mut face = templated(points, t);
        if let Some(s) = sealed {
            face = face.with_context(&sealed_context(s)).unwrap();
        }
        let file = PositionFile::new(dir.path().join("sparkplug.pos"));
        SparkplugPublisher::open(fake.clone(), face, file, sample_log(), config())
            .unwrap()
            .with_clock(|| TimestampMs::new(1))
    }

    fn nbirths(fake: &Fake) -> Vec<sparkplug_proto::Payload> {
        fake.broker
            .lock()
            .unwrap()
            .sent
            .iter()
            .filter(|(t, _, _)| t.contains("/NBIRTH/"))
            .map(|(_, p, _)| sparkplug_proto::decode(p).unwrap())
            .collect()
    }

    fn definition(p: &sparkplug_proto::Payload, name: &str) -> Option<sparkplug_proto::Template> {
        p.metrics.iter().find_map(|m| match &m.value {
            Some(metric::Value::TemplateValue(t)) if m.name.as_deref() == Some(name) => {
                Some(t.clone())
            }
            _ => None,
        })
    }

    #[tokio::test(start_paused = true)]
    async fn a_measure_added_mid_run_gives_exactly_one_rebirth_after_the_pacing_window() {
        let mut site = small_site();
        // tk-1 has a pressure point the model does not yet give a measure.
        site.push(Pt {
            measure: None,
            ..pt("tk-1", "tank", "pressure", PayloadEncoding::F64Be)
        });
        let first = snapshot("v1", &site);
        let (mut store, _) = sealed_log(vec![
            Record::of(&first.clone()).unwrap(),
            reading(
                &channel(&site[0]),
                1000,
                1.0f64.to_be_bytes().to_vec(),
                None,
            ),
        ])
        .await;
        let mut t = layout();
        t.rebirth_pace_ms = 150;
        let pace = Duration::from_millis(t.rebirth_pace_ms);
        let fake = Fake::default();
        let dir = tempfile::tempdir().unwrap();
        let mut p = templated_publisher(&fake, &dir, &site, t, Some(&first));
        for _ in 0..4 {
            p.turn(&mut store).await;
        }
        assert_eq!(nbirths(&fake).len(), 1);
        let v1 = definition(&nbirths(&fake)[0], "_types_/tank").unwrap();
        assert_eq!(v1.metrics.len(), 2);
        // A burst of mapping changes: pressure gets its measure, then a unit.
        site[5].measure = Some("pressure".into());
        let second = snapshot("v2", &site);
        site[5].unit = Some("bar".into());
        let third = snapshot("v3", &site);
        store
            .append(vec![
                Record::of(&second).unwrap(),
                reading(
                    &channel(&site[5]),
                    2000,
                    3.0f64.to_be_bytes().to_vec(),
                    None,
                ),
                Record::of(&third).unwrap(),
            ])
            .await
            .unwrap();
        // The window runs from when the publisher reads the first change (the v2 snapshot).
        let first_change = SeqId::new(3).unwrap();
        turn_until(&mut p, &mut store, "the first change read", |p| {
            p.persisted() >= Some(first_change)
        })
        .await;
        let read = now();
        let poll = config().poll;
        step(&mut p, &mut store, pace - 2 * poll).await;
        assert_eq!(nbirths(&fake).len(), 1, "nothing inside the pacing window");
        turn_until(&mut p, &mut store, "the rebirth", |_| {
            nbirths(&fake).len() >= 2
        })
        .await;
        assert!(
            now() - read <= pace + 3 * poll,
            "the rebirth comes when the window ends: {:?}",
            now() - read
        );
        // Two more windows: a second rebirth for the same burst would show here.
        step(&mut p, &mut store, 2 * pace).await;
        settle(&mut p, &mut store).await;
        let births = nbirths(&fake);
        assert_eq!(births.len(), 2, "one rebirth for the burst");
        assert_eq!(births[1].seq, Some(0));
        assert_eq!(
            bd_of(&from_proto(&births[1])),
            bd_of(&from_proto(&births[0])),
            "same session"
        );
        let v2 = definition(&births[1], "_types_/tank").unwrap();
        assert_ne!(v2.version, v1.version, "a changed kind is a new version");
        let members: Vec<_> = v2.metrics.iter().map(|m| m.name.clone().unwrap()).collect();
        assert_eq!(members, ["level", "pressure", "temp"]);
        let sent = fake.sent();
        let after = sent
            .iter()
            .position(|(t, _, _)| t.contains("/NBIRTH/"))
            .unwrap();
        let rebirth = sent
            .iter()
            .rposition(|(t, _, _)| t.contains("/NBIRTH/"))
            .unwrap();
        assert!(after < rebirth);
        let dbirths = sent[rebirth..]
            .iter()
            .filter(|(t, _, _)| t.contains("/DBIRTH/"))
            .count();
        assert_eq!(dbirths, 4, "every DBIRTH after the NBIRTH");
        // A host that missed it gets it with the next birth: here a reconnect.
        fake.broker.lock().unwrap().sessions.push_back(false);
        for _ in 0..4 {
            p.turn(&mut store).await;
        }
        let births = nbirths(&fake);
        assert_eq!(births.len(), 3);
        assert_eq!(
            definition(&births[2], "_types_/tank").unwrap().version,
            v2.version
        );
        assert_eq!(bd_of(&from_proto(&births[2])), 1);
    }

    #[tokio::test]
    async fn kill_broker_down_and_restart_lose_nothing_with_templates_on() {
        let site = small_site();
        let model = snapshot("v1", &site);
        let mut records = vec![Record::of(&model.clone()).unwrap()];
        records.extend((0..20).map(|i| {
            reading(
                &channel(&site[i % 3]),
                1000 + i64::try_from(i).unwrap(),
                match site[i % 3].encoding {
                    PayloadEncoding::F64Be => 1.5f64.to_be_bytes().to_vec(),
                    _ => 4i16.to_be_bytes().to_vec(),
                },
                None,
            )
        }));
        let (mut store, _) = sealed_log(records).await;
        let head = kyubi_core::LogReplay::head(&store).unwrap().id();
        let dir = tempfile::tempdir().unwrap();
        // Killed with every DDATA unacknowledged: nothing confirmed.
        let fake = Fake::default();
        fake.broker.lock().unwrap().hold_acks = true;
        let mut p = templated_publisher(&fake, &dir, &site, layout(), Some(&model));
        for _ in 0..4 {
            p.turn(&mut store).await;
        }
        assert!(
            p.persisted() <= Some(SeqId::FIRST),
            "only the model record, which has no message, is confirmed"
        );
        drop(p);
        // Broker down at restart: no birth, no position, retries.
        let fake = Fake::default();
        fake.broker.lock().unwrap().down = true;
        let mut p = templated_publisher(&fake, &dir, &site, layout(), Some(&model));
        for _ in 0..3 {
            p.turn(&mut store).await;
        }
        assert!(fake.sent().is_empty());
        assert!(p.persisted() <= Some(SeqId::FIRST));
        // Broker back: a templated birth under a new bdSeq, then every record.
        fake.broker.lock().unwrap().down = false;
        for _ in 0..8 {
            p.turn(&mut store).await;
        }
        assert_eq!(p.persisted(), Some(head));
        let births = nbirths(&fake);
        assert_eq!(births.len(), 1);
        assert!(definition(&births[0], "_types_/tank").is_some());
        assert!(
            bd_of(&from_proto(&births[0])) >= 1,
            "a new bdSeq after the kill"
        );
        let seqs: Vec<u64> =
            fake.broker
                .lock()
                .unwrap()
                .sent
                .iter()
                .filter(|(t, _, _)| t.contains("/DDATA/"))
                .flat_map(|(_, p, _)| {
                    let p = sparkplug_proto::decode(p).unwrap();
                    p.metrics.into_iter().flat_map(|m| match m.value {
                        Some(metric::Value::TemplateValue(t)) => t.metrics,
                        _ => vec![m],
                    })
                })
                .filter_map(|m| {
                    let props = m.properties?;
                    props.keys.iter().zip(props.values).find_map(|(k, v)| {
                        match (k.as_str(), v.value) {
                            ("seq", Some(sparkplug_proto::property_value::Value::LongValue(s))) => {
                                Some(s)
                            }
                            _ => None,
                        }
                    })
                })
                .collect();
        assert_eq!(
            seqs,
            (2..=21).collect::<Vec<u64>>(),
            "every reading once, in order"
        );
        // A restart rebuilds the same templates from the sealed model it confirmed.
        let fake = Fake::default();
        let mut p = templated_publisher(&fake, &dir, &site, layout(), None);
        for _ in 0..3 {
            p.turn(&mut store).await;
        }
        let births = nbirths(&fake);
        assert!(definition(births.last().unwrap(), "_types_/tank").is_some());
    }

    #[test]
    fn engineering_properties_come_only_from_known_facts() {
        let mut site = small_site();
        site.truncate(1);
        let f = templated(&site, layout())
            .with_context(&sealed_context(&snapshot("v1", &site)))
            .unwrap();
        let model = f.templates().unwrap();
        let tank = &model.kinds()["tank"].members()["level"];
        let unit = tank.properties().iter().find(|p| p.name() == "engUnit");
        assert_eq!(
            unit.map(kyubi_clr::output::Property::value),
            Some(&kyubi_clr::output::Cell::Text("m".into()))
        );
        assert!(
            !tank.properties().iter().any(|p| p.name() == "engLow"),
            "no limit in the model, none published"
        );
    }

    fn ncmd(metrics: Vec<sparkplug_proto::Metric>) -> Vec<u8> {
        sparkplug_proto::Payload {
            timestamp: Some(1_700_000_000_123),
            metrics,
            ..Default::default()
        }
        .encode_to_vec()
    }

    fn rebirth_request(value: bool) -> Vec<u8> {
        ncmd(vec![sparkplug_proto::Metric {
            name: Some("Node Control/Rebirth".into()),
            datatype: Some(11),
            value: Some(metric::Value::BooleanValue(value)),
            ..Default::default()
        }])
    }

    const NCMD: &str = "spBv1.0/gis/NCMD/edge01";

    fn send(fake: &Fake, topic: &str, payload: Vec<u8>) {
        fake.broker
            .lock()
            .unwrap()
            .inbox
            .push_back((topic.into(), payload));
    }

    /// The longest (real) time a test waits for a state before it fails: a bound that fails,
    /// never a pass.
    const NEVER: Duration = Duration::from_secs(60);

    /// The publisher paces rebirths, stalls and polls by tokio's clock (`tokio::time::Instant`,
    /// `sleep`, `timeout`). These tests run with that clock paused (`start_paused`), so time moves
    /// only as the publisher's own polls and timeouts advance it: pacing is checked by stepping
    /// the clock, never by a wall-clock window a busy machine can overrun (races are faults).
    fn now() -> tokio::time::Instant {
        tokio::time::Instant::now()
    }

    /// Turns the publisher until the paused clock has moved `by` (each turn advances it by the
    /// publisher's own poll).
    async fn step(p: &mut SparkplugPublisher<Fake>, store: &mut InMemoryLogStore, by: Duration) {
        let until = now() + by;
        let start = std::time::Instant::now();
        while now() < until {
            assert!(start.elapsed() < NEVER, "the clock never moved {by:?}");
            p.turn(store).await;
        }
    }

    /// Turns until `reached` holds; fails the test if it never does: the tests wait for the
    /// state they check.
    async fn turn_until(
        p: &mut SparkplugPublisher<Fake>,
        store: &mut InMemoryLogStore,
        what: &str,
        mut reached: impl FnMut(&mut SparkplugPublisher<Fake>) -> bool,
    ) {
        let start = std::time::Instant::now();
        while !reached(p) {
            assert!(start.elapsed() < NEVER, "never reached: {what}");
            p.turn(store).await;
        }
    }

    /// Born, and everything in the log published and acknowledged.
    async fn settle(p: &mut SparkplugPublisher<Fake>, store: &mut InMemoryLogStore) {
        let start = std::time::Instant::now();
        loop {
            p.turn(store).await;
            if p.drain(store, Duration::ZERO).await {
                return;
            }
            assert!(start.elapsed() < NEVER, "never settled");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_host_that_connects_after_the_births_asks_for_rebirth_and_receives_the_templates() {
        let site = small_site();
        let model = snapshot("v1", &site);
        let (mut store, _) = sealed_log(vec![Record::of(&model.clone()).unwrap()]).await;
        let mut t = layout();
        t.rebirth_pace_ms = 100;
        let pace = Duration::from_millis(t.rebirth_pace_ms);
        let fake = Fake::default();
        let dir = tempfile::tempdir().unwrap();
        let mut p = templated_publisher(&fake, &dir, &site, t, Some(&model));
        assert_eq!(
            fake.broker.lock().unwrap().subscriptions,
            [NCMD, "spBv1.0/gis/DCMD/edge01/+"],
            "commands are subscribed (ADR 0042)"
        );
        settle(&mut p, &mut store).await;
        assert_eq!(nbirths(&fake).len(), 1);
        // The host joins late and asks.
        send(&fake, NCMD, rebirth_request(true));
        turn_until(&mut p, &mut store, "the request answered", |_| {
            nbirths(&fake).len() >= 2
        })
        .await;
        // Two more windows: answering the one request twice would show here.
        step(&mut p, &mut store, 2 * pace).await;
        settle(&mut p, &mut store).await;
        let births = nbirths(&fake);
        assert_eq!(births.len(), 2, "the request is answered, once");
        assert!(
            definition(&births[1], "_types_/tank").is_some(),
            "with the templates"
        );
        assert_eq!(
            bd_of(&from_proto(&births[1])),
            bd_of(&from_proto(&births[0]))
        );
        let sent = fake.sent();
        let at = sent
            .iter()
            .rposition(|(t, _, _)| t.contains("/NBIRTH/"))
            .unwrap();
        assert_eq!(
            sent[at..]
                .iter()
                .filter(|(t, _, _)| t.contains("/DBIRTH/"))
                .count(),
            4,
            "every DBIRTH after it"
        );
        // Recorded: when it came and the host's own timestamp.
        let record = kyubi_mqtt::RebirthRequests::beside(
            &PositionFile::new(dir.path().join("sparkplug.pos")),
            100,
        )
        .load();
        assert_eq!(record.len(), 1);
        assert_eq!(record[0].host_timestamp_ms, Some(1_700_000_000_123));
        assert_eq!(record[0].received_ms, 1);
    }

    #[tokio::test(start_paused = true)]
    async fn a_rebirth_request_is_answered_in_the_flat_shape_too() {
        let (mut store, _) = sealed_log(records()).await;
        let fake = Fake::default();
        let dir = tempfile::tempdir().unwrap();
        let mut p = open(&fake, &dir);
        settle(&mut p, &mut store).await;
        assert_eq!(nbirths(&fake).len(), 1);
        send(&fake, NCMD, rebirth_request(true));
        turn_until(&mut p, &mut store, "the request answered", |_| {
            nbirths(&fake).len() >= 2
        })
        .await;
        let pace = Duration::from_millis(Layout::default().sparkplug.unwrap().rebirth_pace_ms);
        step(&mut p, &mut store, 2 * pace).await;
        settle(&mut p, &mut store).await;
        assert_eq!(nbirths(&fake).len(), 2, "answered once");
    }

    #[tokio::test(start_paused = true)]
    async fn a_flood_of_rebirth_requests_gives_paced_rebirths_and_a_bounded_record() {
        let site = small_site();
        let model = snapshot("v1", &site);
        let (mut store, _) = sealed_log(vec![Record::of(&model.clone()).unwrap()]).await;
        let mut t = layout();
        t.rebirth_pace_ms = 100;
        t.rebirth_requests_kept = 5;
        let pace = Duration::from_millis(t.rebirth_pace_ms);
        let fake = Fake::default();
        let dir = tempfile::tempdir().unwrap();
        let mut p = templated_publisher(&fake, &dir, &site, t, Some(&model));
        settle(&mut p, &mut store).await;
        let born = now();
        // Requests keep coming for six windows of the paused clock.
        let flood = 6 * pace;
        let mut sent = 0;
        let start = std::time::Instant::now();
        while now() - born < flood {
            assert!(start.elapsed() < NEVER, "the clock never moved");
            for _ in 0..20 {
                send(&fake, NCMD, rebirth_request(true));
                sent += 1;
            }
            p.turn(&mut store).await;
        }
        // Then one more window with none, for the last paced answer.
        step(&mut p, &mut store, pace).await;
        settle(&mut p, &mut store).await;
        assert!(sent > 100);
        // Every rebirth at least one window after the birth before it, and a flood of six windows
        // answered once in each: never one per request, never none.
        let at = fake.broker.lock().unwrap().births_at.clone();
        for pair in at.windows(2) {
            assert!(
                pair[1] - pair[0] >= pace,
                "a rebirth {:?} after the one before it, inside the {pace:?} window",
                pair[1] - pair[0]
            );
        }
        assert_eq!(at.len() - 1, 6, "{sent} requests over six windows");
        let record = kyubi_mqtt::RebirthRequests::beside(
            &PositionFile::new(dir.path().join("sparkplug.pos")),
            5,
        )
        .load();
        assert_eq!(record.len(), 5, "only the newest are kept");
    }

    #[tokio::test(start_paused = true)]
    async fn other_commands_malformed_and_false_requests_are_refused_and_not_acted_on() {
        let site = small_site();
        let model = snapshot("v1", &site);
        let (mut store, _) = sealed_log(vec![Record::of(&model.clone()).unwrap()]).await;
        let mut t = layout();
        t.rebirth_pace_ms = 10;
        let pace = Duration::from_millis(t.rebirth_pace_ms);
        let fake = Fake::default();
        let dir = tempfile::tempdir().unwrap();
        let mut p = templated_publisher(&fake, &dir, &site, t, Some(&model));
        settle(&mut p, &mut store).await;
        let before = fake.sent().len();
        send(
            &fake,
            "spBv1.0/gis/DCMD/edge01/gis-tk-1",
            rebirth_request(true),
        );
        send(&fake, NCMD, rebirth_request(false));
        send(&fake, NCMD, vec![0xff; 64]);
        send(&fake, NCMD, vec![0x0a; 1_000_000]);
        for _ in 0..100 {
            send(
                &fake,
                NCMD,
                ncmd(vec![sparkplug_proto::Metric {
                    name: Some("Node Control/Next Server'; DROP TABLE x;--".into()),
                    datatype: Some(11),
                    value: Some(metric::Value::BooleanValue(true)),
                    ..Default::default()
                }]),
            );
        }
        turn_until(&mut p, &mut store, "every command read", |_| {
            fake.broker.lock().unwrap().inbox.is_empty()
        })
        .await;
        // A wrongly accepted rebirth would be due within one pace: step two.
        step(&mut p, &mut store, 2 * pace).await;
        settle(&mut p, &mut store).await;
        assert_eq!(fake.sent().len(), before, "nothing published in answer");
        assert!(fake.broker.lock().unwrap().inbox.is_empty(), "all read");
        let record = kyubi_mqtt::RebirthRequests::beside(
            &PositionFile::new(dir.path().join("sparkplug.pos")),
            100,
        );
        assert!(record.load().is_empty());
        assert!(!record.path().exists());
    }

    #[test]
    fn the_shipped_packs_give_units_ranges_and_meaning_on_every_member_of_the_20000_point_model() {
        use kyubi_context::{RawMappingRow, engineering};
        // The shipped isa95 pack with the shipped dictionary, through the mapping check.
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let dictionary = kyubi_context::dictionary_pack::Dictionary::load(
            &root.join("context/dictionary"),
            &["ONT-001".into()],
            std::num::NonZeroUsize::new(1_048_576).unwrap(),
        )
        .unwrap();
        let engine = schema_fixture::engine(&["isa95"])
            .with_dictionary(dictionary)
            .unwrap();
        let configured = vec![ch("tk.level", PayloadEncoding::F64Be)];
        let row = RawMappingRow {
            row: 1,
            device: "plc".into(),
            address: "tk.level".into(),
            equipment: "tk-201".into(),
            signal: "level".into(),
            uom: "m".into(),
            min: "0".into(),
            max: "5".into(),
            status: "confirmed".into(),
            ..Default::default()
        }
        .with_cells([
            ("site", "pbg".into()),
            ("area", "salts".into()),
            ("unit", "u200".into()),
            ("equipment_class", "tank".into()),
            ("signal_property", "level".into()),
            ("uom_ucum", "m".into()),
        ]);
        let checked = kyubi_context::context_mapping::check(&engine, &configured, &[row]).unwrap();
        let fields = engineering::row_fields(&engine, &checked[0]);
        assert_eq!(fields[engineering::UNIT_CODE], "m");
        assert_eq!(fields[engineering::RANGE_LOW], "0");
        assert_eq!(fields[engineering::RANGE_HIGH], "5");
        assert_eq!(
            fields[engineering::MEANING],
            "Level: How full a tank or vessel is."
        );
        let facts = fields.clone();
        // The 20,000-point plant, every point with those mapped facts.
        let plant = plant();
        let all = plant
            .iter()
            .map(|p| (channel(p).id(), facts.clone()))
            .collect();
        let mut f = templated(&plant, layout())
            .with_engineering(all)
            .with_context(&sealed_context(&snapshot("v1", &plant)))
            .unwrap();
        let births = f.birth(BdSeq::new(0), TimestampMs::new(1));
        let keys = |m: &kyubi_mqtt::kokonoe_sparkplug::Metric| -> Vec<String> {
            m.properties.iter().map(|p| p.key.clone()).collect()
        };
        let mut members = 0;
        for msg in &births[1..] {
            for m in &msg.payload.metrics {
                let Some(MetricValue::Template(t)) = &m.value else {
                    continue;
                };
                for member in &t.metrics {
                    let k = keys(member);
                    for want in ["engUnit", "engLow", "engHigh", "Documentation"] {
                        assert!(k.iter().any(|x| x == want), "{want} on {:?}", member.name);
                    }
                    members += 1;
                }
            }
        }
        assert_eq!(members, 20_000, "units on every instance member");
        // Every thing agrees, so the definitions carry them too.
        let Some(MetricValue::Template(def)) = &births[0].payload.metrics[2].value else {
            panic!("definition")
        };
        let props: Vec<_> = def.metrics[0]
            .properties
            .iter()
            .map(|p| (p.key.as_str(), p.value.clone()))
            .collect();
        assert_eq!(
            props,
            [
                (
                    "semanticRole",
                    PropertyValue::String(Some("measure".into()))
                ),
                ("engUnit", PropertyValue::String(Some("m".into()))),
                ("engLow", PropertyValue::Double(Some(0.0))),
                ("engHigh", PropertyValue::Double(Some(5.0))),
                (
                    "Documentation",
                    PropertyValue::String(Some("Level: How full a tank or vessel is.".into()))
                ),
            ]
        );
    }

    /// Our templated output, read back by the source through a local broker.
    #[tokio::test(flavor = "multi_thread")]
    async fn our_template_output_reads_back_per_member_with_kind_and_unit() {
        let site = small_site();
        let mut f = templated(&site, layout());
        let tk1_level = channel(&site[0]);
        let (_store, envs) = sealed_log(vec![
            Record::of(&snapshot("v1", &site)).unwrap(),
            reading(
                &tk1_level,
                1_700_000_000_000,
                2.5f64.to_be_bytes().to_vec(),
                None,
            ),
        ])
        .await;
        f.rebuild(&envs[0]);
        let mut sent: Vec<(String, Vec<u8>)> = f
            .birth(BdSeq::new(1), TimestampMs::new(1_700_000_000_000))
            .into_iter()
            .map(|m| (m.topic, sparkplug_proto::encode(&m.payload)))
            .collect();
        sent.extend(
            envs[1..]
                .iter()
                .filter_map(|e| f.data(e))
                .map(|m| (m.topic, sparkplug_proto::encode(&m.payload))),
        );
        let points = super::read_back::through_broker(&sent).await;
        let level = points
            .iter()
            .filter(|p| p.model.key == "gis/edge01/gis-tk-1/tank/level")
            .collect::<Vec<_>>();
        assert_eq!(
            level
                .iter()
                .map(|p| p.model.value.get())
                .collect::<Vec<_>>(),
            ["null", "2.5"],
            "birth (no value yet, unknown), then the data value: {:?}",
            points.iter().map(|p| &p.model.key).collect::<Vec<_>>()
        );
        let names = level[1].names.clone().unwrap();
        assert_eq!(names.kind.as_deref(), Some("tank"));
        assert_eq!(level[1].model.unit.as_deref(), Some("m"));
        assert_eq!(
            level[1].model.quality,
            Some(2),
            "no source quality: the output says uncertain"
        );
        // Every member of every instance is a channel.
        for thing in [
            "gis-tk-1/tank/level",
            "gis-tk-1/tank/temp",
            "gis-tk-2/tank/level",
            "gis-p-1/pump/run",
            "gis-x-1/flow",
        ] {
            assert!(
                points
                    .iter()
                    .any(|p| p.model.key == format!("gis/edge01/{thing}")),
                "{thing}"
            );
        }
    }
}

/// The source role reading this output back through a local broker.
mod read_back {
    use super::*;
    use native_mqtt_in::{
        broker::{Broker, Options},
        language::{Out, Point},
        package,
        recording::{self, Speed},
        session::{Endpoint, Subscription},
    };

    pub(super) async fn through_broker(messages: &[(String, Vec<u8>)]) -> Vec<Point> {
        let policy = package::DOCUMENTS.policy().unwrap();
        let broker = Broker::start("127.0.0.1:0".parse().unwrap(), Options::new(4 << 20, 4096))
            .await
            .unwrap();
        let endpoint = Endpoint {
            host: "127.0.0.1".into(),
            port: broker.address().port(),
            tls: None,
            client_id: package::client_id("kyubi-test-"),
            keep_alive: Duration::from_secs(30),
            login: None,
            max_packet_bytes: policy.max_packet_bytes.get(),
            connect_timeout: Duration::from_secs(5),
            qos: rumqttc::QoS::AtLeastOnce,
            clean_session: true,
            inflight: policy.inflight.get(),
        };
        let mut subscription = Subscription::open(&endpoint, &["spBv1.0/#".to_owned()])
            .await
            .unwrap();
        let timed: Vec<_> = messages
            .iter()
            .map(|(t, b)| (t.clone(), b.clone(), 0))
            .collect();
        recording::publish(
            broker.address(),
            "kyubi-output",
            &timed,
            Speed::Max,
            recording::Pace {
                max_packet_bytes: 4 << 20,
                ..policy.pace()
            },
        )
        .await
        .unwrap();
        let mut reader = package::language("sparkplug-b.json", &policy)
            .unwrap()
            .reader();
        let mut out = Vec::new();
        for _ in messages {
            let p = subscription
                .next(tokio::time::Instant::now() + Duration::from_secs(5))
                .await
                .unwrap()
                .unwrap(); // every published message arrives
            reader.accept(&p.topic, &p.payload, &mut out);
        }
        assert!(
            !out.iter()
                .any(|o| matches!(o, Out::Refused(_) | Out::Gap { .. })),
            "{out:?}"
        );
        out.into_iter()
            .filter_map(|o| match o {
                Out::Reading(p) => Some(*p),
                _ => None,
            })
            .collect()
    }

    /// Our flat output, read back: the same channels, values, units, names and quality.
    #[tokio::test(flavor = "multi_thread")]
    async fn our_flat_output_reads_back_as_the_same_channels_values_and_units() {
        let sent: Vec<(String, Vec<u8>)> = transcript()
            .await
            .into_iter()
            .map(|(t, p)| (t, sparkplug_proto::encode(&p)))
            .collect();
        let points = through_broker(&sent).await;
        let series = |suffix: &str| {
            points
                .iter()
                .filter(|p| p.model.key.ends_with(suffix))
                .map(|p| {
                    (
                        p.model.value.get().to_owned(),
                        p.model.quality,
                        p.model.unit.clone(),
                        p.status,
                    )
                })
                .collect::<Vec<_>>()
        };
        let device = "gis/edge01/gis-pbg-salts-u200-tk-201";
        assert!(
            points
                .iter()
                .any(|p| p.model.key == format!("{device}/level"))
        );
        let level = series("tk-201/level");
        // Birth (no record yet: bad, unknown), value and backfill (no source quality: the
        // output says uncertain), gap (bad, unknown); the backfill is historical.
        assert_eq!(
            level
                .iter()
                .map(|l| (l.0.as_str(), l.1, l.3))
                .collect::<Vec<_>>(),
            [
                ("null", Some(3), 0),
                ("2.5", Some(2), 0),
                ("null", Some(3), 0),
                ("1.25", Some(2), native_mqtt_in::language::STATUS_HISTORICAL),
            ]
        );
        assert!(level.iter().all(|l| l.2.as_deref() == Some("m")));
        let temp = series("tk-201/temp");
        assert_eq!(
            temp.last().map(|t| (t.0.as_str(), t.2.as_deref())),
            Some(("-3", Some("degC")))
        );
        assert!(!series("p-101/run").is_empty());
        let names = points
            .iter()
            .find(|p| p.model.key.ends_with("tk-201/temp"))
            .and_then(|p| p.names.clone())
            .unwrap();
        assert_eq!(
            (names.name.as_str(), names.datatype.as_deref()),
            ("temp", Some("Int16"))
        );
    }
}

/// Will send: the delivering face and encoder on a copy; nothing is published, no seq spent,
/// and the bytes read back as the data messages the next turn publishes.
#[tokio::test]
async fn a_dry_run_encodes_what_would_be_published_without_publishing() {
    let (mut store, envs) = sealed_log(records()).await;
    let fake = Fake::default();
    let dir = tempfile::tempdir().unwrap();
    let mut p = open(&fake, &dir);
    // Connected and born, nothing of the records published yet.
    fake.broker.lock().unwrap().hold_acks = true;
    let before = fake.sent().len();
    let dry = p.dry_run(&envs);
    let again = p.dry_run(&envs);
    assert_eq!(dry, again, "a dry run spends no seq");
    assert_eq!(fake.sent().len(), before, "nothing published");
    assert!(!dry.is_empty() && dry.iter().all(|(t, _)| t.contains("DDATA")));
    for _ in 0..3 {
        p.turn(&mut store).await;
    }
    let published: Vec<_> = fake
        .sent()
        .into_iter()
        .filter(|(t, _, _)| t.contains("DDATA"))
        .collect();
    assert_eq!(published.len(), dry.len());
    for ((topic, bytes), (sent_topic, sent, _)) in dry.iter().zip(&published) {
        assert_eq!(topic, sent_topic);
        let read = from_proto(&sparkplug_proto::decode(bytes).unwrap());
        assert_eq!(read.metrics[0].value, sent.metrics[0].value);
    }
    assert!(!p.metric_names().is_empty());
}
