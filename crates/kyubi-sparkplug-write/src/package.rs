//! The installed write-driver package: its manifest, its settings document and
//! the `open` that turns them into one [`SparkplugWriteDriver`].
use crate::{Connection, SparkplugWriteDriver};
use kyubi_adapter_contract::adapter::{AdapterManifest, PackageFile, ResourceKind};
use kyubi_adapter_contract::adapter_write::{
    Declaration, DriverOpen, WRITE_CONTRACT, plain_text_allowed,
};
use kyubi_adapter_contract::connection_setup::{SetupAdapter, SetupDraft};
use kyubi_core::SourceChannel;
use kyubi_sparkplug::{CommandTarget, DataType, SparkplugId};
use std::collections::BTreeMap;
use std::num::{NonZeroU64, NonZeroUsize};
use std::time::Duration;

const SETUP: &str = include_str!("../../../connectors/kyubi-sparkplug-write/setup.toml");
const POLICY: &str = include_str!("../../../connectors/kyubi-sparkplug-write/policy.toml");
/// The settings document table this package reads.
pub const TABLE: &str = "sparkplug_write";

/// Package-owned bounds.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    /// Adapter id of the channels written (the reader's namespace).
    pub adapter: String,
    /// Protocols named in the manifest.
    pub protocols: Vec<String>,
    pub runtime_threads: NonZeroUsize,
    pub frame_bytes: NonZeroUsize,
    pub open_ms: NonZeroU64,
}

/// The package policy.
///
/// # Errors
/// The shipped policy file is invalid.
pub fn policy() -> Result<Policy, String> {
    toml::from_str(POLICY).map_err(|error| error.to_string())
}

/// The settings declaration.
///
/// # Errors
/// The shipped setup file is invalid.
pub fn setup() -> Result<SetupAdapter, String> {
    let setup: SetupAdapter = toml::from_str(SETUP).map_err(|error| error.to_string())?;
    setup.validate()?;
    Ok(setup)
}

/// The installation manifest for exact artifact bytes.
///
/// # Errors
/// The shipped declarations are invalid or the inventory is not.
pub fn manifest(path: String, sha256: String, bytes: u64) -> Result<AdapterManifest, String> {
    let policy = policy()?;
    let mut manifest = AdapterManifest::native(
        setup()?,
        PackageFile {
            path,
            sha256,
            bytes,
        },
        env!("CARGO_PKG_VERSION"),
        WRITE_CONTRACT,
        ResourceKind::Write,
    )
    .map_err(|error| error.to_string())?;
    manifest.protocols = policy.protocols;
    manifest.command = Some(Declaration {
        adapter: Some(policy.adapter),
        frame_bytes: policy.frame_bytes,
        open_ms: policy.open_ms,
    });
    Ok(manifest)
}

#[derive(serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct Metric {
    group: String,
    node: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    device: Option<String>,
    metric: String,
    datatype: String,
    /// The fence (docs/designs/write-ownership.md): `form` (`session-message` or `none`),
    /// `keeps` (`retentive`) and the three metric names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fence: Option<PointFence>,
}

#[derive(serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct PointFence {
    form: String,
    keeps: String,
    generation: String,
    sequence: String,
    request: String,
}

fn text(value: &toml::Value) -> Option<String> {
    match value {
        toml::Value::String(text) => Some(text.clone()),
        toml::Value::Integer(number) => Some(number.to_string()),
        toml::Value::Boolean(flag) => Some(flag.to_string()),
        _ => None,
    }
}

/// A short, stable tag of a point (FNV-1a over its device and address).
fn point_tag(channel: &SourceChannel) -> u32 {
    let mut hash: u32 = 0x811c_9dc5;
    for byte in channel
        .device
        .as_str()
        .bytes()
        .chain([0])
        .chain(channel.address.as_str().bytes())
    {
        hash = (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193);
    }
    hash
}

fn millis(values: &BTreeMap<String, String>, id: &str) -> Result<u64, String> {
    values
        .get(id)
        .and_then(|value| value.parse().ok())
        .ok_or_else(|| format!("{id} is not a number"))
}

