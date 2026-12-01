//! Installed publisher lifecycle. Compacted evidence and broker state remain package-owned.
use crate::*;
use async_trait::async_trait;
use futures_util::stream;
use kyubi_adapter_contract::{
    adapter_sink::{DeliveryPolicy, MappingRow},
    connection_setup::{SetupAdapter, SetupDraft},
};
use kyubi_core::{
    BoxStream, ChainHead, ChannelId, Envelope, LogId, LogReplay, LogStoreError, Record, SeqId,
};
use kyubi_credentials::CredentialValues;
use kyubi_payload::{Latest, replaces_latest};
use kyubi_sink_process::{Error, server::Backend};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
    path::{Path, PathBuf},
    time::Duration,
};

/// Package-selected wire face. The host does not interpret these identities.
#[derive(Clone, Copy)]
pub enum Format {
    /// Contextual JSON topics.
    Json,
    /// Sparkplug birth/data/death lifecycle.
    Sparkplug,
}
/// Package-owned far-side versions and served representations.
pub fn compatibility(
    format: Format,
) -> Result<kyubi_adapter_contract::adapter_versions::Compatibility, String> {
    let key = match format {
        Format::Json => "versions.json",
        Format::Sparkplug => "sparkplug-versions.json",
    };
    kyubi_sink_process::data::json(
        key,
        match format {
            Format::Json => include_str!("../../../connectors/native-mqtt/versions.json"),
            Format::Sparkplug => {
                include_str!("../../../connectors/native-mqtt/sparkplug-versions.json")
            }
        },
    )
    .map_err(|_| "Invalid package version declarations".into())
}
/// The same policy is emitted into the reviewed manifest and captured by the server.
pub fn policy() -> Result<DeliveryPolicy, String> {
    kyubi_sink_process::data::toml(
        "delivery.toml",
        include_str!("../../../connectors/native-mqtt/delivery.toml"),
    )
    .map_err(|_| "Invalid delivery policy".into())
}
/// The JSON output's writer (hole 60): the format its connection names (`format`, one of the
/// shapes it serves; none: the first), loaded only through the CLR, addressed by the package's own
/// `addressing.toml`. Every message body is this writer's; the transport builds none.
///
/// # Errors
/// The format is not served or not shipped, or the addressing does not read.
pub fn json_writer(settings: Option<&SetupDraft>) -> Result<kyubi_clr::writer::Writer, String> {
    let setting = |name: &str| settings.and_then(|s| s.values.get(name).cloned());
    kyubi_clr::writer::Writer::selected(
        setting(kyubi_adapter_contract::adapter_versions::FORMAT).as_deref(),
        &kyubi_sink_process::data::text(
            "formats.toml",
            include_str!("../../../connectors/native-mqtt/formats.toml"),
        )?,
        &compatibility(Format::Json)?.formats(),
    )?
    .addressed(
        &kyubi_sink_process::data::text(
            "addressing.toml",
            include_str!("../../../connectors/native-mqtt/addressing.toml"),
        )?,
        setting,
    )
}
/// The Sparkplug output's writer (hole 60): the `metrics` format its connection names
/// (`format`, one of the shapes it serves; none: the first), loaded through the CLR with the
/// codec's datatypes and the Sparkplug language injected here, its composition root. Every
/// metric's value and properties are this writer's; the session only names, aliases and
/// sequences them.
///
/// # Errors
/// The format is not served or not shipped.
pub fn sparkplug_writer(
    settings: Option<&SetupDraft>,
) -> Result<kyubi_clr::writer::Writer, String> {
    let setting = |name: &str| settings.and_then(|s| s.values.get(name).cloned());
    kyubi_clr::writer::Writer::selected_with(
        setting(kyubi_adapter_contract::adapter_versions::FORMAT).as_deref(),
        &kyubi_sink_process::data::text(
            "sparkplug-formats.toml",
            include_str!("../../../connectors/native-mqtt/sparkplug-formats.toml"),
        )?,
        &compatibility(Format::Sparkplug)?.formats(),
        &crate::sparkplug_metrics::formats()?,
    )
}
/// The writer of the plant model's context documents beside Sparkplug (hole 60): the format the
/// publication layout's context section names, laid out by that section, addressed by the MQTT
/// addressing's context topics (`addressing.toml`), writing of each context set only what the
/// output's selection `admits` (none: all of it), open on `log`. Every document is this writer's.
///
/// # Errors
/// The format is not shipped, the addressing does not bind, or the layout does not hold.
pub fn context_writer(
    layout: &kyubi_sink_context::publication::Layout,
    settings: Option<&SetupDraft>,
    admits: Option<BTreeSet<String>>,
    log: &LogId,
) -> Result<kyubi_clr::writer::Writer, String> {
    let setting = |name: &str| settings.and_then(|s| s.values.get(name).cloned());
    let writer = kyubi_clr::writer::Writer::shipped(&layout.format)?
        .addressed(
            &kyubi_sink_process::data::text(
                "addressing.toml",
                include_str!("../../../connectors/native-mqtt/addressing.toml"),
            )?,
            setting,
        )?
        .laid_out(layout.document())?;
    let mut writer = match admits {
        Some(ids) => writer.admitting(ids),
        None => writer,
    };
    writer.open(log.clone());
    Ok(writer)
}
/// The documents `writer` writes of the context set `envelope`, each with its topic.
///
/// # Errors
/// The writer refuses the set, or a document has no topic.
pub fn documents(
    writer: &kyubi_clr::writer::Writer,
    envelope: &Envelope,
) -> Result<Vec<(String, Vec<u8>)>, String> {
    let batch = writer
        .documents(std::slice::from_ref(envelope))
        .map_err(|e| e.to_string())?;
    if let Some((_, why)) = batch.refused {
        return Err(why);
    }
    batch
        .items
        .into_iter()
        .map(|(_, message)| {
            if message.topic().is_empty() {
                return Err("this output's addressing names no context topic".to_owned());
            }
            Ok((message.topic().join("/"), message.bytes().to_vec()))
        })
        .collect()
}
/// Adapter-owned settings, independent of host UI or protocol knowledge.
pub fn declaration(format: Format) -> Result<SetupAdapter, String> {
    let key = match format {
        Format::Json => "json-setup.toml",
        Format::Sparkplug => "sparkplug-setup.toml",
    };
    kyubi_sink_process::data::toml(
        key,
        match format {
            Format::Json => include_str!("../../../connectors/native-mqtt/json-setup.toml"),
            Format::Sparkplug => {
                include_str!("../../../connectors/native-mqtt/sparkplug-setup.toml")
            }
        },
    )
    .map(|setup| compatibility(format).map(|v| v.setup(setup)))
    .map_err(|_| "Invalid setup declaration".to_owned())?
}
/// Exact artifact-bound installation inventory.
pub fn manifest(
    format: Format,
    artifact: String,
    hash: String,
    bytes: u64,
) -> Result<kyubi_adapter_contract::adapter::AdapterManifest, String> {
    let mut manifest = kyubi_sink_process::package::manifest(
        kyubi_sink_process::package::NativeArtifact {
            file: kyubi_adapter_contract::adapter::PackageFile {
                path: artifact,
                sha256: hash,
                bytes,
            },
            version: env!("CARGO_PKG_VERSION").into(),
        },
        declaration(format)?,
        policy()?,
        kyubi_sink_process::data::toml(
            "rating.toml",
            include_str!("../../../connectors/native-mqtt/rating.toml"),
        )
        .map_err(|_| "Invalid rating")?,
        credentials()?,
        match format {
            Format::Json => vec!["mqtt".into()],
            Format::Sparkplug => vec!["mqtt".into(), "sparkplug-b".into()],
        },
        compatibility(format)?,
    )?;
    if let kyubi_adapter_contract::adapter::EntryPoint::Native { arguments, .. } =
        &mut manifest.entry
    {
        arguments.extend([
            "--format".into(),
            match format {
                Format::Json => "json",
                Format::Sparkplug => "sparkplug",
            }
            .into(),
        ]);
    }
    kyubi_sink_context::enable(&mut manifest)?;
    kyubi_sink_process::package::enable_window(&mut manifest)?;
    // Neither format writes from the contract's lines: JSON's body is its format's (hole 60),
    // Sparkplug's metric shape is fixed. Both show what they will send.
    // Both formats' topics and payloads are Kyubi's own on a broker that keeps no schema: each
    // answers "describe yourself" from the signed map, as unchecked, so a signed contract is
    // delivered under (docs/designs/output-map-gate.md, decision 4), never held for want of it.
    kyubi_sink_process::package::enable_describe(&mut manifest)?;
    kyubi_sink_process::package::enable_preview(&mut manifest)?;
    Ok(manifest)
}

