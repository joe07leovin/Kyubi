//! Real plant first: record what a broker sends (read only), replay a recording into a
//! loopback broker in order, and shape a recording into a look-alike plan whose every
//! name and value is replaced, then play that plan as a generated plant.
use crate::Error;
use crate::session::{Endpoint, Subscription};
use kyubi_mqtt::kokonoe_sparkplug::{self as spec, DataType, MessageType, NAMESPACE, SEQ_VALUES};
use kyubi_mqtt::sparkplug_proto::{self as proto, Metric, Payload, metric::Value as V};
use prost::Message;
use rumqttc::{AsyncClient, Event, MqttOptions, Packet, QoS};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap},
    io::{BufRead, Write},
    net::SocketAddr,
    path::Path,
    time::Duration,
};
use tokio::time::Instant;

const FORMAT: &str = "kyubi-mqtt-recording";
const STOPPED: &str = "Recording writer stopped";
const WRITE_FAILED: &str = "Recording write failed";

/// Recording header.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Header {
    /// Fixed format word.
    pub format: String,
    /// Format version.
    pub version: u32,
    /// Filters the recorder subscribed.
    pub filters: Vec<String>,
    /// Wall time the recording started.
    pub started_ms: i64,
}
/// One received message.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    /// Topic as received.
    pub topic: String,
    /// Payload bytes, hex.
    pub payload: String,
    /// Delivery QoS.
    pub qos: u8,
    /// Retain flag as delivered.
    pub retain: bool,
    /// Receive wall time.
    pub received_ms: i64,
    /// Chain hash over the previous hash and this message.
    pub hash: String,
}
/// Closing seal.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Seal {
    /// Messages recorded.
    pub messages: u64,
    /// Payload bytes recorded.
    pub bytes: u64,
    /// Last chain hash.
    pub head: String,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Line {
    Header(Header),
    Message(Entry),
    Seal(Seal),
}

/// A verified recording.
#[derive(Debug, Clone)]
pub struct Recording {
    /// Header.
    pub header: Header,
    /// Messages in receive order: topic, payload, receive time.
    pub messages: Vec<(String, Vec<u8>, i64)>,
    /// Seal.
    pub seal: Seal,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
fn unhex(text: &str) -> Result<Vec<u8>, Error> {
    if !text.len().is_multiple_of(2) {
        return Err(Error::Refused("odd payload hex"));
    }
    (0..text.len())
        .step_by(2)
        .map(|i| {
            u8::from_str_radix(&text[i..i + 2], 16)
                .map_err(|_| Error::Refused("invalid payload hex"))
        })
        .collect()
}
fn chain(previous: &str, topic: &str, payload: &[u8], qos: u8, retain: bool, at: i64) -> String {
    let mut h = Sha256::new();
    h.update(previous.as_bytes());
    h.update((topic.len() as u64).to_be_bytes());
    h.update(topic.as_bytes());
    h.update((payload.len() as u64).to_be_bytes());
    h.update(payload);
    h.update([qos, u8::from(retain)]);
    h.update(at.to_be_bytes());
    hex(&h.finalize())
}

/// Refuse a path inside a source checkout: real messages never land in the repository.
/// # Errors
/// An ancestor holds `.git`, or the parent cannot be resolved.
pub fn refuse_inside_repo(path: &Path) -> Result<(), Error> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let parent = parent.canonicalize().map_err(|source| Error::File {
        what: "The recording folder must exist",
        source,
    })?;
    if parent.ancestors().any(|a| a.join(".git").exists()) {
        return Err(Error::Refused(
            "A recording is never written inside a repository",
        ));
    }
    Ok(())
}

/// Recording bounds; the first one reached ends the recording.
#[derive(Clone, Copy, Debug)]
pub struct Bounds {
    /// Most payload bytes.
    pub bytes: u64,
    /// Longest duration.
    pub duration: Duration,
    /// Received messages waiting for the file writer.
    pub queue: usize,
    /// Orderly close wait.
    pub close: Duration,
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .unwrap_or(0)
}

