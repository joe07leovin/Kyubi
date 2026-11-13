//! Read-only Sparkplug B subscribe-in package (a non-primary host application).
//! One channel is one metric: `group/edge/device/metric`, with an empty device
//! for edge-node metrics. Births give names, aliases and types; a death is a lost
//! connection; a broken `seq` is loss for that node's channels. It never
//! publishes STATE, rebirth requests or commands, and acknowledges nothing.
use kyubi_core::{
    GapCause, QualityClass,
    adapter::{AdapterManifest, PackageFile, ReadCapability},
    adapter_capabilities::DiscoveredChannel,
    adapter_source::{SourceFailure, WireChannel, WireEvent, WireProtocol, WireSample},
    adapter_versions::Compatibility,
    connection_setup::{SetupAdapter, SetupDraft},
    credentials::CredentialDeclaration,
};
use kyubi_mqtt::{
    kokonoe_sparkplug::{BD_SEQ_METRIC, NAMESPACE},
    sparkplug_proto::{self, Metric, Payload, metric::Value},
};
use kyubi_mqtt_subscribe::source::{Decoder, Policy, Protocol, now_ms};
use rumqttc::Publish;
use std::collections::{BTreeMap, VecDeque};

mod fixture;
pub use fixture::{FIXTURE_CHANNELS, FIXTURE_EDGE, FIXTURE_GROUP, fixture, fixture_will};

/// Installed implementation identity.
pub const ID: &str = "native-sparkplug-in";
/// Name of the optional metric property carrying an OPC-style quality code.
pub const QUALITY_PROPERTY: &str = "Quality";

/// Package budgets.
pub fn policy() -> Result<Policy, String> {
    kyubi_source_process::data::toml(
        "policy.toml",
        include_str!("../../../connectors/native-sparkplug-in/policy.toml"),
    )
    .map_err(|e| e.to_string())
}
/// Far-side declarations.
pub fn compatibility() -> Result<Compatibility, String> {
    kyubi_source_process::data::toml(
        "versions.toml",
        include_str!("../../../connectors/native-sparkplug-in/versions.toml"),
    )
    .map_err(|e| e.to_string())
}
/// Setup declaration.
pub fn declaration() -> Result<SetupAdapter, String> {
    kyubi_source_process::data::toml(
        "setup.toml",
        include_str!("../../../connectors/native-sparkplug-in/setup.toml"),
    )
    .map_err(|e| e.to_string())
}
/// Credential requirements for the optional login.
pub fn credentials() -> Result<Vec<CredentialDeclaration>, String> {
    #[derive(serde::Deserialize)]
    struct File {
        credentials: Vec<CredentialDeclaration>,
    }
    kyubi_source_process::data::toml::<File>(
        "credentials.toml",
        include_str!("../../../connectors/native-sparkplug-in/credentials.toml"),
    )
    .map(|file| file.credentials)
    .map_err(|e| e.to_string())
}

/// Channel address of one metric; `device` is empty for edge-node metrics.
pub fn address(group: &str, edge: &str, device: &str, metric: &str) -> String {
    format!("{group}/{edge}/{device}/{metric}")
}
/// One metric channel in this package's namespace.
pub fn channel(address: &str, encoding: &str) -> Result<WireChannel, String> {
    Ok(WireChannel {
        settings: Default::default(),
        protocol: WireProtocol {
            namespace: policy()?.namespace,
        },
        address: address.into(),
        encoding: encoding.into(),
    })
}

/// Kyubi encoding of a Sparkplug datatype code; `None` for types not kept as one value.
pub fn encoding(datatype: u32) -> Option<&'static str> {
    Some(match datatype {
        1 => "i8",
        2 => "i16be",
        3 => "i32be",
        4 => "i64be",
        5 => "u8",
        6 => "u16be",
        7 => "u32be",
        8 | 13 => "u64be", // UInt64; DateTime is milliseconds since the epoch.
        9 => "f32be",
        10 => "f64be",
        11 => "bool",
        12 | 14 | 15 => "utf8", // String, Text, UUID.
        17 | 18 => "bytes",     // Bytes, File.
        _ => return None,       // DataSet, Template, property sets and arrays.
    })
}

