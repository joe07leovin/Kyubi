//! Kokonoe's Sparkplug B face (ADR 0018, M6 step 7): the model and the state
//! of one edge node. Broker-agnostic, no I/O, no protobuf type: the MQTT
//! adapter encodes [`Payload`] with `prost`.
//!
//! - One edge node: `group` and `edge_node` come from config.
//! - Device = the pack-resolved owning entity, folded with the step 2
//!   escaper; metric = the signal. Unmapped channels are not published.
//! - [`SparkplugFace::birth`] restarts `seq` at 0: NBIRTH (with `bdSeq`),
//!   then one DBIRTH per device with every metric's current value.
//! - [`SparkplugFace::data`] makes one DDATA per value or gap, `seq` 0-255
//!   wrapping. A gap is `is_null` with `quality` bad, never the last value.
//! - Every metric's value, time and properties are the CLR writer's (hole 60:
//!   the output's `format`, a `metrics` write profile): this face only names,
//!   aliases and sequences them ([`crate::sparkplug_metrics`]). So is the template
//!   model (definitions, instances, engineering properties) and the birth metric of a
//!   point with no record yet (`Writer::templates`, [`crate::sparkplug_templates`]).
//! - Forward-only ([`replaces_latest`]) decides what is current. A record
//!   that does not become current (a late value that is older, a backfill or
//!   operator value, or a replay of a record the face already saw) is
//!   `is_historical`.
//! - Nothing is retained, and no command topic exists (ADR 0012).

use std::collections::BTreeMap;

use crate::kokonoe_topic::PointPath;
use kyubi_clr::output::{MetricList, ReadContext, TemplateModel, TemplatePoint, TemplatePoints};
use kyubi_clr::writer::Writer;
use kyubi_context::mapping_suggest::suggest_segment;
use kyubi_core::ChannelId;
use kyubi_core::Envelope;
use kyubi_core::LogId;
use kyubi_core::PayloadEncoding;
use kyubi_core::Record;
use kyubi_core::SeqId;
use kyubi_core::TimestampMs;
use kyubi_core::UnitOfMeasure;
use kyubi_payload::{Latest, MappingVersion, Origin, replaces_latest};

use crate::kokonoe_template::{TemplateError, TemplateLayout};

/// The wire model is the shared Sparkplug codec's; this face only maps the
/// site's channels onto it.
pub use kyubi_sparkplug::{
    BD_SEQ_METRIC, BdSeq, DataType, IdError, MessageType, Metric, MetricValue, NAMESPACE, Payload,
    Property, PropertyValue, REBIRTH_METRIC, SparkplugId, SparkplugMessage, TemplateValue,
};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SparkplugError {
    /// A group or edge node id that is empty or holds `/`, `+` or `#`.
    #[error(transparent)]
    Id(#[from] IdError),
    /// An equipment path with nothing left once folded.
    #[error("equipment path {path:?} folds to nothing")]
    Unfoldable { path: String },
    /// Two channels on one device and metric.
    #[error("channels {first} and {second} both map to Sparkplug metric {device}/{metric}")]
    Collision {
        /// The shared device.
        device: String,
        /// The shared metric.
        metric: String,
        /// The channel that claimed it first (in `ChannelId` order).
        first: ChannelId,
        /// The channel that collided with it.
        second: ChannelId,
    },
}

/// One channel to publish on Sparkplug.
#[derive(Debug, Clone)]
pub struct SparkplugPoint {
    pub channel: ChannelId,
    /// Its point; an unmapped one is skipped.
    pub point: PointPath,
    /// How its payload is encoded; gives the metric's datatype.
    pub encoding: PayloadEncoding,
    /// Its unit of measure, if mapped.
    pub unit: Option<UnitOfMeasure>,
}

/// One metric of the edge node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetricDef {
    device: String,
    name: String,
    alias: u64,
    encoding: PayloadEncoding,
    unit: Option<String>,
}

impl MetricDef {
    pub fn device(&self) -> &str {
        &self.device
    }

    /// The metric name (the signal).
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The alias, from 1.
    pub fn alias(&self) -> u64 {
        self.alias
    }

    pub fn encoding(&self) -> PayloadEncoding {
        self.encoding
    }

    /// The datatype its births announce: a metric whose record carries no value goes out null
    /// under it.
    pub fn datatype(&self) -> DataType {
        DataType::of(self.encoding)
    }
}

/// Each mapped channel's device, metric and alias under one edge node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SparkplugMap {
    group: SparkplugId,
    node: SparkplugId,
    metrics: BTreeMap<ChannelId, MetricDef>,
}

impl SparkplugMap {
    /// Builds the map. Unmapped points are skipped. Aliases are 1.. in
    /// (device, metric) order. Fails on two channels with one device and
    /// metric (checked in `ChannelId` order).
    pub fn build(
        group: SparkplugId,
        node: SparkplugId,
        points: impl IntoIterator<Item = SparkplugPoint>,
    ) -> Result<Self, SparkplugError> {
        let mut by_channel = BTreeMap::new();
        for p in points {
            let PointPath::Mapped(path) = &p.point else {
                continue;
            };
            let owner = path.owner.as_ref().ok_or(SparkplugError::Unfoldable {
                path: path.topic.clone(),
            })?;
            let device = suggest_segment(owner).ok_or_else(|| SparkplugError::Unfoldable {
                path: owner.clone(),
            })?;
            by_channel.insert(
                p.channel,
                (
                    device,
                    path.name
                        .clone()
                        .ok_or_else(|| SparkplugError::Unfoldable {
                            path: path.topic.clone(),
                        })?,
                    p.encoding,
                    p.unit.map(|u| u.as_str().to_owned()),
                ),
            );
        }
        let mut seen: BTreeMap<(String, String), ChannelId> = BTreeMap::new();
        for (channel, (device, metric, _, _)) in &by_channel {
            let key = (device.clone(), metric.clone());
            if let Some(first) = seen.get(&key) {
                return Err(SparkplugError::Collision {
                    device: key.0,
                    metric: key.1,
                    first: *first,
                    second: *channel,
                });
            }
            seen.insert(key, *channel);
        }
        let aliases: BTreeMap<ChannelId, u64> =
            seen.values().zip(1u64..).map(|(c, a)| (*c, a)).collect();
        let metrics = by_channel
            .into_iter()
            .map(|(channel, (device, name, encoding, unit))| {
                let alias = aliases.get(&channel).copied().unwrap_or_default();
                (
                    channel,
                    MetricDef {
                        device,
                        name,
                        alias,
                        encoding,
                        unit,
                    },
                )
            })
            .collect();
        Ok(Self {
            group,
            node,
            metrics,
        })
    }

