//! Installed source using the runtime service descriptor and the shared mapping.
use crate::{
    Transport,
    profile::{Operation, Profile},
    remote::{Remote, Updates},
};
use async_trait::async_trait;
use kyubi_adapter_contract::adapter_source::SourceFailure;
use kyubi_http_common::package::{Open, Source};
use kyubi_plant_source::{Documents, config, disconnected};
use serde::Deserialize;
use std::num::NonZeroUsize;

/// Profile-defined read invocation.
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Poll one unary method.
    Unary,
    /// Pull one message from a persistent server stream.
    ServerStream,
}

/// Connection operations and schema budget.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// Service, methods and protobuf size budgets.
    pub rpc: Profile,
    /// Source invocation style.
    pub mode: Mode,
    /// Maximum returned descriptor files in reflection.
    pub reflection_files: NonZeroUsize,
    /// The point owned by the gateway write driver.
    pub write_address: String,
}

pub(crate) static DOCS: Documents = Documents {
    setup: include_str!("../../../connectors/native-grpc/setup.toml"),
    policy: include_str!("../../../connectors/native-grpc/policy.toml"),
    versions: include_str!("../../../connectors/native-grpc/versions.toml"),
    rating: include_str!("../../../connectors/native-grpc/rating.toml"),
    events: true,
};
/// One installed read-only gRPC session.
pub struct Peer {
    remote: Remote,
    method: Transport,
    request: serde_json::Value,
    stream: Option<Updates>,
}
#[async_trait]
impl Source for Peer {
    type Settings = Settings;
    const CHANGES_ONLY: bool = false;
    fn documents() -> &'static Documents {
        &DOCS
    }
    fn http_settings() -> &'static str {
        include_str!("../../../connectors/native-grpc/http.toml")
    }
    async fn open(open: Open<Settings>) -> Result<Self, SourceFailure> {
        let remote = Remote::open(open.config, open.settings, &open.secrets)
            .await
            .map_err(disconnected)?;
        let settings = open.site.transport;
        let profile = settings.rpc;
        let pool = remote
            .schema(&profile, &open.root, settings.reflection_files)
            .await
            .map_err(config)?;
        let kind = match settings.mode {
            Mode::Unary => Operation::Read,
            Mode::ServerStream => Operation::Subscribe,
        };
        let mut method = remote.bind(&profile, &pool, kind).map_err(config)?;
        let stream = if kind == Operation::Subscribe {
            Some(
                remote
                    .subscribe(&mut method, profile.request.clone())
                    .await
                    .map_err(disconnected)?,
            )
        } else {
            None
        };
        Ok(Self {
            remote,
            method,
            request: profile.request,
            stream,
        })
    }
    async fn next(&mut self) -> Result<Option<Vec<u8>>, SourceFailure> {
        let msg = match &mut self.stream {
            Some(stream) => stream
                .next()
                .await
                .map_err(disconnected)?
                .ok_or(SourceFailure::Disconnected)?,
            None => self
                .remote
                .unary(&mut self.method, self.request.clone())
                .await
                .map_err(disconnected)?,
        };
        Ok(Some(crate::mapping::json(&msg).map_err(disconnected)?))
    }
}