/// Exact bytes of a value in `encoding`, or `None` when the value does not fit it.
fn encode(value: &Value, encoding: &str) -> Option<Vec<u8>> {
    Some(match (value, encoding) {
        (Value::IntValue(v), "i8") => (*v as i32 as i8).to_be_bytes().to_vec(),
        (Value::IntValue(v), "i16be") => (*v as i32 as i16).to_be_bytes().to_vec(),
        (Value::IntValue(v), "i32be") => (*v as i32).to_be_bytes().to_vec(),
        (Value::IntValue(v), "u8") => u8::try_from(*v).ok()?.to_be_bytes().to_vec(),
        (Value::IntValue(v), "u16be") => u16::try_from(*v).ok()?.to_be_bytes().to_vec(),
        (Value::IntValue(v), "u32be") => v.to_be_bytes().to_vec(),
        (Value::LongValue(v), "i64be") => (*v as i64).to_be_bytes().to_vec(),
        (Value::LongValue(v), "u64be") => v.to_be_bytes().to_vec(),
        (Value::FloatValue(v), "f32be") => v.to_be_bytes().to_vec(),
        (Value::DoubleValue(v), "f64be") => v.to_be_bytes().to_vec(),
        (Value::BooleanValue(v), "bool") => vec![u8::from(*v)],
        (Value::StringValue(v), "utf8") => v.as_bytes().to_vec(),
        (Value::BytesValue(v), "bytes") => v.clone(),
        _ => return None,
    })
}

/// Encoding for a value whose birth type is unknown: the operator's declaration
/// when the value fits it, else the widest unsigned form of the value's field.
fn observed_encoding(value: &Value, declared: &str) -> &'static str {
    let fallback = match value {
        Value::IntValue(_) => "u32be",
        Value::LongValue(_) => "u64be",
        Value::FloatValue(_) => "f32be",
        Value::DoubleValue(_) => "f64be",
        Value::BooleanValue(_) => "bool",
        Value::StringValue(_) => "utf8",
        Value::BytesValue(_) => "bytes",
    };
    [
        "i8", "i16be", "i32be", "i64be", "u8", "u16be", "u32be", "u64be", "f32be", "f64be", "bool",
        "utf8", "bytes",
    ]
    .into_iter()
    .find(|candidate| *candidate == declared && encode(value, candidate).is_some())
    .unwrap_or(fallback)
}

fn quality(metric: &Metric) -> (QualityClass, Option<u32>) {
    use sparkplug_proto::property_value::Value as P;
    let code = metric.properties.as_ref().and_then(|set| {
        set.keys
            .iter()
            .position(|key| key == QUALITY_PROPERTY)
            .and_then(|index| set.values.get(index))
            .and_then(|value| match value.value {
                Some(P::IntValue(v)) => Some(v),
                Some(P::LongValue(v)) => u32::try_from(v).ok(),
                _ => None,
            })
    });
    // OPC quality bits: 0xC0 good, 0x40 uncertain, otherwise bad.
    let class = match code.map(|code| code & 0xC0) {
        None | Some(0xC0) => QualityClass::Good,
        Some(0x40) => QualityClass::Uncertain,
        Some(_) => QualityClass::Bad,
    };
    (class, code)
}

/// Message kinds this host application reads.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    NodeBirth,
    NodeDeath,
    DeviceBirth,
    DeviceDeath,
    NodeData,
    DeviceData,
}

/// `spBv1.0/group/TYPE/edge[/device]`; commands and STATE are not data.
fn topic(topic: &str) -> Option<(Kind, &str, &str, &str)> {
    let mut parts = topic.split('/');
    if parts.next()? != NAMESPACE {
        return None;
    }
    let group = parts.next()?;
    let kind = match parts.next()? {
        "NBIRTH" => Kind::NodeBirth,
        "NDEATH" => Kind::NodeDeath,
        "DBIRTH" => Kind::DeviceBirth,
        "DDEATH" => Kind::DeviceDeath,
        "NDATA" => Kind::NodeData,
        "DDATA" => Kind::DeviceData,
        _ => return None,
    };
    let edge = parts.next()?;
    let device = parts.next().unwrap_or("");
    let device_message = matches!(
        kind,
        Kind::DeviceBirth | Kind::DeviceDeath | Kind::DeviceData
    );
    if group.is_empty()
        || edge.is_empty()
        || parts.next().is_some()
        || device_message == device.is_empty()
    {
        return None;
    }
    Some((kind, group, edge, device))
}

