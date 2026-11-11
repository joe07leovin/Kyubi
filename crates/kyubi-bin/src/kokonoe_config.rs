//! `[kokonoe]` in `channels.toml` (ADR 0018, Config; M6 step 8).
//!
//! Kokonoe is off unless `enabled = true`. Each face has its own flag (`json`,
//! `sparkplug`, both on by default once Kokonoe is enabled). Credentials are
//! never written in this file: it names an environment variable or a file
//! for each of username and password, read when `run` starts and never
//! logged.

use std::path::PathBuf;
use std::time::Duration;

use anyhow::{anyhow, bail};
use kyubi_core::{BrokerAddr, Isa95Segment, PointPath, SparkplugId};
use serde::Deserialize;

/// Default MQTT port without and with TLS.
const PORT: u16 = 1883;
const TLS_PORT: u16 = 8883;
/// `[kokonoe]` as written.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct KokonoeSection {
    #[serde(default)]
    enabled: bool,
    #[serde(default = "yes")]
    json: bool,
    #[serde(default = "yes")]
    sparkplug: bool,
    #[serde(default)]
    broker: Vec<BrokerSection>,
    tls: Option<TlsSection>,
    credentials: Option<CredentialsSection>,
    sparkplug_group: Option<String>,
    sparkplug_edge_node: Option<String>,
    client_id: Option<String>,
    window: Option<u64>,
    ack_timeout_ms: Option<u64>,
    failover_after: Option<u64>,
    shutdown_timeout_ms: Option<u64>,
    keepalive_s: Option<u64>,
    tuning: Option<kyubi_mqtt::MqttSettings>,
    #[serde(default)]
    publish_unmapped: bool,
    #[serde(default)]
    allow: Vec<String>,
    #[serde(default)]
    deny: Vec<String>,
}

fn yes() -> bool {
    true
}

/// `[[kokonoe.broker]]`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct BrokerSection {
    host: String,
    port: Option<u16>,
    #[serde(default)]
    tls: bool,
}

/// `[kokonoe.tls]`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TlsSection {
    /// PEM CA certificate (or chain) that signs the broker's certificate.
    pub ca_file: PathBuf,
    /// PEM client certificate, for mutual TLS.
    pub client_cert_file: Option<PathBuf>,
    /// PEM client key, for mutual TLS.
    pub client_key_file: Option<PathBuf>,
}

/// MQTT configuration retains only explicit credential references.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CredentialsSection {
    #[serde(deserialize_with = "kyubi_core::credentials::deserialize_reference")]
    pub username: String,
    #[serde(deserialize_with = "kyubi_core::credentials::deserialize_reference")]
    pub password: String,
}
impl CredentialsSection {
    pub fn resolve(
        &self,
        provider: &dyn kyubi_core::credentials::CredentialProvider,
        limit: std::num::NonZeroUsize,
    ) -> anyhow::Result<(
        kyubi_core::credentials::SecretValue,
        kyubi_core::credentials::SecretValue,
    )> {
        provider.validate(&self.username)?;
        provider.validate(&self.password)?;
        Ok((
            provider.resolve(&self.username, limit)?,
            provider.resolve(&self.password, limit)?,
        ))
    }
}

/// An ISA-95 path prefix of 1 to 6 whole segments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PathPrefix(Vec<Isa95Segment>);

impl PathPrefix {
    pub(crate) fn parse(text: &str) -> anyhow::Result<Self> {
        let segments: Vec<Isa95Segment> = text
            .trim_matches('/')
            .split('/')
            .map(|s| Isa95Segment::new(s).map_err(|e| anyhow!("{text:?}: {e}")))
            .collect::<anyhow::Result<_>>()?;
        if segments.is_empty() || segments.len() > 6 {
            bail!("{text:?}: a path prefix has 1 to 6 segments");
        }
        Ok(Self(segments))
    }

    /// Whether `path`'s leading segments equal this prefix, segment by
    /// segment (`gis/pbg/salts` matches `gis/pbg/salts/u200/...`, not
    /// `gis/pbg/salts-2/...`).
    pub fn matches(&self, path: &[&str]) -> bool {
        self.0.len() <= path.len() && self.0.iter().zip(path).all(|(p, s)| p.as_str() == *s)
    }
}

