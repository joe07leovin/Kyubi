//! Source-v3 dispatch: settings, channel admission, streaming reads, discovery and setup.
//! Read positions are kept per topic partition in the package data directory and moved
//! only when the host sends the matching sealed-through receipt: it may repeat after a crash, never skips.
use crate::{
    Policy,
    client::{Budgets, Cluster, Fault},
    wire::{self, Batch, FetchRequest, Metadata},
};
use async_trait::async_trait;
use base64::Engine as _;
use kyubi_core::{
    GapCause, QualityClass,
    adapter_capabilities::DiscoveredChannel,
    adapter_source::*,
    adapter_versions::PeerVersion,
    connection_setup::{SetupDraft, SetupReport},
    operations::LinkState,
};
use kyubi_source_position::Positions;
use kyubi_source_process::server::{Backend, EventsBudget, ReplyBudget, RequestContext};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    path::PathBuf,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::time::Instant;

/// Encodings an operator may declare for a topic channel.
const ENCODINGS: [&str; 3] = ["bytes", "utf8", "json"];
/// Kafka error codes after which fresh metadata (a new leader) resolves the problem.
const REROUTE: [i16; 8] = [3, 5, 6, 9, 56, 74, 75, 100];

/// What one reading carries.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Payload {
    /// One JSON object per record: topic, partition, offset, time, key, value, headers.
    Record,
    /// The exact value bytes only.
    Value,
}
/// Validated connection settings.
struct Settings {
    brokers: Vec<String>,
    client: String,
    /// Where a partition without a stored position starts at the first connect.
    start: i64,
    payload: Payload,
}
fn settings(draft: &SetupDraft) -> Result<Settings, SourceFailure> {
    crate::declaration()
        .map_err(|_| SourceFailure::Configuration)?
        .validate_draft_details(draft)
        .map_err(|_| SourceFailure::Configuration)?;
    let value = |key: &str| draft.values.get(key).map(String::as_str).unwrap_or("");
    if value("security_protocol") != "plaintext" {
        return Err(SourceFailure::Configuration);
    }
    let brokers: Vec<String> = value("brokers")
        .split(',')
        .map(str::trim)
        .map(str::to_owned)
        .collect();
    for broker in &brokers {
        let (host, port) = broker
            .rsplit_once(':')
            .ok_or(SourceFailure::Configuration)?;
        if host.is_empty()
            || host.contains(['@', '/', ' '])
            || port.parse::<u16>().map_or(true, |p| p == 0)
        {
            return Err(SourceFailure::Configuration);
        }
    }
    let client = value("client_id").to_owned();
    if client.is_empty() || client.chars().any(char::is_control) {
        return Err(SourceFailure::Configuration);
    }
    let start = match value("start") {
        "earliest" => wire::EARLIEST,
        "latest" => wire::LATEST,
        _ => return Err(SourceFailure::Configuration),
    };
    let payload = match value("payload") {
        "record" => Payload::Record,
        "value" => Payload::Value,
        _ => return Err(SourceFailure::Configuration),
    };
    Ok(Settings {
        brokers,
        client,
        start,
        payload,
    })
}
/// Kafka's own topic-name rule.
fn topic_name(topic: &str) -> bool {
    !topic.is_empty()
        && topic.len() <= 249
        && topic != "."
        && topic != ".."
        && topic
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}
fn wall_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .unwrap_or(0)
}
fn policy() -> Result<Policy, SourceFailure> {
    crate::policy().map_err(|_| SourceFailure::Configuration)
}

