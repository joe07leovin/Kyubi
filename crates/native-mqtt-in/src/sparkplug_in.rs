//! Sparkplug B as a source: a decoder module behind the shared translation port, plus
//! the read-only host state a subscriber needs (births, aliases, sequence, deaths).
//! The protobuf types are the output's own (`sparkplug_proto`). Which property carries
//! quality, unit, range and documentation, and how partly compliant nodes behave, is
//! data in the language file, never code.
use super::language::{Names, Out, Point, Reader, STATUS_HISTORICAL, STATUS_NO_BIRTH, Scope};
use kyubi_clr::seal::Typed;
use kyubi_clr::{
    Error, Limits,
    profile::{Capability, Language, Model, Wire},
};
use kyubi_core::{GapCause, Hash32};
use kyubi_sparkplug::proto::{
    self as proto, Metric, Payload, PropertySet, Template, metric::Value as V,
    property_value::Value as P,
};
use prost::Message;
use serde_json::value::RawValue;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, VecDeque},
    sync::Arc,
};

use kyubi_sparkplug::{BD_SEQ_METRIC, DataType, MessageType as Kind, topic::Topic};

const TEMPLATE: u32 = DataType::Template.code();

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum Births {
    /// Data without a known birth is refused as a departure.
    Required,
    /// Data that names its metrics is read before any birth, marked as such.
    Optional,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum Slash {
    /// Keep `/` inside metric names (the specification's own folders use it).
    #[default]
    Keep,
    /// Refuse metric names holding `/`.
    Refuse,
}
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct QualityRule {
    property: String,
    table: BTreeMap<String, u8>,
}
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    #[allow(dead_code, reason = "names this module; checked by the loader")]
    decoder: String,
    births: Births,
    store_and_forward: bool,
    held_without_birth: usize,
    quality: Vec<QualityRule>,
    unit: Vec<String>,
    low: Vec<String>,
    high: Vec<String>,
    documentation: Vec<String>,
    #[serde(default)]
    metric_slash: Slash,
}

/// Sparkplug B decoder module and its reviewed settings.
#[derive(Debug)]
pub struct SparkplugB {
    config: Config,
    limits: Limits,
    digest: Hash32,
}

impl SparkplugB {
    /// Load the module file.
    /// # Errors
    /// Malformed file, an empty or irreversible quality table, or zero bounds.
    pub fn load(bytes: &[u8], limits: Limits) -> Result<Self, Error> {
        let config: Config = serde_json::from_slice(bytes)?;
        let words = config
            .unit
            .iter()
            .chain(&config.low)
            .chain(&config.high)
            .chain(&config.documentation)
            .chain(config.quality.iter().map(|q| &q.property));
        let mut count = 0;
        for word in words {
            count += 1;
            if word.is_empty() || word.len() > limits.text_bytes {
                return Err(Error::Document("invalid property name"));
            }
        }
        if count > limits.fields || config.held_without_birth == 0 {
            return Err(Error::Budget("module settings"));
        }
        for rule in &config.quality {
            let mut classes = BTreeSet::new();
            if rule.table.is_empty()
                || rule
                    .table
                    .values()
                    .any(|v| !(1..=3).contains(v) || !classes.insert(*v))
            {
                return Err(Error::Document(
                    "quality table must be reversible and match its selector",
                ));
            }
        }
        Ok(Self {
            config,
            limits,
            digest: kyubi_clr::digest(bytes),
        })
    }
}

/// Subscriptions must stay inside the Sparkplug namespace, one group or all groups.
/// # Errors
/// A filter outside `spBv1.0/`.
pub fn check_filters(filters: &[String]) -> Result<(), &'static str> {
    if filters
        .iter()
        .all(|f| kyubi_sparkplug::topic::under_namespace(f))
    {
        Ok(())
    } else {
        Err("a Sparkplug source subscribes under spBv1.0/ only")
    }
}

#[derive(Clone, Debug)]
struct Info {
    address: String,
    datatype: u32,
    names: Names,
    /// Template definition an instance refers to.
    template: Option<String>,
}

#[derive(Debug, Default)]
struct Node {
    born: bool,
    bd_seq: Option<u64>,
    next_seq: Option<u64>,
    aliases: HashMap<u64, Info>,
    by_address: HashMap<String, Info>,
    definitions: HashMap<String, Vec<Metric>>,
    held: VecDeque<(String, Vec<u8>)>,
}

