//! Kokonoe in `kyubi run` (ADR 0018, M6 step 8).
//!
//! Built from `[kokonoe]` only when it is enabled; otherwise nothing here runs
//! and `run` behaves as before. Each face (JSON, Sparkplug) is its own task
//! over its own connection, reading the log through a detached reader: it
//! never writes the log and never holds the writer, so a panic, a hung or a
//! dead broker stalls only that face. On shutdown the log is closed first;
//! then the faces drain up to its head, publish their offline message and
//! disconnect, in parallel, each phase bounded by `shutdown_timeout`.
//!
//! Files under the state folder's `kokonoe/`: `json.position`,
//! `sparkplug.position` (+ `.bdseq`), `mapping-version`, `published-set`.
//!
//! `published-set` holds the topics (both trees) of the points the last JSON
//! birth published. At start, topics in it that the new set no longer owns
//! (narrowed `allow`, new `deny`, `publish_unmapped` off) are cleared like a
//! rename's, acknowledged before the birth; the new file is written only
//! after the birth, so a crash redoes the clears. Missing or corrupt: warn,
//! clear nothing from it, never block start.
//!
//! Mapping-only changes can be selected live by `run_reload`; collection and
//! connection changes still require restart. On every face start, `mapping-version`
//! holds the bundle the last JSON birth used. If the current bundle differs, the
//! JSON face rebuilds the old topic map from that bundle, clears the topics
//! it vacated (both trees), waits for the acknowledgements, births, and
//! only then writes the new version (a crash before redoes the clears). A
//! missing old bundle or a corrupt file is warned about and the face
//! publishes with the current map; stale retained topics may remain.

use std::collections::{BTreeSet, HashMap};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, anyhow};
use kyubi_core::{
    ChannelId, ChannelMapping, EdgeId, KokonoeProjection, KokonoeTransport, LogId, MappingVersion,
    PayloadEncoding, PointPath, SourceChannel, SparkplugFace, SparkplugId, SparkplugMap,
    SparkplugPoint, TopicMap, TopicTree, UnitOfMeasure,
};
use kyubi_core::{LogReplay, LogReplaySource};
use kyubi_mqtt::{
    Credentials, FaceReport, FaceTiming, JsonStart, KokonoePublisher, MqttKokonoeTransport,
    MqttKokonoeTransportBuilder, PositionFile, PublisherConfig, SparkplugPublisher, StateSizes,
    TlsOptions, run_json_face, run_sparkplug_face,
};
use tokio::task::{AbortHandle, JoinHandle};
use tokio_util::sync::CancellationToken;

use crate::channels::Channels;
use crate::kokonoe_config::{KokonoeConfig, Selection};

/// The folder under the state folder.
pub(crate) const DIR: &str = "kokonoe";
const VERSION_FILE: &str = "mapping-version";
const VERSION_MAGIC: &str = "kyubi-kokonoe-mapping-version 1";
const SET_FILE: &str = "published-set";
const SET_MAGIC: &str = "kyubi-kokonoe-published-set 1";
const LEGACY_SET_MAGIC: &str = "\x73elvedge-kokonoe-published-set 1";
const SET_END: &str = "end";

type FaceFuture = Pin<Box<dyn Future<Output = FaceReport> + Send>>;
/// Starts one face, given its own log reader and the shutdown token.
pub(crate) type Launch =
    Box<dyn FnOnce(Box<dyn LogReplay>, CancellationToken) -> FaceFuture + Send>;

