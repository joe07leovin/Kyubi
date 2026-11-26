//! Installed WebSocket source and approved write driver, using the shared framing library.
use async_trait::async_trait;
use kyubi_adapter_contract::{
    adapter_source::SourceFailure,
    adapter_write::{WireNotSent, WireOutcome},
};
use kyubi_core::BoxFuture;
use kyubi_http_common::{
    client::Client,
    package::{Open, Source, Writer},
    retry::{Retry, Verdict},
};
use kyubi_plant_source::{Documents, config, disconnected};
use kyubi_websocket_framing::{
    Event, Limits,
    client::{Stream, connect},
    subscription::Session,
};
use serde::Deserialize;
use serde_json::Value;
use std::{
    num::NonZeroU64,
    sync::Arc,
    time::{Duration, Instant},
};
use tungstenite::{Message, WebSocket};

/// Send format bound by the profile.
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    /// Structured JSON.
    Json,
    /// Array of bytes.
    Binary,
}
/// Settings for an authenticated subscription and approved sends.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// Fixed subscription payload.
    pub subscribe: Value,
    /// Frame and message budgets.
    pub limits: Limits,
    /// Time between pings.
    pub heartbeat_ms: NonZeroU64,
    /// Maximum pong delay.
    pub pong_timeout_ms: NonZeroU64,
    /// Time to wake the framing worker.
    pub io_timeout_ms: NonZeroU64,
    /// Upgrade path below the endpoint.
    pub path: Vec<String>,
    /// Point owned by the write gateway.
    pub write_address: String,
    /// Outbound representation.
    pub write_frame: Format,
    /// Wrap opaque binary frames as an array of bytes below this value field.
    pub binary: Option<BinaryFields>,
}
/// An opaque binary message belongs to one configured channel.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BinaryFields {
    /// Channel identity.
    pub point: String,
    /// JSON member holding its identity.
    pub key: String,
    /// JSON member holding its bytes.
    pub value: String,
}
static DOCS: Documents = Documents {
    setup: include_str!("../../../connectors/native-websocket/setup.toml"),
    policy: include_str!("../../../connectors/native-websocket/policy.toml"),
    versions: include_str!("../../../connectors/native-websocket/versions.toml"),
    rating: include_str!("../../../connectors/native-websocket/rating.toml"),
    events: true,
};
async fn socket(client: &Client, s: &Settings) -> Result<WebSocket<Stream>, SourceFailure> {
    let mut retry = Retry::new(&client.settings().retry);
    loop {
        let result = connect(
            |headers| async {
                client
                    .upgrade(s.path.clone(), headers)
                    .await
                    .map_err(|error| match error {
                        kyubi_http_common::Error::Connect => {
                            kyubi_websocket_framing::Error::Connect
                        }
                        _ => kyubi_websocket_framing::Error::Invalid("upgrade failed"),
                    })
            },
            None,
            &s.limits,
            Duration::from_millis(s.io_timeout_ms.get()),
        )
        .await;
        match result {
            Ok(socket) => return Ok(socket),
            Err(kyubi_websocket_framing::Error::Connect) => {
                match retry.after_error(&kyubi_http_common::Error::Connect) {
                    Verdict::After(wait) => tokio::time::sleep(wait).await,
                    Verdict::Done => return Err(SourceFailure::Unreachable),
                }
            }
            Err(kyubi_websocket_framing::Error::Upgrade(401 | 403)) => {
                return Err(SourceFailure::Authentication);
            }
            Err(_) => return Err(SourceFailure::Disconnected),
        }
    }
}
/// A subscription whose socket is recreated after a reported loss.
pub struct Peer {
    client: Client,
    settings: Arc<Settings>,
    session: Option<Session<Stream>>,
}
impl Peer {
    async fn reconnect(&mut self) -> Result<(), SourceFailure> {
        let wire = socket(&self.client, &self.settings).await?;
        let s = self.settings.clone();
        self.session = Some(
            tokio::task::spawn_blocking(move || {
                Session::subscribe(
                    wire,
                    &s.subscribe,
                    &s.limits,
                    Duration::from_millis(s.heartbeat_ms.get()),
                    Duration::from_millis(s.pong_timeout_ms.get()),
                    Instant::now(),
                )
            })
            .await
            .map_err(disconnected)?
            .map_err(disconnected)?,
        );
        Ok(())
    }
}
#[async_trait]
impl Source for Peer {
    type Settings = Settings;
    const CHANGES_ONLY: bool = true;
    fn documents() -> &'static Documents {
        &DOCS
    }
    fn http_settings() -> &'static str {
        include_str!("../../../connectors/native-websocket/http.toml")
    }
    async fn open(open: Open<Settings>) -> Result<Self, SourceFailure> {
        let client = open.client().map_err(config)?;
        let mut peer = Self {
            client,
            settings: Arc::new(open.site.transport),
            session: None,
        };
        peer.reconnect().await?;
        Ok(peer)
    }
    async fn next(&mut self) -> Result<Option<Vec<u8>>, SourceFailure> {
        if self.session.is_none() {
            self.reconnect().await?;
        }
        let mut session = self.session.take().ok_or(SourceFailure::Disconnected)?;
        let (session, event) = tokio::task::spawn_blocking(move || {
            let event = session.poll();
            (session, event)
        })
        .await
        .map_err(disconnected)?;
        let event = event.map_err(disconnected)?;
        self.session = Some(session);
        match event {
            Some(Event::Json(value)) => serde_json::to_vec(&value).map(Some).map_err(disconnected),
            Some(Event::Binary(bytes)) => match &self.settings.binary {
                None => Ok(Some(bytes)),
                Some(fields) => serde_json::to_vec(
                    &serde_json::json!({(&fields.key):fields.point,(&fields.value):bytes}),
                )
                .map(Some)
                .map_err(disconnected),
            },
            _ => Ok(None),
        }
    }
}
/// Write-only connection. No application send is retried.
pub struct SendDriver {
    socket: Option<WebSocket<Stream>>,
    settings: Arc<Settings>,
}
#[async_trait]
impl Writer for SendDriver {
    type Reader = Peer;
    fn setup() -> &'static str {
        include_str!("../../../connectors/native-websocket/write-setup.toml")
    }
    async fn open(open: Open<Settings>, address: &str) -> Result<(Self, String), String> {
        let client = open.client().map_err(|e| e.to_string())?;
        let s = open.site.transport;
        if s.write_address != address {
            return Err("profile does not own this target".into());
        }
        let wire = socket(&client, &s).await.map_err(|_| "connection failed")?;
        Ok((
            Self {
                socket: Some(wire),
                settings: Arc::new(s),
            },
            String::new(),
        ))
    }
}
impl kyubi_write_process::parameters::ParameterWriter for SendDriver {
    fn attempt<'a>(
        &'a mut self,
        params: &'a [u8],
        timeout: Duration,
    ) -> BoxFuture<'a, WireOutcome> {
        Box::pin(async move {
            let msg = match self.settings.write_frame {
                Format::Json => serde_json::from_slice::<Value>(params)
                    .ok()
                    .and_then(|v| serde_json::to_string(&v).ok())
                    .map(Message::text),
                Format::Binary => serde_json::from_slice::<Vec<u8>>(params)
                    .ok()
                    .map(Message::binary),
            };
            let Some(msg) = msg else {
                return WireOutcome::NotSent(WireNotSent::InvalidValue);
            };
            if msg.len() > self.settings.limits.frame_bytes {
                return WireOutcome::NotSent(WireNotSent::InvalidValue);
            }
            let Some(mut wire) = self.socket.take() else {
                return WireOutcome::NotSent(WireNotSent::NotConnected);
            };
            let limits = self.settings.limits.clone();
            let started = std::time::Instant::now();
            let send = tokio::task::spawn_blocking(move || {
                if started.elapsed() >= timeout {
                    return None;
                }
                let result = kyubi_websocket_framing::send(&mut wire, msg, &limits);
                Some((wire, result))
            });
            if let Ok(Ok(Some((wire, Ok(()))))) = tokio::time::timeout(timeout, send).await {
                self.socket = Some(wire);
            }
            // RFC 6455 has no application delivery acknowledgment; the gateway uses readback.
            WireOutcome::Uncertain
        })
    }
}