#[derive(Default)]
struct Node {
    seq: Option<u64>,
    bd_seq: Option<u64>,
    /// alias -> (device, metric name)
    aliases: BTreeMap<u64, (String, String)>,
    /// (device, metric name) -> datatype from the latest birth
    types: BTreeMap<(String, String), u32>,
}

struct Metrics {
    selected: BTreeMap<String, WireChannel>,
    nodes: BTreeMap<(String, String), Node>,
    last_seen: BTreeMap<String, i64>,
}

impl Metrics {
    fn gap(&self, address: &str, cause: GapCause, out: &mut VecDeque<WireEvent>) {
        if let Some(channel) = self.selected.get(address) {
            let now = now_ms();
            out.push_back(WireEvent::Gap {
                channel: channel.clone(),
                cause: cause.code(),
                last_seen_ms: self.last_seen.get(address).copied().unwrap_or(now),
                detected_at_ms: now,
            });
        }
    }
    /// Selected channels below `group/edge/` and, when given, one device.
    fn under(&self, group: &str, edge: &str, device: Option<&str>) -> Vec<String> {
        let prefix = match device {
            Some(device) => format!("{group}/{edge}/{device}/"),
            None => format!("{group}/{edge}/"),
        };
        self.selected
            .keys()
            .filter(|address| address.starts_with(&prefix))
            .cloned()
            .collect()
    }
    fn loss(&self, group: &str, edge: &str, cause: GapCause, out: &mut VecDeque<WireEvent>) {
        for address in self.under(group, edge, None) {
            self.gap(&address, cause, out);
        }
    }
    fn reading(
        &mut self,
        address: String,
        datatype: Option<u32>,
        metric: &Metric,
        payload_time: Option<u64>,
        out: &mut VecDeque<WireEvent>,
    ) {
        let Some(selected) = self.selected.get(&address).cloned() else {
            return;
        };
        let (class, status) = quality(metric);
        let mut observed = selected.clone();
        let time = metric
            .timestamp
            .or(payload_time)
            .and_then(|t| i64::try_from(t).ok());
        let (bytes, class) = if metric.is_null == Some(true) {
            // An explicit null: no value, kept as an empty, bad observation.
            observed.encoding = "bytes".into();
            (Vec::new(), QualityClass::Bad)
        } else {
            let Some(value) = metric.value.as_ref() else {
                // A type kept as more than one value (data set, template, array).
                return self.gap(&address, GapCause::EncodeFailure, out);
            };
            let encoding = match datatype {
                Some(code) => match encoding(code) {
                    Some(encoding) => encoding,
                    None => return self.gap(&address, GapCause::EncodeFailure, out),
                },
                None => observed_encoding(value, &selected.encoding),
            };
            let Some(bytes) = encode(value, encoding) else {
                return self.gap(&address, GapCause::EncodeFailure, out);
            };
            observed.encoding = encoding.into();
            (bytes, class)
        };
        self.last_seen.insert(address, now_ms());
        out.push_back(WireEvent::Reading {
            selected,
            sample: WireSample {
                channel: observed,
                payload: bytes,
                source_time_ms: time,
                quality: Some(class.code()),
                status,
            },
        });
    }
}

