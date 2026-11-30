//! The installed command-intake package: its manifest, its settings table and
//! the transport the gateway pipe serves.
use crate::{CommandMqtt, ResultSender, Session, TopicLayout};
use kyubi_adapter_contract::adapter::{AdapterManifest, PackageFile, ResourceKind};
use kyubi_adapter_contract::adapter_write::{
    Declaration, Delivery, INTAKE_CONTRACT, IntakeOpen, IntakeReply,
};
use kyubi_adapter_contract::connection_setup::SetupAdapter;
use kyubi_core::BoxFuture;
use kyubi_write_process::package::{IntakeTransport, ResultPublisher};
use std::num::{NonZeroU64, NonZeroUsize};
use std::sync::Arc;
use std::time::Duration;

const POLICY: &str = include_str!("../../../connectors/kyubi-command-mqtt/policy.toml");
const SETUP: &str = include_str!("../../../connectors/kyubi-command-mqtt/setup.toml");

/// Package-owned bounds.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    /// Worker threads.
    pub runtime_threads: NonZeroUsize,
    /// Pipe frame bound.
    pub frame_bytes: NonZeroUsize,
    /// Open wait.
    pub open_ms: NonZeroU64,
    /// Broker session defaults.
    #[serde(flatten)]
    pub session: Session,
    /// Wait after the broker fails before polling again, ms.
    pub reconnect_ms: NonZeroU64,
    /// Longest wait to queue one result, ms.
    pub publish_timeout_ms: NonZeroU64,
}

/// The package policy.
///
/// # Errors
/// The shipped policy file is invalid.
pub fn policy() -> Result<Policy, String> {
    toml::from_str(POLICY).map_err(|error| error.to_string())
}

/// The installation manifest for exact artifact bytes.
///
/// # Errors
/// The shipped declarations are invalid or the inventory is not.
pub fn manifest(path: String, sha256: String, bytes: u64) -> Result<AdapterManifest, String> {
    let policy = policy()?;
    let setup: SetupAdapter = toml::from_str(SETUP).map_err(|error| error.to_string())?;
    let mut manifest = AdapterManifest::native(
        setup,
        PackageFile {
            path,
            sha256,
            bytes,
        },
        env!("CARGO_PKG_VERSION"),
        INTAKE_CONTRACT,
        ResourceKind::Intake,
    )
    .map_err(|error| error.to_string())?;
    manifest.protocols = vec!["mqtt".into()];
    manifest.command = Some(Declaration {
        adapter: None,
        frame_bytes: policy.frame_bytes,
        open_ms: policy.open_ms,
        fencing: false,
    });
    Ok(manifest)
}

/// The gateway's `[intake.settings]` table, as this package reads it.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    broker_host: String,
    broker_port: u16,
    #[serde(default)]
    topics: Option<TopicLayout>,
    #[serde(default)]
    reconnect_ms: Option<NonZeroU64>,
}

/// The broker transport behind the pipe.
pub struct Transport {
    mqtt: CommandMqtt,
    layout: TopicLayout,
    edge: String,
    reconnect: Duration,
    publish_timeout: Duration,
}

/// Connect from the open frame (the broker is local only; nothing is awaited
/// here, the first poll connects).
///
/// # Errors
/// Invalid settings or topics, a non-local broker, or an unusable identity.
pub async fn open(open: IntakeOpen) -> Result<Transport, String> {
    let policy = policy()?;
    let settings: Settings =
        toml::from_str(&open.settings).map_err(|_| "intake settings are invalid")?;
    let layout = settings.topics.unwrap_or_default();
    layout.validate()?;
    if settings.broker_port == 0 {
        return Err("local demo broker required".into());
    }
    let mqtt = CommandMqtt::local(
        &settings.broker_host,
        settings.broker_port,
        &open.client,
        &open.username,
        &open.password,
        &open.edge,
        &policy.session,
    )
    .await
    .map_err(|_| "local demo broker required")?
    .with_topics(layout.clone(), &open.edge)
    .map_err(|_| "invalid command topics")?;
    Ok(Transport {
        mqtt,
        layout,
        edge: open.edge,
        reconnect: Duration::from_millis(
            settings.reconnect_ms.unwrap_or(policy.reconnect_ms).get(),
        ),
        publish_timeout: Duration::from_millis(policy.publish_timeout_ms.get()),
    })
}

struct Publisher {
    sender: ResultSender,
    edge: String,
    wait: Duration,
}
impl ResultPublisher for Publisher {
    fn publish(&self, actor: String, body: String) -> BoxFuture<'static, ()> {
        let sender = self.sender.clone();
        let edge = self.edge.clone();
        let wait = self.wait;
        Box::pin(async move {
            if !matches!(
                tokio::time::timeout(wait, sender.send(&edge, &actor, body.into_bytes())).await,
                Ok(Ok(()))
            ) {
                eprintln!("result publication unavailable; retry the same id for durable state");
            }
        })
    }
}

impl IntakeTransport for Transport {
    fn next(&mut self) -> BoxFuture<'_, IntakeReply> {
        Box::pin(async move {
            loop {
                match self.mqtt.next().await {
                    Ok(Some(delivery)) => {
                        return match self.layout.request_parts(&delivery.topic, &self.edge) {
                            Some((actor, action)) => IntakeReply::Delivery(Delivery {
                                actor: actor.to_owned(),
                                action: action.to_owned(),
                                retained: delivery.retained,
                                payload: delivery.payload,
                                // A broker principal never approves: this intake carries no
                                // signature, so it can only ask (hole 63).
                                assertion: None,
                            }),
                            None => IntakeReply::Foreign,
                        };
                    }
                    Ok(None) => {}
                    Err(_) => {
                        tokio::time::sleep(self.reconnect).await;
                        return IntakeReply::Down;
                    }
                }
            }
        })
    }
    fn publisher(&self) -> Arc<dyn ResultPublisher> {
        Arc::new(Publisher {
            sender: self.mqtt.sender(),
            edge: self.edge.clone(),
            wait: self.publish_timeout,
        })
    }
}
