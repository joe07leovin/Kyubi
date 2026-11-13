//! Source-v3 dispatch: settings, channel admission, streaming reads, discovery and setup.
use crate::{
    Policy,
    client::{Budgets, Cluster, Fault},
    wire::{self, Batch, FetchRequest, Metadata},
};
use async_trait::async_trait;
use kyubi_core::{
    GapCause, QualityClass,
    adapter_capabilities::DiscoveredChannel,
    adapter_source::*,
    adapter_versions::PeerVersion,
    connection_setup::{SetupDraft, SetupReport},
    operations::LinkState,
};
use kyubi_source_process::server::{Backend, EventsBudget, ReplyBudget, RequestContext};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::time::Instant;

/// Encodings an operator may declare for a topic channel.
const ENCODINGS: [&str; 3] = ["bytes", "utf8", "json"];
/// Kafka error codes after which fresh metadata (a new leader) resolves the problem.
const REROUTE: [i16; 8] = [3, 5, 6, 9, 56, 74, 75, 100];

/// Validated connection settings.
struct Settings {
    brokers: Vec<String>,
    client: String,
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
    Ok(Settings { brokers, client })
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

struct Active {
    policy: Policy,
    purpose: SourcePurpose,
    channels: Vec<WireChannel>,
    topics: Vec<String>,
    cluster: Cluster,
    connected: bool,
    stale: bool,
    partitions: BTreeMap<(usize, i32), Partition>,
    refresh: Instant,
    retry: Instant,
    pending: VecDeque<WireEvent>,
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
            policy,
            purpose,
            channels,
            connected: false,
            stale: false,
            partitions: BTreeMap::new(),
            refresh: Instant::now(),
            retry: Instant::now(),
            pending: VecDeque::new(),
            stopping: false,
            finished: false,
            discovery: None,
            cursor: 0,
        }
    }
    fn gap(&mut self, channel: usize, cause: GapCause) {
        self.pending.push_back(WireEvent::Gap {
            channel: self.channels[channel].clone(),
            cause: cause.code(),
            last_seen_ms: self.last_seen[channel],
            detected_at_ms: wall_ms(),
        });
    }
    /// Connection loss: one source-wide loss report per failed attempt; the host keeps
    /// exactly one open gap per channel and counts the attempts.
    fn lost(&mut self) {
        self.connected = false;
        self.cluster.disconnect();
        self.pending.push_back(WireEvent::Loss {
            cause: GapCause::Disconnected.code(),
        });
        self.retry = Instant::now() + Duration::from_millis(self.policy.retry_ms.get());
        if self.stopping {
            self.finished = true;
        }
    }
    /// Read metadata for the selected topics and position every partition. Partitions
    /// seen at the first connect start at the live end; partitions that appear later
    /// start at their oldest record; known partitions keep their expected offset.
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
                match self.partitions.get_mut(&(index, p.partition)) {
                    Some(known) => known.leader = leader,
                    None if leader >= 0 => {
                        let at = if initial {
                            wire::LATEST
                        } else {
                            wire::EARLIEST
                        };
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
                        self.partitions.insert(
                            (index, part.partition),
                            Partition {
                                leader,
                                next: part.offset,
                            },
                        );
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
    /// Observed representation: the declared encoding when the value fits it, else bytes.
    fn reading(&mut self, index: usize, record: wire::Record) {
        let selected = self.channels[index].clone();
        let tombstone = record.value.is_none();
        let payload = record.value.unwrap_or_default();
        if payload.len() > self.policy.max_value_bytes.get() {
            self.gap(index, GapCause::EncodeFailure);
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
        self.pending.push_back(WireEvent::Reading {
            selected,
            sample: WireSample {
                channel,
                payload,
                source_time_ms: record.timestamp,
                quality: Some(QualityClass::Good.code()),
                status: tombstone.then_some(1),
            },
        });
    }
    /// Apply one partition's batches: readings go to `pending`, loss causes to `causes`.
    fn apply(
        &mut self,
        key: (usize, i32),
        batches: Vec<Batch>,
        causes: &mut BTreeSet<(usize, u8)>,
    ) {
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
                        self.reading(key.0, record);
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
                self.gap(index, cause);
            }
        }
        Ok(())
    }
    /// After OFFSET_OUT_OF_RANGE: continue from the oldest retained record when behind,
    /// or from the live end when ahead (the log was truncated or recreated).
    async fn reposition(&mut self, leader: i32, key: (usize, i32)) -> Result<(), Fault> {
        let topic = self.topics[key.0].clone();
        let mut bounds = [0i64; 2];
        for (slot, at) in [wire::EARLIEST, wire::LATEST].into_iter().enumerate() {
            let answer = self
                .cluster
                .list_offsets(leader, &vec![(topic.clone(), vec![(key.1, at)])])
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
            bounds[slot] = part.offset;
        }
        if let Some(p) = self.partitions.get_mut(&key) {
            p.next = if p.next < bounds[0] {
                bounds[0]
            } else {
                bounds[1]
            };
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
        if self.pending.is_empty() && !self.finished && !self.stopping {
            if !self.connected {
                let wait = Duration::from_millis(u64::from(self.policy.max_wait_ms.get()));
                tokio::time::sleep_until(self.retry.min(Instant::now() + wait)).await;
                if Instant::now() >= self.retry && self.connect().await.is_err() {
                    self.lost();
                }
            }
            if self.connected && self.fetch_round().await.is_err() {
                self.lost();
            }
        }
        let mut budget = EventsBudget::new(ctx)?;
        let mut events = Vec::new();
        while events.len() < limit {
            let Some(event) = self.pending.pop_front() else {
                break;
            };
            if budget.admit(&event) {
                events.push(event);
                continue;
            }
            if !events.is_empty() {
                self.pending.push_front(event);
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
            self.gap(index, GapCause::EncodeFailure);
            if let Some(gap) = self.pending.pop_back() {
                self.pending.push_front(gap);
            }
        }
        Ok(SourceResult::Events {
            events,
            link: if self.connected {
                LinkState::Up
            } else {
                LinkState::Down
            },
            finished: self.finished && self.pending.is_empty(),
            issue: None,
        })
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
fn admit_channels(policy: &Policy, channels: &[WireChannel]) -> Result<(), SourceFailure> {
    let mut seen = BTreeSet::new();
    for c in channels {
        if c.protocol.namespace != policy.namespace
            || !topic_name(&c.address)
            || !ENCODINGS.contains(&c.encoding.as_str())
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
        _ => SourceFailure::Unreachable,
    }
}

/// Package-local session. Exactly one open session per process.
#[derive(Default)]
pub struct Native {
    active: Option<Active>,
}
impl Native {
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
                let mut active = Active::new(policy, parsed, SourcePurpose::Browse, vec![]);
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
                                "Never committed; no consumer group".into(),
                            ),
                        ],
                    },
                })
            }
            SourceOperation::Open {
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
                admit_channels(&policy, &channels)?;
                let mut active = Active::new(policy, parsed, purpose, channels);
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
            .map(|c| c.unannounced())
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