/// What the Sparkplug publisher writes for each central part, as its edge schema says
/// (`context/edge/sparkplug-paths.toml`, the fields with a `from` part; the agreement tests of
/// hole 47 hold the publisher to it): the only lines a Sparkplug describe answers, since it does
/// not take the contract's lines. The quality is the language's own property, as its format
/// writes it.
///
/// # Errors
/// The shipped edge schema does not read.
fn sparkplug_writes() -> Result<std::collections::BTreeSet<(String, String)>, Error> {
    #[derive(serde::Deserialize)]
    struct Edge {
        field: Vec<Field>,
    }
    #[derive(serde::Deserialize)]
    struct Field {
        name: String,
        from: Option<String>,
    }
    let edge: Edge = toml::from_str(include_str!("../../../context/edge/sparkplug-paths.toml"))
        .map_err(|e| Error::Detail(format!("sparkplug-paths.toml does not read: {e}")))?;
    Ok(edge
        .field
        .into_iter()
        .filter_map(|f| Some((f.from?, f.name)))
        .collect())
}

enum Publisher<T: KokonoeTransport> {
    Json(Box<KokonoePublisher<T, KokonoeProjection>>),
    Sparkplug(Box<SparkplugPublisher<T>>),
}
/// Ordered sparse compacted replay plus the complete unconfirmed batch.
struct Evidence {
    log: LogId,
    entries: BTreeMap<SeqId, Envelope>,
}
impl LogReplay for Evidence {
    fn log(&self) -> &LogId {
        &self.log
    }
    fn head(&self) -> Option<ChainHead> {
        self.entries.last_key_value().map(|(_, e)| ChainHead::of(e))
    }
    fn replay(&self, from: SeqId) -> BoxStream<'_, Result<Envelope, LogStoreError>> {
        Box::pin(stream::iter(
            self.entries.range(from..).map(|(_, e)| Ok(e.clone())),
        ))
    }
}
/// Owned publisher backend; production injects the broker transport, tests inject a fake.
pub struct Package<T: KokonoeTransport> {
    format: Format,
    policy: DeliveryPolicy,
    directory: PathBuf,
    transport: Option<T>,
    publisher: Option<Publisher<T>>,
    evidence: Option<Evidence>,
    cache: Option<crate::cache::Cache>,
    cache_records: usize,
    cache_bytes: u64,
    /// The writer of the context documents beside Sparkplug; none: no context topics.
    context_writer: Option<kyubi_clr::writer::Writer>,
    context_channels: BTreeSet<String>,
    owned_topics: BTreeSet<String>,
    /// Publishes awaiting `PUBACK`: the package's number until the host sends its window.
    window: usize,
    /// The signed contract's lines, for describe: what the format writes of them is answered.
    lines: Vec<kyubi_adapter_contract::adapter_sink::MappedLine>,
    /// The contract the host names, as it cites it, applied to the writer when it opens.
    contract: Option<String>,
}
/// The most publishes awaiting `PUBACK` the client takes: its admission, in-flight and
/// acknowledgement limits from the shipped MQTT settings. The host's window stays below it.
fn native_window() -> usize {
    let settings = crate::DEFAULT_SETTINGS;
    usize::try_from(
        settings
            .max_window
            .min(settings.inflight_limit)
            .min(settings.ack_capacity),
    )
    .unwrap_or(1)
    .max(1)
}
impl<T: KokonoeTransport> Package<T> {
    /// Capture package-owned storage and optionally an injected test transport.
    pub fn new(
        format: Format,
        policy: DeliveryPolicy,
        directory: PathBuf,
        transport: Option<T>,
    ) -> Self {
        let in_flight = policy.in_flight.get();
        Self {
            format,
            policy,
            directory,
            transport,
            publisher: None,
            evidence: None,
            cache: None,
            cache_records: 0,
            cache_bytes: 0,
            context_writer: None,
            context_channels: BTreeSet::new(),
            owned_topics: BTreeSet::new(),
            window: in_flight,
            lines: Vec::new(),
            contract: None,
        }
    }
    /// The newest context set the evidence cache holds, as sealed.
    fn latest_context(&self) -> Option<Envelope> {
        self.evidence
            .as_ref()
            .and_then(|e| {
                e.entries.values().rev().find(|e| {
                    <kyubi_context_contract::context_rows::Snapshot as kyubi_core::RecordKind>::is(
                        &e.record().kind(),
                    )
                })
            })
            .cloned()
    }
    fn context_messages(
        &self,
        _log: &LogId,
        envelope: &Envelope,
    ) -> Result<Vec<(String, Vec<u8>)>, Error> {
        // JSON: the context set is the writer's messages, one per asset on its context topic.
        if let Some(Publisher::Json(p)) = self.publisher.as_ref() {
            return p.encoder().context(envelope).map_err(Error::Detail);
        }
        // Sparkplug: the context documents' writer, one per asset on the same topics.
        match &self.context_writer {
            Some(writer) => documents(writer, envelope).map_err(Error::Detail),
            None => Ok(vec![]),
        }
    }
    fn persist_topics(&self) -> Result<(), Error> {
        let bytes = kyubi_process::encode_bounded(
            &self.owned_topics,
            usize::try_from(self.cache_bytes).map_err(|_| Error::Protocol)?,
        )
        .map_err(|_| Error::Protocol)?;
        atomic(&self.directory.join("published-topics.json"), &bytes)
    }
    fn compact(&mut self, through: SeqId) -> Result<(), Error> {
        let evidence = self.evidence.as_mut().ok_or(Error::Protocol)?;
        let mut latest: BTreeMap<ChannelId, (SeqId, Latest)> = BTreeMap::new();
        let mut gaps = BTreeSet::new();
        let mut context = None;
        let mut contexts = BTreeSet::new();
        for (seq, envelope) in &evidence.entries {
            let view =
                kyubi_observation_contract::reading_view(envelope).map_err(|_| Error::Protocol)?;
            let channel = match view.record() {
                Record::Unknown(_) if <kyubi_context_contract::context_rows::Snapshot as kyubi_core::RecordKind>::is(&envelope.kind()) => {
                    context = Some(*seq);
                    contexts.insert(*seq);
                    None
                }
                Record::RawPayload(value) => Some(value.channel.id()),
                Record::DataGap(gap) => {
                    gaps.insert(*seq);
                    Some(gap.channel)
                }
                _ => {
                    if let Some(Ok(recovery)) = envelope.open::<kyubi_history_contract::GapRecovery>()
                        && matches!(
                        recovery.outcome,
                        kyubi_history_contract::RecoveryOutcome::Full
                            | kyubi_history_contract::RecoveryOutcome::NotRecoverable(_)
                    ) && *seq <= through
                    {
                        gaps.remove(&recovery.gap.seq);
                    }
                    None
                }
            };
            // Only confirmed records can be announced at a restart (the view is
            // rebuilt up to the confirmed position), so the latest kept per
            // channel is the latest confirmed one; later records are kept whole.
            if let (Some(channel), Some(candidate)) = (channel, Latest::of(envelope.record()))
                && *seq <= through
                && replaces_latest(latest.get(&channel).map(|(_, l)| l), &candidate)
            {
                latest.insert(channel, (*seq, candidate));
            }
        }
        // JSON: a kept reading is written again at a restart (the view is rebuilt from what is
        // kept) against the context in force at its position, so that context set is kept too and
        // the reading reads exactly as it was first published.
        let in_force: Vec<SeqId> = if matches!(self.format, Format::Json) {
            latest
                .values()
                .map(|(seq, _)| *seq)
                .chain(gaps.iter().copied())
                .filter_map(|seq| contexts.range(..seq).next_back().copied())
                .collect()
        } else {
            Vec::new()
        };
        let kept: BTreeSet<_> = latest
            .values()
            .map(|(seq, _)| *seq)
            .chain(gaps)
            .chain(context)
            .chain(in_force)
            .collect();
        let removed: Vec<_> = evidence
            .entries
            .keys()
            .filter(|seq| **seq <= through && !kept.contains(seq))
            .copied()
            .collect();
        self.cache
            .as_mut()
            .ok_or(Error::Protocol)?
            .remove(&removed)?;
        evidence
            .entries
            .retain(|seq, _| *seq > through || kept.contains(seq));
        Ok(())
    }
}
fn topic_maps(
    mappings: &[MappingRow],
    selection: &crate::selection::Selection,
    structured: bool,
    layout: crate::layout::Layout,
) -> Result<(TopicMap, Vec<SparkplugPoint>), Error> {
    let mut topics = vec![];
    let mut points = vec![];
    for row in mappings {
        let channel = row.channel_id().map_err(|_| Error::Protocol)?;
        let fields = &row.fields;
        let field = |key: &str| fields.get(key).map(String::as_str).ok_or(Error::Protocol);
        let point = match fields.get("context") {
            Some(serialized) => PointPath::mapped(
                serde_json::from_str::<kyubi_context_contract::context::ResolvedContext>(
                    serialized,
                )
                .map_err(|_| Error::Protocol)?,
            ),
            None => PointPath::unmapped(
                &kyubi_core::DeviceId::new(field("device")?).map_err(|_| Error::Protocol)?,
                &kyubi_core::ChannelAddress::new(field("address")?).map_err(|_| Error::Protocol)?,
            )
            .map_err(|_| Error::Protocol)?,
        };
        if !selection.admits(&point, structured) {
            continue;
        }
        if let PointPath::Mapped(_) = &point {
            points.push(SparkplugPoint {
                channel,
                point: point.clone(),
                encoding: kyubi_core::PayloadEncoding::from_name(field("encoding")?)
                    .ok_or(Error::Protocol)?,
                unit: fields
                    .get("uom")
                    .map(|s| kyubi_core::UnitOfMeasure::new(s.clone()))
                    .transpose()
                    .map_err(|_| Error::Protocol)?,
            });
        }
        topics.push((channel, point));
    }
    Ok((
        TopicMap::build(
            TopicTree::with_layout(layout).map_err(Error::Detail)?,
            topics,
        )
        .map_err(|_| Error::Protocol)?,
        points,
    ))
}