/// The faces to start, built before the runtime starts.
pub(crate) struct Prepared {
    pub sizes: Arc<StateSizes>,
    pub faces: Vec<(&'static str, Launch)>,
    /// How long shutdown waits for all faces before abandoning them.
    pub bound: Duration,
}

/// Bound on a whole face shutdown: drain, offline publish, disconnect.
#[cfg(test)]
pub(crate) fn bound(shutdown_timeout: Duration) -> Duration {
    bound_with_policy(shutdown_timeout, Default::default())
}
fn bound_with_policy(
    shutdown_timeout: Duration,
    policy: kyubi_core::configuration::PublishingPolicy,
) -> Duration {
    // Three sequential phases: drain, offline publication, disconnect.
    shutdown_timeout * 3 + Duration::from_millis(policy.shutdown_slack_ms.get())
}

/// One channel's facts for both faces.
#[derive(Debug, Clone)]
pub(crate) struct ChannelPoint {
    pub channel: ChannelId,
    pub point: PointPath,
    pub encoding: PayloadEncoding,
    pub unit: Option<UnitOfMeasure>,
}

/// Every configured channel with its point: mapped where `mappings` gives
/// an ISA-95 path, else unmapped. A channel whose names fold to nothing is
/// skipped with a warning.
pub(crate) fn points(
    configured: &[SourceChannel],
    mappings: &[ChannelMapping],
) -> Vec<ChannelPoint> {
    let by_key: HashMap<(&str, &str), &ChannelMapping> = mappings
        .iter()
        .map(|m| ((m.device.as_str(), m.address.as_str()), m))
        .collect();
    configured
        .iter()
        .filter_map(|c| {
            let mapping = by_key.get(&(c.device.as_str(), c.address.as_str()));
            let point = match mapping.and_then(|m| m.path.clone()) {
                Some(path) => PointPath::mapped(path),
                None => match PointPath::unmapped(&c.device, &c.address) {
                    Ok(p) => p,
                    Err(e) => {
                        tracing::warn!(device = %c.device, "kokonoe skips a channel: {e}");
                        return None;
                    }
                },
            };
            Some(ChannelPoint {
                channel: c.id(),
                point,
                encoding: c.encoding,
                unit: mapping.and_then(|m| m.uom.clone()),
            })
        })
        .collect()
}

/// The JSON topic map: the points `selection` lets through, or every point
/// (unmapped included) when `None` (the old map a rename is cleared from).
pub(crate) fn json_map(
    points: &[ChannelPoint],
    selection: Option<&Selection>,
) -> anyhow::Result<TopicMap> {
    TopicMap::build(
        TopicTree::default(),
        points
            .iter()
            .filter(|p| selection.is_none_or(|s| s.json(&p.point)))
            .map(|p| (p.channel, p.point.clone())),
    )
    .map_err(|e| anyhow!("kokonoe topic map: {e}"))
}

/// The Sparkplug map: mapped points `selection` lets through.
pub(crate) fn sparkplug_map(
    points: &[ChannelPoint],
    selection: &Selection,
    group: SparkplugId,
    node: SparkplugId,
) -> anyhow::Result<SparkplugMap> {
    SparkplugMap::build(
        group,
        node,
        points
            .iter()
            .filter(|p| selection.sparkplug(&p.point))
            .map(|p| SparkplugPoint {
                channel: p.channel,
                point: p.point.clone(),
                encoding: p.encoding,
                unit: p.unit.clone(),
            }),
    )
    .map_err(|e| anyhow!("kokonoe sparkplug map: {e}"))
}

/// What `mapping-version` holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum StoredVersion {
    /// No file: nothing was born under a bundle yet.
    Missing,
    /// Unreadable or not in the expected form.
    Corrupt(String),
    /// The bundle the last JSON birth used.
    At(u32),
}

/// Reads `mapping-version`.
pub(crate) fn read_version(path: &Path) -> StoredVersion {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return StoredVersion::Missing,
        Err(e) => return StoredVersion::Corrupt(e.to_string()),
    };
    let mut lines = text.lines();
    match (
        lines.next(),
        lines.next().map(str::parse::<u32>),
        lines.next(),
    ) {
        (Some(VERSION_MAGIC), Some(Ok(n)), None) => StoredVersion::At(n),
        _ => StoredVersion::Corrupt("not a kokonoe mapping-version file".into()),
    }
}

/// Replaces `mapping-version` atomically.
pub(crate) fn write_version(path: &Path, version: u32) -> anyhow::Result<()> {
    crate::mapping_export::write_atomically(
        path,
        format!("{VERSION_MAGIC}\n{version}\n").as_bytes(),
    )
}

/// What `published-set` holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum StoredSet {
    /// No file: nothing recorded yet.
    Missing,
    /// Unreadable, truncated or not in the expected form.
    Corrupt(String),
    /// The topics of the last birth.
    Topics(BTreeSet<String>),
}