impl Decoder for Metrics {
    fn accept(&mut self, publish: Publish, out: &mut VecDeque<WireEvent>) {
        let Some((kind, group, edge, device)) = topic(&publish.topic) else {
            return;
        };
        let (group, edge, device) = (group.to_owned(), edge.to_owned(), device.to_owned());
        let Ok(payload) = sparkplug_proto::decode(&publish.payload) else {
            // Unreadable message: whatever it carried for this node is lost.
            return self.loss(&group, &edge, GapCause::EncodeFailure, out);
        };
        let key = (group.clone(), edge.clone());
        let node = self.nodes.entry(key.clone()).or_default();
        if kind == Kind::NodeDeath {
            let bd_seq = metric_long(&payload, BD_SEQ_METRIC);
            // A death for an older session (stale bdSeq) is not this session's end.
            if node.bd_seq.is_none() || bd_seq.is_none() || node.bd_seq == bd_seq {
                node.seq = None;
                node.aliases.clear();
                node.types.clear();
                if !self.under(&group, &edge, None).is_empty() {
                    out.push_back(WireEvent::Loss {
                        cause: GapCause::Disconnected.code(),
                    });
                }
            }
            return;
        }
        let mut broken = false;
        match (kind, payload.seq, node.seq) {
            (Kind::NodeBirth, _, _) => {}
            (_, Some(seq), Some(previous)) => broken = seq != (previous + 1) % 256,
            (_, None, Some(_)) => broken = true,
            _ => {}
        }
        node.seq = payload.seq;
        if kind == Kind::NodeBirth {
            node.bd_seq = metric_long(&payload, BD_SEQ_METRIC);
            node.aliases.clear();
            node.types.clear();
        }
        if kind == Kind::DeviceBirth {
            node.aliases.retain(|_, (owner, _)| owner != &device);
            node.types.retain(|(owner, _), _| owner != &device);
        }
        if matches!(kind, Kind::NodeBirth | Kind::DeviceBirth) {
            for metric in &payload.metrics {
                if let Some(name) = &metric.name {
                    if let Some(alias) = metric.alias {
                        node.aliases.insert(alias, (device.clone(), name.clone()));
                    }
                    if let Some(datatype) = metric.datatype {
                        node.types.insert((device.clone(), name.clone()), datatype);
                    }
                }
            }
        }
        if broken {
            self.loss(&group, &edge, GapCause::Overflow, out);
        }
        if kind == Kind::DeviceDeath {
            if !self.under(&group, &edge, Some(&device)).is_empty() {
                out.push_back(WireEvent::Loss {
                    cause: GapCause::Disconnected.code(),
                });
            }
            return;
        }
        let mut unbound = false;
        let mut resolved = Vec::new();
        {
            let node = self.nodes.entry(key).or_default();
            for metric in &payload.metrics {
                let name = match (&metric.name, metric.alias) {
                    (Some(name), _) => Some(name.clone()),
                    (None, Some(alias)) => node
                        .aliases
                        .get(&alias)
                        .filter(|(owner, _)| owner == &device)
                        .map(|(_, name)| name.clone()),
                    (None, None) => None,
                };
                let Some(name) = name else {
                    unbound = true;
                    continue;
                };
                let datatype = metric
                    .datatype
                    .or_else(|| node.types.get(&(device.clone(), name.clone())).copied());
                resolved.push((address(&group, &edge, &device, &name), datatype, metric));
            }
        }
        if unbound {
            // Values whose birth was missed cannot be named: report, never guess.
            self.loss(&group, &edge, GapCause::Overflow, out);
        }
        for (address, datatype, metric) in resolved {
            self.reading(address, datatype, metric, payload.timestamp, out);
        }
    }
}

fn metric_long(payload: &Payload, name: &str) -> Option<u64> {
    payload
        .metrics
        .iter()
        .find(|metric| metric.name.as_deref() == Some(name))
        .and_then(|metric| match metric.value {
            Some(Value::LongValue(v)) => Some(v),
            Some(Value::IntValue(v)) => Some(u64::from(v)),
            _ => None,
        })
}

/// The protocol description handed to the shared session.
pub struct Sparkplug {
    policy: Policy,
    declaration: SetupAdapter,
    credentials: Vec<CredentialDeclaration>,
    compatibility: Compatibility,
}
impl Sparkplug {
    /// Load every declaration once.
    pub fn load() -> Result<Self, String> {
        Ok(Self {
            policy: policy()?,
            declaration: declaration()?,
            credentials: credentials()?,
            compatibility: compatibility()?,
        })
    }
}

fn group(settings: &SetupDraft) -> Result<&str, SourceFailure> {
    settings
        .values
        .get("group")
        .map(String::as_str)
        .filter(|group| *group == "+" || (!group.is_empty() && !group.contains(['/', '+', '#'])))
        .ok_or(SourceFailure::Configuration)
}