#[async_trait]
impl<T: KokonoeTransport> Backend for Package<T> {
    fn window(&mut self, in_flight: std::num::NonZeroUsize) -> std::num::NonZeroUsize {
        // The client's own limit caps it; the host learns that from the answer.
        self.window = in_flight.get().min(native_window());
        match self.publisher.as_mut() {
            Some(Publisher::Json(p)) => p.set_window(self.window),
            Some(Publisher::Sparkplug(p)) => p.set_window(self.window),
            None => {}
        }
        std::num::NonZeroUsize::new(self.window).unwrap_or(std::num::NonZeroUsize::MIN)
    }
    fn speaks(&self) -> Vec<kyubi_adapter_contract::adapter_versions::PeerVersion> {
        kyubi_sink_context::speaks()
    }
    fn peer_versions(&self) -> Vec<kyubi_adapter_contract::adapter_versions::PeerVersion> {
        // A successful CONNACK confirms the requested MQTT level, not the broker's release.
        compatibility(self.format)
            .map(|metadata| {
                let mut observations = metadata.unannounced();
                if self.publisher.is_some()
                    && let Some(confirmed) = observations.first_mut()
                {
                    confirmed.version = metadata.serves.first().map(|served| served.level.clone());
                }
                observations
            })
            .unwrap_or_default()
    }
    async fn validate(&mut self, settings: SetupDraft) -> Result<(), Error> {
        validate_settings(self.format, &settings)
    }
    async fn open(
        &mut self,
        log: LogId,
        settings: SetupDraft,
        mappings: Vec<MappingRow>,
        _credentials: CredentialValues,
    ) -> Result<(), Error> {
        self.validate(settings.clone()).await?;
        if !self.directory.is_absolute() {
            return Err(Error::Protocol);
        }
        kyubi_fs::create_dir_durable(&self.directory)
            .map_err(|error| Error::io(&self.directory, error))?;
        kyubi_fs::private_directory(&self.directory)
            .map_err(|error| Error::io(&self.directory, error))?;
        self.cache_records = settings
            .values
            .get("cache_records")
            .ok_or(Error::Protocol)?
            .parse()
            .map_err(|_| Error::Protocol)?;
        self.cache_bytes = settings
            .values
            .get("cache_bytes")
            .ok_or(Error::Protocol)?
            .parse()
            .map_err(|_| Error::Protocol)?;
        let cache = crate::cache::Cache::open(
            &self.directory.join("evidence.db"),
            &log,
            self.cache_records,
            self.cache_bytes,
        )?;
        let entries = cache.load()?;
        self.cache = Some(cache);
        self.evidence = Some(Evidence {
            log: log.clone(),
            entries,
        });
        let selection = crate::selection::Selection::parse(&settings)?;
        let mut layout = crate::layout::Layout::reviewed().map_err(Error::Detail)?;
        layout.context_identity = layout.context.is_some();
        let (topics, points) = topic_maps(
            &mappings,
            &selection,
            matches!(self.format, Format::Sparkplug),
            layout.clone(),
        )?;
        self.context_channels = mappings
            .iter()
            .filter_map(|m| {
                m.channel_id()
                    .ok()
                    .filter(|id| topics.point(id).is_some())
                    .map(|id| id.to_string())
            })
            .collect();
        self.context_writer = match (&self.format, &layout.context) {
            (Format::Sparkplug, Some(context)) => Some(
                context_writer(
                    context,
                    Some(&settings),
                    Some(self.context_channels.clone()),
                    &log,
                )
                .map_err(Error::Detail)?,
            ),
            _ => None,
        };
        let latest_context = self.latest_context();
        // JSON: every message is the writer's, under the connection's format and contract.
        let mut projection = match self.format {
            Format::Json => {
                let mut projection = KokonoeProjection::new(
                    log.clone(),
                    topics.clone(),
                    // A context set carries only what this output's selection admits.
                    json_writer(Some(&settings))
                        .map_err(Error::Detail)?
                        .admitting(self.context_channels.clone()),
                );
                projection.contract(self.contract.as_deref());
                Some(projection)
            }
            Format::Sparkplug => None,
        };
        let cached_context = match (&projection, &latest_context) {
            (Some(projection), Some(e)) => projection.context(e).map_err(Error::Detail)?,
            (None, Some(e)) => self.context_messages(&log, e)?,
            (_, None) => Vec::new(),
        };
        self.owned_topics = if matches!(self.format, Format::Json) {
            topics
                .owned_topics()
                .into_iter()
                .map(|t| t.as_str().to_owned())
                .collect()
        } else {
            BTreeSet::new()
        };
        self.owned_topics
            .extend(cached_context.iter().map(|(topic, _)| topic.clone()));
        let previous_path = self.directory.join("published-topics.json");
        let previous: Vec<String> = match std::fs::File::open(&previous_path) {
            Ok(file) => {
                serde_json::from_reader(file.take(self.cache_bytes)).map_err(|_| Error::Protocol)?
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => vec![],
            Err(e) => return Err(Error::io(&previous_path, e)),
        };
        let clears: Vec<_> = previous
            .into_iter()
            .filter(|topic| !self.owned_topics.contains(topic))
            .collect();
        let transport = self.transport.take().ok_or(Error::Protocol)?;
        let config = PublisherConfig {
            window: native_window(),
            poll: Duration::from_millis(self.policy.idle_ms.get()),
            ack_timeout: Duration::from_millis(self.policy.ack_timeout_ms.get()),
        };
        let position = PositionFile::new(self.directory.join("confirmed.position"));
        self.publisher = Some(match self.format {
            Format::Json => {
                let status = topics.tree().status(&log.edge).as_str().to_owned();
                let mut publisher = KokonoePublisher::open(
                    transport,
                    projection.take().ok_or(Error::Protocol)?,
                    position,
                    log.clone(),
                    config,
                )
                .map_err(|_| Error::Protocol)?
                .with_status(status);
                publisher
                    .transport_mut()
                    .connect()
                    .await
                    .map_err(|error| Error::Detail(error.to_string()))?;
                if !publisher.clear(&clears, config.ack_timeout).await {
                    return Err(Error::Destination);
                }
                Publisher::Json(Box::new(publisher))
            }
            Format::Sparkplug => {
                let group =
                    SparkplugId::new(settings.values.get("group").ok_or(Error::Protocol)?.clone())
                        .map_err(|_| Error::Protocol)?;
                let node = SparkplugId::new(
                    settings
                        .values
                        .get("edge_node")
                        .ok_or(Error::Protocol)?
                        .clone(),
                )
                .map_err(|_| Error::Protocol)?;
                let map = SparkplugMap::build(group, node, points).map_err(|_| Error::Protocol)?;
                let templates = layout.sparkplug.clone();
                let mut face = SparkplugFace::new(
                    log.clone(),
                    map,
                    None,
                    sparkplug_writer(Some(&settings)).map_err(Error::Detail)?,
                )
                .with_layout(layout);
                face.contract(self.contract.as_deref());
                if let Some(templates) = templates {
                    // The writer reads the engineering facts its format names from each point's
                    // mapping row.
                    face = face.with_templates(templates).with_engineering(
                        mappings
                            .iter()
                            .filter_map(|row| Some((row.channel_id().ok()?, row.fields.clone())))
                            .collect(),
                    );
                }
                face.ready()
                    .map_err(|error| Error::Detail(error.to_string()))?;
                // Layout time: the model already sealed is checked before connecting.
                if let Some(context) = &latest_context {
                    face = face
                        .with_context(context)
                        .map_err(|error| Error::Detail(error.to_string()))?;
                }
                let mut publisher =
                    SparkplugPublisher::open(transport, face, position, log.clone(), config)
                        .map_err(|_| Error::Protocol)?;
                publisher
                    .transport_mut()
                    .connect()
                    .await
                    .map_err(|error| Error::Detail(error.to_string()))?;
                if !clears.is_empty()
                    && !publisher
                        .publish_context(clears.iter().map(|t| (t.clone(), vec![])).collect(), true)
                        .await
                {
                    return Err(Error::Destination);
                }
                Publisher::Sparkplug(Box::new(publisher))
            }
        });
        match self.publisher.as_mut().ok_or(Error::Protocol)? {
            Publisher::Json(p) => {
                p.set_context(cached_context);
                p.set_window(self.window);
            }
            Publisher::Sparkplug(p) => {
                p.set_context(cached_context);
                p.set_window(self.window);
            }
        }
        self.persist_topics()?;
        Ok(())
    }
    fn lines(&mut self, lines: Vec<kyubi_adapter_contract::adapter_sink::MappedLine>) {
        self.lines = lines;
    }
    fn contract(&mut self, contract: Option<String>) {
        match self.publisher.as_mut() {
            Some(Publisher::Json(p)) => p.encoder_mut().contract(contract.as_deref()),
            Some(Publisher::Sparkplug(p)) => p.face_mut().contract(contract.as_deref()),
            None => {}
        }
        self.contract = contract;
    }
    fn resume(&mut self, in_force: Envelope) {
        match self.publisher.as_mut() {
            Some(Publisher::Json(p)) => p.encoder_mut().resume(&in_force),
            Some(Publisher::Sparkplug(p)) => p.face_mut().resume(&in_force),
            None => {}
        }
    }
    /// The target as this output makes it: a broker keeps no schema, so a field is the
    /// publisher's own, answered as unchecked, never as the target's description. JSON: a line
    /// is answered where the format writes its field (`kyubi_clr::writer::Writer::answered`, the
    /// one answer for every message output); the body is the format's, never reshaped by the
    /// lines. Sparkplug does not take them (its metric shape is fixed): only a line naming a
    /// field it really writes for that part ([`sparkplug_writes`]) is answered; another is left
    /// unanswered, so the check says it is gone rather than claim a rename the publisher ignores.
    async fn describe(
        &mut self,
        only: Vec<String>,
    ) -> Result<Vec<kyubi_adapter_contract::adapter_sink::DescribedField>, Error> {
        let asked = kyubi_adapter_contract::adapter_sink::asked(&self.lines, &only);
        let answered: Vec<&kyubi_adapter_contract::adapter_sink::MappedLine> = match self.format {
            Format::Json => {
                let opened;
                let writer = match self.publisher.as_ref() {
                    Some(Publisher::Json(p)) => p.encoder().writer(),
                    _ => {
                        opened = json_writer(None).map_err(Error::Detail)?;
                        &opened
                    }
                };
                writer.answered(asked)
            }
            Format::Sparkplug => {
                let writes = sparkplug_writes()?;
                asked
                    .filter(|l| writes.contains(&(l.part.clone(), l.field.clone())))
                    .collect()
            }
        };
        Ok(answered
            .into_iter()
            .map(|l| {
                kyubi_adapter_contract::adapter_sink::DescribedField::self_made(l.field.clone())
            })
            .collect())
    }
    async fn preview(
        &mut self,
        envelopes: Vec<Envelope>,
        lines: Vec<kyubi_adapter_contract::adapter_sink::MappedLine>,
        limit: std::num::NonZeroUsize,
    ) -> Result<(Vec<kyubi_adapter_contract::adapter_sink::PreviewItem>, u64), Error> {
        // A copy of the delivering encoder: topic and message exactly as the next delivery
        // would publish them, read in log order; nothing is published.
        let publisher = match self.publisher.as_mut() {
            Some(Publisher::Json(publisher)) => publisher,
            Some(Publisher::Sparkplug(publisher)) => {
                return Ok(sparkplug_preview(publisher, &envelopes, limit));
            }
            None => {
                return Err(Error::Detail(
                    "this output cannot show what it will send without sending it".into(),
                ));
            }
        };
        let mut encoder = publisher.encoder().clone();
        // Every body is the format's JSON.
        let shown = |bytes: &[u8]| {
            serde_json::from_slice::<serde_json::Value>(bytes)
                .map(|body| kyubi_sink_process::preview::json(&body, &lines))
                .map_err(|_| Error::Protocol)
        };
        let mut items = Vec::new();
        for envelope in &envelopes {
            let at = envelope.id();
            // A context set: one item per asset message. Every record is projected (in log
            // order), so the readings after a context set read against it.
            let context = encoder.context(envelope);
            let projected = encoder.project(envelope);
            match context {
                Ok(messages) if !messages.is_empty() => {
                    for (topic, bytes) in messages {
                        items.push(kyubi_sink_process::preview::item(
                            format!("topic {topic}"),
                            shown(&bytes)?,
                        ));
                    }
                    continue;
                }
                Ok(_) => {}
                Err(why) => {
                    items.push(kyubi_sink_process::preview::declared(
                        at.get(),
                        "refused",
                        &why,
                    ));
                    continue;
                }
            }
            let item = match projected {
                Projection::Publish(published) => {
                    let Projected { topic, message } = *published;
                    let mut pieces = shown(message.bytes())?;
                    for loss in message.losses() {
                        kyubi_sink_process::preview::push(
                            &mut pieces,
                            format!("\nno value for {}: {}", loss.field, loss.reason),
                        );
                    }
                    kyubi_sink_process::preview::item(format!("topic {topic}"), pieces)
                }
                Projection::NotSent(n) => {
                    kyubi_sink_process::preview::declared(at.get(), &n.kind, &n.why)
                }
                Projection::Refused(why) => {
                    kyubi_sink_process::preview::declared(at.get(), "refused", &why)
                }
                Projection::NotPublished => continue,
            };
            items.push(item);
        }
        let more = items.len().saturating_sub(limit.get());
        // Newest first.
        let items = items.into_iter().rev().take(limit.get()).collect();
        Ok((items, u64::try_from(more).unwrap_or(u64::MAX)))
    }
    async fn arrived(
        &mut self,
        _limit: std::num::NonZeroUsize,
        _after: Option<String>,
    ) -> Result<
        (
            Vec<kyubi_adapter_contract::adapter_sink::ArrivedItem>,
            Option<String>,
        ),
        Error,
    > {
        Err(Error::Detail(
            "an MQTT broker keeps no history to read back; subscribe to the output's topics to see what arrives".into(),
        ))
    }
    async fn deliver(&mut self, mut envelopes: Vec<Envelope>) -> Result<SeqId, Error> {
        // The batch is written first (JSON messages, Sparkplug metrics); a record the format
        // refuses is refused to the host (set aside, a recorded loss) once every record before it
        // is confirmed, and is never staged, so nothing publishes it.
        let mut refused = None;
        let first_refused = match self.publisher.as_mut() {
            Some(Publisher::Json(p)) => p.encoder_mut().prepare(&envelopes),
            Some(Publisher::Sparkplug(p)) => p.face_mut().prepare(&envelopes),
            None => None,
        };
        if let Some((at, reason)) = first_refused {
            envelopes.retain(|e| e.id() < at);
            refused = Some(Error::Refused { at, reason });
        }
        let Some(last) = envelopes.last() else {
            return Err(refused.unwrap_or(Error::Protocol));
        };
        let through = last.id();
        self.cache
            .as_mut()
            .ok_or(Error::Protocol)?
            .stage(&envelopes)?;
        let latest_context = self
            .evidence
            .as_ref()
            .into_iter()
            .flat_map(|e| e.entries.values())
            .chain(envelopes.iter())
            .filter(|e| {
                <kyubi_context_contract::context_rows::Snapshot as kyubi_core::RecordKind>::is(
                    &e.record().kind(),
                )
            })
            .map(Envelope::id)
            .max();
        let mut topics_changed = false;
        for envelope in &envelopes {
            if <kyubi_context_contract::context_rows::Snapshot as kyubi_core::RecordKind>::is(
                &envelope.record().kind(),
            ) {
                let log = &self.evidence.as_ref().ok_or(Error::Protocol)?.log;
                let messages = self.context_messages(log, envelope)?;
                if Some(envelope.id()) == latest_context {
                    let before = self.owned_topics.len();
                    self.owned_topics
                        .extend(messages.iter().map(|(topic, _)| topic.clone()));
                    topics_changed |= before != self.owned_topics.len();
                }
                let confirmed = match self.publisher.as_mut().ok_or(Error::Protocol)? {
                    Publisher::Json(p) => {
                        p.publish_context(messages, Some(envelope.id()) == latest_context)
                            .await
                    }
                    Publisher::Sparkplug(p) => {
                        p.publish_context(messages, Some(envelope.id()) == latest_context)
                            .await
                    }
                };
                if !confirmed {
                    return Err(Error::Destination);
                }
            }
        }
        if topics_changed {
            self.persist_topics()?;
        }
        let evidence = self.evidence.as_mut().ok_or(Error::Protocol)?;
        for envelope in envelopes {
            evidence.entries.insert(envelope.id(), envelope);
        }
        let publisher = self.publisher.as_mut().ok_or(Error::Protocol)?;
        let evidence = self.evidence.as_mut().ok_or(Error::Protocol)?;
        tokio::time::timeout(
            Duration::from_millis(self.policy.ack_timeout_ms.get()),
            async {
                loop {
                    let position = match publisher {
                        Publisher::Json(p) => {
                            p.turn(evidence).await;
                            p.persisted()
                        }
                        Publisher::Sparkplug(p) => {
                            p.turn(evidence).await;
                            p.persisted()
                        }
                    };
                    let cause = match publisher {
                        Publisher::Json(p) => p.transport().failure_reason(),
                        Publisher::Sparkplug(p) => p.transport().failure_reason(),
                    };
                    if let Some(cause) = cause {
                        return Err(Error::Detail(cause));
                    }
                    if position >= Some(through) {
                        return Ok::<_, Error>(());
                    }
                }
            },
        )
        .await
        .map_err(|_| Error::Timeout)??;
        self.compact(through)?;
        match refused {
            Some(refused) => Err(refused),
            None => Ok(through),
        }
    }
    /// What the batch was written without, counted from what the writer prepared for it: JSON
    /// messages, Sparkplug metric lists.
    fn lost(&mut self) -> Option<kyubi_adapter_contract::adapter_sink::Lost> {
        match self.publisher.as_mut()? {
            Publisher::Json(p) => p.encoder_mut().lost(),
            Publisher::Sparkplug(p) => p.face_mut().lost(),
        }
    }
    async fn maintain(&mut self) -> Result<(), Error> {
        let publisher = self.publisher.as_mut().ok_or(Error::Protocol)?;
        let evidence = self.evidence.as_mut().ok_or(Error::Protocol)?;
        match publisher {
            Publisher::Json(p) => p.turn(evidence).await,
            Publisher::Sparkplug(p) => p.turn(evidence).await,
        }
        let cause = match publisher {
            Publisher::Json(p) => p.transport().failure_reason(),
            Publisher::Sparkplug(p) => p.transport().failure_reason(),
        };
        if let Some(cause) = cause {
            return Err(Error::Detail(cause));
        }
        Ok(())
    }
    async fn close(&mut self) -> Result<(), Error> {
        if let Some(publisher) = self.publisher.as_mut() {
            let max = Duration::from_millis(self.policy.ack_timeout_ms.get());
            let done = match publisher {
                Publisher::Json(p) => p.go_offline(max).await,
                Publisher::Sparkplug(p) => p.go_offline(max).await,
            };
            if !done {
                return Err(Error::Shutdown);
            }
        }
        self.publisher = None;
        self.evidence = None;
        self.cache = None;
        Ok(())
    }
}
fn atomic(path: &Path, bytes: &[u8]) -> Result<(), Error> {
    kyubi_fs::save(path, bytes).map_err(|error| Error::io(path, error))
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct CredentialMetadata {
    credentials: Vec<kyubi_credentials::CredentialDeclaration>,
}
fn credentials() -> Result<Vec<kyubi_credentials::CredentialDeclaration>, String> {
    kyubi_sink_process::data::toml::<CredentialMetadata>(
        "credentials.toml",
        include_str!("../../../connectors/native-mqtt/credentials.toml"),
    )
    .map(|metadata| metadata.credentials)
    .map_err(|_| "Invalid credential declaration".into())
}

/// Validate semantic connection settings without resolving secrets or contacting a destination.
pub fn validate_settings(format: Format, settings: &SetupDraft) -> Result<(), Error> {
    crate::layout::Layout::reviewed().map_err(Error::Detail)?;
    declaration(format)
        .map_err(|_| Error::Protocol)?
        .validate_draft_details(settings)
        .map_err(|_| Error::Protocol)?;
    crate::selection::Selection::parse(settings)?;
    let value = |name: &str| settings.values.get(name).map(String::as_str).unwrap_or("");
    if value("host").contains(['@', '/', '\\', '?', '#'])
        || value("host").chars().any(char::is_whitespace)
    {
        return Err(Error::Protocol);
    }
    value("tls").parse::<bool>().map_err(|_| Error::Protocol)?;
    let encrypted = brokers(settings)?.iter().any(BrokerAddr::tls);
    if encrypted && !Path::new(value("ca_file")).is_absolute() {
        return Err(Error::Protocol);
    }
    if value("client_cert_file").is_empty() != value("client_key").is_empty()
        || (!value("client_cert_file").is_empty()
            && (!encrypted || !Path::new(value("client_cert_file")).is_absolute()))
    {
        return Err(Error::Protocol);
    }
    if value("username").is_empty() != value("password").is_empty() {
        return Err(Error::Protocol);
    }
    if matches!(format, Format::Sparkplug) {
        SparkplugId::new(value("group")).map_err(|_| Error::Protocol)?;
        SparkplugId::new(value("edge_node")).map_err(|_| Error::Protocol)?;
    }
    Ok(())
}

/// Decode the package-owned ordered failover declaration; the host never parses broker URLs.
pub fn brokers(settings: &SetupDraft) -> Result<Vec<BrokerAddr>, Error> {
    let value = |key: &str| settings.values.get(key).map(String::as_str).unwrap_or("");
    let mut brokers = vec![
        BrokerAddr::new(
            value("host"),
            value("port").parse().map_err(|_| Error::Protocol)?,
            value("tls").parse().map_err(|_| Error::Protocol)?,
        )
        .map_err(|_| Error::Protocol)?,
    ];
    for endpoint in value("failover_brokers")
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let (scheme, authority) = endpoint.split_once("://").ok_or(Error::Protocol)?;
        let tls = match scheme {
            "mqtt" => false,
            "mqtts" => true,
            _ => return Err(Error::Protocol),
        };
        let (host, port) = authority.rsplit_once(':').ok_or(Error::Protocol)?;
        let host = host.trim_start_matches('[').trim_end_matches(']');
        if host.is_empty()
            || host.contains(['@', '/', '\\', '?', '#'])
            || host.chars().any(char::is_whitespace)
        {
            return Err(Error::Protocol);
        }
        brokers.push(
            BrokerAddr::new(host, port.parse().map_err(|_| Error::Protocol)?, tls)
                .map_err(|_| Error::Protocol)?,
        );
    }
    Ok(brokers)
}

#[cfg(test)]
mod resolved_context_tests {
    use super::*;
    #[test]
    fn delivery_metadata_uses_the_host_projection_without_hierarchy_columns() {
        let channel = kyubi_core::SourceChannel {
            device: kyubi_core::DeviceId::new("d").unwrap(),
            adapter: "fixture".into(),
            address: kyubi_core::ChannelAddress::new("a").unwrap(),
            encoding: kyubi_core::PayloadEncoding::Bytes,
        };
        let context = kyubi_context_contract::context::ResolvedContext {
            path: kyubi_context_contract::context::Path::Levels(vec![
                kyubi_context_contract::context::Level {
                    id: "company-level".into(),
                    segment: "value".into(),
                },
            ]),
            topic: "company/value/member".into(),
            owner: Some("company/value".into()),
            name: Some("member".into()),
            role: None,
            edition: None,
        };
        let row = MappingRow {
            channel: channel.id().to_string(),
            fields: std::collections::BTreeMap::from([
                ("device".into(), "d".into()),
                ("address".into(), "a".into()),
                ("encoding".into(), "bytes".into()),
                ("context".into(), serde_json::to_string(&context).unwrap()),
            ]),
        };
        let selection = crate::selection::Selection::parse(
            &kyubi_adapter_contract::connection_setup::SetupDraft {
                adapter: "fixture".into(),
                values: Default::default(),
            },
        )
        .unwrap();
        let (topics, points) =
            topic_maps(&[row], &selection, true, crate::layout::Layout::default()).unwrap();
        assert_eq!(points.len(), 1);
        assert_eq!(
            topics.state(&channel.id()).unwrap().as_str(),
            "kokonoe/company/value/member/state"
        );
    }
}

/// Sparkplug "Will send": the data messages the delivering face and encoder make, newest first
/// (at most `limit`, the rest counted), each read back from its encoded bytes: what the broker
/// receives, metric by metric. Nothing is published.
fn sparkplug_preview<T: KokonoeTransport>(
    publisher: &SparkplugPublisher<T>,
    envelopes: &[Envelope],
    limit: std::num::NonZeroUsize,
) -> (Vec<kyubi_adapter_contract::adapter_sink::PreviewItem>, u64) {
    let messages = publisher.dry_run(envelopes);
    let names = publisher.metric_names();
    let more = messages.len().saturating_sub(limit.get());
    let items = messages
        .iter()
        .rev()
        .take(limit.get())
        .map(|(topic, bytes)| {
            kyubi_sink_process::preview::item(topic.clone(), sparkplug_pieces(bytes, &names))
        })
        .collect();
    (items, u64::try_from(more).unwrap_or(u64::MAX))
}

/// One encoded Sparkplug payload as a person reads it: its `seq` and size, then one line per
/// metric (name, type, value, source time) with its value as the piece's value.
fn sparkplug_pieces(
    bytes: &[u8],
    names: &std::collections::BTreeMap<u64, String>,
) -> Vec<kyubi_adapter_contract::adapter_sink::PreviewPiece> {
    use kyubi_sink_process::preview::push;
    use kyubi_sparkplug::proto::metric::Value;
    let mut out = Vec::new();
    let Ok(payload) = kyubi_sparkplug::proto::decode(bytes) else {
        push(
            &mut out,
            format!("{} bytes that do not read back as Sparkplug\n", bytes.len()),
        );
        return out;
    };
    push(
        &mut out,
        format!(
            "seq {} \u{b7} {} bytes protobuf\n",
            payload
                .seq
                .map_or_else(|| "-".to_owned(), |s| s.to_string()),
            bytes.len()
        ),
    );
    for metric in &payload.metrics {
        let name = metric
            .name
            .clone()
            .or_else(|| metric.alias.and_then(|a| names.get(&a).cloned()))
            .unwrap_or_else(|| format!("alias {}", metric.alias.unwrap_or_default()));
        let kind = metric
            .datatype
            .and_then(kyubi_sparkplug::DataType::name_of)
            .unwrap_or("?");
        let value = match &metric.value {
            _ if metric.is_null == Some(true) => None,
            Some(Value::IntValue(v)) => Some(v.to_string()),
            Some(Value::LongValue(v)) => Some(v.to_string()),
            Some(Value::FloatValue(v)) => Some(v.to_string()),
            Some(Value::DoubleValue(v)) => Some(v.to_string()),
            Some(Value::BooleanValue(v)) => Some(v.to_string()),
            Some(Value::StringValue(v)) => Some(v.clone()),
            Some(Value::BytesValue(v)) => Some(format!("{} bytes", v.len())),
            Some(Value::TemplateValue(t)) => Some(format!("template, {} members", t.metrics.len())),
            None => None,
        };
        push(&mut out, format!("{name} ({kind}) = "));
        out.push(kyubi_adapter_contract::adapter_sink::PreviewPiece {
            text: value.clone().unwrap_or_else(|| "null".into()),
            field: None,
            value,
        });
        let at = metric
            .timestamp
            .map(|t| format!(" at {t}"))
            .unwrap_or_default();
        push(&mut out, format!("{at}\n"));
    }
    out
}

#[cfg(test)]
mod sparkplug_describe_tests {
    use super::*;
    use kyubi_adapter_contract::adapter_sink::MappedLine;