/// Read position of one partition. `next` is the next offset this session expects.
struct Partition {
    leader: i32,
    next: i64,
}
/// A partition: selected channel index and partition number.
type Key = (usize, i32);
/// The stored position of one topic partition inside this source's data directory.
fn position_key(topic: &str, partition: i32) -> String {
    format!("native-kafka-in/topic/{topic}/partition/{partition}")
}
/// One queued event and the partition position reached once it is handed over. An entry
/// without an event only moves a position (batches without data, a new start point).
struct Queued {
    event: Option<WireEvent>,
    mark: Option<(Key, i64)>,
}
/// One record as a reading in `record` payload mode. Field order is fixed, so a repeat
/// of the same record is byte-identical.
#[derive(serde::Serialize)]
struct RecordJson<'a> {
    topic: &'a str,
    partition: i32,
    offset: i64,
    timestamp_ms: Option<i64>,
    key: Option<String>,
    value: Option<String>,
    headers: Vec<(&'a str, Option<String>)>,
}
fn record_json(topic: &str, partition: i32, record: &wire::Record) -> Option<Vec<u8>> {
    let encode = |bytes: &Option<Vec<u8>>| {
        bytes
            .as_ref()
            .map(|b| base64::engine::general_purpose::STANDARD.encode(b))
    };
    let headers = record
        .headers
        .iter()
        .map(|(name, value)| Some((std::str::from_utf8(name).ok()?, encode(value))))
        .collect::<Option<Vec<_>>>()?;
    serde_json::to_vec(&RecordJson {
        topic,
        partition,
        offset: record.offset,
        timestamp_ms: record.timestamp,
        key: encode(&record.key),
        value: encode(&record.value),
        headers,
    })
    .ok()
}