/// Read-only host state for one connection.
pub struct Host {
    language: Arc<SparkplugB>,
    nodes: HashMap<String, Node>,
    departures: BTreeMap<(String, &'static str), u64>,
    /// The topic of the message being read (a held one's own, when it is read later).
    topic: String,
}

impl std::fmt::Debug for Host {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Host")
            .field("nodes", &self.nodes.len())
            .finish_non_exhaustive()
    }
}

/// A metric value typed by its Sparkplug datatype; `None` for a value this host cannot
/// represent (a template). The CLR spells and seals it.
fn typed(value: &V, datatype: u32) -> Option<Typed> {
    Some(match value {
        V::IntValue(v) => match datatype {
            1..=3 => Typed::I32(*v as i32),
            _ => Typed::U32(*v),
        },
        V::LongValue(v) => match datatype {
            1..=4 => Typed::I64(*v as i64),
            _ => Typed::U64(*v),
        },
        V::FloatValue(v) => Typed::F32(*v),
        V::DoubleValue(v) => Typed::F64(*v),
        V::BooleanValue(v) => Typed::Bool(*v),
        V::StringValue(v) => Typed::Utf8(v.clone()),
        V::BytesValue(v) => Typed::Bytes(v.clone()),
        V::TemplateValue(_) => return None,
    })
}

fn property<'a>(set: Option<&'a PropertySet>, keys: &[String]) -> Option<&'a P> {
    let set = set?;
    keys.iter().find_map(|key| {
        set.keys
            .iter()
            .position(|k| k == key)
            .and_then(|i| set.values.get(i))
            .and_then(|v| v.value.as_ref())
    })
}

fn text(value: &P) -> String {
    match value {
        P::IntValue(v) => v.to_string(),
        P::LongValue(v) => v.to_string(),
        P::FloatValue(v) => v.to_string(),
        P::DoubleValue(v) => v.to_string(),
        P::BooleanValue(v) => v.to_string(),
        P::StringValue(v) => v.clone(),
    }
}

fn number(value: &P) -> Option<f64> {
    match value {
        P::IntValue(v) => Some(f64::from(*v)),
        P::FloatValue(v) if v.is_finite() => Some(f64::from(*v)),
        P::DoubleValue(v) if v.is_finite() => Some(*v),
        P::StringValue(v) => v.trim().parse().ok().filter(|v: &f64| v.is_finite()),
        _ => None,
    }
}

impl Host {
    /// Fresh state: no node born yet.
    pub fn new(language: Arc<SparkplugB>) -> Self {
        Self {
            language,
            nodes: HashMap::new(),
            departures: BTreeMap::new(),
            topic: String::new(),
        }
    }

    fn depart(&mut self, node: &str, kind: &'static str, out: &mut Vec<Out>) {
        *self.departures.entry((node.to_owned(), kind)).or_default() += 1;
        out.push(Out::Departure {
            node: node.to_owned(),
            kind,
        });
    }

    fn valid_name(&self, name: &str) -> bool {
        !name.is_empty()
            && name.len() <= self.language.limits.text_bytes
            && !name.contains(['+', '#'])
            && !name.chars().any(char::is_control)
            && (self.language.config.metric_slash == Slash::Keep || !name.contains('/'))
    }

    fn quality(&self, set: Option<&PropertySet>) -> Option<u8> {
        self.language.config.quality.iter().find_map(|rule| {
            property(set, std::slice::from_ref(&rule.property))
                .and_then(|v| rule.table.get(&text(v)).copied())
        })
    }

    fn names(&self, name: &str, metric: &Metric, kind: Option<String>) -> Names {
        let c = &self.language.config;
        let set = metric.properties.as_ref();
        Names {
            name: name.to_owned(),
            kind,
            unit: property(set, &c.unit).map(text),
            low: property(set, &c.low).and_then(number),
            high: property(set, &c.high).and_then(number),
            documentation: property(set, &c.documentation).map(text),
            datatype: metric
                .datatype
                .and_then(DataType::name_of)
                .map(str::to_owned),
        }
    }