/// Subscribe read-only and write every message as received, then seal. Each QoS 1
/// delivery is acknowledged only after its line is written.
/// # Errors
/// The path is inside a repository or exists, the broker refuses, or a write fails.
pub async fn record(
    endpoint: &Endpoint,
    filters: &[String],
    out: &Path,
    bounds: Bounds,
) -> Result<Seal, Error> {
    // File work stays off the async workers: the checks and the open run on the
    // blocking pool, then one writer task there, fed through a bounded queue.
    let target = out.to_path_buf();
    let file = tokio::task::spawn_blocking(move || {
        refuse_inside_repo(&target)?;
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
            .map_err(|source| Error::File {
                what: "Cannot create the recording",
                source,
            })
    })
    .await
    .map_err(|_| Error::Refused(STOPPED))??;
    let (tx, mut rx) =
        tokio::sync::mpsc::channel::<(Line, tokio::sync::oneshot::Sender<bool>)>(bounds.queue);
    let writer = tokio::task::spawn_blocking(move || -> Result<(), Error> {
        let mut w = std::io::BufWriter::new(file);
        while let Some((line, done)) = rx.blocking_recv() {
            let seal = matches!(line, Line::Seal(_));
            let written = serde_json::to_string(&line)
                .map_err(std::io::Error::other)
                .and_then(|text| writeln!(w, "{text}"))
                .and_then(|()| w.flush())
                .and_then(|()| if seal { w.get_ref().sync_all() } else { Ok(()) });
            let _ = done.send(written.is_ok());
            written.map_err(|source| Error::File {
                what: "Recording write failed",
                source,
            })?;
        }
        Ok(())
    });
    let send = |line: Line| {
        let tx = tx.clone();
        async move {
            let (done, wait) = tokio::sync::oneshot::channel();
            tx.send((line, done))
                .await
                .map_err(|_| Error::Refused(STOPPED))?;
            wait.await.map_err(|_| Error::Refused(STOPPED))
        }
    };
    if !send(Line::Header(Header {
        format: FORMAT.into(),
        version: 1,
        filters: filters.to_vec(),
        started_ms: now_ms(),
    }))
    .await?
    {
        return Err(Error::Refused(WRITE_FAILED));
    }
    let mut subscription = Subscription::open(endpoint, filters)
        .await
        .map_err(|failure| Error::Broker {
            what: "Broker refused the recorder",
            failure,
        })?;
    let acker = subscription.acker();
    let end = Instant::now() + bounds.duration;
    let (mut head, mut messages, mut bytes) = (String::new(), 0u64, 0u64);
    loop {
        let Some(publish) = subscription
            .next(end)
            .await
            .map_err(|failure| Error::Broker {
                what: "Broker connection ended",
                failure,
            })?
        else {
            break;
        };
        if bytes.saturating_add(publish.payload.len() as u64) > bounds.bytes {
            break;
        }
        let at = now_ms();
        let qos = publish.qos as u8;
        head = chain(
            &head,
            &publish.topic,
            &publish.payload,
            qos,
            publish.retain,
            at,
        );
        let written = send(Line::Message(Entry {
            topic: publish.topic.clone(),
            payload: hex(&publish.payload),
            qos,
            retain: publish.retain,
            received_ms: at,
            hash: head.clone(),
        }))
        .await?;
        if !written {
            return Err(Error::Refused(WRITE_FAILED));
        }
        acker.ack(&publish);
        messages += 1;
        bytes += publish.payload.len() as u64;
    }
    subscription.close(bounds.close).await;
    let seal = Seal {
        messages,
        bytes,
        head,
    };
    let sealed = send(Line::Seal(seal.clone())).await?;
    drop(tx);
    writer.await.map_err(|_| Error::Refused(STOPPED))??;
    if !sealed {
        return Err(Error::Refused("Recording seal failed"));
    }
    Ok(seal)
}

/// Read and verify a recording: every chain hash, the counts and the seal. Blocking
/// file work: call it from the blocking pool (as the package binary does).
/// # Errors
/// The file is unreadable, tampered with, truncated or unsealed.
pub fn read(path: &Path, max_bytes: u64) -> Result<Recording, Error> {
    let file = std::fs::File::open(path).map_err(|source| Error::File {
        what: "Cannot open",
        source,
    })?;
    let size = file
        .metadata()
        .map_err(|source| Error::File {
            what: "Cannot read the recording",
            source,
        })?
        .len();
    if size > max_bytes {
        return Err(Error::Refused("Recording exceeds the read bound"));
    }
    let mut header = None;
    let mut seal = None;
    let mut messages = Vec::new();
    let mut head = String::new();
    let mut bytes = 0u64;
    for line in std::io::BufReader::new(file).lines() {
        let line = line.map_err(|source| Error::File {
            what: "Cannot read the recording",
            source,
        })?;
        if seal.is_some() {
            return Err(Error::Refused("Data after the seal"));
        }
        match serde_json::from_str::<Line>(&line).map_err(Error::Line)? {
            Line::Header(h) if header.is_none() && h.format == FORMAT && h.version == 1 => {
                header = Some(h);
            }
            Line::Message(e) if header.is_some() => {
                let payload = unhex(&e.payload)?;
                head = chain(&head, &e.topic, &payload, e.qos, e.retain, e.received_ms);
                if head != e.hash {
                    return Err(Error::Refused("Recording chain broken"));
                }
                bytes += payload.len() as u64;
                messages.push((e.topic, payload, e.received_ms));
            }
            Line::Seal(s) if header.is_some() => {
                if s.head != head || s.messages != messages.len() as u64 || s.bytes != bytes {
                    return Err(Error::Refused("Recording seal does not match"));
                }
                seal = Some(s);
            }
            _ => return Err(Error::Refused("Unexpected recording line")),
        }
    }
    Ok(Recording {
        header: header.ok_or(Error::Refused("Recording has no header"))?,
        messages,
        seal: seal.ok_or(Error::Refused("Recording is not sealed"))?,
    })
}