/// Build the driver for `channel` from the open frame. No TLS settings are declared yet, so
/// the broker connection is plain text and the shared rule ([`plain_text_allowed`]) decides:
/// the person's explicit simulator consent and a loopback broker. Returns the driver and its
/// canonical settings (JSON text).
///
/// # Errors
/// No consent, a broker that is not loopback, an unusable endpoint, a missing or invalid
/// settings table, or no metric for the channel's address.
pub fn open(
    channel: SourceChannel,
    open: &DriverOpen,
) -> Result<(SparkplugWriteDriver, String), String> {
    let (host, port) = open
        .endpoint
        .rsplit_once(':')
        .and_then(|(host, port)| Some((host, port.parse::<u16>().ok()?)))
        .filter(|(host, port)| !host.is_empty() && *port != 0)
        .ok_or("endpoint must be host:port")?;
    plain_text_allowed(open.acknowledge_insecure, host)?;
    let document: toml::Table = toml::from_str(open.document.as_deref().unwrap_or_default())
        .map_err(|_| "settings document is not TOML")?;
    let table = document
        .get(TABLE)
        .and_then(toml::Value::as_table)
        .ok_or_else(|| format!("settings document has no [{TABLE}] table"))?;
    let setup = setup()?;
    let mut values = BTreeMap::new();
    for field in &setup.fields {
        let value = match table.get(&field.id) {
            Some(value) => text(value).ok_or_else(|| format!("{} must be a value", field.id))?,
            None => field.default.clone().unwrap_or_default(),
        };
        values.insert(field.id.clone(), value);
    }
    if let Some(unknown) = table
        .keys()
        .find(|key| *key != "metrics" && !setup.fields.iter().any(|f| &f.id == *key))
    {
        return Err(format!("unknown setting {unknown}"));
    }
    let draft = SetupDraft {
        adapter: setup.id.clone(),
        values,
    };
    setup
        .validate_draft_details(&draft)
        .map_err(|error| error.to_string())?;
    let metric: Metric = table
        .get("metrics")
        .and_then(|metrics| metrics.get(channel.address.as_str()))
        .cloned()
        .ok_or("no metric for this address in the settings document")?
        .try_into()
        .map_err(|_| "metric needs group, node, metric, datatype and optionally device")?;
    let id = |value: &str| SparkplugId::new(value).map_err(|_| "invalid Sparkplug id".to_owned());
    let target = CommandTarget {
        group: id(&metric.group)?,
        node: id(&metric.node)?,
        device: metric.device.as_deref().map(id).transpose()?,
        metric: metric.metric.clone(),
        datatype: DataType::from_name(&metric.datatype).ok_or("unknown datatype")?,
    };
    let values = &draft.values;
    let connection = Connection {
        host: host.to_owned(),
        port,
        tls: None,
        login: None,
        // One broker session per point: each driver process gets its own client id, or the
        // broker would close one point's session when the next point's process connects.
        client_id: format!("{}-{:08x}", values["client_id"], point_tag(&channel)),
        keep_alive: Duration::from_millis(millis(values, "keep_alive_ms")?),
        max_packet_bytes: usize::try_from(millis(values, "max_packet_bytes")?)
            .map_err(|_| "packet bound too large")?,
        reconnect_first: Duration::from_millis(millis(values, "reconnect_first_ms")?),
        reconnect_ceiling: Duration::from_millis(millis(values, "reconnect_ceiling_ms")?),
    };
    let mut driver = SparkplugWriteDriver::new(
        channel.adapter.clone(),
        connection,
        [(channel.address.as_str().to_owned(), target)],
    )
    .map_err(|error| error.to_string())?;
    if let Some(fence) = &metric.fence {
        // No restart signal is named here: a node that forgets its pair is unfenced.
        let declared =
            kyubi_write_process::fence::declare(&fence.form, &[crate::FORM], &fence.keeps, false)?;
        if matches!(
            declared,
            kyubi_command_contract::write::Fencing::Fenced { .. }
        ) {
            driver = driver
                .with_fence(
                    channel.address.as_str(),
                    crate::FenceMetrics {
                        generation: fence.generation.clone(),
                        sequence: fence.sequence.clone(),
                        request: fence.request.clone(),
                    },
                )
                .map_err(
                    |_| "fence metrics must be named, and differ from the value's and each other",
                )?;
        }
    }
    let settings = serde_json::json!({ "values": draft.values, "metric": metric });
    Ok((driver, settings.to_string()))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const DOCUMENT: &str = "[sparkplug_write]\nclient_id = 'writer'\n\
        [sparkplug_write.metrics.\"pump-1/speed_sp\"]\ngroup = 'plant'\nnode = 'edge01'\n\
        device = 'pump-1'\nmetric = 'speed_sp'\ndatatype = 'Int16'\n";

    fn frame(endpoint: &str, consent: bool) -> DriverOpen {
        DriverOpen {
            device: "pump-1".into(),
            address: "pump-1/speed_sp".into(),
            endpoint: endpoint.into(),
            state: std::env::temp_dir().display().to_string(),
            acknowledge_insecure: consent,
            document: Some(DOCUMENT.into()),
            saved: None,
            encoding: None,
            secrets: Default::default(),
        }
    }

    fn channel() -> SourceChannel {
        let mut channel = kyubi_command_contract::testing::target();
        channel.address = kyubi_core::ChannelAddress::new("pump-1/speed_sp").unwrap();
        channel
    }

    #[test]
    fn plain_text_to_a_broker_off_this_computer_is_refused_even_with_consent() {
        for endpoint in [
            "10.0.0.5:1883",
            "broker.plant:1883",
            "127.0.0.1.plant:1883",
            "0.0.0.0:1883",
            // A name is never trusted, `localhost` included: the hosts file can redirect it.
            "localhost:1883",
        ] {
            let refused = open(channel(), &frame(endpoint, true)).err().unwrap();
            // The one shared rule refused it, not a copy of it.
            assert_eq!(
                refused,
                plain_text_allowed(true, "broker.plant").unwrap_err(),
                "{endpoint}"
            );
        }
    }

    #[test]
    fn plain_text_to_a_loopback_broker_opens_only_with_consent() {
        for endpoint in ["127.0.0.1:1883", "127.0.0.2:1883", "[::1]:1883"] {
            assert!(
                open(channel(), &frame(endpoint, true)).is_ok(),
                "{endpoint}"
            );
            let refused = open(channel(), &frame(endpoint, false)).err().unwrap();
            assert_eq!(
                refused,
                plain_text_allowed(false, "127.0.0.1").unwrap_err(),
                "{endpoint}"
            );
        }
    }
}