    /// Learn and read one birth's metrics under `prefix` (`group/node` or `group/node/device`).
    fn birth(&mut self, node_key: &str, prefix: &str, payload: &Payload, out: &mut Vec<Out>) {
        let mut seen_alias = BTreeSet::new();
        let mut seen_address = BTreeSet::new();
        for metric in &payload.metrics {
            let Some(name) = metric.name.as_deref() else {
                self.depart(node_key, "birth_metric_without_name", out);
                continue;
            };
            if let Some(V::TemplateValue(t)) = &metric.value
                && t.is_definition == Some(true)
            {
                self.nodes
                    .entry(node_key.to_owned())
                    .or_default()
                    .definitions
                    .insert(name.to_owned(), t.metrics.clone());
                continue;
            }
            if !self.valid_name(name) {
                out.push(Out::Refused("hostile_name"));
                self.depart(node_key, "hostile_name", out);
                continue;
            }
            let address = format!("{prefix}/{name}");
            if !seen_address.insert(address.clone())
                || metric.alias.is_some_and(|a| !seen_alias.insert(a))
            {
                out.push(Out::Refused("alias_collision"));
                self.depart(node_key, "alias_collision", out);
                continue;
            }
            let template = match &metric.value {
                Some(V::TemplateValue(t)) => t.template_ref.clone(),
                _ => None,
            };
            let info = Info {
                address: address.clone(),
                datatype: metric.datatype.unwrap_or_default(),
                names: self.names(name, metric, template.clone()),
                template,
            };
            let node = self.nodes.entry(node_key.to_owned()).or_default();
            if let Some(alias) = metric.alias {
                node.aliases.insert(alias, info.clone());
            }
            node.by_address.insert(address, info.clone());
            self.read(node_key, &info, metric, payload.timestamp, 0, out);
        }
    }

    /// Emit the value(s) of one resolved metric.
    fn read(
        &mut self,
        node_key: &str,
        info: &Info,
        metric: &Metric,
        message_time: Option<u64>,
        status: u32,
        out: &mut Vec<Out>,
    ) {
        let status = status
            | if metric.is_historical == Some(true) {
                STATUS_HISTORICAL
            } else {
                0
            };
        let time_ms = metric
            .timestamp
            .or(message_time)
            .and_then(|t| i64::try_from(t).ok());
        let datatype = metric.datatype.unwrap_or(info.datatype);
        if datatype == TEMPLATE || info.template.is_some() {
            let Some(V::TemplateValue(t)) = &metric.value else {
                if metric.is_null != Some(true) {
                    self.depart(node_key, "unsupported_datatype", out);
                }
                return;
            };
            self.members(node_key, info, t, time_ms, status, out);
            return;
        }
        let value = if metric.is_null == Some(true) {
            Some("null".to_owned())
        } else {
            match &metric.value {
                Some(v) => typed(v, datatype).and_then(|v| kyubi_clr::seal::json_value(&v)),
                None => None,
            }
        };
        let Some(value) = value else {
            self.depart(node_key, "unsupported_datatype", out);
            return;
        };
        let Ok(value) = RawValue::from_string(value) else {
            return;
        };
        let mut names = info.names.clone();
        let set = metric.properties.as_ref();
        if let Some(unit) = property(set, &self.language.config.unit) {
            names.unit = Some(text(unit));
        }
        out.push(Out::Reading(Box::new(Point {
            model: Model {
                key: info.address.clone(),
                value,
                time_ms,
                quality: self.quality(set),
                unit: names.unit.clone(),
                // The device status travels beside the model, as before.
                status: None,
            },
            status,
            names: Some(names),
            topic: Some(self.topic.clone()),
        })));
    }