/// Replay pace.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Speed {
    /// As fast as the broker takes it.
    Max,
    /// The recorded gaps divided by this factor (1.0 is real time).
    Times(f64),
}

/// How a loopback publisher behaves; every value from the package policy.
#[derive(Clone, Debug)]
pub struct Publishing {
    /// Largest packet sent or read.
    pub max_packet_bytes: usize,
    /// Keep-alive interval.
    pub keep_alive: Duration,
    /// Messages kept in flight.
    pub inflight: u16,
    /// Longest wait for every PUBACK.
    pub ack_wait: Duration,
    /// How often the PUBACK count is checked.
    pub poll: Duration,
    /// Orderly close wait.
    pub close: Duration,
}

impl From<&crate::package::Policy> for Publishing {
    fn from(policy: &crate::package::Policy) -> Self {
        let tools = &policy.tools;
        Self {
            max_packet_bytes: policy.max_packet_bytes.get(),
            keep_alive: Duration::from_millis(tools.publish_keep_alive_ms.get()),
            inflight: tools.publish_inflight.get(),
            ack_wait: Duration::from_millis(tools.publish_ack_wait_ms.get()),
            poll: Duration::from_millis(tools.publish_poll_ms.get()),
            close: Duration::from_millis(tools.publish_close_ms.get()),
        }
    }
}

/// Publish messages into a loopback broker in order at QoS 1, waiting for every PUBACK.
/// # Errors
/// The broker is not on loopback or does not acknowledge every message.
pub async fn publish(
    broker: SocketAddr,
    client_id: &str,
    messages: &[(String, Vec<u8>, i64)],
    speed: Speed,
    how: &Publishing,
) -> Result<u64, Error> {
    if !broker.ip().is_loopback() {
        return Err(Error::Refused(
            "Replay and look-alike plants publish to a loopback broker only",
        ));
    }
    let mut options = MqttOptions::new(client_id, broker.ip().to_string(), broker.port());
    options
        .set_keep_alive(how.keep_alive)
        .set_max_packet_size(how.max_packet_bytes, how.max_packet_bytes)
        .set_inflight(how.inflight);
    let (client, mut events) = AsyncClient::new(options, usize::from(how.inflight));
    let counter = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let counted = counter.clone();
    let acks = tokio::spawn(async move {
        while let Ok(event) = events.poll().await {
            if matches!(event, Event::Incoming(Packet::PubAck(_))) {
                counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
        }
    });
    let started = Instant::now();
    let first = messages.first().map_or(0, |m| m.2);
    for (topic, payload, at) in messages {
        if let Speed::Times(factor) = speed
            && factor > 0.0
        {
            let offset = Duration::from_secs_f64(((at - first).max(0) as f64 / 1000.0) / factor);
            tokio::time::sleep_until(started + offset).await;
        }
        client
            .publish(topic.clone(), QoS::AtLeastOnce, false, payload.clone())
            .await
            .map_err(Error::Client)?;
    }
    let total = messages.len() as u64;
    // Wait for every acknowledgement, then leave cleanly.
    let deadline = Instant::now() + how.ack_wait;
    while counter.load(std::sync::atomic::Ordering::SeqCst) < total
        && Instant::now() < deadline
        && !acks.is_finished()
    {
        tokio::time::sleep(how.poll).await;
    }
    let _ = client.try_disconnect();
    let _ = tokio::time::timeout(how.close, acks).await;
    let acked = counter.load(std::sync::atomic::Ordering::SeqCst);
    if acked != total {
        return Err(Error::Unacknowledged { acked, total });
    }
    Ok(total)
}

/// One metric of the look-alike plan; no source text.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PlanMetric {
    /// Replacement name.
    pub name: String,
    /// Sparkplug datatype code.
    pub datatype: u32,
    /// Replacement template name, for template members.
    pub template: Option<String>,
    /// Values seen.
    pub updates: u64,
}
/// One device.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PlanDevice {
    /// Replacement name.
    pub name: String,
    /// Device births.
    pub births: u64,
    /// Device deaths.
    pub deaths: u64,
    /// Data messages.
    pub data_messages: u64,
    /// Metrics.
    pub metrics: Vec<PlanMetric>,
}
/// One edge node.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PlanNode {
    /// Replacement name.
    pub name: String,
    /// Node births (rebirths included).
    pub births: u64,
    /// Node deaths.
    pub deaths: u64,
    /// Sequence gaps seen.
    pub seq_gaps: u64,
    /// Node data messages.
    pub data_messages: u64,
    /// Node metrics.
    pub metrics: Vec<PlanMetric>,
    /// Devices.
    pub devices: Vec<PlanDevice>,
}
/// One group.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PlanGroup {
    /// Replacement name.
    pub name: String,
    /// Edge nodes.
    pub nodes: Vec<PlanNode>,
}
/// A look-alike plant: the recording's shape, none of its names or values.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    /// Seed used for the replacement names and generated values.
    pub seed: u64,
    /// Recorded span.
    pub duration_ms: u64,
    /// Messages outside the Sparkplug namespace, or not decodable.
    pub other_messages: u64,
    /// Groups.
    pub groups: Vec<PlanGroup>,
}