    /// The channel's metric, if it publishes.
    pub fn metric(&self, channel: &ChannelId) -> Option<&MetricDef> {
        self.metrics.get(channel)
    }

    /// Every metric, in alias order.
    pub fn metrics(&self) -> Vec<(ChannelId, &MetricDef)> {
        let mut all: Vec<_> = self.metrics.iter().map(|(c, d)| (*c, d)).collect();
        all.sort_by_key(|(_, d)| d.alias);
        all
    }

    /// The topic of a message: `spBv1.0/<group>/<type>/<edge_node>[/<device>]`.
    pub fn topic(&self, kind: MessageType, device: Option<&str>) -> String {
        kyubi_sparkplug::topic::format(self.group.as_str(), kind, self.node.as_str(), device)
    }
}

#[derive(Debug, Clone)]
struct Current {
    latest: Latest,
    metric: Metric,
}

/// Template state: the session's settings, the model waiting for the next (paced) rebirth and
/// the last refusal logged.
#[derive(Debug, Clone)]
struct Templates {
    layout: TemplateLayout,
    pending: Option<TemplateModel>,
    refused: Option<TemplateError>,
}

/// The state of one edge node: the current value per metric (rebuilt from
/// the log), what it has seen, and the message `seq`.
#[derive(Debug, Clone)]
pub struct SparkplugFace {
    layout: crate::layout::Layout,
    log: LogId,
    /// The output's writer: the only place a metric's value and properties, and the template
    /// model, are built.
    writer: Writer,
    /// The reader before any context record was read.
    base: ReadContext,
    /// The reader as it stood after each context record read, by the record's position.
    readers: BTreeMap<SeqId, ReadContext>,
    /// What the writer wrote of records a delivery prepared, by position.
    prepared: BTreeMap<SeqId, Written>,
    /// What the metric lists of the batches prepared since the package last asked were
    /// written without.
    lost: kyubi_clr::lost::LossTally,
    map: SparkplugMap,
    mapping_version: Option<MappingVersion>,
    /// Each point's mapping facts (its mapping row's fields), by channel: the writer reads the
    /// engineering facts the format names from them.
    facts: BTreeMap<ChannelId, BTreeMap<String, String>>,
    /// The points as the writer's template form reads them, in alias order.
    points: TemplatePoints,
    /// The writer's template form the last birth announced (before any context set, and in the
    /// flat shape: only each point's birth metric with no record yet).
    born: TemplateModel,
    /// Why the writer gave no template form for these points, if it did not.
    unwritten: Option<TemplateError>,
    current: BTreeMap<ChannelId, Current>,
    through: Option<SeqId>,
    seq: u8,
    templates: Option<Templates>,
    rebirth: Option<TemplateLayout>,
}

/// What the writer wrote of one record: its metric list, nothing (a kind it declares not
/// sent), or why it refuses it.
type Written = Result<Option<MetricList>, String>;

fn millis(t: TimestampMs) -> Option<u64> {
    u64::try_from(t.get()).ok()
}

impl SparkplugFace {
    /// A face of `log` through `map`, named by bundle `mapping_version`, its metrics written by
    /// `writer` (opened here on `log`).
    pub fn new(
        log: LogId,
        map: SparkplugMap,
        mapping_version: Option<MappingVersion>,
        mut writer: Writer,
    ) -> Self {
        writer.open(log.clone());
        let base = writer.reader().cloned().unwrap_or_else(|| {
            ReadContext::new(
                log.clone(),
                kyubi_adapter_contract::sample_reading::Sources::shipped(),
            )
        });
        let mut face = Self {
            layout: crate::layout::Layout::default(),
            writer,
            base,
            readers: BTreeMap::new(),
            prepared: BTreeMap::new(),
            lost: kyubi_clr::lost::LossTally::default(),
            log,
            map,
            mapping_version,
            facts: BTreeMap::new(),
            points: TemplatePoints::default(),
            born: TemplateModel::default(),
            unwritten: None,
            current: BTreeMap::new(),
            through: None,
            seq: 0,
            templates: None,
            rebirth: None,
        };
        face.refresh();
        face
    }

    /// The points as the writer reads them now, and their template form before any context set
    /// (each point's birth metric with no record yet).
    fn refresh(&mut self) {
        self.points = TemplatePoints {
            points: self
                .map
                .metrics()
                .into_iter()
                .map(|(channel, def)| TemplatePoint {
                    id: channel.to_string(),
                    device: def.device.clone(),
                    alias: def.alias,
                    encoding: def.encoding,
                    unit: def.unit.clone(),
                    facts: self.facts.get(&channel).cloned().unwrap_or_default(),
                })
                .collect(),
            mapping_version: self.mapping_version.map(MappingVersion::get),
            // The installed context joins by the point's identity.
            identified: self.layout.point_identity_key().is_some(),
        };
        match self.writer.unrecorded(&self.points) {
            Ok(Ok(model)) => {
                self.born = model;
                self.unwritten = None;
            }
            Ok(Err(refused)) => self.unwritten = Some(refused.into()),
            Err(e) => self.unwritten = Some(TemplateError::Unwritten(e.to_string())),
        }
    }

    /// Whether the writer gives every point its birth metric: the package refuses to open
    /// otherwise.
    ///
    /// # Errors
    /// Why the writer gave no template form for these points.
    pub fn ready(&self) -> Result<(), TemplateError> {
        self.unwritten.clone().map_or(Ok(()), Err)
    }