impl Protocol for Sparkplug {
    fn id(&self) -> &str {
        ID
    }
    fn policy(&self) -> &Policy {
        &self.policy
    }
    fn declaration(&self) -> Result<SetupAdapter, String> {
        Ok(self.declaration.clone())
    }
    fn credentials(&self) -> Vec<CredentialDeclaration> {
        self.credentials.clone()
    }
    fn capabilities(&self) -> Vec<ReadCapability> {
        vec![
            ReadCapability::Read,
            ReadCapability::Subscribe,
            ReadCapability::Browse,
            ReadCapability::Setup,
        ]
    }
    fn compatibility(&self) -> Compatibility {
        self.compatibility.clone()
    }
    fn filters(
        &self,
        settings: &SetupDraft,
        channels: &[WireChannel],
    ) -> Result<Vec<String>, SourceFailure> {
        let followed = group(settings)?;
        if channels.is_empty() {
            return Err(SourceFailure::Configuration);
        }
        for channel in channels {
            let parts: Vec<&str> = channel.address.splitn(4, '/').collect();
            let [group, edge, _device, metric] = parts.as_slice() else {
                return Err(SourceFailure::Configuration);
            };
            if channel.protocol.namespace != self.policy.namespace
                || !channel.settings.is_empty()
                || group.is_empty()
                || edge.is_empty()
                || metric.is_empty()
                || (followed != "+" && *group != followed)
                || ![1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 17]
                    .iter()
                    .any(|code| encoding(*code) == Some(channel.encoding.as_str()))
            {
                return Err(SourceFailure::Configuration);
            }
        }
        Ok(vec![format!("{NAMESPACE}/{followed}/#")])
    }
    fn decoder(&self, _: &SetupDraft, channels: &[WireChannel]) -> Box<dyn Decoder> {
        Box::new(Metrics {
            selected: channels
                .iter()
                .map(|channel| (channel.address.clone(), channel.clone()))
                .collect(),
            nodes: BTreeMap::new(),
            last_seen: BTreeMap::new(),
        })
    }
    fn browse_filter(&self, settings: &SetupDraft) -> Result<String, SourceFailure> {
        Ok(format!("{NAMESPACE}/{}/#", group(settings)?))
    }
    fn discover(&self, _: &SetupDraft, publish: &Publish) -> Vec<DiscoveredChannel> {
        let Some((kind, group, edge, device)) = topic(&publish.topic) else {
            return Vec::new();
        };
        if !matches!(kind, Kind::NodeBirth | Kind::DeviceBirth) {
            return Vec::new();
        }
        let Ok(payload) = sparkplug_proto::decode(&publish.payload) else {
            return Vec::new();
        };
        payload
            .metrics
            .iter()
            .filter_map(|metric| {
                let name = metric.name.clone()?;
                let encoding = encoding(metric.datatype?)?;
                let mut path = vec![group.to_owned(), edge.to_owned()];
                if !device.is_empty() {
                    path.push(device.to_owned());
                }
                Some(DiscoveredChannel {
                    channel: WireChannel {
                        settings: Default::default(),
                        protocol: WireProtocol {
                            namespace: self.policy.namespace.clone(),
                        },
                        address: address(group, edge, device, &name),
                        encoding: encoding.into(),
                    },
                    display_name: format!("{} / {name}", path.join(" / ")),
                    name,
                    path,
                    properties: [(
                        "datatype".to_owned(),
                        metric.datatype.unwrap_or_default().to_string(),
                    )]
                    .into(),
                    hints: Default::default(),
                })
            })
            .collect()
    }
}

/// Standard manifest for the exact built artifact.
pub fn manifest(path: String, sha256: String, bytes: u64) -> Result<AdapterManifest, String> {
    kyubi_mqtt_subscribe::source::manifest(
        &Sparkplug::load()?,
        PackageFile {
            path,
            sha256,
            bytes,
        },
        env!("CARGO_PKG_VERSION"),
        kyubi_source_process::data::toml(
            "rating.toml",
            include_str!("../../../connectors/native-sparkplug-in/rating.toml"),
        )
        .map_err(|e| e.to_string())?,
    )
}

/// Package entry point: simulator, fixture publisher, or the host session.
pub async fn run(args: &[String]) -> Result<(), String> {
    kyubi_mqtt_subscribe::source::run(Sparkplug::load()?, args, fixture(), Some(fixture_will()))
        .await
}

#[doc(hidden)]
/// Test access to one decoder with this selection.
pub fn decoder_for(channels: &[WireChannel]) -> Result<Box<dyn Decoder>, String> {
    let protocol = Sparkplug::load()?;
    let settings = declaration()?.initial_draft().map_err(|e| e.to_string())?;
    Ok(protocol.decoder(&settings, channels))
}

#[doc(hidden)]
/// Encoded Sparkplug payload, for fixtures and tests.
pub fn encode_payload(payload: &Payload) -> Vec<u8> {
    use prost::Message as _;
    payload.encode_to_vec()
}

/// Re-exported for fixtures and tests.
pub use kyubi_mqtt::sparkplug_proto::{Metric as ProtoMetric, Payload as ProtoPayload, metric};