/// Reads `published-set`: magic, one topic per line, then `end`.
pub(crate) fn read_set(path: &Path) -> StoredSet {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return StoredSet::Missing,
        Err(e) => return StoredSet::Corrupt(e.to_string()),
    };
    let mut lines: Vec<&str> = text.lines().collect();
    if !matches!(lines.first().copied(), Some(SET_MAGIC | LEGACY_SET_MAGIC))
        || lines.pop() != Some(SET_END)
    {
        return StoredSet::Corrupt("not a kokonoe published-set file".into());
    }
    let topics: BTreeSet<String> = lines[1..].iter().map(|l| (*l).to_owned()).collect();
    if topics.iter().any(String::is_empty) {
        return StoredSet::Corrupt("empty topic".into());
    }
    StoredSet::Topics(topics)
}

/// Replaces `published-set` atomically.
pub(crate) fn write_set(path: &Path, topics: &[String]) -> anyhow::Result<()> {
    let mut text = format!("{SET_MAGIC}\n");
    for t in topics {
        text.push_str(t);
        text.push('\n');
    }
    text.push_str(SET_END);
    text.push('\n');
    crate::mapping_export::write_atomically(path, text.as_bytes())
}

/// The topics of `map`, as the file records them.
pub(crate) fn owned_topics(map: &TopicMap) -> Vec<String> {
    map.owned_topics()
        .iter()
        .map(|t| t.as_str().to_owned())
        .collect()
}

/// The topics the last birth published that `new` no longer owns, in both
/// trees. Empty, with a warning, when the file is missing or corrupt: the
/// set is not guessed.
pub(crate) fn plan_set_clears(stored: &StoredSet, new: &TopicMap) -> Vec<String> {
    match stored {
        StoredSet::Missing => {
            tracing::warn!(
                "kokonoe has no published-set file; points removed from the published set before now are not cleared"
            );
            Vec::new()
        }
        StoredSet::Corrupt(why) => {
            tracing::warn!(
                "kokonoe published-set is corrupt ({why}); not guessing, stale retained topics may remain"
            );
            Vec::new()
        }
        StoredSet::Topics(old) => {
            let kept: BTreeSet<String> = owned_topics(new).into_iter().collect();
            let clears: Vec<String> = old.difference(&kept).cloned().collect();
            if !clears.is_empty() {
                tracing::info!(
                    topics = clears.len(),
                    "kokonoe published set narrowed; clearing topics that left it"
                );
            }
            clears
        }
    }
}

/// `first`, then the topics of `second` it lacks.
pub(crate) fn merge_clears(mut first: Vec<String>, second: Vec<String>) -> Vec<String> {
    for t in second {
        if !first.contains(&t) {
            first.push(t);
        }
    }
    first
}

/// The topics to clear at start: those the bundle of the last birth used
/// that `new` no longer uses, in both trees. Empty (with a warning where
/// something is unknown) unless the stored and current bundles both exist
/// and differ.
pub(crate) fn plan_clears(
    stored: &StoredVersion,
    current: Option<u32>,
    new: &TopicMap,
    configured: &[SourceChannel],
    old_mappings: impl FnOnce(u32) -> anyhow::Result<Vec<ChannelMapping>>,
) -> Vec<String> {
    let Some(current) = current else {
        return Vec::new();
    };
    let old = match stored {
        StoredVersion::Missing => return Vec::new(),
        StoredVersion::Corrupt(why) => {
            tracing::warn!(
                "kokonoe mapping-version is corrupt ({why}); publishing with the current map, stale retained topics may remain"
            );
            return Vec::new();
        }
        StoredVersion::At(old) if *old == current => return Vec::new(),
        StoredVersion::At(old) => *old,
    };
    let old_map = old_mappings(old).and_then(|m| json_map(&points(configured, &m), None));
    match old_map {
        Ok(old_map) => {
            let clears: Vec<String> = TopicMap::rename_clears(&old_map, new)
                .into_iter()
                .map(|t| t.as_str().to_owned())
                .collect();
            tracing::info!(
                from = old,
                to = current,
                topics = clears.len(),
                "kokonoe mapping changed; clearing vacated topics"
            );
            clears
        }
        Err(e) => {
            tracing::warn!(
                "kokonoe cannot rebuild the topic map of mapping bundle {old:04} ({e:#}); publishing with the current map, stale retained topics may remain"
            );
            Vec::new()
        }
    }
}