    /// Publish things as instances of their kind's Template when `layout`
    /// says `templates`; `flat` leaves the face as it was.
    #[must_use]
    pub fn with_templates(mut self, layout: TemplateLayout) -> Self {
        self.rebirth = Some(layout.clone());
        if layout.templates() {
            self.templates = Some(Templates {
                layout,
                pending: None,
                refused: None,
            });
        }
        self
    }

    /// Each point's mapping facts (its mapping row's fields), by channel: the writer publishes
    /// the engineering facts its format names as member properties.
    #[must_use]
    pub fn with_engineering(
        mut self,
        facts: BTreeMap<ChannelId, BTreeMap<String, String>>,
    ) -> Self {
        self.facts = facts;
        self.refresh();
        self
    }

    /// Builds the templates of the sealed context set `context` now (layout time): the first
    /// birth carries them. Without templates on, does nothing.
    ///
    /// # Errors
    /// A name, member count, conflict or birth size the format or layout refuses, or a record
    /// the writer does not read.
    pub fn with_context(mut self, context: &Envelope) -> Result<Self, TemplateError> {
        if self.templates.is_some()
            && let Some(model) = self.model_at(context)?
        {
            self.born = model;
        }
        Ok(self)
    }

    /// The pacing of a wanted rebirth: `Some` once a context change gave a
    /// new template model that no birth has announced yet.
    pub fn rebirth_wanted(&self) -> Option<std::time::Duration> {
        let t = self.templates.as_ref()?;
        t.pending
            .as_ref()
            .map(|_| std::time::Duration::from_millis(t.layout.rebirth_pace_ms))
    }

    /// The layout section whose pacing and limits rebirths follow, if given.
    pub fn rebirth_layout(&self) -> Option<&TemplateLayout> {
        self.templates
            .as_ref()
            .map(|t| &t.layout)
            .or(self.rebirth.as_ref())
    }

    /// The template model the last birth announced (templates on).
    pub fn templates(&self) -> Option<&TemplateModel> {
        self.templates.as_ref().map(|_| &self.born)
    }

    /// The writer's template model of the context set `envelope`, read at its position and
    /// checked against the birth budget; none when it is no context set.
    fn model_at(&self, envelope: &Envelope) -> Result<Option<TemplateModel>, TemplateError> {
        let batch = self
            .writer
            .templates_from(
                self.reader_at(envelope.id()),
                std::slice::from_ref(envelope),
                &self.points,
            )
            .map_err(|e| TemplateError::Unwritten(e.to_string()))?;
        if let Some((_, why)) = batch.refused {
            return Err(TemplateError::Unwritten(why));
        }
        let Some((_, outcome)) = batch.items.into_iter().next() else {
            return Ok(None);
        };
        let model = outcome?;
        self.check(&model)?;
        Ok(Some(model))
    }

    /// Refuses a model whose births the codec does not write, or one of whose birth packets is
    /// over the layout's budget (topic and PUBLISH header included).
    fn check(&self, model: &TemplateModel) -> Result<(), TemplateError> {
        let Some(t) = &self.templates else {
            return Ok(());
        };
        let limit = t.layout.max_birth_bytes;
        let mut faults = Vec::new();
        let births = self.births(
            model,
            BdSeq::new(u8::MAX),
            TimestampMs::new(i64::MAX),
            &mut faults,
        );
        if let Some(why) = faults.into_iter().next() {
            return Err(TemplateError::Unwritten(why));
        }
        // The first message is the NBIRTH; the rest are DBIRTHs.
        for (index, msg) in births.into_iter().enumerate() {
            let bytes = kyubi_sparkplug::proto::encode(&msg.payload).len()
                + msg.topic.len()
                + crate::kokonoe_template::PUBLISH_OVERHEAD;
            if bytes as u64 > limit {
                let device = msg.topic.rsplit('/').next().unwrap_or_default();
                let (message, kind) = if index == 0 {
                    let largest = model
                        .kinds()
                        .iter()
                        .max_by_key(|(_, k)| k.members().len())
                        .map(|(name, _)| name.clone())
                        .unwrap_or_default();
                    (MessageType::NBirth.as_str().to_owned(), largest)
                } else {
                    (
                        format!("{} {device}", MessageType::DBirth.as_str()),
                        model
                            .instances()
                            .get(device)
                            .map(|i| i.kind().to_owned())
                            .unwrap_or_default(),
                    )
                };
                return Err(TemplateError::BirthTooLarge {
                    message,
                    kind,
                    bytes,
                    limit,
                });
            }
        }
        Ok(())
    }

    /// A sealed context change: a new model waits for the paced rebirth; a
    /// model the format or layout refuses is logged once and the born one kept.
    fn context(&mut self, envelope: &Envelope) {
        if self.templates.is_none() {
            return;
        }
        let result = self.model_at(envelope);
        let born = &self.born;
        let Some(t) = self.templates.as_mut() else {
            return;
        };
        match result {
            Ok(Some(model)) => {
                t.refused = None;
                t.pending = (&model != born).then_some(model);
            }
            Ok(None) => {}
            Err(err) => {
                if t.refused.as_ref() != Some(&err) {
                    tracing::warn!(error = %err, "kokonoe sparkplug keeps its announced templates");
                    t.refused = Some(err);
                }
            }
        }
    }

    /// Use the same validated property and quality layout as the publication package.
    #[must_use]
    pub fn with_layout(mut self, layout: crate::layout::Layout) -> Self {
        self.layout = layout;
        self.refresh();
        self
    }

    pub fn map(&self) -> &SparkplugMap {
        &self.map
    }

    /// The writer: its profile is the one answer to what a metric holds.
    pub fn writer(&self) -> &Writer {
        &self.writer
    }

    /// The contract the next records are written under, as the host cites it.
    pub fn contract(&mut self, cited: Option<&str>) {
        self.writer.contract(cited);
        // A metric prepared under another contract is written again under this one.
        self.prepared.clear();
    }

