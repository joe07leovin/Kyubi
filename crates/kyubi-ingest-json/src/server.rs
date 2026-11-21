//! Restricted HTTP/1.1 ingress: one POST per connection, no transfer encoding,
//! no browser/CORS API, no public bind and no independent WAL writer.
use kyubi_business::business::{BusinessError, BusinessIngest, IngestError};
use std::{
    net::SocketAddr,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::Semaphore,
    task::JoinSet,
};
use tokio_util::sync::CancellationToken;

/// Explicit per-service admission policy; credentials never appear in Debug.
pub struct Policy {
    token: kyubi_credentials::SecretValue,
    sources: Vec<(String, String)>,
    limits: kyubi_adapter_contract::configuration::IngressPolicy,
    settings: crate::server_settings::JsonIngressSettings,
}
impl Policy {
    /// A local bearer credential and approved dataset/instance pairs under owned defaults.
    pub fn new(token: String, sources: Vec<(String, String)>) -> Result<Self, &'static str> {
        Self::new_with_settings(token, sources, Default::default())
    }
    /// Capture the validated adapter-owned admission snapshot once.
    pub fn new_with_settings(
        token: String,
        sources: Vec<(String, String)>,
        settings: crate::server_settings::JsonIngressSettings,
    ) -> Result<Self, &'static str> {
        let limit = std::num::NonZeroUsize::new(maximum_token_bytes())
            .ok_or("invalid ingress token representation")?;
        let token = kyubi_credentials::SecretValue::new(token, limit)
            .map_err(|_| "invalid business ingress policy")?;
        Self::new_with_credential(token, sources, settings)
    }
    /// Consume the shared resolver's transient value without a plaintext persistence copy.
    pub fn new_with_credential(
        token: kyubi_credentials::SecretValue,
        sources: Vec<(String, String)>,
        settings: crate::server_settings::JsonIngressSettings,
    ) -> Result<Self, &'static str> {
        if !crate::ingress_protocol::valid_token(token.expose()) {
            return Err("invalid business ingress policy");
        }
        settings.validate_sources(
            sources
                .iter()
                .map(|(scope, instance)| (scope.as_str(), instance.as_str())),
        )?;
        Ok(Self {
            token,
            sources,
            limits: Default::default(),
            settings,
        })
    }
    /// Capture host concurrency and whole-request deadline; credentials remain private.
    pub fn with_limits(
        mut self,
        limits: kyubi_adapter_contract::configuration::IngressPolicy,
    ) -> Self {
        self.limits = limits;
        self
    }
    fn authenticated(&self, header: &str) -> bool {
        let Some(value) = header.strip_prefix("Bearer ") else {
            return false;
        };
        if value.len() != self.token.expose().len() {
            return false;
        }
        value
            .bytes()
            .zip(self.token.expose().bytes())
            .fold(0u8, |diff, (a, b)| diff | (a ^ b))
            == 0
    }
}
/// Existing immutable ingress-v1 token ceiling, shared with reference admission.
pub fn maximum_token_bytes() -> usize {
    crate::ingress_protocol::TOKEN_MAX_BYTES
}
/// Serve under the captured concurrency and whole-request deadline.
/// Submitted requests can outlive a lost HTTP reply in the writer queue; retry
/// with the same identity/content, never invent a replacement source revision.
pub async fn serve(
    listener: TcpListener,
    policy: Policy,
    ingest: Arc<dyn BusinessIngest>,
    stop: CancellationToken,
) -> std::io::Result<()> {
    if !listener.local_addr()?.ip().is_loopback() {
        return Err(std::io::Error::other("business ingress requires loopback"));
    }
    let policy = Arc::new(policy);
    let permits = Arc::new(Semaphore::new(policy.limits.max_in_flight.get()));
    let mut tasks = JoinSet::new();
    loop {
        tokio::select! {
            biased;
            ()=stop.cancelled()=>break,
            Some(_)=tasks.join_next(),if !tasks.is_empty()=>{},
            accepted=listener.accept()=>{
                let (socket,_)=accepted?;
                let Ok(permit)=permits.clone().try_acquire_owned() else {drop(socket);continue;};
                let policy=policy.clone();let ingest=ingest.clone();
                tasks.spawn(async move {let _permit=permit;let _=tokio::time::timeout(Duration::from_millis(policy.limits.request_timeout_ms.get()),handle(socket,&policy,ingest.as_ref())).await;});
            }
        }
    }
    tasks.abort_all();
    while tasks.join_next().await.is_some() {}
    Ok(())
}
/// Bind only a loopback interface; an ephemeral port is supported for tests.
pub async fn bind(address: SocketAddr) -> std::io::Result<TcpListener> {
    if !address.ip().is_loopback() {
        return Err(std::io::Error::other("business ingress requires loopback"));
    }
    TcpListener::bind(address).await
}
async fn reply(socket: &mut TcpStream, status: u16, body: &[u8]) -> std::io::Result<()> {
    let header = format!(
        "HTTP/1.1 {status} Result\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    socket.write_all(header.as_bytes()).await?;
    socket.write_all(body).await?;
    socket.shutdown().await
}
async fn handle(
    mut socket: TcpStream,
    policy: &Policy,
    ingest: &dyn BusinessIngest,
) -> std::io::Result<()> {
    let mut header = Vec::new();
    while !header.ends_with(b"\r\n\r\n") {
        if header.len() >= policy.settings.header_max_bytes as usize {
            return reply(&mut socket, 431, b"{}").await;
        }
        header.push(socket.read_u8().await?);
    }
    let Ok(text) = std::str::from_utf8(&header) else {
        return reply(&mut socket, 400, b"{}").await;
    };
    let mut lines = text.split("\r\n");
    let request_line = format!(
        "POST {} HTTP/1.1",
        crate::ingress_protocol::OBSERVATIONS_PATH
    );
    if lines.next() != Some(request_line.as_str()) {
        return reply(&mut socket, 404, b"{}").await;
    }
    let mut length = None;
    let mut auth = None;
    let mut content_type = false;
    let mut host = false;
    let mut seen = std::collections::HashSet::new();
    for line in lines.filter(|line| !line.is_empty()) {
        let Some((name, value)) = line.split_once(':') else {
            return reply(&mut socket, 400, b"{}").await;
        };
        let name = name.to_ascii_lowercase();
        if ["authorization", "content-length", "content-type", "host"].contains(&name.as_str())
            && !seen.insert(name.clone())
        {
            return reply(&mut socket, 400, b"{}").await;
        }
        let value = value.trim();
        match name.as_str() {
            "authorization" if auth.is_none() => auth = Some(value),
            "content-length" if length.is_none() => {
                if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
                    return reply(&mut socket, 400, b"{}").await;
                }
                length = value.parse::<usize>().ok();
            }
            "content-type" if !content_type => content_type = value == "application/json",
            "host" if !host => host = true,
            "authorization" | "content-length" | "content-type" | "host" | "transfer-encoding"
            | "expect" => return reply(&mut socket, 400, b"{}").await,
            _ => {}
        }
    }
    if !policy.authenticated(auth.unwrap_or_default()) {
        return reply(&mut socket, 401, b"{}").await;
    }
    let Some(length) = length.filter(|n| *n <= policy.settings.body_max_bytes as usize) else {
        return reply(&mut socket, 413, b"{}").await;
    };
    if !host || !content_type {
        return reply(&mut socket, 400, b"{}").await;
    }
    let mut body = vec![0; length];
    socket.read_exact(&mut body).await?;
    let Ok(submission) = crate::decode(&body) else {
        return reply(&mut socket, 422, b"{}").await;
    };
    if !policy.sources.iter().any(|(scope, instance)| {
        scope == submission.identity.scope.as_str()
            && instance == submission.identity.instance.as_str()
    }) {
        return reply(&mut socket, 403, b"{}").await;
    }
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(std::io::Error::other)?;
    let now = i64::try_from(elapsed.as_millis()).map_err(std::io::Error::other)?;
    match ingest
        .ingest(submission.observation(kyubi_core::TimestampMs::new(now)))
        .await
    {
        Ok(receipt) => {
            let body=serde_json::to_vec(&serde_json::json!({"version":1,"durable":true,"identity_digest":receipt.key.identity.to_string(),"content_digest":receipt.key.content.to_string(),"record_ref":{"log":receipt.record.log.to_string(),"seq":receipt.record.seq.get()},"record_hash":receipt.hash.to_string()})).map_err(std::io::Error::other)?;
            reply(
                &mut socket,
                if receipt.duplicate {
                    crate::ingress_protocol::ACCEPTED_DUPLICATE
                } else {
                    crate::ingress_protocol::ACCEPTED_NEW
                },
                &body,
            )
            .await
        }
        Err(IngestError::Admission(BusinessError::RevisionConflict)) => {
            reply(
                &mut socket,
                crate::ingress_protocol::REVISION_CONFLICT,
                b"{}",
            )
            .await
        }
        Err(IngestError::Admission(BusinessError::IndexFull)) => {
            reply(&mut socket, 507, b"{}").await
        }
        Err(IngestError::Admission(_)) => reply(&mut socket, 422, b"{}").await,
        Err(IngestError::Unavailable) => reply(&mut socket, 503, b"{}").await,
    }
}