struct Names {
    seed: u64,
    seen: HashMap<(char, String), String>,
}
impl Names {
    fn get(&mut self, kind: char, original: &str) -> String {
        let next = self.seen.len() as u64;
        let seed = self.seed;
        self.seen
            .entry((kind, original.to_owned()))
            .or_insert_with(|| {
                let mut h = Sha256::new();
                h.update(seed.to_be_bytes());
                h.update(next.to_be_bytes());
                format!("{kind}{next}-{}", &hex(&h.finalize())[..6])
            })
            .clone()
    }
}

/// A metric by device (none for node metrics) and name.
type MetricKey = (Option<String>, String);
/// Datatype, template name and update count of one metric.
type MetricSeen = (u32, Option<String>, u64);

#[derive(Default)]
struct ShapeNode {
    births: u64,
    deaths: u64,
    seq_gaps: u64,
    data: u64,
    next_seq: Option<u64>,
    aliases: HashMap<u64, (Option<String>, String)>,
    metrics: BTreeMap<MetricKey, MetricSeen>,
    devices: BTreeMap<String, (u64, u64, u64)>,
}

/// Shape a recording into a look-alike plan; names and values never survive.
pub fn shape(recording: &Recording, seed: u64) -> Plan {
    let mut nodes: BTreeMap<(String, String), ShapeNode> = BTreeMap::new();
    let mut other = 0;
    for (topic, payload, _) in &recording.messages {
        let parts = topic.split('/').collect::<Vec<_>>();
        let (Some(&NAMESPACE), Some(group), Some(Some(kind)), Some(node)) = (
            parts.first(),
            parts.get(1),
            parts.get(2).map(|level| MessageType::parse(level)),
            parts.get(3),
        ) else {
            other += 1;
            continue;
        };
        let Ok(p) = proto::Payload::decode(payload.as_slice()) else {
            other += 1;
            continue;
        };
        let device = parts.get(4).map(|d| (*d).to_owned());
        let n = nodes
            .entry(((*group).to_owned(), (*node).to_owned()))
            .or_default();
        if kind != MessageType::NDeath
            && let Some(seq) = p.seq
        {
            if kind != MessageType::NBirth && n.next_seq.is_some_and(|e| e != seq) {
                n.seq_gaps += 1;
            }
            n.next_seq = Some((seq + 1) % SEQ_VALUES);
        }
        let learn = |n: &mut ShapeNode, m: &Metric, birth: bool| {
            let name = m.name.clone().or_else(|| {
                m.alias
                    .and_then(|a| n.aliases.get(&a))
                    .map(|(_, nm)| nm.clone())
            });
            let Some(name) = name else {
                return;
            };
            if birth && let Some(a) = m.alias {
                n.aliases.insert(a, (device.clone(), name.clone()));
            }
            let template = match &m.value {
                Some(V::TemplateValue(t)) => t.template_ref.clone(),
                _ => None,
            };
            let entry = n.metrics.entry((device.clone(), name)).or_insert((
                m.datatype.unwrap_or_default(),
                template,
                0,
            ));
            entry.2 += 1;
        };
        match kind {
            MessageType::NBirth => {
                n.births += 1;
                n.aliases.clear();
                for m in &p.metrics {
                    learn(n, m, true);
                }
            }
            MessageType::NDeath => n.deaths += 1,
            MessageType::NData => {
                n.data += 1;
                for m in &p.metrics {
                    learn(n, m, false);
                }
            }
            MessageType::DBirth | MessageType::DDeath | MessageType::DData => {
                let Some(d) = device.clone() else {
                    other += 1;
                    continue;
                };
                let stats = n.devices.entry(d).or_default();
                match kind {
                    MessageType::DBirth => stats.0 += 1,
                    MessageType::DDeath => stats.1 += 1,
                    _ => stats.2 += 1,
                }
                if kind != MessageType::DDeath {
                    for m in &p.metrics {
                        learn(n, m, kind == MessageType::DBirth);
                    }
                }
            }
            MessageType::NCmd | MessageType::DCmd => other += 1,
        }
    }
    let mut names = Names {
        seed,
        seen: HashMap::new(),
    };
    let mut groups: BTreeMap<String, PlanGroup> = BTreeMap::new();
    for ((group, node), n) in nodes {
        let group_name = names.get('g', &group);
        let mut plan = PlanNode {
            name: names.get('n', &format!("{group}/{node}")),
            births: n.births,
            deaths: n.deaths,
            seq_gaps: n.seq_gaps,
            data_messages: n.data,
            ..PlanNode::default()
        };
        let mut devices: BTreeMap<String, PlanDevice> = n
            .devices
            .iter()
            .map(|(d, (b, de, da))| {
                (
                    d.clone(),
                    PlanDevice {
                        name: names.get('d', &format!("{group}/{node}/{d}")),
                        births: *b,
                        deaths: *de,
                        data_messages: *da,
                        metrics: Vec::new(),
                    },
                )
            })
            .collect();
        for ((device, metric), (datatype, template, updates)) in n.metrics {
            let m = PlanMetric {
                name: names.get('m', &format!("{group}/{node}/{device:?}/{metric}")),
                datatype,
                template: template.map(|t| names.get('t', &t)),
                updates,
            };
            match device.and_then(|d| devices.get_mut(&d)) {
                Some(d) => d.metrics.push(m),
                None => plan.metrics.push(m),
            }
        }
        plan.devices = devices.into_values().collect();
        groups
            .entry(group_name.clone())
            .or_insert_with(|| PlanGroup {
                name: group_name,
                nodes: Vec::new(),
            })
            .nodes
            .push(plan);
    }
    let span = match (recording.messages.first(), recording.messages.last()) {
        (Some(a), Some(b)) => u64::try_from(b.2 - a.2).unwrap_or(0),
        _ => 0,
    };
    Plan {
        seed,
        duration_ms: span,
        other_messages: other,
        groups: groups.into_values().collect(),
    }
}