    /// The record in force before where delivery resumes, from the host: the reader after it is
    /// kept at its position, as if this face had read it.
    pub fn resume(&mut self, in_force: &Envelope) {
        let mut writer = self.writer.clone();
        writer.open(self.log.clone());
        writer.resume(in_force);
        if let Some(reader) = writer.reader() {
            self.readers
                .entry(in_force.id())
                .or_insert_with(|| reader.clone());
        }
    }

    /// Writes a batch the package is about to deliver, in log order, and keeps each result for
    /// the publisher. The first record the format refuses, with why, ends the batch: the package
    /// refuses it to the host (set aside, a recorded loss) and none after it is written.
    pub fn prepare(&mut self, envelopes: &[Envelope]) -> Option<(SeqId, String)> {
        for envelope in envelopes {
            self.prepared.remove(&envelope.id());
            let written = self.written(envelope);
            match &written {
                Err(why) => return Some((envelope.id(), why.clone())),
                Ok(Some(list)) => self.lost.count([(envelope.id(), list)]),
                Ok(None) => {}
            }
            self.prepared.insert(envelope.id(), written);
        }
        None
    }

    /// What the metric lists of the batches prepared since the last call were written without:
    /// the package takes it once per delivery and hands it to the host with the confirmation.
    pub fn lost(&mut self) -> Option<kyubi_adapter_contract::adapter_sink::Lost> {
        self.lost.take()
    }

    /// Records up to `through` are delivered and persisted: forgets the readers only earlier
    /// records needed (the newest one at or before `through` stays) and what was prepared.
    pub fn delivered(&mut self, through: SeqId) {
        if let Some(keep) = self
            .readers
            .range(..=through)
            .next_back()
            .map(|(at, _)| *at)
        {
            self.readers.retain(|at, _| *at >= keep);
        }
        self.prepared.retain(|at, _| *at > through);
    }

    fn reader_at(&self, at: SeqId) -> ReadContext {
        self.readers
            .range(..at)
            .next_back()
            .map_or_else(|| self.base.clone(), |(_, r)| r.clone())
    }

    /// What the writer writes of `envelope`, read against the context in force at its position.
    fn written(&mut self, envelope: &Envelope) -> Written {
        let at = envelope.id();
        if let Some(prepared) = self.prepared.remove(&at) {
            return prepared;
        }
        let batch = self
            .writer
            .metrics_from(self.reader_at(at), std::slice::from_ref(envelope))
            .map_err(|e| e.to_string())?;
        if <kyubi_context_contract::context_rows::Snapshot as kyubi_core::RecordKind>::is(
            &envelope.record().kind(),
        ) {
            self.readers.insert(at, batch.reader().clone());
        }
        if let Some((_, why)) = batch.refused {
            return Err(why);
        }
        Ok(batch.items.into_iter().next().map(|(_, list)| list))
    }

    /// The highest record seen.
    pub fn through(&self) -> Option<SeqId> {
        self.through
    }

    /// Reads a record while rebuilding the current values from the log.
    pub fn rebuild(&mut self, envelope: &Envelope) {
        self.observe(envelope);
    }

    /// The NDEATH for `bd_seq`, to register as the will before connecting.
    pub fn death(&self, bd_seq: BdSeq) -> SparkplugMessage {
        SparkplugMessage {
            topic: self.map.topic(MessageType::NDeath, None),
            payload: Payload {
                timestamp: None,
                seq: None,
                metrics: vec![bd_seq_metric(bd_seq)],
            },
        }
    }

    /// The birth of a connection whose will carries `bd_seq`: `seq` restarts
    /// at 0 with NBIRTH, then one DBIRTH per device (device order) holding
    /// each of its metrics' current value (a metric with no record yet is
    /// `is_null`, quality bad).
    pub fn birth(&mut self, bd_seq: BdSeq, now: TimestampMs) -> Vec<SparkplugMessage> {
        if let Some(t) = self.templates.as_mut()
            && let Some(model) = t.pending.take()
        {
            self.born = model;
        }
        let mut faults = Vec::new();
        let out = self.births(&self.born, bd_seq, now, &mut faults);
        for why in faults {
            tracing::warn!(
                why,
                "kokonoe sparkplug births without a metric the codec does not write"
            );
        }
        self.seq = (out.len() % 256) as u8;
        out
    }

    /// NBIRTH and the DBIRTHs under `model` (flat when templates are off or it has no kinds),
    /// `seq` from 0. What the codec does not write of the writer's form is left out, and why is
    /// added to `faults`.
    fn births(
        &self,
        model: &TemplateModel,
        bd_seq: BdSeq,
        now: TimestampMs,
        faults: &mut Vec<String>,
    ) -> Vec<SparkplugMessage> {
        let mut seq = 0u8;
        let mut next_seq = || {
            let s = seq;
            seq = seq.wrapping_add(1);
            Some(u64::from(s))
        };
        let timestamp = millis(now);
        let mut node_metrics = vec![
            bd_seq_metric(bd_seq),
            Metric {
                name: Some(REBIRTH_METRIC.to_owned()),
                alias: None,
                timestamp,
                datatype: DataType::Boolean,
                is_historical: false,
                value: Some(MetricValue::Boolean(false)),
                properties: Vec::new(),
            },
        ];
        let templates = self.templates.is_some();
        if templates {
            for kind in model.kinds().values() {
                match crate::sparkplug_templates::definition(kind, timestamp) {
                    Ok(metric) => node_metrics.push(metric),
                    Err(why) => faults.push(why),
                }
            }
        }
        let mut out = vec![SparkplugMessage {
            topic: self.map.topic(MessageType::NBirth, None),
            payload: Payload {
                timestamp,
                seq: next_seq(),
                metrics: node_metrics,
            },
        }];
        let mut devices: BTreeMap<String, Vec<Metric>> = BTreeMap::new();
        let mut members: BTreeMap<String, Vec<Metric>> = BTreeMap::new();
        for (channel, def) in self.map.metrics() {
            let id = channel.to_string();
            let mut metric = match self.current.get(&channel) {
                Some(c) => c.metric.clone(),
                None => match crate::sparkplug_templates::unrecorded(model, &id) {
                    Some(Ok(metric)) => metric,
                    Some(Err(why)) => {
                        faults.push(why);
                        continue;
                    }
                    None => {
                        faults.push(format!("point {id} has no birth metric"));
                        continue;
                    }
                },
            };
            metric.is_historical = false;
            if let Some((_, member)) = model.member(&id).filter(|_| templates) {
                metric.name = Some(member.name().to_owned());
                metric.alias = None;
                match crate::sparkplug_templates::member_properties(member) {
                    Ok(properties) => metric.properties.extend(properties),
                    Err(why) => faults.push(why),
                }
                members.entry(def.device.clone()).or_default().push(metric);
                devices.entry(def.device.clone()).or_default();
            } else {
                metric.name = Some(def.name.clone());
                metric.alias = Some(def.alias);
                devices.entry(def.device.clone()).or_default().push(metric);
            }
        }
        for (device, flat) in devices {
            let mut metrics = Vec::with_capacity(flat.len() + 1);
            if templates && let Some(instance) = model.instances().get(&device) {
                metrics.push(crate::sparkplug_templates::instance(
                    instance,
                    timestamp,
                    true,
                    false,
                    members.remove(&device).unwrap_or_default(),
                ));
            }
            metrics.extend(flat);
            out.push(SparkplugMessage {
                topic: self.map.topic(MessageType::DBirth, Some(&device)),
                payload: Payload {
                    timestamp,
                    seq: next_seq(),
                    metrics,
                },
            });
        }
        out
    }