    fn members(
        &mut self,
        node_key: &str,
        instance: &Info,
        template: &Template,
        time_ms: Option<i64>,
        status: u32,
        out: &mut Vec<Out>,
    ) {
        let kind = template.template_ref.clone().or(instance.template.clone());
        let definitions = self.nodes.get(node_key).map(|n| &n.definitions);
        let exact = kind
            .as_ref()
            .and_then(|k| definitions.and_then(|d| d.get(k)))
            .cloned();
        // The specification names the definition exactly; some publishers (ours among
        // them) put a folder prefix on the definition only. One unique match is read
        // and counted as a departure.
        let suffixed = || {
            let k = kind.as_ref()?;
            let mut found = definitions?
                .iter()
                .filter(|(name, _)| name.ends_with(&format!("/{k}")));
            let first = found.next()?;
            found.next().is_none().then(|| first.1.clone())
        };
        let definition = match exact {
            Some(d) => Some(d),
            None => {
                let d = suffixed();
                if d.is_some() {
                    self.depart(node_key, "template_ref_by_folder", out);
                }
                d
            }
        };
        for member in &template.metrics {
            let Some(name) = member.name.as_deref() else {
                self.depart(node_key, "member_without_name", out);
                continue;
            };
            if !self.valid_name(name) {
                out.push(Out::Refused("hostile_name"));
                self.depart(node_key, "hostile_name", out);
                continue;
            }
            let defined = definition
                .as_ref()
                .and_then(|d| d.iter().find(|m| m.name.as_deref() == Some(name)));
            let mut names = self.names(name, member, kind.clone());
            if let Some(d) = defined {
                let from_definition = self.names(name, d, kind.clone());
                names.unit = names.unit.or(from_definition.unit);
                names.low = names.low.or(from_definition.low);
                names.high = names.high.or(from_definition.high);
                names.documentation = names.documentation.or(from_definition.documentation);
                names.datatype = names.datatype.or(from_definition.datatype);
            }
            let info = Info {
                address: format!("{}/{name}", instance.address),
                datatype: member
                    .datatype
                    .or(defined.and_then(|d| d.datatype))
                    .unwrap_or_default(),
                names,
                template: None,
            };
            let mut member = member.clone();
            member.timestamp = member
                .timestamp
                .or(time_ms.and_then(|t| u64::try_from(t).ok()));
            self.read(node_key, &info, &member, None, status, out);
        }
    }

    /// Resolve every metric of a data message, or `None` when an alias has no birth yet.
    fn data(
        &mut self,
        node_key: &str,
        prefix: &str,
        payload: &Payload,
        out: &mut Vec<Out>,
    ) -> bool {
        let births = self.language.config.births;
        let mut resolved = Vec::with_capacity(payload.metrics.len());
        let mut before_birth = false;
        for metric in &payload.metrics {
            let node = self.nodes.entry(node_key.to_owned()).or_default();
            let by_alias = metric.alias.and_then(|a| node.aliases.get(&a)).cloned();
            let info = match (by_alias, metric.name.as_deref()) {
                (Some(info), _) => info,
                (None, Some(name)) => {
                    let address = format!("{prefix}/{name}");
                    match node.by_address.get(&address) {
                        Some(info) => info.clone(),
                        None => {
                            if !self.valid_name(name) {
                                out.push(Out::Refused("hostile_name"));
                                self.depart(node_key, "hostile_name", out);
                                continue;
                            }
                            before_birth = true;
                            let template = match &metric.value {
                                Some(V::TemplateValue(t)) => t.template_ref.clone(),
                                _ => None,
                            };
                            Info {
                                address,
                                datatype: metric.datatype.unwrap_or_default(),
                                names: self.names(name, metric, template.clone()),
                                template,
                            }
                        }
                    }
                }
                (None, None) => return false,
            };
            resolved.push((info, metric));
        }
        if before_birth {
            self.depart(node_key, "data_before_birth", out);
            if births == Births::Required {
                out.push(Out::Gap {
                    scope: Scope::Under(format!("{prefix}/")),
                    cause: GapCause::Disconnected,
                    reason: "data_before_birth",
                });
                return true;
            }
        }
        for (info, metric) in resolved {
            let born = self
                .nodes
                .get(node_key)
                .is_some_and(|n| n.by_address.contains_key(&info.address));
            let status = if born { 0 } else { STATUS_NO_BIRTH };
            self.read(node_key, &info, metric, payload.timestamp, status, out);
        }
        true
    }

    fn sequence(&mut self, node_key: &str, kind: Kind, payload: &Payload, out: &mut Vec<Out>) {
        let Some(seq) = payload.seq else {
            self.depart(node_key, "seq_missing", out);
            return;
        };
        if seq > 255 {
            self.depart(node_key, "seq_out_of_range", out);
            return;
        }
        let expected = self.nodes.get(node_key).and_then(|n| n.next_seq);
        if kind == Kind::NBirth {
            if seq != 0 {
                self.depart(node_key, "seq_reset", out);
            }
        } else if let Some(expected) = expected
            && expected != seq
        {
            self.depart(node_key, "seq_gap", out);
            out.push(Out::Gap {
                scope: Scope::Under(format!("{node_key}/")),
                cause: GapCause::Disconnected,
                reason: "seq_gap",
            });
        }
        self.nodes.entry(node_key.to_owned()).or_default().next_seq = Some((seq + 1) % 256);
    }