fn generated(datatype: u32, n: u64) -> Option<V> {
    use DataType as D;
    Some(match DataType::from_code(datatype) {
        Some(D::Int8 | D::Int16 | D::Int32 | D::UInt8 | D::UInt16 | D::UInt32) => {
            V::IntValue((n % 100) as u32)
        }
        Some(D::Int64 | D::UInt64 | D::DateTime) => V::LongValue(n % 1000),
        Some(D::Float) => V::FloatValue((n % 100) as f32 / 4.0),
        Some(D::Boolean) => V::BooleanValue(n.is_multiple_of(2)),
        Some(D::String | D::Text | D::Uuid) => V::StringValue(format!("v{}", n % 10)),
        Some(D::Bytes | D::File) => V::BytesValue(vec![(n % 256) as u8]),
        Some(D::Double | D::Template) | None => V::DoubleValue((n % 1000) as f64 / 8.0),
    })
}

fn metric(index: usize, m: &PlanMetric, birth: bool, n: u64) -> Metric {
    let datatype = if m.datatype == DataType::Template.code() || m.datatype == 0 {
        DataType::Double.code()
    } else {
        m.datatype
    };
    Metric {
        name: birth.then(|| m.name.clone()),
        alias: Some(index as u64 + 1),
        timestamp: None,
        datatype: Some(datatype),
        is_historical: None,
        is_transient: None,
        is_null: None,
        properties: None,
        value: generated(datatype, n),
    }
}

