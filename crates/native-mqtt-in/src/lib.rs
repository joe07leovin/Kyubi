//! Read-only MQTT 3.1.1 subscribe-in package. One channel is one exact topic;
//! every message is kept with its exact bytes. Subscriptions are QoS 0, so
//! nothing is ever acknowledged to the broker; a lost connection is loss.
//! Admitted batches are journaled until a matching durable sealing receipt.
use kyubi_core::{
    QualityClass,
    adapter::{AdapterManifest, PackageFile, ReadCapability},
    adapter_capabilities::DiscoveredChannel,
    adapter_source::{SourceFailure, WireChannel, WireEvent, WireProtocol, WireSample},
    adapter_versions::Compatibility,
    connection_setup::{SetupAdapter, SetupDraft},
    credentials::CredentialDeclaration,
};
use kyubi_mqtt_subscribe::{
    publisher::Message,
    source::{Decoder, Policy, Protocol},
    valid_filter, valid_topic,
};
use rumqttc::Publish;
use std::collections::{BTreeMap, VecDeque};

/// Installed implementation identity.
pub const ID: &str = "native-mqtt-in";
/// Encodings a topic may declare; anything else is refused at review.
pub const ENCODINGS: [&str; 3] = ["bytes", "utf8", "json"];
/// Protocol-native status for a retained message replayed by the broker.
pub const RETAINED: u32 = 1;

/// Package budgets.
pub fn policy() -> Result<Policy, String> {
    kyubi_source_process::data::toml(
        "policy.toml",
        include_str!("../../../connectors/native-mqtt-in/policy.toml"),
    )
    .map_err(|e| e.to_string())
}
/// Far-side declarations.
pub fn compatibility() -> Result<Compatibility, String> {
    kyubi_source_process::data::toml(
        "versions.toml",
        include_str!("../../../connectors/native-mqtt-in/versions.toml"),
    )
    .map_err(|e| e.to_string())
}
/// Setup declaration.
pub fn declaration() -> Result<SetupAdapter, String> {
    kyubi_source_process::data::toml(
        "setup.toml",
        include_str!("../../../connectors/native-mqtt-in/setup.toml"),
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
        include_str!("../../../connectors/native-mqtt-in/credentials.toml"),
    )
    .map(|file| file.credentials)
    .map_err(|e| e.to_string())
}
/// One topic channel in this package's namespace.
pub fn channel(topic: &str, encoding: &str) -> Result<WireChannel, String> {
    Ok(WireChannel {
        settings: Default::default(),
        protocol: WireProtocol {
            namespace: policy()?.namespace,
        },
        address: topic.into(),
        encoding: encoding.into(),
    })
}

/// The protocol description handed to the shared session.
pub struct Mqtt {
    policy: Policy,
    replay: kyubi_mqtt_subscribe::journal::ReplayPolicy,
    declaration: SetupAdapter,
    credentials: Vec<CredentialDeclaration>,
    compatibility: Compatibility,
}
impl Mqtt {
    /// Load every declaration once.
    pub fn load() -> Result<Self, String> {
        Ok(Self {
            policy: policy()?,
            replay: kyubi_source_process::data::toml(
                "replay.toml",
                include_str!("../../../connectors/native-mqtt-in/replay.toml"),
            )?,
            declaration: declaration()?,
            credentials: credentials()?,
            compatibility: compatibility()?,
        })
    }
}

fn fits(encoding: &str, payload: &[u8]) -> bool {
    match encoding {
        "utf8" => std::str::from_utf8(payload).is_ok(),
        "json" => serde_json::from_slice::<serde::de::IgnoredAny>(payload).is_ok(),
        _ => true,
    }
}

struct Topics {
    selected: BTreeMap<String, WireChannel>,
}
impl Decoder for Topics {
    fn accept(&mut self, publish: Publish, out: &mut VecDeque<WireEvent>) {
        // Subscriptions are exact topics, so a message names one selected channel.
        let Some(selected) = self.selected.get(&publish.topic) else {
            return;
        };
        let mut observed = selected.clone();
        if !fits(&selected.encoding, &publish.payload) {
            // Keep the exact bytes with their real representation; never coerce.
            observed.encoding = "bytes".into();
        }
        out.push_back(WireEvent::Reading {
            selected: selected.clone(),
            sample: WireSample {
                channel: observed,
                payload: publish.payload.to_vec(),
                // MQTT 3.1.1 carries no message time.
                source_time_ms: None,
                quality: Some(QualityClass::Good.code()),
                status: publish.retain.then_some(RETAINED),
            },
        });
    }
}