    fn no_history(&self) -> &'static str {
        if self.language.config.store_and_forward {
            "death"
        } else {
            "source_keeps_no_history"
        }
    }

    fn retry_held(&mut self, node_key: &str, out: &mut Vec<Out>) {
        let held = self
            .nodes
            .get_mut(node_key)
            .map(|n| std::mem::take(&mut n.held))
            .unwrap_or_default();
        for (topic, payload) in held {
            self.message(&topic, &payload, out, true);
        }
    }

    fn message(&mut self, text: &str, bytes: &[u8], out: &mut Vec<Out>, retried: bool) {
        let outer = std::mem::replace(&mut self.topic, text.to_owned());
        self.read_message(text, bytes, out, retried);
        self.topic = outer;
    }

    fn read_message(&mut self, text: &str, bytes: &[u8], out: &mut Vec<Out>, retried: bool) {
        if bytes.len() > self.language.limits.message_bytes {
            out.push(Out::Refused("over_budget"));
            return;
        }
        let Some(t) = Topic::parse(text) else {
            out.push(Out::Refused("not_in_language"));
            return;
        };
        if matches!(t.kind, Kind::NCmd | Kind::DCmd) {
            // Commands are not data, never read.
            return;
        }
        let Ok(payload) = proto::Payload::decode(bytes) else {
            out.push(Out::Refused("malformed"));
            return;
        };
        if payload.metrics.len() > self.language.limits.channels {
            out.push(Out::Refused("over_budget"));
            return;
        }
        let node_key = format!("{}/{}", t.group, t.node);
        let prefix = match t.device {
            Some(d) => format!("{node_key}/{d}"),
            None => node_key.clone(),
        };
        if !retried && t.kind != Kind::NDeath {
            self.sequence(&node_key, t.kind, &payload, out);
        }
        match t.kind {
            Kind::NBirth => {
                let bd_seq = payload
                    .metrics
                    .iter()
                    .find(|m| m.name.as_deref() == Some(BD_SEQ_METRIC))
                    .and_then(|m| match m.value {
                        Some(V::LongValue(v)) => Some(v),
                        Some(V::IntValue(v)) => Some(u64::from(v)),
                        _ => None,
                    });
                let node = self.nodes.entry(node_key.clone()).or_default();
                let held = std::mem::take(&mut node.held);
                let next_seq = node.next_seq;
                *node = Node {
                    born: true,
                    bd_seq,
                    next_seq,
                    held,
                    ..Node::default()
                };
                self.birth(&node_key, &prefix, &payload, out);
                self.retry_held(&node_key, out);
            }
            Kind::DBirth => {
                if !self.nodes.get(&node_key).is_some_and(|n| n.born) {
                    self.depart(&node_key, "device_birth_without_node_birth", out);
                }
                // A device rebirth replaces that device's metrics.
                if let Some(node) = self.nodes.get_mut(&node_key) {
                    let under = format!("{prefix}/");
                    node.aliases.retain(|_, i| !i.address.starts_with(&under));
                    node.by_address.retain(|a, _| !a.starts_with(&under));
                }
                self.birth(&node_key, &prefix, &payload, out);
                self.retry_held(&node_key, out);
            }
            Kind::NData | Kind::DData => {
                if !self.data(&node_key, &prefix, &payload, out) {
                    let limit = self.language.config.held_without_birth;
                    let node = self.nodes.entry(node_key.clone()).or_default();
                    if node.held.len() >= limit {
                        node.held.pop_front();
                        out.push(Out::Gap {
                            scope: Scope::Under(format!("{node_key}/")),
                            cause: GapCause::Overflow,
                            reason: "alias_without_birth",
                        });
                        self.depart(&node_key, "alias_without_birth", out);
                    }
                    let node = self.nodes.entry(node_key.clone()).or_default();
                    node.held.push_back((text.to_owned(), bytes.to_vec()));
                }
            }
            Kind::NDeath => {
                let bd_seq = payload
                    .metrics
                    .iter()
                    .find(|m| m.name.as_deref() == Some(BD_SEQ_METRIC))
                    .and_then(|m| match m.value {
                        Some(V::LongValue(v)) => Some(v),
                        Some(V::IntValue(v)) => Some(u64::from(v)),
                        _ => None,
                    });
                let current = self.nodes.get(&node_key).and_then(|n| n.bd_seq);
                if current.is_some() && bd_seq.is_some() && current != bd_seq {
                    self.depart(&node_key, "stale_death", out);
                    return;
                }
                if let Some(node) = self.nodes.get_mut(&node_key) {
                    node.born = false;
                    node.next_seq = None;
                }
                out.push(Out::Gap {
                    scope: Scope::Under(format!("{node_key}/")),
                    cause: GapCause::Disconnected,
                    reason: self.no_history(),
                });
            }
            Kind::DDeath => out.push(Out::Gap {
                scope: Scope::Under(format!("{prefix}/")),
                cause: GapCause::Disconnected,
                reason: self.no_history(),
            }),
            Kind::NCmd | Kind::DCmd => {}
        }
    }
}

