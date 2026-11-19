//! Real plant first: record what a broker sends (read only), replay a recording into a
//! loopback broker in order, and shape a recording into a look-alike plan whose every
//! name and value is replaced, then play that plan as a generated plant.
use super::session::{Endpoint, Subscription};
use kyubi_sparkplug::proto::{self as proto, Metric, Payload, metric::Value as V};
use kyubi_sparkplug::{BD_SEQ_METRIC, MessageType, NAMESPACE, topic::format};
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
fn unhex(text: &str) -> Result<Vec<u8>, String> {
    if !text.len().is_multiple_of(2) {
        return Err("odd payload hex".into());
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).map_err(|_| "invalid payload hex".into()))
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
pub fn refuse_inside_repo(path: &Path) -> Result<(), String> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let parent = parent
        .canonicalize()
        .map_err(|_| "The recording folder must exist".to_owned())?;
    if parent.ancestors().any(|a| a.join(".git").exists()) {
        return Err("A recording is never written inside a repository".into());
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
) -> Result<Seal, String> {
    refuse_inside_repo(out)?;
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(out)
        .map_err(|e| format!("Cannot create the recording: {}", e.kind()))?;
    // File writes stay off the async workers: one writer thread, a bounded queue.
    let (tx, rx) =
        std::sync::mpsc::sync_channel::<(Line, Option<tokio::sync::oneshot::Sender<bool>>)>(64);
    let writer = std::thread::spawn(move || -> Result<(), String> {
        let mut w = std::io::BufWriter::new(file);
        for (line, done) in rx {
            let text = serde_json::to_string(&line).map_err(|e| e.to_string())?;
            let ok = writeln!(w, "{text}").and_then(|()| w.flush()).is_ok();
            let seal = matches!(line, Line::Seal(_));
            if seal && ok {
                w.get_ref().sync_all().map_err(|e| e.kind().to_string())?;
            }
            if let Some(done) = done {
                let _ = done.send(ok);
            }
            if !ok {
                return Err("Recording write failed".into());
            }
        }
        Ok(())
    });
    let send = |line: Line| -> Result<tokio::sync::oneshot::Receiver<bool>, String> {
        let (done, wait) = tokio::sync::oneshot::channel();
        tx.send((line, Some(done)))
            .map_err(|_| "Recording writer stopped".to_owned())?;
        Ok(wait)
    };
    send(Line::Header(Header {
        format: FORMAT.into(),
        version: 1,
        filters: filters.to_vec(),
        started_ms: now_ms(),
    }))?
    .await
    .map_err(|_| "Recording writer stopped".to_owned())?;
    let mut subscription = Subscription::open(endpoint, filters)
        .await
        .map_err(|f| format!("Broker refused the recorder: {f:?}"))?;
    let acker = subscription.acker();
    let end = Instant::now() + bounds.duration;
    let (mut head, mut messages, mut bytes) = (String::new(), 0u64, 0u64);
    loop {
        let Some(publish) = subscription
            .next(end)
            .await
            .map_err(|f| format!("Broker connection ended: {f:?}"))?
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
        }))?
        .await
        .unwrap_or(false);
        if !written {
            return Err("Recording write failed".into());
        }
        acker.ack(&publish);
        messages += 1;
        bytes += publish.payload.len() as u64;
    }
    subscription.close(Duration::from_secs(1)).await;
    let seal = Seal {
        messages,
        bytes,
        head,
    };
    let sealed = send(Line::Seal(seal.clone()))?.await.unwrap_or(false);
    drop(tx);
    writer
        .join()
        .map_err(|_| "Recording writer stopped".to_owned())??;
    if !sealed {
        return Err("Recording seal failed".into());
    }
    Ok(seal)
}