/// Messages of the look-alike plant, in order: births, data rounds with the planned
/// sequence gaps, deaths followed by rebirths.
pub fn plant(plan: &Plan) -> Vec<(String, Vec<u8>, i64)> {
    let mut out = Vec::new();
    let mut at = 0i64;
    for group in &plan.groups {
        for node in &group.nodes {
            let node_metrics = node.metrics.iter().collect::<Vec<_>>();
            let device_metrics = node
                .devices
                .iter()
                .flat_map(|d| d.metrics.iter().map(move |m| (d, m)))
                .collect::<Vec<_>>();
            let rounds = node
                .data_messages
                .max(
                    node.devices
                        .iter()
                        .map(|d| d.data_messages)
                        .max()
                        .unwrap_or(0),
                )
                .max(1);
            let lives = node.births.max(1);
            let mut seq;
            let mut gaps = node.seq_gaps;
            let mut n = plan.seed;
            for life in 0..lives {
                let mut push = |topic: String, metrics: Vec<Metric>, seq: Option<u64>| {
                    at += 1;
                    out.push((
                        topic,
                        Payload {
                            timestamp: Some(1_700_000_000_000 + at as u64),
                            metrics,
                            seq,
                            uuid: None,
                            body: None,
                        }
                        .encode_to_vec(),
                        at,
                    ));
                };
                seq = 0;
                let mut birth = vec![Metric {
                    name: Some(spec::BD_SEQ_METRIC.into()),
                    alias: None,
                    timestamp: None,
                    datatype: Some(DataType::UInt64.code()),
                    is_historical: None,
                    is_transient: None,
                    is_null: None,
                    properties: None,
                    value: Some(V::LongValue(life % SEQ_VALUES)),
                }];
                birth.extend(
                    node_metrics
                        .iter()
                        .enumerate()
                        .map(|(i, m)| metric(i, m, true, n)),
                );
                push(
                    spec::topic(&group.name, MessageType::NBirth, &node.name, None),
                    birth,
                    Some(seq),
                );
                let offset = node_metrics.len();
                for device in &node.devices {
                    seq = (seq + 1) % SEQ_VALUES;
                    let metrics = device_metrics
                        .iter()
                        .enumerate()
                        .filter(|(_, (d, _))| d.name == device.name)
                        .map(|(i, (_, m))| metric(offset + i, m, true, n))
                        .collect();
                    push(
                        spec::topic(
                            &group.name,
                            MessageType::DBirth,
                            &node.name,
                            Some(&device.name),
                        ),
                        metrics,
                        Some(seq),
                    );
                }
                for _ in 0..rounds.div_ceil(lives) {
                    n = n.wrapping_add(1);
                    // A planned gap skips one sequence number.
                    if gaps > 0 {
                        seq = (seq + 1) % SEQ_VALUES;
                        gaps -= 1;
                    }
                    if !node_metrics.is_empty() {
                        let metrics = node_metrics
                            .iter()
                            .enumerate()
                            .map(|(i, m)| metric(i, m, false, n))
                            .collect();
                        seq = (seq + 1) % SEQ_VALUES;
                        push(
                            spec::topic(&group.name, MessageType::NData, &node.name, None),
                            metrics,
                            Some(seq),
                        );
                    }
                    for device in &node.devices {
                        let metrics = device_metrics
                            .iter()
                            .enumerate()
                            .filter(|(_, (d, _))| d.name == device.name)
                            .map(|(i, (_, m))| metric(offset + i, m, false, n))
                            .collect::<Vec<_>>();
                        if metrics.is_empty() {
                            continue;
                        }
                        seq = (seq + 1) % SEQ_VALUES;
                        push(
                            spec::topic(
                                &group.name,
                                MessageType::DData,
                                &node.name,
                                Some(&device.name),
                            ),
                            metrics,
                            Some(seq),
                        );
                    }
                }
                if life < node.deaths {
                    push(
                        spec::topic(&group.name, MessageType::NDeath, &node.name, None),
                        vec![Metric {
                            name: Some(spec::BD_SEQ_METRIC.into()),
                            alias: None,
                            timestamp: None,
                            datatype: Some(DataType::UInt64.code()),
                            is_historical: None,
                            is_transient: None,
                            is_null: None,
                            properties: None,
                            value: Some(V::LongValue(life % SEQ_VALUES)),
                        }],
                        None,
                    );
                }
            }
        }
    }
    out
}