impl Protocol for Mqtt {
    fn replay_policy(&self) -> Option<&kyubi_mqtt_subscribe::journal::ReplayPolicy> {
        Some(&self.replay)
    }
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
        capabilities()
    }
    fn compatibility(&self) -> Compatibility {
        self.compatibility.clone()
    }
    fn filters(
        &self,
        _: &SetupDraft,
        channels: &[WireChannel],
    ) -> Result<Vec<String>, SourceFailure> {
        if channels.is_empty() {
            return Err(SourceFailure::Configuration);
        }
        channels
            .iter()
            .map(|channel| {
                if channel.protocol.namespace != self.policy.namespace
                    || !channel.settings.is_empty()
                    || !ENCODINGS.contains(&channel.encoding.as_str())
                    || !valid_topic(&channel.address)
                    || channel.address.contains(['+', '#'])
                {
                    return Err(SourceFailure::Configuration);
                }
                Ok(channel.address.clone())
            })
            .collect()
    }
    fn decoder(&self, _: &SetupDraft, channels: &[WireChannel]) -> Box<dyn Decoder> {
        Box::new(Topics {
            selected: channels
                .iter()
                .map(|channel| (channel.address.clone(), channel.clone()))
                .collect(),
        })
    }
    fn browse_filter(&self, settings: &SetupDraft) -> Result<String, SourceFailure> {
        settings
            .values
            .get("browse_filter")
            .filter(|filter| valid_filter(filter))
            .cloned()
            .ok_or(SourceFailure::Configuration)
    }
    fn discover(&self, _: &SetupDraft, publish: &Publish) -> Vec<DiscoveredChannel> {
        let encoding = if std::str::from_utf8(&publish.payload).is_ok() {
            "utf8"
        } else {
            "bytes"
        };
        let mut path: Vec<String> = publish.topic.split('/').map(Into::into).collect();
        let name = path.pop().unwrap_or_default();
        vec![DiscoveredChannel {
            channel: WireChannel {
                settings: Default::default(),
                protocol: WireProtocol {
                    namespace: self.policy.namespace.clone(),
                },
                address: publish.topic.clone(),
                encoding: encoding.into(),
            },
            name,
            display_name: publish.topic.clone(),
            path,
            properties: Default::default(),
            hints: Default::default(),
        }]
    }
}

fn capabilities() -> Vec<ReadCapability> {
    vec![
        ReadCapability::Read,
        ReadCapability::SealedThrough,
        ReadCapability::Subscribe,
        ReadCapability::Browse,
        ReadCapability::Setup,
    ]
}

/// Standard manifest for the exact built artifact.
pub fn manifest(path: String, sha256: String, bytes: u64) -> Result<AdapterManifest, String> {
    kyubi_mqtt_subscribe::source::manifest(
        &Mqtt::load()?,
        PackageFile {
            path,
            sha256,
            bytes,
        },
        env!("CARGO_PKG_VERSION"),
        kyubi_source_process::data::toml(
            "rating.toml",
            include_str!("../../../connectors/native-mqtt-in/rating.toml"),
        )
        .map_err(|e| e.to_string())?,
    )
}

/// Fixture topics published by the simulator and used by the tests and smoke run.
pub const FIXTURE_TOPICS: [&str; 2] = ["plant/line1/temperature", "plant/line1/count"];

/// Fixture messages: a decimal counter on each topic, as text.
pub fn fixture() -> impl FnMut(bool) -> Vec<Message> + Send + 'static {
    let mut counter = 0_u64;
    move |_| {
        counter = counter.wrapping_add(1);
        FIXTURE_TOPICS
            .iter()
            .map(|topic| Message {
                topic: (*topic).into(),
                payload: counter.to_string().into_bytes(),
                retain: false,
            })
            .collect()
    }
}

/// Package entry point: simulator, fixture publisher, or the host session.
pub async fn run(args: &[String]) -> Result<(), String> {
    kyubi_mqtt_subscribe::source::run(Mqtt::load()?, args, fixture(), None).await
}