/// The JSON face, given its transport (not connected yet).
#[allow(clippy::too_many_arguments)]
#[cfg(test)]
pub(crate) fn json_face<T: KokonoeTransport + 'static>(
    transport: T,
    projection: KokonoeProjection,
    status_topic: String,
    position: PositionFile,
    log: LogId,
    config: PublisherConfig,
    start: JsonStart,
    timing: FaceTiming,
    policy: kyubi_core::configuration::PublishingPolicy,
) -> anyhow::Result<Launch> {
    json_face_with_settings(
        transport,
        projection,
        status_topic,
        position,
        log,
        config,
        start,
        timing,
        policy,
        Default::default(),
    )
}

#[allow(clippy::too_many_arguments)]
fn json_face_with_settings<T: KokonoeTransport + 'static>(
    transport: T,
    projection: KokonoeProjection,
    status_topic: String,
    position: PositionFile,
    log: LogId,
    config: PublisherConfig,
    start: JsonStart,
    timing: FaceTiming,
    policy: kyubi_core::configuration::PublishingPolicy,
    settings: kyubi_mqtt::MqttSettings,
) -> anyhow::Result<Launch> {
    let publisher = KokonoePublisher::open_with_settings(
        transport, projection, position, log, config, settings,
    )
    .map_err(|e| anyhow!("kokonoe json: {e}"))?
    .with_status(status_topic)
    .with_idle_ack(policy.idle_ack_ms);
    Ok(Box::new(move |reader, stop| {
        Box::pin(run_json_face(
            publisher,
            reader,
            start,
            stop.cancelled_owned(),
            timing,
        ))
    }))
}

/// The Sparkplug face, given its transport (not connected yet).
#[cfg(test)]
pub(crate) fn sparkplug_face<T: KokonoeTransport + 'static>(
    transport: T,
    face: SparkplugFace,
    position: PositionFile,
    log: LogId,
    config: PublisherConfig,
    timing: FaceTiming,
    policy: kyubi_core::configuration::PublishingPolicy,
) -> anyhow::Result<Launch> {
    sparkplug_face_with_settings(
        transport,
        face,
        position,
        log,
        config,
        timing,
        policy,
        Default::default(),
    )
}

#[allow(clippy::too_many_arguments)]
fn sparkplug_face_with_settings<T: KokonoeTransport + 'static>(
    transport: T,
    face: SparkplugFace,
    position: PositionFile,
    log: LogId,
    config: PublisherConfig,
    timing: FaceTiming,
    policy: kyubi_core::configuration::PublishingPolicy,
    settings: kyubi_mqtt::MqttSettings,
) -> anyhow::Result<Launch> {
    let publisher =
        SparkplugPublisher::open_with_settings(transport, face, position, log, config, settings)
            .map_err(|e| anyhow!("kokonoe sparkplug: {e}"))?
            .with_idle_ack(policy.idle_ack_ms);
    // Birth timestamps are wall-clock metadata; deterministic in transport fixtures.
    #[cfg(test)]
    let publisher = publisher.with_clock(|| kyubi_core::TimestampMs::new(0));
    Ok(Box::new(move |reader, stop| {
        Box::pin(run_sparkplug_face(
            publisher,
            reader,
            stop.cancelled_owned(),
            timing,
        ))
    }))
}