    /// The DDATA for `envelope`, or `None` if it is not a value or gap of a
    /// published metric. Call it in log order after [`Self::birth`].
    pub fn data(&mut self, envelope: &Envelope) -> Option<SparkplugMessage> {
        let (channel, metric, current, received) = self.observe(envelope)?;
        self.ddata(channel, metric, current, received)
    }

    /// The DDATA of `channel`'s metric (the writer's), received at `received`: aliased, or
    /// inside its thing's instance when templates are on.
    fn ddata(
        &mut self,
        channel: ChannelId,
        mut metric: Metric,
        current: bool,
        received: TimestampMs,
    ) -> Option<SparkplugMessage> {
        let def = self.map.metric(&channel)?;
        metric.alias = Some(def.alias);
        metric.is_historical = !current;
        if self.templates.is_some()
            && let Some((instance, member)) = self.born.member(&channel.to_string())
        {
            metric.alias = None;
            metric.name = Some(member.name().to_owned());
            let timestamp = metric.timestamp;
            metric = crate::sparkplug_templates::instance(
                instance,
                timestamp,
                false,
                !current,
                vec![metric],
            );
        }
        let topic = self.map.topic(MessageType::DData, Some(&def.device));
        Some(SparkplugMessage {
            topic,
            payload: Payload {
                timestamp: millis(received),
                seq: Some(self.next_seq()),
                metrics: vec![metric],
            },
        })
    }

    fn next_seq(&mut self) -> u64 {
        let s = self.seq;
        self.seq = self.seq.wrapping_add(1);
        u64::from(s)
    }

    /// Notes the record; returns its channel, metric body (the writer's), whether it became
    /// current (new to the face, live or forward in time) and its receive time. A context set
    /// gives the next template model (templates on).
    fn observe(&mut self, sealed: &Envelope) -> Option<(ChannelId, Metric, bool, TimestampMs)> {
        // Every record goes through the writer, in log order: a context set it reads is in
        // force for the readings after it.
        let written = self.written(sealed);
        let view = kyubi_observation_contract::reading_view(sealed).ok()?;
        let envelope = &*view;
        let seq = envelope.id();
        let fresh = self.through.is_none_or(|t| seq > t);
        self.through = self.through.max(Some(seq));
        let (channel, received) = match envelope.record() {
            Record::RawPayload(r) => (r.channel.id(), r.t_wall),
            Record::Unknown(_) if <kyubi_context_contract::context_rows::Snapshot as kyubi_core::RecordKind>::is(&envelope.kind()) => {
                // Kept as evidence when it does not read; the announced templates stay as they are.
                self.context(sealed);
                return None;
            }
            Record::DataGap(g) => (g.channel, g.detected_at),
            _ => return None,
        };
        let def = self.map.metric(&channel)?;
        let metric = match written {
            Ok(Some(list)) => match crate::sparkplug_metrics::metric(&list, def.datatype()) {
                Ok(metric) => metric,
                Err(why) => {
                    tracing::warn!(
                        seq = seq.get(),
                        why,
                        "kokonoe sparkplug does not publish a record"
                    );
                    return None;
                }
            },
            // Declared not sent, or refused (the package refused it to the host before it was
            // published): never published.
            Ok(None) | Err(_) => return None,
        };
        let latest = Latest::of(envelope.record())?;
        let late = matches!(
            latest,
            Latest::Value {
                origin: Origin::Backfill | Origin::Operator,
                ..
            }
        );
        let becomes =
            fresh && replaces_latest(self.current.get(&channel).map(|c| &c.latest), &latest);
        if becomes {
            self.current.insert(
                channel,
                Current {
                    latest,
                    metric: metric.clone(),
                },
            );
        }
        Some((channel, metric, becomes && !late, received))
    }
}

fn bd_seq_metric(bd_seq: BdSeq) -> Metric {
    Metric {
        name: Some(BD_SEQ_METRIC.to_owned()),
        alias: None,
        timestamp: None,
        datatype: DataType::Int64,
        is_historical: false,
        value: Some(MetricValue::Long(u64::from(bd_seq.get()))),
        properties: Vec::new(),
    }
}

#[cfg(test)]
use crate::schema_fixture;

#[cfg(test)]
mod tests {
    use super::*;
    use kyubi_core::QualityClass;

    use kyubi_core::Chain;
    use kyubi_core::EdgeId;
    use kyubi_core::Payload as Bytes;
    use kyubi_core::{ChannelAddress, DeviceId, SourceChannel};
    use kyubi_core::{DataGap, GapCause};
    use kyubi_core::{LateDelivery, RawReading, RecordRef};
    use kyubi_core::{MonoNs, RunId};

