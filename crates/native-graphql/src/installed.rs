//! Installed GraphQL query, subscription and approved mutation packages.
use crate::{
    Subscription,
    http::{HttpOperation, PageProfile, Walk},
    socket::{Connection, Timing, Update},
};
use async_trait::async_trait;
use kyubi_adapter_contract::{
    adapter_source::SourceFailure,
    adapter_write::{WireNotSent, WireOutcome},
};
use kyubi_core::BoxFuture;
use kyubi_http_common::{
    client::Client,
    package::{Open, Source, Writer},
};
use kyubi_plant_source::{Documents, config, disconnected};
use kyubi_websocket_framing::{
    Limits,
    client::{Stream, connect},
};
use serde::Deserialize;
use serde_json::{Map, Value};
use std::{num::NonZeroU64, time::Duration};
static DOCS: Documents = Documents {
    setup: include_str!("../../../connectors/native-graphql/setup.toml"),
    policy: include_str!("../../../connectors/native-graphql/policy.toml"),
    versions: include_str!("../../../connectors/native-graphql/versions.toml"),
    rating: include_str!("../../../connectors/native-graphql/rating.toml"),
    events: true,
};
/// Source transport selected by the profile.
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// HTTP query.
    Query,
    /// WebSocket subscription.
    Subscription,
}
/// An acknowledged WebSocket operation with data-defined budgets.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Socket {
    id: String,
    limits: Limits,
    heartbeat_ms: NonZeroU64,
    pong_timeout_ms: NonZeroU64,
    ack_timeout_ms: NonZeroU64,
    io_timeout_ms: NonZeroU64,
}
/// Data driving a GraphQL connection.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    mode: Mode,
    query: Option<HttpOperation>,
    subscription: Option<HttpOperation>,
    mutation: Option<HttpOperation>,
    inputs: Map<String, Value>,
    page: Option<PageProfile>,
    socket: Option<Socket>,
    write_address: Option<String>,
}
/// One query traversal or subscription generation.
pub struct Peer {
    client: Client,
    settings: Settings,
    walk: Option<Walk>,
    connection: Option<Connection<Stream>>,
}
impl Peer {
    async fn connect(&mut self) -> Result<(), SourceFailure> {
        let op = self
            .settings
            .subscription
            .as_ref()
            .ok_or(SourceFailure::Configuration)?;
        let s = self
            .settings
            .socket
            .as_ref()
            .ok_or(SourceFailure::Configuration)?;
        let start = Subscription::start(
            s.id.clone(),
            &op.operation,
            op.variables(&self.settings.inputs).map_err(config)?,
            Map::new(),
        )
        .map_err(config)?;
        let wire = connect(
            |headers| async {
                self.client
                    .upgrade(op.path.clone(), headers)
                    .await
                    .map_err(|_| kyubi_websocket_framing::Error::Invalid("upgrade failed"))
            },
            Some("graphql-transport-ws"),
            &s.limits,
            Duration::from_millis(s.io_timeout_ms.get()),
        )
        .await
        .map_err(disconnected)?;
        let limits = s.limits.clone();
        let timing = Timing {
            heartbeat: Duration::from_millis(s.heartbeat_ms.get()),
            pong_timeout: Duration::from_millis(s.pong_timeout_ms.get()),
            ack_timeout: Duration::from_millis(s.ack_timeout_ms.get()),
        };
        self.connection = Some(
            tokio::task::spawn_blocking(move || {
                Connection::from_wire(wire, start, &limits, &timing)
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
    const CHANGES_ONLY: bool = false;
    fn documents() -> &'static Documents {
        &DOCS
    }
    fn http_settings() -> &'static str {
        include_str!("../../../connectors/native-graphql/http.toml")
    }
    async fn open(open: Open<Settings>) -> Result<Self, SourceFailure> {
        let client = open.client().map_err(config)?;
        let mut peer = Self {
            client,
            settings: open.site.transport,
            walk: None,
            connection: None,
        };
        if matches!(peer.settings.mode, Mode::Subscription) {
            peer.connect().await?;
        }
        Ok(peer)
    }
    async fn next(&mut self) -> Result<Option<Vec<u8>>, SourceFailure> {
        let data = match self.settings.mode {
            Mode::Query => {
                let op = self
                    .settings
                    .query
                    .as_ref()
                    .ok_or(SourceFailure::Configuration)?;
                let page = self
                    .settings
                    .page
                    .as_ref()
                    .ok_or(SourceFailure::Configuration)?;
                if self.walk.is_none() {
                    self.walk = Some(Walk::new(&self.client, op, page).map_err(config)?);
                }
                let value = self
                    .walk
                    .as_mut()
                    .ok_or(SourceFailure::Configuration)?
                    .next(&self.client, op, page, &self.settings.inputs)
                    .await
                    .map_err(disconnected)?;
                if value.is_none() {
                    self.walk = None;
                }
                value
            }
            Mode::Subscription => {
                if self.connection.is_none() {
                    self.connect().await?;
                }
                let mut conn = self.connection.take().ok_or(SourceFailure::Disconnected)?;
                let (conn, update) = tokio::task::spawn_blocking(move || {
                    let update = conn.poll();
                    (conn, update)
                })
                .await
                .map_err(disconnected)?;
                let update = update.map_err(disconnected)?;
                if matches!(update, Update::Complete) {
                    return Err(SourceFailure::Disconnected);
                }
                self.connection = Some(conn);
                match update {
                    Update::Data(data) => Some(data),
                    _ => None,
                }
            }
        };
        data.map(|v| serde_json::to_vec(&v).map_err(disconnected))
            .transpose()
    }
}
/// One gateway-approved HTTP mutation, with separate readback.
pub struct Mutation {
    op: HttpOperation,
    client: Client,
}
#[async_trait]
impl Writer for Mutation {
    type Reader = Peer;
    fn setup() -> &'static str {
        include_str!("../../../connectors/native-graphql/write-setup.toml")
    }
    async fn open(open: Open<Settings>, address: &str) -> Result<(Self, String), String> {
        let client = open.client().map_err(|e| e.to_string())?;
        let s = open.site.transport;
        if s.write_address.as_deref() != Some(address) {
            return Err("profile does not own the target".into());
        }
        let op = s.mutation.ok_or("missing mutation")?;
        Ok((Self { op, client }, String::new()))
    }
}
impl kyubi_write_process::parameters::ParameterWriter for Mutation {
    fn attempt<'a>(
        &'a mut self,
        params: &'a [u8],
        timeout: Duration,
    ) -> BoxFuture<'a, WireOutcome> {
        Box::pin(async move {
            let Ok(inputs) = serde_json::from_slice(params) else {
                return WireOutcome::NotSent(WireNotSent::InvalidValue);
            };
            match tokio::time::timeout(timeout, self.op.mutation(&self.client, &inputs)).await {
                Ok(Ok((status, _))) => WireOutcome::Accepted(u32::from(status)),
                Ok(Err(crate::Error::Http(kyubi_http_common::Error::Status(
                    code @ (401 | 403),
                )))) => WireOutcome::Rejected(u32::from(code)),
                Ok(Err(crate::Error::Http(kyubi_http_common::Error::Connect))) => {
                    WireOutcome::NotSent(WireNotSent::NotConnected)
                }
                _ => WireOutcome::Uncertain,
            }
        })
    }
}