    /// The quality goes out under the Sparkplug language's own property, as the format writes
    /// it (hole 60): describe answers it there, and never under a name a layout key gives.
    #[tokio::test]
    async fn describe_answers_the_quality_where_the_format_writes_it() {
        let mut package: Package<crate::MqttKokonoeTransport> =
            Package::new(Format::Sparkplug, policy().unwrap(), PathBuf::new(), None);
        let line = |field: &str| MappedLine {
            part: "quality".into(),
            field: field.into(),
            layout_column: false,
        };
        package.lines(vec![line("metric.quality"), line("metric.PlantQuality")]);
        let got = package.describe(vec!["metric".into()]).await.unwrap();
        let names: Vec<&str> = got.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["metric.quality"]);
    }
}

#[cfg(test)]
mod sparkplug_preview_tests {
    use super::sparkplug_pieces;

    #[test]
    fn a_payload_reads_back_metric_by_metric_and_rubbish_is_said_plainly() {
        let payload = kyubi_sparkplug::Payload {
            timestamp: Some(1),
            seq: Some(4),
            metrics: vec![kyubi_sparkplug::Metric {
                name: None,
                alias: Some(9),
                timestamp: Some(1_764_000_000_000),
                datatype: kyubi_sparkplug::DataType::Double,
                is_historical: false,
                value: Some(kyubi_sparkplug::MetricValue::Double(21.5)),
                properties: vec![],
            }],
        };
        let bytes = kyubi_sparkplug::proto::encode(&payload);
        let names = std::collections::BTreeMap::from([(9, "Pump/speed".to_owned())]);
        let pieces = sparkplug_pieces(&bytes, &names);
        let text: String = pieces.iter().map(|p| p.text.as_str()).collect();
        assert!(text.starts_with("seq 4"), "{text}");
        assert!(text.contains("Pump/speed (Double) = 21.5"), "{text}");
        assert!(pieces.iter().any(|p| p.value.as_deref() == Some("21.5")));
        for rubbish in [&b"\xff\xff\xff"[..], &[0x0a; 64][..]] {
            let text: String = sparkplug_pieces(rubbish, &names)
                .iter()
                .map(|p| p.text.as_str())
                .collect();
            assert!(
                text.contains("do not read back") || text.starts_with("seq"),
                "{text}"
            );
        }
    }
}