impl Reader for Host {
    fn accept(&mut self, topic: &str, payload: &[u8], out: &mut Vec<Out>) {
        self.message(topic, payload, out, false);
    }
    fn disconnected(&mut self, out: &mut Vec<Out>) {
        // Sequence tracking restarts; learned births stay until the node rebirths.
        for node in self.nodes.values_mut() {
            node.next_seq = None;
        }
        out.push(Out::Gap {
            scope: Scope::All,
            cause: GapCause::Disconnected,
            reason: self.no_history(),
        });
    }
    fn waiting_for_birth(&self) -> Vec<(String, u64)> {
        self.nodes
            .iter()
            .filter(|(_, n)| !n.held.is_empty())
            .map(|(node, n)| (node.clone(), n.held.len() as u64))
            .collect()
    }

    fn departures(&self) -> Vec<(String, &'static str, u64)> {
        self.departures
            .iter()
            .map(|((node, kind), n)| (node.clone(), *kind, *n))
            .collect()
    }
}

fn metric_value(value: &RawValue) -> Result<(u32, Option<V>), Error> {
    Ok(
        match serde_json::from_str::<serde_json::Value>(value.get())? {
            serde_json::Value::Null => (10, None),
            serde_json::Value::Bool(b) => (11, Some(V::BooleanValue(b))),
            serde_json::Value::String(s) => (12, Some(V::StringValue(s))),
            serde_json::Value::Number(n) => {
                if let Some(i) = n.as_i64().filter(|_| !n.is_f64()) {
                    (4, Some(V::LongValue(i as u64)))
                } else if let Some(u) = n.as_u64().filter(|_| !n.is_f64()) {
                    (8, Some(V::LongValue(u)))
                } else {
                    let f = n.as_f64().ok_or(Error::Wire("number out of range"))?;
                    (10, Some(V::DoubleValue(f)))
                }
            }
            _ => return Err(Error::Wire("Sparkplug metrics hold scalars")),
        },
    )
}