/// Read and verify a recording: every chain hash, the counts and the seal.
/// # Errors
/// The file is unreadable, tampered with, truncated or unsealed.
pub fn read(path: &Path, max_bytes: u64) -> Result<Recording, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("Cannot open: {}", e.kind()))?;
    if file.metadata().map_err(|e| e.kind().to_string())?.len() > max_bytes {
        return Err("Recording exceeds the read bound".into());
    }
    let mut header = None;
    let mut seal = None;
    let mut messages = Vec::new();
    let mut head = String::new();
    let mut bytes = 0u64;
    for line in std::io::BufReader::new(file).lines() {
        let line = line.map_err(|e| e.kind().to_string())?;
        if seal.is_some() {
            return Err("Data after the seal".into());
        }
        match serde_json::from_str::<Line>(&line).map_err(|_| "Malformed recording line")? {
            Line::Header(h) if header.is_none() && h.format == FORMAT && h.version == 1 => {
                header = Some(h);
            }
            Line::Message(e) if header.is_some() => {
                let payload = unhex(&e.payload)?;
                head = chain(&head, &e.topic, &payload, e.qos, e.retain, e.received_ms);
                if head != e.hash {
                    return Err("Recording chain broken".into());
                }
                bytes += payload.len() as u64;
                messages.push((e.topic, payload, e.received_ms));
            }
            Line::Seal(s) if header.is_some() => {
                if s.head != head || s.messages != messages.len() as u64 || s.bytes != bytes {
                    return Err("Recording seal does not match".into());
                }
                seal = Some(s);
            }
            _ => return Err("Unexpected recording line".into()),
        }
    }
    Ok(Recording {
        header: header.ok_or("Recording has no header")?,
        messages,
        seal: seal.ok_or("Recording is not sealed")?,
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

/// Replay session values and waits, all from the package policy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pace {
    /// Largest packet written.
    pub max_packet_bytes: usize,
    /// MQTT keep-alive, whole seconds.
    pub keep_alive: Duration,
    /// Messages in flight before the next one waits.
    pub inflight: u16,
    /// Longest wait for the broker to take one message, and for the last PUBACK.
    pub ack_wait: Duration,
    /// Longest wait for an orderly DISCONNECT.
    pub close_wait: Duration,
}

/// Aborts the acknowledgement task on every way out, so none outlives the replay.
struct AbortOnDrop(tokio::task::JoinHandle<()>);
impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Publish messages into a loopback broker in order at QoS 1, waiting for every PUBACK.
/// Every wait is bounded by `pace`; nothing keeps running once this returns.
/// # Errors
/// The broker is not on loopback, stalls past the wait, or does not acknowledge every message.
pub async fn publish(
    broker: SocketAddr,
    client_id: &str,
    messages: &[(String, Vec<u8>, i64)],
    speed: Speed,
    pace: Pace,
) -> Result<u64, String> {
    if !broker.ip().is_loopback() {
        return Err("Replay and look-alike plants publish to a loopback broker only".into());
    }
    let mut options = MqttOptions::new(client_id, broker.ip().to_string(), broker.port());
    options
        .set_keep_alive(pace.keep_alive)
        .set_max_packet_size(pace.max_packet_bytes, pace.max_packet_bytes)
        .set_inflight(pace.inflight.max(1));
    let (client, mut events) = AsyncClient::new(options, usize::from(pace.inflight.max(1)));
    let counter = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let counted = counter.clone();
    let (done_tx, mut done) = tokio::sync::watch::channel(false);
    let acks = AbortOnDrop(tokio::spawn(async move {
        while let Ok(event) = events.poll().await {
            if matches!(event, Event::Incoming(Packet::PubAck(_))) {
                counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                done_tx.send_replace(true);
            }
        }
        done_tx.send_replace(true);
    }));
    let started = Instant::now();
    let first = messages.first().map_or(0, |m| m.2);
    for (topic, payload, at) in messages {
        if let Speed::Times(factor) = speed
            && factor > 0.0
        {
            let offset = Duration::from_secs_f64(((at - first).max(0) as f64 / 1000.0) / factor);
            tokio::time::sleep_until(started + offset).await;
        }
        tokio::time::timeout(
            pace.ack_wait,
            client.publish(topic.clone(), QoS::AtLeastOnce, false, payload.clone()),
        )
        .await
        .map_err(|_| "The broker stopped taking messages".to_owned())?
        .map_err(|e| e.to_string())?;
    }
    let total = messages.len() as u64;
    // Wait for every acknowledgement (woken by each one), then leave cleanly.
    let deadline = Instant::now() + pace.ack_wait;
    while counter.load(std::sync::atomic::Ordering::SeqCst) < total && !acks.0.is_finished() {
        if tokio::time::timeout_at(deadline, done.changed())
            .await
            .is_err()
        {
            break;
        }
    }
    let _ = client.try_disconnect();
    let _ = tokio::time::timeout(pace.close_wait, async {
        while !acks.0.is_finished() {
            if done.changed().await.is_err() {
                break;
            }
        }
    })
    .await;
    let acked = counter.load(std::sync::atomic::Ordering::SeqCst);
    if acked != total {
        return Err(format!("Broker acknowledged {acked} of {total}"));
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
        let (Some(&NAMESPACE), Some(group), Some(kind), Some(node)) =
            (parts.first(), parts.get(1), parts.get(2), parts.get(3))
        else {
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
        if *kind != MessageType::NDeath.as_str()
            && let Some(seq) = p.seq
        {
            if *kind != MessageType::NBirth.as_str() && n.next_seq.is_some_and(|e| e != seq) {
                n.seq_gaps += 1;
            }
            n.next_seq = Some((seq + 1) % 256);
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
        match *kind {
            "NBIRTH" => {
                n.births += 1;
                n.aliases.clear();
                for m in &p.metrics {
                    learn(n, m, true);
                }
            }
            "NDEATH" => n.deaths += 1,
            "NDATA" => {
                n.data += 1;
                for m in &p.metrics {
                    learn(n, m, false);
                }
            }
            "DBIRTH" | "DDEATH" | "DDATA" => {
                let Some(d) = device.clone() else {
                    other += 1;
                    continue;
                };
                let stats = n.devices.entry(d).or_default();
                match *kind {
                    "DBIRTH" => stats.0 += 1,
                    "DDEATH" => stats.1 += 1,
                    _ => stats.2 += 1,
                }
                if *kind != "DDEATH" {
                    for m in &p.metrics {
                        learn(n, m, *kind == "DBIRTH");
                    }
                }
            }
            _ => other += 1,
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
    Some(match datatype {
        1..=3 | 5..=7 => V::IntValue((n % 100) as u32),
        4 | 8 | 13 => V::LongValue(n % 1000),
        9 => V::FloatValue((n % 100) as f32 / 4.0),
        11 => V::BooleanValue(n.is_multiple_of(2)),
        12 | 14 | 15 => V::StringValue(format!("v{}", n % 10)),
        17 | 18 => V::BytesValue(vec![(n % 256) as u8]),
        _ => V::DoubleValue((n % 1000) as f64 / 8.0),
    })
}

fn metric(index: usize, m: &PlanMetric, birth: bool, n: u64) -> Metric {
    let datatype = if m.datatype == 19 || m.datatype == 0 {
        10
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
                    name: Some(BD_SEQ_METRIC.into()),
                    alias: None,
                    timestamp: None,
                    datatype: Some(8),
                    is_historical: None,
                    is_transient: None,
                    is_null: None,
                    properties: None,
                    value: Some(V::LongValue(life % 256)),
                }];
                birth.extend(
                    node_metrics
                        .iter()
                        .enumerate()
                        .map(|(i, m)| metric(i, m, true, n)),
                );
                push(
                    format(&group.name, MessageType::NBirth, &node.name, None),
                    birth,
                    Some(seq),
                );
                let offset = node_metrics.len();
                for device in &node.devices {
                    seq = (seq + 1) % 256;
                    let metrics = device_metrics
                        .iter()
                        .enumerate()
                        .filter(|(_, (d, _))| d.name == device.name)
                        .map(|(i, (_, m))| metric(offset + i, m, true, n))
                        .collect();
                    push(
                        format(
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
                        seq = (seq + 1) % 256;
                        gaps -= 1;
                    }
                    if !node_metrics.is_empty() {
                        let metrics = node_metrics
                            .iter()
                            .enumerate()
                            .map(|(i, m)| metric(i, m, false, n))
                            .collect();
                        seq = (seq + 1) % 256;
                        push(
                            format(&group.name, MessageType::NData, &node.name, None),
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
                        seq = (seq + 1) % 256;
                        push(
                            format(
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
                        format(&group.name, MessageType::NDeath, &node.name, None),
                        vec![Metric {
                            name: Some(BD_SEQ_METRIC.into()),
                            alias: None,
                            timestamp: None,
                            datatype: Some(8),
                            is_historical: None,
                            is_transient: None,
                            is_null: None,
                            properties: None,
                            value: Some(V::LongValue(life % 256)),
                        }],
                        None,
                    );
                }
            }
        }
    }
    out
}