#[cfg(test)]
mod carry_tests {
    use super::*;

    /// hole 60: neither set-up names `layout` any more, and a connection saved with one (the
    /// shipped document or another key) carries off as a recorded upgrade revision naming the
    /// old setting and value; the carried settings are exactly the set-up's own.
    #[test]
    fn a_saved_layout_carries_off_and_is_no_setting() {
        for (format, name) in [(Format::Json, "json"), (Format::Sparkplug, "sparkplug")] {
            let setup = declaration(format).unwrap();
            assert!(
                !setup.fields.iter().any(|f| f.id == "layout"),
                "{name} still names layout"
            );
            let fresh = setup.initial_draft().unwrap();
            for old in [crate::layout::DOCUMENT, "site-layout.toml"] {
                let mut saved = fresh.clone();
                saved.values.insert("layout".into(), old.into());
                let (carried, said) = compatibility(format)
                    .unwrap()
                    .carry(&setup, &saved)
                    .unwrap()
                    .unwrap_or_else(|| panic!("{name}: a saved layout is not carried"));
                assert_eq!(carried.values, fresh.values, "{name}");
                assert!(
                    said.iter()
                        .any(|s| s.contains(&format!("`layout` = `{old}` is no longer a setting"))),
                    "{name}: {said:?}"
                );
            }
            // Nothing saved under the old name: nothing to carry.
            assert!(
                compatibility(format)
                    .unwrap()
                    .carry(&setup, &fresh)
                    .unwrap()
                    .is_none()
            );
        }
    }

