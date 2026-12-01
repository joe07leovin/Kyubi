//! Copy this package; replace loopback delivery and its controlled simulator.
//! Keep the standard server, manifest policy, destination confirmations and suite.
use async_trait::async_trait;
use futures_util::{SinkExt, StreamExt};
use kyubi_adapter_contract::{
    adapter::*, adapter_sink::*, adapter_versions::*, connection_setup::*,
};
use kyubi_core::{Envelope, LogId, SeqId};
use kyubi_credentials::CredentialValues;
use kyubi_sink_process::{Error, server::Backend};
use std::{
    io::Write,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::{
    net::{TcpListener, TcpStream},
    time::{Duration, timeout},
};
use tokio_util::codec::{Framed, LinesCodec};

/// Replace the simulator-specific settings in the adjacent policy file.
#[derive(serde::Deserialize)]
pub struct Policy {
    /// Simulator/server worker threads, from fixture policy.
    pub runtime_threads: std::num::NonZeroUsize,
    /// Package-owned protocol namespace.
    pub namespace: String,
    /// Maximum encoded simulator frame bytes.
    pub frame_bytes: std::num::NonZeroUsize,
    /// Connect/hello timeout in milliseconds.
    pub timeout_ms: std::num::NonZeroU64,
    /// Actual simulator hello.
    pub fixture_version: String,
    /// Negative fixture version.
    pub unsupported_version: String,
}
/// Captured fixture policy; replace with your protocol's requirements.
pub fn policy() -> Result<Policy, String> {
    kyubi_sink_process::data::toml(
        "policy.toml",
        include_str!("../../../connectors/template-sink/policy.toml"),
    )
    .map_err(|e| e.to_string())
}
/// Package-owned destination budgets.
pub fn delivery() -> Result<DeliveryPolicy, String> {
    kyubi_sink_process::data::toml(
        "delivery.toml",
        include_str!("../../../connectors/template-sink/delivery.toml"),
    )
    .map_err(|e| e.to_string())
}
/// Far-side declarations and served representations.
pub fn compatibility() -> Result<Compatibility, String> {
    kyubi_sink_process::data::toml(
        "versions.toml",
        include_str!("../../../connectors/template-sink/versions.toml"),
    )
    .map_err(|e| e.to_string())
}
/// Replace endpoint fields in the descriptor; choices come from compatibility data.
pub fn declaration() -> Result<SetupAdapter, String> {
    Ok(compatibility()?.setup(
        kyubi_sink_process::data::toml(
            "setup.toml",
            include_str!("../../../connectors/template-sink/setup.toml"),
        )
        .map_err(|e| e.to_string())?,
    ))
}
/// The standard inventory/manifest builder, not a private package format.
pub fn manifest(path: String, sha256: String, bytes: u64) -> Result<AdapterManifest, String> {
    kyubi_sink_process::package::manifest(
        kyubi_sink_process::package::NativeArtifact {
            file: PackageFile {
                path,
                sha256,
                bytes,
            },
            version: env!("CARGO_PKG_VERSION").into(),
        },
        declaration()?,
        delivery()?,
        kyubi_sink_process::data::toml(
            "rating.toml",
            include_str!("../../../connectors/template-sink/rating.toml"),
        )
        .map_err(|e| e.to_string())?,
        vec![],
        vec![policy()?.namespace],
        compatibility()?,
    )
}
/// Replace this owned session with your destination transport.
#[derive(Default)]
pub struct Native {
    stream: Option<Framed<TcpStream, LinesCodec>>,
    peers: Vec<PeerVersion>,
}
#[async_trait]
impl Backend for Native {
    fn peer_versions(&self) -> Vec<PeerVersion> {
        self.peers.clone()
    }
    async fn validate(&mut self, settings: SetupDraft) -> Result<(), Error> {
        declaration()
            .map_err(Error::Detail)?
            .validate_draft_details(&settings)
            .map_err(|error| Error::Detail(error.to_string()))?;
        compatibility()
            .map_err(Error::Detail)?
            .check_selection(&settings)
            .map_err(|error| Error::Detail(error.to_string()))
    }
    async fn open(
        &mut self,
        _: LogId,
        settings: SetupDraft,
        _: Vec<MappingRow>,
        credentials: CredentialValues,
    ) -> Result<(), Error> {
        if !credentials.is_empty() {
            return Err(Error::Protocol);
        }
        self.validate(settings.clone()).await?;
        let endpoint: std::net::SocketAddr = settings.values["endpoint"]
            .parse()
            .map_err(|_| Error::Protocol)?;
        if !endpoint.ip().is_loopback() {
            return Err(Error::Protocol);
        }
        let policy = policy().map_err(Error::Detail)?;
        let socket = timeout(
            Duration::from_millis(policy.timeout_ms.get()),
            TcpStream::connect(endpoint),
        )
        .await
        .map_err(|_| Error::Timeout)?
        .map_err(|e| Error::Detail(e.to_string()))?;
        let mut stream = Framed::new(
            socket,
            LinesCodec::new_with_max_length(policy.frame_bytes.get()),
        );
        let hello = timeout(
            Duration::from_millis(policy.timeout_ms.get()),
            stream.next(),
        )
        .await
        .map_err(|_| Error::Timeout)?
        .ok_or(Error::Io)?
        .map_err(|e| Error::Detail(e.to_string()))?;
        self.peers = serde_json::from_str(&hello).map_err(|_| Error::Protocol)?;
        self.stream = Some(stream);
        Ok(())
    }
    async fn deliver(&mut self, envelopes: Vec<Envelope>) -> Result<SeqId, Error> {
        let through = envelopes.last().ok_or(Error::Protocol)?.id();
        let stream = self.stream.as_mut().ok_or(Error::Io)?;
        let frame_bytes = policy().map_err(Error::Detail)?.frame_bytes.get();
        for envelope in envelopes {
            let request = frame(envelope.id().get(), &envelope.to_bytes(), frame_bytes)
                .map_err(|_| Error::Protocol)?;
            let request = String::from_utf8(request).map_err(|_| Error::Protocol)?;
            stream
                .send(request)
                .await
                .map_err(|e| Error::Detail(e.to_string()))?;
            let reply = stream
                .next()
                .await
                .ok_or(Error::Io)?
                .map_err(|e| Error::Detail(e.to_string()))?;
            let acknowledged = reply.parse::<u64>().map_err(|_| Error::Protocol)?;
            if acknowledged != envelope.id().get() {
                return Err(Error::Protocol);
            }
        }
        Ok(through)
    }
    async fn close(&mut self) -> Result<(), Error> {
        self.stream = None;
        Ok(())
    }
}
/// One request: the record's position and its sealed bytes, forwarded whole. It takes no model
/// type: the bytes are opaque here.
fn frame(sequence: u64, evidence: &[u8], limit: usize) -> Result<Vec<u8>, serde_json::Error> {
    kyubi_process::encode_bounded(
        &serde_json::json!({"sequence": sequence, "evidence": evidence}),
        limit,
    )
}
/// Own destination fixture. Confirmation is withheld while `available` is false.
/// Replace this peer with your destination's simulator, preserving fault control.
pub async fn simulate(
    listener: TcpListener,
    receipts: PathBuf,
    available: Arc<AtomicBool>,
    version: String,
) -> Result<(), String> {
    if !listener
        .local_addr()
        .map_err(|e| e.to_string())?
        .ip()
        .is_loopback()
    {
        return Err("Template simulator requires loopback".into());
    }
    let policy = policy()?;
    let wait = Duration::from_millis(delivery()?.idle_ms.get());
    loop {
        let (socket, _) = listener.accept().await.map_err(|e| e.to_string())?;
        let hello = serde_json::to_string(&vec![PeerVersion {
            label: compatibility()?.speaks[0].label.clone(),
            version: Some(version.clone()),
        }])
        .map_err(|e| e.to_string())?;
        let limit = policy.frame_bytes.get();
        let available = available.clone();
        let receipts = receipts.clone();
        tokio::spawn(async move {
            let mut stream = Framed::new(socket, LinesCodec::new_with_max_length(limit));
            if stream.send(hello).await.is_err() {
                return;
            }
            while let Some(Ok(request)) = stream.next().await {
                let Ok(value) = serde_json::from_str::<serde_json::Value>(&request) else {
                    break;
                };
                let Some(sequence) = value["sequence"].as_u64() else {
                    break;
                };
                while !available.load(Ordering::Acquire) {
                    tokio::time::sleep(wait).await;
                }
                // Fixture-only durable receipt; a socket send alone is never confirmation.
                let stored = (|| -> std::io::Result<()> {
                    let mut file = std::fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(&receipts)?;
                    writeln!(file, "{request}")?;
                    file.sync_all()
                })();
                if stored.is_err() || stream.send(sequence.to_string()).await.is_err() {
                    break;
                }
            }
        });
    }
}
/// Standard private server, or this package's loopback simulator.
pub async fn run(args: &[String]) -> Result<(), String> {
    if args.first().is_some_and(|arg| arg == "--simulate") {
        let listener = TcpListener::bind(args.get(1).ok_or("Missing simulator endpoint")?)
            .await
            .map_err(|e| e.to_string())?;
        let receipts = PathBuf::from(args.get(2).ok_or("Missing receipts path")?);
        println!(
            "READY {}",
            listener.local_addr().map_err(|e| e.to_string())?
        );
        return simulate(
            listener,
            receipts,
            Arc::new(AtomicBool::new(true)),
            policy()?.fixture_version,
        )
        .await;
    }
    if !args.is_empty() {
        return Err("Unexpected package arguments".into());
    }
    kyubi_sink_process::server::serve(
        tokio::io::stdin(),
        tokio::io::stdout(),
        &mut Native::default(),
        delivery()?,
    )
    .await
    .map_err(|e| e.to_string())
}