/// Which points publish (ADR 0018, step 8).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Selection {
    /// Only mapped points under one of these (empty: every mapped point).
    pub allow: Vec<PathPrefix>,
    /// Never mapped points under one of these; wins over `allow`.
    pub deny: Vec<PathPrefix>,
    /// Unmapped channels publish under `kokonoe/_unmapped/...` (JSON only).
    pub publish_unmapped: bool,
}

impl Selection {
    /// Whether `point` publishes on the JSON face.
    pub fn json(&self, point: &PointPath) -> bool {
        match point {
            PointPath::Mapped(path) => self.mapped(path),
            PointPath::Unmapped { .. } => self.publish_unmapped,
        }
    }

    /// Whether `point` publishes on the Sparkplug face: mapped only.
    pub fn sparkplug(&self, point: &PointPath) -> bool {
        matches!(point, PointPath::Mapped(path) if self.mapped(path))
    }

    fn mapped(&self, path: &kyubi_core::Isa95Path) -> bool {
        let segments = [
            path.enterprise().as_str(),
            path.site().as_str(),
            path.area().as_str(),
            path.unit().as_str(),
            path.equipment().as_str(),
            path.signal().as_str(),
        ];
        let allowed = self.allow.is_empty() || self.allow.iter().any(|p| p.matches(&segments));
        allowed && !self.deny.iter().any(|p| p.matches(&segments))
    }
}

/// `[kokonoe]`, validated. Present only when `enabled = true`.
#[derive(Debug, Clone)]
pub(crate) struct KokonoeConfig {
    pub mqtt: kyubi_mqtt::MqttSettings,
    pub json: bool,
    /// Group and edge node, when the Sparkplug face is on.
    pub sparkplug: Option<(SparkplugId, SparkplugId)>,
    pub brokers: Vec<BrokerAddr>,
    pub tls: Option<TlsSection>,
    pub credentials: Option<CredentialsSection>,
    pub client_id: Option<String>,
    pub window: usize,
    pub ack_timeout: Duration,
    pub failover_after: u32,
    pub shutdown_timeout: Duration,
    pub keepalive: Duration,
    pub selection: Selection,
}

impl KokonoeSection {
    /// The validated config, or `None` when Kokonoe is off.
    pub fn validate(self) -> anyhow::Result<Option<KokonoeConfig>> {
        if !self.enabled {
            return Ok(None);
        }
        if !self.json && !self.sparkplug {
            bail!("[kokonoe] is enabled but both faces are off; set json or sparkplug to true");
        }
        if self.broker.is_empty() {
            bail!("[kokonoe] is enabled but has no [[kokonoe.broker]]");
        }
        let brokers = self
            .broker
            .into_iter()
            .map(|b| {
                let port = b.port.unwrap_or(if b.tls { TLS_PORT } else { PORT });
                BrokerAddr::new(b.host, port, b.tls).map_err(|e| anyhow!("[[kokonoe.broker]]: {e}"))
            })
            .collect::<anyhow::Result<Vec<_>>>()?;
        if brokers.iter().any(BrokerAddr::tls) && self.tls.is_none() {
            bail!("[[kokonoe.broker]] has tls = true but [kokonoe.tls] ca_file is not set");
        }
        let sparkplug = if self.sparkplug {
            let id = |name: &str, v: Option<String>| -> anyhow::Result<SparkplugId> {
                let v =
                    v.ok_or_else(|| anyhow!("[kokonoe] {name} is needed for the Sparkplug face"))?;
                SparkplugId::new(v).map_err(|e| anyhow!("[kokonoe] {name}: {e}"))
            };
            Some((
                id("sparkplug_group", self.sparkplug_group)?,
                id("sparkplug_edge_node", self.sparkplug_edge_node)?,
            ))
        } else {
            None
        };
        let credentials = self.credentials;
        let prefixes = |what: &str, list: Vec<String>| -> anyhow::Result<Vec<PathPrefix>> {
            list.iter()
                .map(|p| PathPrefix::parse(p).map_err(|e| anyhow!("[kokonoe] {what}: {e}")))
                .collect()
        };
        let mqtt = kyubi_mqtt::MqttSettings::resolve(
            self.tuning,
            kyubi_mqtt::LegacyMqttSettings {
                window: self.window,
                ack_timeout_ms: self.ack_timeout_ms,
                failover_after: self.failover_after,
                shutdown_timeout_ms: self.shutdown_timeout_ms,
                keepalive_s: self.keepalive_s,
            },
        )
        .map_err(anyhow::Error::msg)?;
        if sparkplug.is_some() {
            mqtt.validate_sparkplug_session()
                .map_err(anyhow::Error::msg)?;
        }
        let window = usize::try_from(mqtt.window)
            .map_err(|_| anyhow!("Publishing window exceeds this platform's capacity"))?;
        let ack_timeout = Duration::from_millis(mqtt.ack_timeout_ms);
        let failover_after = u32::try_from(mqtt.failover_after)
            .map_err(|_| anyhow!("Failover attempts exceed their declared representation"))?;
        let shutdown_timeout = Duration::from_millis(mqtt.shutdown_timeout_ms);
        let config = KokonoeConfig {
            mqtt,
            json: self.json,
            sparkplug,
            brokers,
            tls: self.tls,
            credentials,
            client_id: self.client_id,
            window,
            ack_timeout,
            failover_after,
            shutdown_timeout,
            keepalive: Duration::from_secs(mqtt.keepalive_s),
            selection: Selection {
                allow: prefixes("allow", self.allow)?,
                deny: prefixes("deny", self.deny)?,
                publish_unmapped: self.publish_unmapped,
            },
        };
        config
            .publisher()
            .validate_with_settings(mqtt)
            .map_err(|e| anyhow!("[kokonoe] {e}"))?;
        Ok(Some(config))
    }
}