    /// hole 60, B8 and B9: a Sparkplug connection saved with `sparkplug-b@2` (or the unversioned
    /// name) is carried to `sparkplug-b@3`, the template model's version, as a recorded upgrade
    /// revision naming the old value; its writer then loads, and a value never shipped is refused.
    #[test]
    fn a_saved_sparkplug_b_2_format_carries_to_version_3() {
        let format = kyubi_adapter_contract::adapter_versions::FORMAT;
        let setup = declaration(Format::Sparkplug).unwrap();
        let versions = compatibility(Format::Sparkplug).unwrap();
        assert_eq!(versions.formats(), ["sparkplug-b@3"]);
        for old in ["sparkplug-b@2", "sparkplug-b"] {
            let mut saved = setup.initial_draft().unwrap();
            saved.values.insert(format.into(), old.into());
            let (carried, said) = versions
                .carry(&setup, &saved)
                .unwrap()
                .unwrap_or_else(|| panic!("{old} is not carried"));
            assert_eq!(
                carried.values.get(format).map(String::as_str),
                Some("sparkplug-b@3"),
                "{old}"
            );
            assert!(said.iter().any(|s| s.contains(old)), "{old}: {said:?}");
            let writer = sparkplug_writer(Some(&carried)).unwrap();
            assert_eq!(writer.profile().cite(), "sparkplug-b@3");
        }
        let mut never = setup.initial_draft().unwrap();
        never.values.insert(format.into(), "sparkplug-b@1".into());
        // A value the carry does not name is this version's as it is: one never shipped is
        // refused by the writer, never written under another version.
        assert!(versions.carry(&setup, &never).unwrap().is_none());
        assert!(sparkplug_writer(Some(&never)).is_err());
    }
}

#[cfg(test)]
mod pin_tests {
    use super::*;

    /// hole 60: what a contract pins for this output (the profile's canonical form and digest,
    /// read by a host that has no codec) is exactly what its own writers encode with, the
    /// Sparkplug metrics profile included (its quality table is part of the digest).
    #[test]
    fn the_pinned_profile_is_the_one_each_writer_encodes_with() {
        let languages =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../context/languages");
        for (format, writer) in [
            (Format::Json, json_writer(None).unwrap()),
            (Format::Sparkplug, sparkplug_writer(None).unwrap()),
        ] {
            let served = compatibility(format).unwrap().formats();
            let pinned = kyubi_clr::writer::shipped_record(&served[0], &languages).unwrap();
            assert_eq!(pinned, writer.profile().record(), "{}", served[0]);
            assert_eq!(pinned.digest_hex(), writer.profile().digest());
        }
    }
}