/// Frozen publication inputs, independent of later edits to the desired pointer.
#[derive(Clone)]
pub(crate) struct Pinned {
    config: KokonoeConfig,
    channels: Channels,
    configured: Vec<SourceChannel>,
    edge: EdgeId,
    path: PathBuf,
    current: Option<u32>,
    mappings: Vec<ChannelMapping>,
    metrics: Option<Arc<crate::ops_metrics::Metrics>>,
    policy: kyubi_core::configuration::PublishingPolicy,
    positions: Option<PathBuf>,
    credentials: Option<Arc<dyn kyubi_core::credentials::CredentialProvider>>,
}
impl Pinned {
    pub fn capture_startup(
        config: &KokonoeConfig,
        channels: &Channels,
        configured: &[SourceChannel],
        edge: &EdgeId,
        path: &Path,
    ) -> Self {
        Self::capture(config, channels, configured, edge, path).unwrap_or_else(|e| {
            tracing::warn!("kokonoe publishes every channel as unmapped: {e:#}");
            Self {
                config: config.clone(),
                channels: channels.clone(),
                configured: configured.to_vec(),
                edge: edge.clone(),
                path: path.into(),
                current: crate::mapping_bundle::current_name(&crate::state::store(path))
                    .ok()
                    .flatten()
                    .and_then(|n| n.parse().ok()),
                mappings: Vec::new(),
                positions: None,
                credentials: None,
                metrics: None,
                policy: Default::default(),
            }
        })
    }
    pub fn capture(
        config: &KokonoeConfig,
        channels: &Channels,
        configured: &[SourceChannel],
        edge: &EdgeId,
        path: &Path,
    ) -> anyhow::Result<Self> {
        let store = crate::state::store(path);
        let current = crate::mapping_bundle::current_name(&store)?.and_then(|n| n.parse().ok());
        let mappings = crate::mapping_bundle::current(&store)
            .and_then(|b| crate::log_view::mappings_at(&b.mapping, channels, configured))?;
        Ok(Self {
            config: config.clone(),
            channels: channels.clone(),
            configured: configured.to_vec(),
            edge: edge.clone(),
            path: path.into(),
            current,
            mappings,
            positions: None,
            credentials: None,
            metrics: None,
            policy: Default::default(),
        })
    }
    /// A distinct publisher state root, without changing mapping lookup.
    pub fn with_positions(mut self, directory: PathBuf) -> Self {
        self.positions = Some(directory);
        self
    }
    pub fn with_credentials(
        mut self,
        provider: Arc<dyn kyubi_core::credentials::CredentialProvider>,
    ) -> anyhow::Result<Self> {
        if let Some(references) = &self.config.credentials {
            provider.validate(&references.username)?;
            provider.validate(&references.password)?;
        }
        self.credentials = Some(provider);
        Ok(self)
    }
    pub fn with_policy(mut self, policy: kyubi_core::configuration::PublishingPolicy) -> Self {
        self.policy = policy;
        self
    }
    pub fn observed(mut self, metrics: Arc<crate::ops_metrics::Metrics>) -> Self {
        self.metrics = Some(metrics);
        self
    }
    pub fn build(&self, sizes: Arc<StateSizes>) -> anyhow::Result<Prepared> {
        let policy = self.policy;
        let config = &self.config;
        let channels = &self.channels;
        let configured = self.configured.as_slice();
        let edge = &self.edge;
        let config_path = self.path.as_path();
        let current = self.current;
        let mappings = self.mappings.clone();
        let dir = self
            .positions
            .clone()
            .unwrap_or_else(|| crate::state::dir(config_path).join(DIR));
        std::fs::create_dir_all(&dir)?;
        let store = crate::state::store(config_path);
        let pts = points(configured, &mappings);
        let builder = transport_builder(config, edge, self.credentials.as_deref())?;
        let log = LogId::raw(edge.clone());
        let version = current.map(MappingVersion::new);
        let timing = FaceTiming {
            retry: Duration::from_millis(policy.retry_ms.get()),
            clear_timeout: config.ack_timeout,
            shutdown_timeout: config.shutdown_timeout,
        };
        let mut faces = Vec::new();
        if config.json {
            let map = json_map(&pts, Some(&config.selection))?;
            let version_file = dir.join(VERSION_FILE);
            let set_file = dir.join(SET_FILE);
            let owned = owned_topics(&map);
            let set_clears = plan_set_clears(&read_set(&set_file), &map);
            let clears = plan_clears(
                &read_version(&version_file),
                current,
                &map,
                configured,
                |old| {
                    let file = crate::mapping_bundle::mapping_path(&store, &format!("{old:04}"));
                    if !file.exists() {
                        return Err(anyhow!("{} is missing", file.display()));
                    }
                    crate::log_view::mappings_at(&file, channels, configured)
                },
            );
            let clears = merge_clears(clears, set_clears);
            let status = map.tree().status(edge).as_str().to_owned();
            let transport = with_id(&builder, "json").build()?;
            let transport = match &self.metrics {
                Some(metrics) => transport.with_observer(metrics.face("json")),
                None => transport,
            };
            faces.push((
                "json",
                json_face_with_settings(
                    transport,
                    KokonoeProjection::new(log.clone(), map, version),
                    status,
                    PositionFile::new(dir.join("json.position")),
                    log.clone(),
                    config.publisher(),
                    JsonStart {
                        sizes: Some(sizes.clone()),
                        clears,
                        on_born: Some(on_born(
                            current.map(|v| (version_file, v)),
                            (set_file, owned),
                        )),
                    },
                    timing,
                    policy,
                    config.mqtt,
                )?,
            ));
        }
        if let Some((group, node)) = &config.sparkplug {
            let map = sparkplug_map(&pts, &config.selection, group.clone(), node.clone())?;
            let transport = with_id(&builder, "spb").will_retain(false).build()?;
            let transport = match &self.metrics {
                Some(metrics) => transport.with_observer(metrics.face("sparkplug")),
                None => transport,
            };
            faces.push((
                "sparkplug",
                sparkplug_face_with_settings(
                    transport,
                    SparkplugFace::new(log.clone(), map, version),
                    PositionFile::new(dir.join("sparkplug.position")),
                    log.clone(),
                    config.publisher(),
                    timing,
                    policy,
                    config.mqtt,
                )?,
            ));
        }
        Ok(Prepared {
            sizes,
            faces,
            bound: bound_with_policy(config.shutdown_timeout, policy),
        })
    }
}