impl KokonoeConfig {
    /// The publisher tuning: window and ack timeout from the file; poll
    /// 200 ms or the ack timeout if shorter.
    pub fn publisher(&self) -> kyubi_mqtt::PublisherConfig {
        kyubi_mqtt::PublisherConfig {
            window: self.window,
            ack_timeout: self.ack_timeout,
            poll: Duration::from_millis(self.mqtt.poll_ms).min(self.ack_timeout),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> anyhow::Result<Option<KokonoeConfig>> {
        toml::from_str::<KokonoeSection>(text)?.validate()
    }

    const ON: &str = "enabled = true\nsparkplug_group = \"gis\"\nsparkplug_edge_node = \"edge-1\"\n[[broker]]\nhost = \"localhost\"\n";

    #[test]
    fn kokonoe_is_off_by_default() {
        assert!(parse("").unwrap().is_none());
        assert!(
            parse("json = true\n[[broker]]\nhost = \"h\"\n")
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn both_faces_default_on_with_the_adr_bounds() {
        let c = parse(ON).unwrap().unwrap();
        assert!(c.json);
        assert_eq!(c.sparkplug.as_ref().unwrap().0.as_str(), "gis");
        assert_eq!(c.brokers[0].port(), 1883);
        assert_eq!(c.window, 32);
        assert_eq!(c.ack_timeout, Duration::from_secs(10));
        assert_eq!(c.failover_after, 3);
        assert_eq!(c.shutdown_timeout, Duration::from_secs(3));
        assert!(!c.selection.publish_unmapped);
    }

    #[test]
    fn faces_are_independent_flags() {
        let json_only = parse("enabled = true\nsparkplug = false\n[[broker]]\nhost = \"h\"\n")
            .unwrap()
            .unwrap();
        assert!(json_only.json && json_only.sparkplug.is_none());
        let spb_only = parse(&format!("json = false\n{ON}")).unwrap().unwrap();
        assert!(!spb_only.json && spb_only.sparkplug.is_some());
        let none =
            parse("enabled = true\njson = false\nsparkplug = false\n[[broker]]\nhost = \"h\"\n");
        assert!(none.is_err());
    }

    #[test]
    fn bad_values_are_refused_when_the_config_loads() {
        for bad in [
            "enabled = true\nsparkplug = false\n",
            &format!("window = 0\n{ON}"),
            &format!("window = 101\n{ON}"),
            &format!("ack_timeout_ms = 1\n{ON}"),
            &format!("failover_after = 0\n{ON}"),
            &format!("shutdown_timeout_ms = 0\n{ON}"),
            &format!("allow = [\"gis/Pbg\"]\n{ON}"),
            &format!("password = \"x\"\n{ON}"),
            "enabled = true\n[[broker]]\nhost = \"h\"\n",
            "enabled = true\nsparkplug = false\n[[broker]]\nhost = \"h\"\ntls = true\n",
            "enabled = true\nsparkplug_group = \"a/b\"\nsparkplug_edge_node = \"e\"\n[[broker]]\nhost = \"h\"\n",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn credentials_are_references_and_registered_providers_need_no_caller_change() {
        let plain = format!(
            "{ON}[credentials]\nusername = \"inline-user\"\npassword = \"inline-private-value\"\n"
        );
        assert!(parse(&plain).is_err());
        let config = parse(&format!(
            "{ON}[credentials]\nusername = \"test:username\"\npassword = \"test:password\"\n"
        ))
        .unwrap()
        .unwrap();
        let references = config.credentials.unwrap();
        let (user, password) = references
            .resolve(
                &crate::credential_tests::provider(),
                std::num::NonZeroUsize::new(128).unwrap(),
            )
            .unwrap();
        assert_eq!(user.expose(), crate::credential_tests::CANARY);
        assert_eq!(password.expose(), crate::credential_tests::CANARY);
        assert!(!format!("{references:?}").contains(crate::credential_tests::CANARY));
        let missing = references
            .resolve(
                &kyubi_security::credentials::Resolver::environment(),
                std::num::NonZeroUsize::new(128).unwrap(),
            )
            .unwrap_err()
            .to_string();
        assert!(missing.contains("test:username"));
        assert!(!missing.contains(crate::credential_tests::CANARY));
    }

    fn path(p: &str) -> PointPath {
        let s: Vec<Isa95Segment> = p
            .split('/')
            .map(|x| Isa95Segment::new(x).unwrap())
            .collect();
        PointPath::mapped(kyubi_core::Isa95Path::new(
            s[0].clone(),
            s[1].clone(),
            s[2].clone(),
            s[3].clone(),
            s[4].clone(),
            s[5].clone(),
        ))
    }

    #[test]
    fn allow_and_deny_match_whole_segments_not_string_prefixes() {
        let sel = Selection {
            allow: vec![PathPrefix::parse("gis/pbg/salts").unwrap()],
            deny: vec![PathPrefix::parse("gis/pbg/salts/u200/tk-201").unwrap()],
            publish_unmapped: false,
        };
        assert!(sel.json(&path("gis/pbg/salts/u100/tk-101/level")));
        assert!(
            !sel.json(&path("gis/pbg/salts-2/u100/tk-101/level")),
            "salts is not a prefix of salts-2 segment-wise"
        );
        assert!(!sel.json(&path("gis/pbg/sal/u100/tk-101/level")));
        assert!(
            !sel.json(&path("gis/pbg/salts/u200/tk-201/level")),
            "deny wins"
        );
        assert!(sel.json(&path("gis/pbg/salts/u200/tk-2010/level")));
        assert!(sel.sparkplug(&path("gis/pbg/salts/u100/tk-101/level")));
        let all = Selection::default();
        assert!(
            all.json(&path("a/b/c/d/e/f")),
            "empty allow: every mapped point"
        );
    }

    #[test]
    fn unmapped_channels_publish_on_json_only_and_only_when_asked() {
        let unmapped = PointPath::unmapped(
            &kyubi_core::DeviceId::new("plc").unwrap(),
            &kyubi_core::ChannelAddress::new("ns=2;s=T").unwrap(),
        )
        .unwrap();
        let off = Selection::default();
        assert!(!off.json(&unmapped) && !off.sparkplug(&unmapped));
        let on = Selection {
            publish_unmapped: true,
            ..Selection::default()
        };
        assert!(on.json(&unmapped));
        assert!(!on.sparkplug(&unmapped), "never on Sparkplug");
    }
}