struct Active {
    policy: Policy,
    purpose: SourcePurpose,
    channels: Vec<WireChannel>,
    topics: Vec<String>,
    cluster: Cluster,
    connected: bool,
    stale: bool,
    start: i64,
    payload: Payload,
    partitions: BTreeMap<Key, Partition>,
    positions: Option<Positions>,
    /// Positions reached by the events of the last reply, stored on the sealed-through receipt.
    handed: BTreeMap<Key, i64>,
    offered: Option<String>,
    /// Positions already stored.
    saved: BTreeMap<Key, i64>,
    refresh: Instant,
    retry: Instant,
    pending: VecDeque<Queued>,
    last_seen: Vec<i64>,
    stopping: bool,
    finished: bool,
    discovery: Option<Vec<DiscoveredChannel>>,
    cursor: usize,
}
impl Active {
    fn new(
        policy: Policy,
        settings: Settings,
        purpose: SourcePurpose,
        channels: Vec<WireChannel>,
        positions: Option<Positions>,
    ) -> Self {
        let budgets = Budgets {
            client: settings.client,
            frame_bytes: policy.frame_bytes.get(),
            timeout: Duration::from_millis(policy.timeout_ms.get()),
        };
        let now = wall_ms();
        Self {
            topics: channels.iter().map(|c| c.address.clone()).collect(),
            last_seen: vec![now; channels.len()],
            cluster: Cluster::new(settings.brokers, budgets),
            start: settings.start,
            payload: settings.payload,
            policy,
            purpose,
            channels,
            connected: false,
            stale: false,
            partitions: BTreeMap::new(),
            positions,
            handed: BTreeMap::new(),
            offered: None,
            saved: BTreeMap::new(),
            refresh: Instant::now(),
            retry: Instant::now(),
            pending: VecDeque::new(),
            stopping: false,
            finished: false,
            discovery: None,
            cursor: 0,
        }
    }
    fn gap_event(&self, channel: usize, cause: GapCause) -> WireEvent {
        WireEvent::Gap {
            channel: self.channels[channel].clone(),
            cause: cause.code(),
            last_seen_ms: self.last_seen[channel],
            detected_at_ms: wall_ms(),
        }
    }
    fn gap(&mut self, channel: usize, cause: GapCause, mark: Option<(Key, i64)>) {
        let event = Some(self.gap_event(channel, cause));
        self.pending.push_back(Queued { event, mark });
    }
    /// The stored next offset of a partition, if any. A damaged position is an error.
    fn stored(&self, key: Key) -> Result<Option<i64>, Fault> {
        Ok(self.saved.get(&key).copied())
    }
    /// Store only the positions covered by the matching durable receipt.
    fn store_handed(&mut self) -> Result<(), SourceFailure> {
        for (key, next) in std::mem::take(&mut self.handed) {
            if self.saved.get(&key) == Some(&next) {
                continue;
            }
            self.positions
                .as_ref()
                .ok_or(SourceFailure::Configuration)?
                .save(&position_key(&self.topics[key.0], key.1), &next.to_string())
                .map_err(|_| SourceFailure::Uncertain)?;
            self.saved.insert(key, next);
        }
        Ok(())
    }
    /// Connection loss: one source-wide loss report per failed attempt; the host keeps
    /// exactly one open gap per channel and counts the attempts.
    fn lost(&mut self) {
        self.connected = false;
        self.cluster.disconnect();
        self.pending.push_back(Queued {
            event: Some(WireEvent::Loss {
                cause: GapCause::Disconnected.code(),
            }),
            mark: None,
        });
        self.retry = Instant::now() + Duration::from_millis(self.policy.retry_ms.get());
        if self.stopping {
            self.finished = true;
        }
    }
    /// Read metadata for the selected topics and position every partition. A stored
    /// position is fetched from (a record may repeat, none is skipped). Without one,
    /// partitions seen at the first connect start where the `start` setting says;
    /// partitions that appear later start at their oldest record; known partitions keep
    /// their expected offset.
    async fn connect(&mut self) -> Result<(), Fault> {
        let metadata = self.cluster.metadata(Some(&self.topics)).await?;
        let mut first: BTreeMap<i32, wire::ByTopic<(i32, i64)>> = BTreeMap::new();
        let initial = self.partitions.is_empty();
        self.stale = false;
        for (index, topic) in self.topics.iter().enumerate() {
            let meta = metadata
                .topics
                .iter()
                .find(|t| &t.name == topic)
                .ok_or_else(|| Fault::MissingTopic(topic.clone()))?;
            if meta.error == wire::UNKNOWN_TOPIC_OR_PARTITION {
                return Err(Fault::MissingTopic(topic.clone()));
            }
            if meta.error != wire::NONE {
                self.stale = true;
                continue;
            }
            for p in &meta.partitions {
                let leader = if p.error == wire::NONE { p.leader } else { -1 };
                self.stale |= leader < 0;
                let key = (index, p.partition);
                match self.partitions.get_mut(&key) {
                    Some(known) => known.leader = leader,
                    None if leader >= 0 => {
                        if let Some(next) = self.stored(key)? {
                            self.saved.insert(key, next);
                            self.partitions.insert(key, Partition { leader, next });
                            continue;
                        }
                        let at = if initial { self.start } else { wire::EARLIEST };
                        let group = first.entry(leader).or_default();
                        match group.iter_mut().find(|(t, _)| t == topic) {
                            Some((_, parts)) => parts.push((p.partition, at)),
                            None => group.push((topic.clone(), vec![(p.partition, at)])),
                        }
                    }
                    None => {}
                }
            }
        }
        for (leader, request) in first {
            for (topic, parts) in self.cluster.list_offsets(leader, &request).await? {
                let Some(index) = self.topics.iter().position(|t| *t == topic) else {
                    continue;
                };
                for part in parts {
                    if part.error == wire::NONE {
                        let key = (index, part.partition);
                        self.partitions.insert(
                            key,
                            Partition {
                                leader,
                                next: part.offset,
                            },
                        );
                        // The start point is stored like any position: after a handover.
                        self.pending.push_back(Queued {
                            event: None,
                            mark: Some((key, part.offset)),
                        });
                    } else {
                        self.stale = true;
                    }
                }
            }
        }
        self.connected = true;
        self.refresh =
            Instant::now() + Duration::from_millis(self.policy.metadata_refresh_ms.get());
        Ok(())
    }
    /// Observed representation: the declared encoding when the payload fits it, else
    /// bytes. In `record` mode the payload is the record's JSON object.
    fn reading(&mut self, key: Key, record: wire::Record) {
        let index = key.0;
        let mark = Some((key, record.offset + 1));
        let selected = self.channels[index].clone();
        let tombstone = record.value.is_none();
        let timestamp = record.timestamp;
        let payload = match self.payload {
            Payload::Value => record.value,
            Payload::Record => record_json(&self.topics[index], key.1, &record),
        };
        let Some(payload) = payload.or((self.payload == Payload::Value).then(Vec::new)) else {
            // A header name that is not text cannot be carried in the record object.
            self.gap(index, GapCause::EncodeFailure, mark);
            return;
        };
        if payload.len() > self.policy.max_value_bytes.get() {
            self.gap(index, GapCause::EncodeFailure, mark);
            return;
        }
        let fits = match selected.encoding.as_str() {
            "utf8" => std::str::from_utf8(&payload).is_ok(),
            "json" => serde_json::from_slice::<&serde_json::value::RawValue>(&payload).is_ok(),
            _ => true,
        };
        let mut channel = selected.clone();
        if !fits {
            channel.encoding = "bytes".into();
        }
        self.last_seen[index] = wall_ms();
        self.pending.push_back(Queued {
            event: Some(WireEvent::Reading {
                selected,
                sample: WireSample {
                    channel,
                    payload,
                    source_time_ms: timestamp,
                    quality: Some(QualityClass::Good.code()),
                    status: tombstone.then_some(1),
                },
            }),
            mark,
        });
    }
    /// Apply one partition's batches: readings go to `pending`, loss causes to `causes`.
    fn apply(&mut self, key: Key, batches: Vec<Batch>, causes: &mut BTreeSet<(usize, u8)>) {
        let Some(mut next) = self.partitions.get(&key).map(|p| p.next) else {
            return;
        };
        for batch in batches {
            let (first, end) = match &batch {
                Batch::Data { next, records } => {
                    (records.first().map_or(*next, |r| r.offset), *next)
                }
                Batch::Control { first, next } | Batch::Unreadable { first, next, .. } => {
                    (*first, *next)
                }
            };
            if end <= next {
                continue; // Entirely before the expected offset (whole-batch fetch).
            }
            if first > next && !matches!(batch, Batch::Unreadable { .. }) {
                causes.insert((key.0, GapCause::Overflow.code()));
            }
            match batch {
                Batch::Data { records, .. } => {
                    for record in records {
                        if record.offset < next {
                            continue;
                        }
                        if record.offset > next {
                            causes.insert((key.0, GapCause::Overflow.code()));
                        }
                        next = record.offset + 1;
                        self.reading(key, record);
                    }
                    if end > next {
                        // Offsets removed inside the batch (compaction) are records not seen.
                        causes.insert((key.0, GapCause::Overflow.code()));
                    }
                }
                Batch::Control { .. } => {}
                Batch::Unreadable { .. } => {
                    causes.insert((key.0, GapCause::EncodeFailure.code()));
                }
            }
            next = end;
        }
        if let Some(p) = self.partitions.get_mut(&key) {
            p.next = next;
        }
    }
    /// One fetch per partition leader; records and per-channel losses go to `pending`.
    async fn fetch_round(&mut self) -> Result<(), Fault> {
        if self.stale || Instant::now() >= self.refresh {
            self.connect().await?;
        }
        let mut leaders: BTreeMap<i32, Vec<(usize, i32, i64)>> = BTreeMap::new();
        for ((index, partition), p) in &self.partitions {
            if p.leader >= 0 {
                leaders
                    .entry(p.leader)
                    .or_default()
                    .push((*index, *partition, p.next));
            }
        }
        let mut causes = BTreeSet::new();
        let mut fetched = BTreeSet::new();
        for (leader, parts) in leaders {
            let mut topics: wire::ByTopic<(i32, i64, i32)> = Vec::new();
            for (index, partition, offset) in parts {
                let entry = (
                    partition,
                    offset,
                    i32::try_from(self.policy.partition_max_bytes.get()).unwrap_or(i32::MAX),
                );
                match topics.iter_mut().find(|(t, _)| *t == self.topics[index]) {
                    Some((_, list)) => list.push(entry),
                    None => topics.push((self.topics[index].clone(), vec![entry])),
                }
            }
            let request = FetchRequest {
                max_wait_ms: i32::try_from(self.policy.max_wait_ms.get()).unwrap_or(i32::MAX),
                max_bytes: i32::try_from(self.policy.max_bytes.get()).unwrap_or(i32::MAX),
                topics,
            };
            for (topic, parts) in self.cluster.fetch(leader, &request).await? {
                let Some(index) = self.topics.iter().position(|t| *t == topic) else {
                    continue;
                };
                for part in parts {
                    let key = (index, part.partition);
                    fetched.insert(key);
                    match part.error {
                        wire::NONE => {
                            let batches = wire::decode_batches(&part.records)?;
                            self.apply(key, batches, &mut causes);
                        }
                        wire::OFFSET_OUT_OF_RANGE => {
                            self.reposition(leader, key).await?;
                            causes.insert((index, GapCause::Overflow.code()));
                        }
                        code if REROUTE.contains(&code) => self.stale = true,
                        code => return Err(Fault::Broker(code)),
                    }
                }
            }
        }
        for (index, cause) in causes {
            if let Some(cause) = GapCause::from_code(cause) {
                self.gap(index, cause, None);
            }
        }
        // Positions past batches without readings (markers, unreadable, holes, a
        // retention jump) move only once the gaps above were handed over.
        for key in fetched {
            if let Some(p) = self.partitions.get(&key) {
                let mark = Some((key, p.next));
                self.pending.push_back(Queued { event: None, mark });
            }
        }
        Ok(())
    }
    /// After OFFSET_OUT_OF_RANGE (the caller records an overflow gap): continue from
    /// the oldest retained record, whether the position was behind it (records deleted
    /// by retention) or ahead of the log end (truncated or recreated): never skip.
    async fn reposition(&mut self, leader: i32, key: Key) -> Result<(), Fault> {
        let topic = self.topics[key.0].clone();
        let answer = self
            .cluster
            .list_offsets(leader, &vec![(topic, vec![(key.1, wire::EARLIEST)])])
            .await?;
        let part = answer
            .into_iter()
            .flat_map(|(_, parts)| parts)
            .find(|p| p.partition == key.1)
            .ok_or(Fault::Malformed("missing partition offset"))?;
        if part.error != wire::NONE {
            self.stale = true;
            return Ok(());
        }
        if let Some(p) = self.partitions.get_mut(&key) {
            p.next = part.offset;
        }
        Ok(())
    }
    async fn read(
        &mut self,
        limit: usize,
        ctx: RequestContext,
    ) -> Result<SourceResult, SourceFailure> {
        if limit == 0 || self.purpose != SourcePurpose::Collect {
            return Err(SourceFailure::Configuration);
        }
        if self.offered.is_some() {
            return Err(SourceFailure::Configuration);
        }
        let waiting = !self.pending.iter().any(|q| q.event.is_some());
        if waiting && !self.finished && !self.stopping {
            if !self.connected {
                let wait = Duration::from_millis(u64::from(self.policy.max_wait_ms.get()));
                tokio::time::sleep_until(self.retry.min(Instant::now() + wait)).await;
                if Instant::now() >= self.retry {
                    match self.connect().await {
                        Ok(()) => {}
                        Err(Fault::Position) => return Err(SourceFailure::Uncertain),
                        Err(_) => self.lost(),
                    }
                }
            }
            if self.connected {
                match self.fetch_round().await {
                    Ok(()) => {}
                    Err(Fault::Position) => return Err(SourceFailure::Uncertain),
                    Err(_) => self.lost(),
                }
            }
        }
        let mut budget = EventsBudget::positioned(ctx, self.policy.position_bytes.get())?;
        let mut events = Vec::new();
        let mut handed = BTreeMap::new();
        while let Some(Queued { event, mark }) = self.pending.pop_front() {
            let Some(event) = event else {
                handed.extend(mark);
                continue;
            };
            if events.len() >= limit {
                self.pending.push_front(Queued {
                    event: Some(event),
                    mark,
                });
                break;
            }
            if budget.admit(&event) {
                events.push(event);
                handed.extend(mark);
                continue;
            }
            if !events.is_empty() {
                self.pending.push_front(Queued {
                    event: Some(event),
                    mark,
                });
                break;
            }
            // A single reading larger than the reply frame cannot be carried: report it
            // as an encode-failure gap for its channel rather than stalling or dropping it.
            let WireEvent::Reading { selected, .. } = event else {
                return Err(SourceFailure::Budget);
            };
            let index = self
                .channels
                .iter()
                .position(|c| *c == selected)
                .ok_or(SourceFailure::Budget)?;
            let gap = Some(self.gap_event(index, GapCause::EncodeFailure));
            self.pending.push_front(Queued { event: gap, mark });
        }
        self.handed = handed;
        let batch = SourceResult::Events {
            events,
            link: if self.connected {
                LinkState::Up
            } else {
                LinkState::Down
            },
            finished: self.finished && self.pending.is_empty(),
            issue: None,
        };
        if self.handed.is_empty() {
            Ok(batch)
        } else {
            let mut checkpoint = self.saved.clone();
            checkpoint.extend(self.handed.clone());
            let token = serde_json::to_string(&checkpoint.into_iter().collect::<Vec<_>>())
                .map_err(|_| SourceFailure::Configuration)?;
            kyubi_core::source_position::validate_token(&token, self.policy.position_bytes.get())
                .map_err(|_| SourceFailure::Budget)?;
            self.offered = Some(token.clone());
            Ok(SourceResult::Positioned {
                batch: Box::new(batch),
                token,
            })
        }
    }
    async fn browse(
        &mut self,
        cursor: Option<String>,
        limit: usize,
        ctx: RequestContext,
    ) -> Result<SourceResult, SourceFailure> {
        let expected = (self.cursor != 0).then(|| self.cursor.to_string());
        if self.purpose != SourcePurpose::Browse || limit == 0 || cursor != expected {
            return Err(SourceFailure::Configuration);
        }
        if self.discovery.is_none() {
            let metadata = self
                .cluster
                .metadata(None)
                .await
                .map_err(|_| SourceFailure::Unreachable)?;
            self.cluster.disconnect();
            self.discovery = Some(discovered(&self.policy, &metadata)?);
        }
        let rows = self
            .discovery
            .as_ref()
            .ok_or(SourceFailure::Configuration)?;
        let mut budget = ReplyBudget::new(
            ctx,
            SourceResult::Browsed {
                channels: vec![],
                names: vec![],
                issues: vec![],
                next: Some(usize::MAX.to_string()),
                complete: false,
            },
        )?;
        let mut channels = Vec::new();
        let mut names = Vec::new();
        for row in rows.iter().skip(self.cursor).take(limit) {
            if !budget.admit_pair(&row.channel, row) {
                if channels.is_empty() {
                    return Err(SourceFailure::Budget);
                }
                break;
            }
            channels.push(row.channel.clone());
            names.push(row.clone());
        }
        self.cursor += channels.len();
        let complete = self.cursor == rows.len();
        Ok(SourceResult::Browsed {
            channels,
            names,
            issues: vec![],
            next: (!complete).then(|| self.cursor.to_string()),
            complete,
        })
    }
}
fn discovered(
    policy: &Policy,
    metadata: &Metadata,
) -> Result<Vec<DiscoveredChannel>, SourceFailure> {
    let mut topics: Vec<_> = metadata
        .topics
        .iter()
        .filter(|t| t.error == wire::NONE && !t.internal && topic_name(&t.name))
        .collect();
    if topics.len() > policy.browse_topics.get() {
        return Err(SourceFailure::Budget);
    }
    topics.sort_by(|a, b| a.name.cmp(&b.name));
    topics
        .into_iter()
        .map(|t| {
            let channel =
                crate::channel(&t.name, "bytes").map_err(|_| SourceFailure::Configuration)?;
            Ok(DiscoveredChannel {
                channel,
                name: t.name.clone(),
                display_name: format!("{} ({} partitions)", t.name, t.partitions.len()),
                path: vec![],
                properties: [("partitions".to_owned(), t.partitions.len().to_string())].into(),
                hints: Default::default(),
            })
        })
        .collect()
}
fn admit_channels(
    policy: &Policy,
    payload: Payload,
    channels: &[WireChannel],
) -> Result<(), SourceFailure> {
    let mut seen = BTreeSet::new();
    for c in channels {
        let encoding = match payload {
            Payload::Record => c.encoding == "json",
            Payload::Value => ENCODINGS.contains(&c.encoding.as_str()),
        };
        if c.protocol.namespace != policy.namespace
            || !topic_name(&c.address)
            || !encoding
            || !c.settings.is_empty()
            || !seen.insert(c.address.as_str())
        {
            return Err(SourceFailure::Configuration);
        }
    }
    Ok(())
}
fn refused(fault: Fault) -> SourceFailure {
    match fault {
        Fault::MissingTopic(_) => SourceFailure::Configuration,
        Fault::Broker(wire::UNSUPPORTED_VERSION) => SourceFailure::Unsupported,
        Fault::Position => SourceFailure::Uncertain,
        _ => SourceFailure::Unreachable,
    }
}