/// Writes the version and the published set once the first birth after the
/// clears is out.
fn on_born(
    version: Option<(PathBuf, u32)>,
    set: (PathBuf, Vec<String>),
) -> Box<dyn FnOnce() + Send> {
    Box::new(move || {
        if let Some((path, version)) = version {
            match write_version(&path, version) {
                Ok(()) => {
                    tracing::info!(
                        version,
                        "kokonoe recorded the mapping version of this birth"
                    );
                }
                Err(e) => tracing::warn!("kokonoe could not record the mapping version: {e:#}"),
            }
        }
        match write_set(&set.0, &set.1) {
            Ok(()) => tracing::info!(topics = set.1.len(), "kokonoe recorded the published set"),
            Err(e) => tracing::warn!("kokonoe could not record the published set: {e:#}"),
        }
    })
}

/// The shared transport settings; each face sets its own client id.
fn transport_builder(
    config: &KokonoeConfig,
    edge: &EdgeId,
    provider: Option<&dyn kyubi_core::credentials::CredentialProvider>,
) -> anyhow::Result<MqttKokonoeTransportBuilder> {
    let id = config
        .client_id
        .clone()
        .unwrap_or_else(|| format!("kyubi-{edge}"));
    let mut b = MqttKokonoeTransportBuilder::new(id)
        .settings(config.mqtt)
        .brokers(config.brokers.iter().cloned())
        .keepalive(config.keepalive)
        .failover_after(config.failover_after);
    if let Some(tls) = &config.tls {
        let read =
            |p: &Path| std::fs::read(p).with_context(|| format!("cannot read {}", p.display()));
        let mut options = TlsOptions::new(read(&tls.ca_file)?);
        match (&tls.client_cert_file, &tls.client_key_file) {
            (Some(cert), Some(key)) => options = options.with_client_auth(read(cert)?, read(key)?),
            (None, None) => {}
            _ => {
                return Err(anyhow!(
                    "[kokonoe.tls] set both client_cert_file and client_key_file, or neither"
                ));
            }
        }
        b = b.tls(options);
    }
    if let Some(references) = &config.credentials {
        let provider = provider.context("Credential provider was not injected")?;
        let limit = std::num::NonZeroUsize::new(
            usize::try_from(config.mqtt.outgoing_packet_bytes)?.min(usize::from(u16::MAX)),
        )
        .context("Invalid MQTT credential byte allowance")?;
        let (username, password) = references.resolve(provider, limit)?;
        b = b.credentials(Credentials::new(username, password));
    }
    Ok(b)
}

fn with_id(builder: &MqttKokonoeTransportBuilder, face: &str) -> FaceBuilder {
    FaceBuilder(builder.clone(), face.to_owned())
}

/// A face's transport builder: the shared settings, its own client id.
struct FaceBuilder(MqttKokonoeTransportBuilder, String);