    /// The shipped Sparkplug format's writer, as the package composes it.
    fn writer() -> Writer {
        Writer::shipped_with(
            "sparkplug-b@3",
            &crate::sparkplug_metrics::formats().unwrap(),
        )
        .unwrap()
    }

    fn log() -> LogId {
        LogId::raw(EdgeId::new("pbg-salts-edge01").unwrap())
    }

    fn channel(address: &str) -> SourceChannel {
        SourceChannel {
            device: DeviceId::new("plc").unwrap(),
            adapter: "fixture-a".into(),
            address: ChannelAddress::new(address).unwrap(),
            encoding: PayloadEncoding::U8,
        }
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

    fn point(ch: &SourceChannel, p: PointPath) -> SparkplugPoint {
        SparkplugPoint {
            channel: ch.id(),
            point: p,
            encoding: ch.encoding,
            unit: None,
        }
    }

    fn ids() -> (SparkplugId, SparkplugId) {
        (
            SparkplugId::new("gis").unwrap(),
            SparkplugId::new("edge01").unwrap(),
        )
    }

    fn value(ch: &SourceChannel, ms: i64, v: u8, late: Option<LateDelivery>) -> Record {
        Record::RawPayload(RawReading {
            channel: ch.clone(),
            payload: Bytes::from(vec![v]),
            run: RunId::new(1),
            t_wall: TimestampMs::new(ms),
            t_mono: MonoNs::new(0),
            t_origin: Some(TimestampMs::new(ms)),
            source_id: None,
            source_quality: None,
            late,
        })
    }

    fn gap(ch: &SourceChannel, ms: i64) -> Record {
        Record::DataGap(DataGap {
            channel: ch.id(),
            cause: GapCause::Silence,
            last_seen: TimestampMs::new(ms - 500),
            detected_at: TimestampMs::new(ms),
            lost: None,
        })
    }

    fn sealed(records: Vec<Record>) -> Vec<Envelope> {
        let mut chain = Chain::new(log());
        records
            .into_iter()
            .map(|r| chain.append(r).unwrap())
            .collect()
    }

    fn face(a: &SourceChannel) -> SparkplugFace {
        let (g, n) = ids();
        let map = SparkplugMap::build(g, n, [point(a, path("tk-201", "level"))]).unwrap();
        SparkplugFace::new(log(), map, Some(MappingVersion::new(3)), writer())
    }

    #[test]
    fn ids_reject_separators_and_wildcards() {
        for bad in ["", "a/b", "a+", "#"] {
            assert!(SparkplugId::new(bad).is_err(), "{bad:?}");
        }
        assert!(SparkplugId::new("Edge 01").is_ok());
    }

    #[test]
    fn device_is_the_folded_equipment_path_metric_the_signal_unmapped_skipped() {
        let (a, b) = (channel("a"), channel("b"));
        let (g, n) = ids();
        let unmapped = PointPath::unmapped(&b.device, &b.address).unwrap();
        let map = SparkplugMap::build(
            g,
            n,
            [point(&a, path("tk-201", "level")), point(&b, unmapped)],
        )
        .unwrap();
        let def = map.metric(&a.id()).unwrap();
        assert_eq!(
            (def.device(), def.name(), def.alias()),
            ("gis-pbg-salts-u200-tk-201", "level", 1)
        );
        assert!(map.metric(&b.id()).is_none());
        assert_eq!(
            map.topic(MessageType::DData, Some(def.device())),
            "spBv1.0/gis/DDATA/edge01/gis-pbg-salts-u200-tk-201"
        );
    }

    #[test]
    fn two_channels_on_one_device_metric_are_rejected() {
        let (a, b) = (channel("a"), channel("b"));
        let (g, n) = ids();
        let err = SparkplugMap::build(
            g,
            n,
            [
                point(&a, path("tk-201", "level")),
                point(&b, path("tk-201", "level")),
            ],
        )
        .unwrap_err();
        assert!(matches!(err, SparkplugError::Collision { .. }), "{err:?}");
    }

    #[test]
    fn seq_wraps_after_255_and_birth_restarts_it() {
        let a = channel("a");
        let mut f = face(&a);
        let births = f.birth(BdSeq::new(0), TimestampMs::new(1));
        let seqs: Vec<_> = births.iter().map(|m| m.payload.seq).collect();
        assert_eq!(seqs, [Some(0), Some(1)]);
        let records = (0..300).map(|i| value(&a, 1000 + i, 1, None)).collect();
        let got: Vec<u64> = sealed(records)
            .iter()
            .map(|e| f.data(e).unwrap().payload.seq.unwrap())
            .collect();
        assert_eq!(&got[..3], &[2, 3, 4]);
        assert_eq!(got[253], 255);
        assert_eq!(got[254], 0);
        assert!(got.iter().all(|s| *s <= 255));
        let again = f.birth(BdSeq::new(1), TimestampMs::new(2));
        assert_eq!(again[0].payload.seq, Some(0));
    }

    #[test]
    fn a_gap_is_null_and_bad_never_the_last_value() {
        let a = channel("a");
        let mut f = face(&a);
        let envs = sealed(vec![value(&a, 1000, 7, None), gap(&a, 2000)]);
        f.rebuild(&envs[0]);
        let g = f.data(&envs[1]).unwrap();
        let m = &g.payload.metrics[0];
        assert_eq!(m.value, None);
        assert!(!m.is_historical);
        // Bad, as the Sparkplug language's Int32 code a SCADA reads.
        assert_eq!(
            m.properties[0].value,
            PropertyValue::Int32(f.layout.sparkplug_quality.code(QualityClass::Bad))
        );
        // The next birth carries the gap, not 7.
        let birth = f.birth(BdSeq::new(0), TimestampMs::new(3));
        assert_eq!(birth[1].payload.metrics[0].value, None);
    }

    #[test]
    fn backfill_and_replays_are_historical_live_new_is_not() {
        let a = channel("a");
        let mut f = face(&a);
        let gap_ref = RecordRef {
            log: log(),
            seq: SeqId::new(2).unwrap(),
        };
        let envs = sealed(vec![
            value(&a, 1000, 1, None),
            gap(&a, 3000),
            value(&a, 4000, 2, Some(LateDelivery::Backfill { gap: gap_ref })),
            value(&a, 5000, 3, None),
        ]);
        // Rebuilt up to record 3, born, then replayed from position 1.
        for e in &envs[..3] {
            f.rebuild(e);
        }
        let birth = f.birth(BdSeq::new(4), TimestampMs::new(9));
        assert_eq!(birth[1].payload.metrics[0].value, Some(MetricValue::Int(2)));
        let hist: Vec<bool> = envs
            .iter()
            .skip(1)
            .map(|e| f.data(e).unwrap().payload.metrics[0].is_historical)
            .collect();
        assert_eq!(hist, [true, true, false]);
    }

    #[test]
    fn a_fresh_backfill_is_historical_even_when_it_moves_current() {
        let a = channel("a");
        let mut f = face(&a);
        let gap_ref = RecordRef {
            log: log(),
            seq: SeqId::new(1).unwrap(),
        };
        let envs = sealed(vec![
            gap(&a, 1000),
            value(&a, 2000, 5, Some(LateDelivery::Backfill { gap: gap_ref })),
        ]);
        f.data(&envs[0]);
        let m = f.data(&envs[1]).unwrap();
        assert!(m.payload.metrics[0].is_historical);
        let birth = f.birth(BdSeq::new(0), TimestampMs::new(3));
        assert_eq!(birth[1].payload.metrics[0].value, Some(MetricValue::Int(5)));
    }

    #[test]
    fn signed_values_are_twos_complement() {
        let mut a = channel("a");
        a.encoding = PayloadEncoding::I8;
        let mut f = face(&a);
        let mut reading = value(&a, 1000, 0xff, None);
        if let Record::RawPayload(r) = &mut reading {
            r.payload = Bytes::from(vec![0xff]);
        }
        let m = f.data(&sealed(vec![reading])[0]).unwrap();
        let metric = &m.payload.metrics[0];
        assert_eq!(metric.datatype, DataType::Int8);
        assert_eq!(metric.value, Some(MetricValue::Int(u32::MAX)));
    }

    fn prop(key: &str, value: PropertyValue) -> Property {
        Property {
            key: key.to_owned(),
            value,
        }
    }

    /// The plant's Sparkplug output before hole 60 (the face built each metric itself), frozen
    /// here as it published a U8 reading with no source quality and a silence gap under the
    /// shipped publication layout. The `sparkplug-b@3` format writes these same bytes for every
    /// property it says (quality, unit, seq, site, pointId); what it no longer writes, or now
    /// writes as its own kind, is named in `changed` and checked apart.
    #[test]
    fn plant_output_is_byte_identical_where_the_format_says() {
        let a = channel("a");
        let mut f = face(&a);
        let envs = sealed(vec![value(&a, 1000, 7, None), gap(&a, 2000)]);
        let site = envs[0].site(&log()).unwrap().to_string();
        let quality = |class| {
            prop(
                "Quality",
                PropertyValue::Int32(f.layout.sparkplug_quality.code(class)),
            )
        };
        let record_ref = |seq: u64| {
            RecordRef {
                log: log(),
                seq: SeqId::new(seq).unwrap(),
            }
            .to_string()
        };
        let old_reading = Metric {
            name: None,
            alias: Some(1),
            timestamp: Some(1000),
            datatype: DataType::UInt8,
            is_historical: false,
            value: Some(MetricValue::Int(7)),
            properties: vec![
                quality(QualityClass::Uncertain),
                prop("status", PropertyValue::UInt64(None)),
                prop("unit", PropertyValue::String(None)),
                prop("recordRef", PropertyValue::String(Some(record_ref(1)))),
                prop("seq", PropertyValue::UInt64(Some(1))),
                prop("mappingVersion", PropertyValue::UInt32(Some(3))),
                prop("source", PropertyValue::String(Some("live".into()))),
                prop("site", PropertyValue::String(Some(site.clone()))),
                prop("pointId", PropertyValue::String(Some(a.id().to_string()))),
            ],
        };
        let old_gap = Metric {
            name: None,
            alias: Some(1),
            timestamp: Some(2000),
            datatype: DataType::UInt8,
            is_historical: false,
            value: None,
            properties: vec![
                quality(QualityClass::Bad),
                prop("status", PropertyValue::UInt64(None)),
                prop("unit", PropertyValue::String(None)),
                prop("recordRef", PropertyValue::String(Some(record_ref(2)))),
                prop("seq", PropertyValue::UInt64(Some(2))),
                prop("mappingVersion", PropertyValue::UInt32(Some(3))),
                prop("source", PropertyValue::String(Some("live".into()))),
                prop("gapCause", PropertyValue::String(Some("silence".into()))),
                prop("site", PropertyValue::String(Some(site.clone()))),
                prop("pointId", PropertyValue::String(Some(a.id().to_string()))),
            ],
        };
        // Not written by the format (the log position is `seq`, the bundle its contract), or
        // written as its own kind (native status u32, the gap's cause by its code).
        let changed = [
            "status",
            "recordRef",
            "mappingVersion",
            "source",
            "gapCause",
        ];
        let said = |mut m: Metric| {
            m.properties.retain(|p| !changed.contains(&p.key.as_str()));
            m
        };
        f.birth(BdSeq::new(0), TimestampMs::new(1));
        for (envelope, old) in envs.iter().zip([old_reading, old_gap]) {
            let new = f.data(envelope).unwrap();
            let old = Payload {
                metrics: vec![said(old)],
                ..new.payload.clone()
            };
            let ours = Payload {
                metrics: vec![said(new.payload.metrics[0].clone())],
                ..new.payload.clone()
            };
            assert_eq!(
                kyubi_sparkplug::proto::encode(&ours),
                kyubi_sparkplug::proto::encode(&old),
                "{ours:?}"
            );
            let kept: Vec<&str> = new.payload.metrics[0]
                .properties
                .iter()
                .map(|p| p.key.as_str())
                .collect();
            let status = new.payload.metrics[0]
                .properties
                .iter()
                .find(|p| p.key == "status");
            let cause = new.payload.metrics[0]
                .properties
                .iter()
                .find(|p| p.key == "gapCause");
            match envelope.record() {
                Record::RawPayload(_) => {
                    assert_eq!(
                        kept,
                        ["Quality", "status", "unit", "seq", "site", "pointId"]
                    );
                    assert_eq!(status.unwrap().value, PropertyValue::UInt32(None));
                }
                _ => {
                    assert_eq!(
                        kept,
                        ["Quality", "unit", "seq", "gapCause", "site", "pointId"]
                    );
                    assert_eq!(
                        cause.unwrap().value,
                        PropertyValue::UInt8(Some(GapCause::Silence.code()))
                    );
                }
            }
        }
    }

    /// A kind the format declares not sent is prepared without a refusal and never published.
    #[test]
    fn a_kind_the_format_declares_not_sent_is_not_published() {
        let a = channel("a");
        let mut f = face(&a);
        let envs = sealed(vec![
            value(&a, 1000, 7, None),
            Record::CheckResult {
                subject: RecordRef {
                    log: log(),
                    seq: SeqId::new(1).unwrap(),
                },
                check: kyubi_core::CheckId::new("c").unwrap(),
                outcome: kyubi_core::CheckOutcome::Pass,
            },
        ]);
        assert_eq!(f.prepare(&envs), None, "a declared kind is not refused");
        assert!(f.data(&envs[0]).is_some());
        assert!(f.data(&envs[1]).is_none(), "declared not sent");
    }

    /// Every value kind and its edge cases (holes 55 and 58) through the Sparkplug format, as
    /// through every output: each goes out as its own datatype with its value exact (`sparkplug-b`
    /// carries NaN and infinity, every 64-bit integer, raw bytes and JSON as text), never a
    /// sample document or a narrowed number.
    #[test]
    fn every_value_kind_is_published_as_the_format_writes_it() {
        use kyubi_clr::seal::Typed;
        use kyubi_clr::writer::matrix;
        let values: Vec<Typed> = matrix::json_values().into_iter().map(|(v, _)| v).collect();
        let envelopes = matrix::readings(&log(), &values);
        let points: Vec<SparkplugPoint> = envelopes
            .iter()
            .enumerate()
            .map(|(n, e)| match e.record() {
                Record::RawPayload(r) => SparkplugPoint {
                    channel: r.channel.id(),
                    point: path("tk-201", &format!("kind-{n}")),
                    encoding: r.channel.encoding,
                    unit: None,
                },
                other => panic!("{other:?}"),
            })
            .collect();
        let (g, n) = ids();
        let map = SparkplugMap::build(g, n, points).unwrap();
        let mut f = SparkplugFace::new(log(), map, None, writer());
        f.birth(BdSeq::new(0), TimestampMs::new(1));
        for (envelope, value) in envelopes.iter().zip(&values) {
            let m = f.data(envelope).unwrap().payload.metrics[0].clone();
            let (datatype, want) = match value {
                Typed::Bool(v) => (DataType::Boolean, MetricValue::Boolean(*v)),
                Typed::I8(v) => (
                    DataType::Int8,
                    MetricValue::Int(i32::from(*v).cast_unsigned()),
                ),
                Typed::U8(v) => (DataType::UInt8, MetricValue::Int(u32::from(*v))),
                Typed::I16(v) => (
                    DataType::Int16,
                    MetricValue::Int(i32::from(*v).cast_unsigned()),
                ),
                Typed::U16(v) => (DataType::UInt16, MetricValue::Int(u32::from(*v))),
                Typed::I32(v) => (DataType::Int32, MetricValue::Int(v.cast_unsigned())),
                Typed::U32(v) => (DataType::UInt32, MetricValue::Int(*v)),
                Typed::I64(v) => (DataType::Int64, MetricValue::Long(v.cast_unsigned())),
                Typed::U64(v) => (DataType::UInt64, MetricValue::Long(*v)),
                Typed::F32(v) => (DataType::Float, MetricValue::Float(*v)),
                Typed::F64(v) => (DataType::Double, MetricValue::Double(*v)),
                Typed::Utf8(v) | Typed::Json(v) => {
                    (DataType::String, MetricValue::String(v.clone()))
                }
                Typed::Bytes(v) => (DataType::Bytes, MetricValue::Bytes(v.clone())),
            };
            assert_eq!(m.datatype, datatype, "{value:?}");
            match (&m.value, &want) {
                (Some(MetricValue::Float(got)), MetricValue::Float(w)) => {
                    assert_eq!(got.to_bits(), w.to_bits(), "{value:?}");
                }
                (Some(MetricValue::Double(got)), MetricValue::Double(w)) => {
                    assert_eq!(got.to_bits(), w.to_bits(), "{value:?}");
                }
                (got, w) => assert_eq!(got.as_ref(), Some(w), "{value:?}"),
            }
            assert_eq!(
                m.timestamp,
                envelope_time(envelope),
                "{value:?}: the source time"
            );
        }
    }

    fn envelope_time(envelope: &Envelope) -> Option<u64> {
        match envelope.record() {
            Record::RawPayload(r) => r.t_origin.and_then(millis),
            _ => None,
        }
    }

    /// A value a Sparkplug metric is written without (its unit, with no context in force) is
    /// counted once per record when the batch is prepared for delivery, and taken once.
    #[test]
    fn what_a_delivered_metric_is_written_without_is_counted_once() {
        let a = channel("a");
        let mut f = face(&a);
        let envs = sealed(vec![value(&a, 1000, 7, None), value(&a, 2000, 8, None)]);
        assert_eq!(f.prepare(&envs), None);
        // Prepared again (a retried batch): counted once.
        assert_eq!(f.prepare(&envs), None);
        let lost = f.lost().unwrap();
        assert_eq!(lost.values, 2, "{lost:?}");
        assert_eq!(f.lost(), None, "taken once");
    }
}