/// Package-local session. Exactly one open session per process. Without a data
/// directory, collection is refused: positions could not be kept.
#[derive(Default)]
pub struct Native {
    data: Option<PathBuf>,
    active: Option<Active>,
}
impl Native {
    /// A session storing read positions under `data` (the package data directory).
    pub fn new(data: PathBuf) -> Self {
        Self {
            data: Some(data),
            active: None,
        }
    }
    /// A session whose data directory comes from the host invocation.
    pub fn from_environment() -> Result<Self, String> {
        let data = std::env::var_os(DATA_DIRECTORY_ENV).map(PathBuf::from);
        if data.as_ref().is_some_and(|path| !path.is_absolute()) {
            return Err("Package data path must be absolute".into());
        }
        Ok(Self { data, active: None })
    }
    async fn dispatch(
        &mut self,
        operation: SourceOperation,
        ctx: RequestContext,
    ) -> Result<SourceResult, SourceFailure> {
        match operation {
            SourceOperation::Describe {} => Ok(SourceResult::Described {
                id: crate::declaration()
                    .map_err(|_| SourceFailure::Configuration)?
                    .id,
                version: env!("CARGO_PKG_VERSION").into(),
                capabilities: crate::capabilities(),
                protocols: vec![WireProtocol {
                    namespace: policy()?.namespace,
                }],
                credentials: vec![],
            }),
            SourceOperation::Validate { settings: draft } => {
                if self.active.is_some() {
                    return Err(SourceFailure::Configuration);
                }
                let policy = policy()?;
                let parsed = settings(&draft)?;
                let payload = match parsed.payload {
                    Payload::Record => "Record object: key, value, headers, partition, offset",
                    Payload::Value => "Value bytes only; keys and headers are not kept",
                };
                let mut active = Active::new(policy, parsed, SourcePurpose::Browse, vec![], None);
                let metadata = active.cluster.metadata(None).await.map_err(refused)?;
                active.cluster.disconnect();
                let visible = metadata.topics.iter().filter(|t| !t.internal).count();
                Ok(SourceResult::Validated {
                    report: SetupReport {
                        summary: "Broker reached and metadata read; collection is not activated"
                            .into(),
                        details: vec![
                            ("Brokers".into(), metadata.brokers.len().to_string()),
                            ("Topics".into(), visible.to_string()),
                            ("Security".into(), "Plaintext: no TLS, no SASL".into()),
                            (
                                "Offsets".into(),
                                "Never committed; no consumer group; position kept locally".into(),
                            ),
                            (
                                "Repeats".into(),
                                "May repeat after a crash, never skips".into(),
                            ),
                            ("Payload".into(), payload.into()),
                        ],
                    },
                })
            }
            SourceOperation::Open {
                resume,
                purpose,
                settings: draft,
                channels,
                ..
            } => {
                if self.active.is_some() || purpose == SourcePurpose::History {
                    return Err(SourceFailure::Configuration);
                }
                let policy = policy()?;
                let parsed = settings(&draft)?;
                admit_channels(&policy, parsed.payload, &channels)?;
                let positions = if purpose == SourcePurpose::Collect {
                    let data = self.data.as_deref().ok_or(SourceFailure::Configuration)?;
                    Some(Positions::new(data, policy.position_bytes.get()))
                } else {
                    None
                };
                let mut active = Active::new(policy, parsed, purpose, channels, positions);
                if let Some(token) = resume {
                    kyubi_core::source_position::validate_token(
                        &token,
                        active.policy.position_bytes.get(),
                    )
                    .map_err(|_| SourceFailure::Configuration)?;
                    let checkpoints: Vec<(Key, i64)> =
                        serde_json::from_str(&token).map_err(|_| SourceFailure::Configuration)?;
                    for (key, offset) in checkpoints {
                        if key.0 >= active.topics.len()
                            || key.1 < 0
                            || offset < 0
                            || active.saved.insert(key, offset).is_some()
                        {
                            return Err(SourceFailure::Configuration);
                        }
                    }
                }
                let link = if purpose == SourcePurpose::Collect {
                    if active.channels.is_empty() {
                        return Err(SourceFailure::Configuration);
                    }
                    active.connect().await.map_err(refused)?;
                    LinkState::Up
                } else {
                    LinkState::Connecting
                };
                self.active = Some(active);
                Ok(SourceResult::Opened { link })
            }
            SourceOperation::Browse { cursor, limit } => {
                self.active
                    .as_mut()
                    .ok_or(SourceFailure::Configuration)?
                    .browse(cursor, limit, ctx)
                    .await
            }
            SourceOperation::SealedThrough { token } => {
                let active = self.active.as_mut().ok_or(SourceFailure::Configuration)?;
                if active.offered.as_ref() != Some(&token) {
                    return Err(SourceFailure::Configuration);
                }
                active.store_handed()?;
                active.offered = None;
                Ok(SourceResult::SealedThrough {})
            }
            SourceOperation::Read { limit } => {
                self.active
                    .as_mut()
                    .ok_or(SourceFailure::Configuration)?
                    .read(limit, ctx)
                    .await
            }
            SourceOperation::StopIntake {} => {
                let active = self.active.as_mut().ok_or(SourceFailure::Configuration)?;
                // Nothing is held on the far side: no group, no commit, no unacknowledged
                // delivery. Already fetched records drain through Read.
                active.stopping = true;
                active.finished = true;
                active.connected = false;
                active.cluster.disconnect();
                Ok(SourceResult::IntakeStopped {})
            }
            SourceOperation::Close {} => {
                self.active = None;
                Ok(SourceResult::Closed {})
            }
            _ => Err(SourceFailure::Unsupported),
        }
    }
}
#[async_trait]
impl Backend for Native {
    fn peer_versions(&self) -> Vec<PeerVersion> {
        crate::compatibility()
            .map(|c| {
                c.unannounced()
                    .into_iter()
                    .map(|mut peer| {
                        if peer.label == POSITION_LABEL {
                            peer.version = Some(POSITION_VERSION.into());
                        }
                        peer
                    })
                    .collect()
            })
            .unwrap_or_default()
    }
    async fn handle(&mut self, operation: SourceOperation, ctx: RequestContext) -> SourceResult {
        self.dispatch(operation, ctx)
            .await
            .unwrap_or_else(|reason| SourceResult::Failed { reason })
    }
    async fn shutdown(&mut self) -> Result<(), SourceFailure> {
        self.active = None;
        Ok(())
    }
}