impl FaceBuilder {
    fn will_retain(mut self, retain: bool) -> Self {
        self.0 = self.0.will_retain(retain);
        self
    }

    fn build(self) -> anyhow::Result<MqttKokonoeTransport> {
        self.0
            .client_id_suffix(&self.1)
            .build()
            .map_err(|e| anyhow!("kokonoe transport: {e}"))
    }
}

/// The running faces.
pub(crate) struct KokonoeTasks {
    stop: CancellationToken,
    faces: Vec<(&'static str, JoinHandle<Option<FaceReport>>, AbortHandle)>,
    bound: Duration,
}

impl KokonoeTasks {
    /// Starts every face, each in its own task with its own reader. A
    /// panic is logged when it happens and never reaches ingest.
    pub fn spawn(prepared: Prepared, reader: &dyn LogReplaySource) -> Self {
        let stop = CancellationToken::new();
        let faces = prepared
            .faces
            .into_iter()
            .map(|(name, launch)| {
                let inner = tokio::spawn(launch(reader.reader(), stop.clone()));
                let abort = inner.abort_handle();
                let outer = tokio::spawn(async move {
                    match inner.await {
                        Ok(report) => Some(report),
                        Err(e) => {
                            tracing::error!("kokonoe {name} face stopped: {e}; ingest goes on");
                            None
                        }
                    }
                });
                (name, outer, abort)
            })
            .collect();
        Self {
            stop,
            faces,
            bound: prepared.bound,
        }
    }

    /// How many faces run.
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.faces.len()
    }

    /// Tells every face to stop and waits, at most the bound in all, for
    /// their drain and offline publishes. A face still running then is
    /// abandoned with a warning.
    pub async fn finish(self) -> Vec<(&'static str, Option<FaceReport>)> {
        self.stop.cancel();
        let deadline = tokio::time::Instant::now() + self.bound;
        let mut out = Vec::new();
        for (name, mut handle, abort) in self.faces {
            let report = match tokio::time::timeout_at(deadline, &mut handle).await {
                Ok(Ok(report)) => report,
                Ok(Err(_)) => None,
                Err(_) => {
                    tracing::warn!("kokonoe {name} face did not stop in time; abandoned");
                    abort.abort();
                    handle.abort();
                    None
                }
            };
            if let Some(r) = &report {
                tracing::info!(
                    face = name,
                    drained = r.drained,
                    offline = r.offline_acked,
                    position = ?r.position.map(|s| s.get()),
                    "kokonoe face stopped"
                );
            }
            out.push((name, report));
        }
        out
    }
}

#[cfg(test)]
mod tests;

/// Read-only connectivity probe through the same builder as production publishing.
pub(crate) fn probe_settings(
    config_path: &Path,
    channels: &Channels,
    provider: &dyn kyubi_core::credentials::CredentialProvider,
) -> anyhow::Result<String> {
    let Some(config) = &channels.kokonoe else {
        return Ok(
            "Settings valid; publishing is disabled. No broker connection was attempted.".into(),
        );
    };
    let policy = crate::settings::effective(config_path)?.runtime;
    let edge = channels.edge_id(None)?;
    let mut settings = config.mqtt;
    // A probe must not leave an orphaned broker session or disturb a running face.
    settings.clean_session = true;
    let mut transport = transport_builder(config, &edge, Some(provider))?
        .settings(settings)
        .client_id_suffix(&format!(
            "settings-check-{}-{}",
            std::process::id(),
            crate::log_view::now().get()
        ))
        .build()
        .map_err(|error| anyhow!("Publishing probe: {error}"))?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let result = runtime.block_on(async {
        tokio::time::timeout(
            Duration::from_millis(policy.browse_timeout_ms.get()),
            async {
                transport.connect().await?;
                transport.disconnect().await?;
                Ok::<_, kyubi_core::KokonoeTransportError>(())
            },
        )
        .await
        .context("Publishing connectivity test reached its deadline")?
        .map_err(|error| anyhow!("Publishing connectivity test failed: {error}"))
    });
    runtime.shutdown_timeout(Duration::from_millis(policy.discovery_shutdown_ms.get()));
    result?;
    Ok("Broker CONNECT accepted and temporary clean test session closed; no data was published. Production session policy is unchanged.".into())
}