impl Language for SparkplugB {
    fn digest(&self) -> Hash32 {
        self.digest
    }
    fn capability(&self) -> Capability {
        Capability::Both
    }
    fn fidelity(&self) -> &'static str {
        "semantic round trip of metric address, value, time, quality and unit; datatypes re-encode as Int64, UInt64, Double, Boolean or String, template members as named metrics, births as data; aliases need the birth (host state)"
    }
    fn decode(&self, wire: &Wire) -> Result<Model, Error> {
        let mut all = self.decode_all(wire)?;
        match all.len() {
            1 => all.pop().ok_or(Error::Wire("no record")),
            _ => Err(Error::Wire("expected exactly one record")),
        }
    }
    fn encode(&self, model: &Model) -> Result<Wire, Error> {
        self.encode_all(std::slice::from_ref(model))
    }
    /// Without a birth, only metrics that carry their names can be read.
    fn decode_all(&self, wire: &Wire) -> Result<Vec<Model>, Error> {
        let mut host = Host::new(Arc::new(Self {
            config: self.config.clone(),
            limits: self.limits.clone(),
            digest: self.digest,
        }));
        let mut out = Vec::new();
        host.message(&wire.path, &wire.bytes, &mut out, true);
        let mut models = Vec::new();
        for o in out {
            match o {
                Out::Reading(p) => models.push(p.model),
                Out::Refused(_) => return Err(Error::Wire("refused Sparkplug message")),
                Out::Gap { .. } | Out::Departure { .. } => {}
            }
        }
        if host.nodes.values().any(|n| !n.held.is_empty()) {
            return Err(Error::Wire("alias needs a birth"));
        }
        Ok(models)
    }
    fn encode_all(&self, models: &[Model]) -> Result<Wire, Error> {
        let first = models.first().ok_or(Error::Wire("no record to encode"))?;
        let parts = first.key.splitn(4, '/').collect::<Vec<_>>();
        let (group, node, device) = match parts.as_slice() {
            [g, n, _] => (*g, *n, None),
            [g, n, d, _] => (*g, *n, Some(*d)),
            _ => return Err(Error::Wire("key is not group/node[/device]/metric")),
        };
        let prefix = match device {
            Some(d) => format!("{group}/{node}/{d}/"),
            None => format!("{group}/{node}/"),
        };
        let quality = self.config.quality.first();
        let unit = self.config.unit.first();
        let mut metrics = Vec::with_capacity(models.len());
        for model in models {
            let name = model
                .key
                .strip_prefix(&prefix)
                .filter(|n| !n.is_empty() && (device.is_some() || !n.contains('/')))
                .ok_or(Error::Wire(
                    "records of one message share a node and device",
                ))?;
            let (datatype, value) = metric_value(&model.value)?;
            let mut set = PropertySet::default();
            if let (Some(rule), Some(class)) = (quality, model.quality) {
                let word = rule
                    .table
                    .iter()
                    .find(|(_, c)| **c == class)
                    .map(|(w, _)| w.clone())
                    .ok_or(Error::Wire("quality missing"))?;
                set.keys.push(rule.property.clone());
                set.values.push(proto::PropertyValue {
                    r#type: Some(12),
                    is_null: None,
                    value: Some(P::StringValue(word)),
                });
            }
            if let (Some(key), Some(u)) = (unit, &model.unit) {
                set.keys.push(key.clone());
                set.values.push(proto::PropertyValue {
                    r#type: Some(12),
                    is_null: None,
                    value: Some(P::StringValue(u.clone())),
                });
            }
            metrics.push(Metric {
                name: Some(name.to_owned()),
                alias: None,
                timestamp: model.time_ms.and_then(|t| u64::try_from(t).ok()),
                datatype: Some(datatype),
                is_historical: None,
                is_transient: None,
                is_null: value.is_none().then_some(true),
                properties: (!set.keys.is_empty()).then_some(set),
                value,
            });
        }
        let path = match device {
            Some(d) => kyubi_sparkplug::topic::format(group, Kind::DData, node, Some(d)),
            None => kyubi_sparkplug::topic::format(group, Kind::NData, node, None),
        };
        let bytes = Payload {
            timestamp: None,
            metrics,
            seq: Some(0),
            uuid: None,
            body: None,
        }
        .encode_to_vec();
        if bytes.len() > self.limits.message_bytes {
            return Err(Error::Budget("encoded bytes"));
        }
        Ok(Wire { path, bytes })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod typed_value_golden {
    use super::*;

    /// Each Sparkplug metric value spells exactly as it did before the CLR formed it
    /// (golden values from the adapter's own former `json()`).
    #[test]
    fn metric_values_spell_as_before() {
        let spelled =
            |v: V, datatype: u32| typed(&v, datatype).and_then(|t| kyubi_clr::seal::json_value(&t));
        assert_eq!(spelled(V::IntValue(u32::MAX), 1).as_deref(), Some("-1"));
        assert_eq!(spelled(V::IntValue(u32::MAX), 3).as_deref(), Some("-1"));
        assert_eq!(
            spelled(V::IntValue(u32::MAX), 7).as_deref(),
            Some("4294967295")
        );
        assert_eq!(spelled(V::LongValue(u64::MAX), 4).as_deref(), Some("-1"));
        assert_eq!(
            spelled(V::LongValue(u64::MAX), 8).as_deref(),
            Some("18446744073709551615")
        );
        assert_eq!(spelled(V::FloatValue(1.5), 9).as_deref(), Some("1.5"));
        assert_eq!(spelled(V::DoubleValue(-0.1), 10).as_deref(), Some("-0.1"));
        assert_eq!(spelled(V::FloatValue(f32::NAN), 9), None);
        assert_eq!(spelled(V::DoubleValue(f64::INFINITY), 10), None);
        assert_eq!(spelled(V::BooleanValue(true), 11).as_deref(), Some("true"));
        assert_eq!(
            spelled(V::StringValue("a\"b".into()), 12).as_deref(),
            Some("\"a\\\"b\"")
        );
        assert_eq!(
            spelled(V::BytesValue(vec![0, 171]), 17).as_deref(),
            Some("\"00ab\"")
        );
    }
}
