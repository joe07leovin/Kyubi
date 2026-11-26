//! The gateway's single-attempt write port. Readback stays on the independent source.
use crate::{
    Error, Result, Transport,
    profile::{Operation, Profile},
};
use kyubi_adapter_contract::adapter_write::{WireNotSent, WireOutcome};
use kyubi_core::{BoxFuture, SourceChannel};
use kyubi_write_process::parameters::{Bound, ParameterWriter};
use prost_reflect::DescriptorPool;
use tonic::{Request, metadata::MetadataMap, transport::Channel};

/// A unary write bound to the gateway's exact target and a profile-approved method.
pub struct Driver {
    transport: Transport,
    metadata: MetadataMap,
    remote: Option<crate::remote::Remote>,
    parameter_bytes: usize,
}

impl Driver {
    /// Construct from the channel and metadata furnished by shared authentication.
    pub fn open(
        target: SourceChannel,
        profile: &Profile,
        pool: &DescriptorPool,
        channel: Channel,
        metadata: MetadataMap,
    ) -> Result<Bound<Self>> {
        Ok(Bound::new(
            target,
            Self {
                transport: profile.bind(pool, channel, Operation::Write)?,
                metadata,
                remote: None,
                parameter_bytes: profile.outgoing_bytes.get(),
            },
        ))
    }
}

impl ParameterWriter for Driver {
    fn attempt<'a>(
        &'a mut self,
        parameters: &'a [u8],
        timeout: std::time::Duration,
    ) -> BoxFuture<'a, WireOutcome> {
        Box::pin(async move {
            if parameters.len() > self.parameter_bytes {
                return WireOutcome::NotSent(WireNotSent::InvalidValue);
            }
            let Ok(parameters) = serde_json::from_slice(parameters) else {
                return WireOutcome::NotSent(WireNotSent::InvalidValue);
            };
            let mut input = Request::new(parameters);
            *input.metadata_mut() = self.metadata.clone();
            let attempt = async {
                match &self.remote {
                    Some(remote) => remote.unary(&mut self.transport, input.into_inner()).await,
                    None => self.transport.unary(input).await,
                }
            };
            match tokio::time::timeout(timeout, attempt).await {
                Ok(Ok(_)) => WireOutcome::Accepted(tonic::Code::Ok as u32),
                Ok(Err(Error::Json(_))) => WireOutcome::NotSent(WireNotSent::InvalidValue),
                Ok(Err(Error::Rpc(
                    code @ (tonic::Code::PermissionDenied | tonic::Code::Unauthenticated),
                ))) => WireOutcome::Rejected(code as u32),
                _ => WireOutcome::Uncertain,
            }
        })
    }
}

#[async_trait::async_trait]
impl kyubi_http_common::package::Writer for Driver {
    type Reader = crate::source::Peer;
    fn setup() -> &'static str {
        include_str!("../../../connectors/native-grpc/write-setup.toml")
    }
    async fn open(
        open: kyubi_http_common::package::Open<crate::source::Settings>,
        address: &str,
    ) -> std::result::Result<(Self, String), String> {
        let s = open.site.transport;
        if s.write_address != address {
            return Err("profile does not own the target".into());
        }
        let remote = crate::remote::Remote::open(open.config, open.settings, &open.secrets)
            .await
            .map_err(|e| e.to_string())?;
        let pool = remote
            .schema(&s.rpc, &open.root, s.reflection_files)
            .await
            .map_err(|e| e.to_string())?;
        let digest = kyubi_clr::digest(&pool.encode_to_vec()).to_string();
        let transport = remote
            .bind(&s.rpc, &pool, Operation::Write)
            .map_err(|e| e.to_string())?;
        Ok((
            Self {
                transport,
                remote: Some(remote),
                metadata: MetadataMap::new(),
                parameter_bytes: s.rpc.outgoing_bytes.get(),
            },
            digest,
        ))
    }
}
