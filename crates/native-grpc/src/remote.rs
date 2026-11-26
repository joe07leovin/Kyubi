//! Open the gRPC channel and authorize each RPC through the shared HTTP policy.
use crate::{
    Error, Result, Transport,
    profile::{Operation, Profile},
};
use kyubi_http_common::{
    client::{Client, ClientConfig, Prepared, Trust},
    retry::MonotonicClock,
    secret::Secrets,
    settings::HttpSettings,
};
use prost_reflect::{DescriptorPool, DynamicMessage};
use serde_json::Value;
use std::{path::Path, sync::Arc, time::Duration};
use tonic::{
    Request,
    metadata::MetadataMap,
    transport::{Certificate, Channel, ClientTlsConfig, Endpoint, Identity},
};

/// One fixed-origin connection. TLS identities, rate and token expiry follow connection data.
pub struct Remote {
    http: Client,
    channel: Channel,
}
impl Remote {
    /// Validate and connect to the same origin used for resolving authentication.
    pub async fn open(
        config: ClientConfig,
        settings: HttpSettings,
        secrets: &Secrets,
    ) -> Result<Self> {
        let http = Client::new(
            config.clone(),
            settings.clone(),
            secrets,
            Arc::new(MonotonicClock::default()),
        )?;
        let mut endpoint = Endpoint::from_shared(http.base().origin().ascii_serialization())
            .map_err(|_| Error::Invalid("invalid gRPC endpoint"))?
            .connect_timeout(Duration::from_millis(
                settings.limits.connect_timeout_ms.get(),
            ))
            .timeout(Duration::from_millis(settings.limits.timeout_ms.get()));
        if http.base().scheme() == "https" {
            let mut tls = match config.trust {
                Trust::System => ClientTlsConfig::new().with_native_roots(),
                Trust::Pem(pem) => {
                    ClientTlsConfig::new().ca_certificate(Certificate::from_pem(pem))
                }
            };
            if let Some(mtls) = config.mtls {
                let (cert, key) = mtls.material(secrets)?;
                tls = tls.identity(Identity::from_pem(cert.expose(), key.expose()));
            }
            endpoint = endpoint.tls_config(tls)?;
        }
        Ok(Self {
            http,
            channel: endpoint.connect().await?,
        })
    }

    /// Compile the profile's schema or use an authenticated v1 reflection call.
    pub async fn schema(
        &self,
        profile: &Profile,
        root: &Path,
        reflection_files: std::num::NonZeroUsize,
    ) -> Result<DescriptorPool> {
        if let Some(pool) = profile.local_schema(root)? {
            return Ok(pool);
        }
        let admission = self
            .http
            .prepare(vec![
                "grpc.reflection.v1.ServerReflection".into(),
                "ServerReflectionInfo".into(),
            ])
            .await?;
        let mut request = Request::new(profile.service.clone());
        *request.metadata_mut() = MetadataMap::from_headers(admission.headers.clone());
        crate::reflection::at(
            self.channel.clone(),
            request,
            profile.incoming_bytes,
            reflection_files,
            Duration::from_millis(profile.timeout_ms.get()),
            route(&admission)?,
        )
        .await
    }

    /// Bind an operation to this remote's schema and method.
    pub fn bind(
        &self,
        profile: &Profile,
        pool: &DescriptorPool,
        kind: Operation,
    ) -> Result<Transport> {
        profile.bind(pool, self.channel.clone(), kind)
    }

    async fn request(
        &self,
        transport: &mut Transport,
        value: Value,
    ) -> Result<(Prepared, Request<Value>)> {
        let admission = self
            .http
            .prepare(vec![
                transport.method.parent_service().full_name().to_owned(),
                transport.method.name().to_owned(),
            ])
            .await?;
        let mut request = Request::new(value);
        *request.metadata_mut() = MetadataMap::from_headers(admission.headers.clone());
        transport.path = route(&admission)?;
        Ok((admission, request))
    }

    /// Perform exactly one bounded unary operation.
    pub async fn unary(&self, transport: &mut Transport, value: Value) -> Result<DynamicMessage> {
        let (_admission, request) = self.request(transport, value).await?;
        transport.unary(request).await
    }

    /// Start a bounded server stream and retain the capacity slot until the stream ends.
    pub async fn subscribe(&self, transport: &mut Transport, value: Value) -> Result<Updates> {
        let (admission, request) = self.request(transport, value).await?;
        Ok(Updates {
            inner: transport.subscribe(request).await?,
            _admission: admission,
        })
    }
}
fn route(prepared: &Prepared) -> Result<tonic::codegen::http::uri::PathAndQuery> {
    let url = &prepared.url;
    let text = match url.query() {
        None => url.path().to_owned(),
        Some(query) => format!("{}?{}", url.path(), query),
    };
    Ok(text.parse()?)
}

/// A stream holding its admission slot.
pub struct Updates {
    inner: tonic::Streaming<DynamicMessage>,
    _admission: Prepared,
}
impl Updates {
    /// Pull one message, applying downstream backpressure.
    pub async fn next(&mut self) -> Result<Option<DynamicMessage>> {
        Ok(self.inner.message().await?)
    }
}
