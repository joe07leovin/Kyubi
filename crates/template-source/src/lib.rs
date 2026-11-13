//! Copy this package; replace loopback I/O and decoding with your protocol.
//! Keep the source server, bounded codec, declared budgets and shared qualification.
use async_trait::async_trait;
use futures_util::{SinkExt, StreamExt};
use kyubi_core::{
    adapter::*, adapter_source::*, adapter_versions::*, connection_setup::*, operations::LinkState,
};
use kyubi_source_process::server::{Backend, Limits, RequestContext};
use tokio::{
    net::{TcpListener, TcpStream},
    time::{Duration, timeout},
};
use tokio_util::codec::{Framed, LinesCodec};

/// Replace these fixture settings in the adjacent connectors policy, not in code.
#[derive(serde::Deserialize)]
pub struct Policy {
    /// Simulator/server worker threads, from fixture policy.
    pub runtime_threads: std::num::NonZeroUsize,
    /// Package-owned address namespace.
    pub namespace: String,
    /// Encoded simulator frame bound.
    pub frame_bytes: std::num::NonZeroUsize,
    /// Simulator I/O deadline, milliseconds.
    pub timeout_ms: std::num::NonZeroU64,
    /// Host pacing for the reference fixture, milliseconds.
    pub poll_ms: std::num::NonZeroU64,
    /// Simulator's actual hello version.
    pub fixture_version: String,
    /// Incompatible peer used by the negative qualification test.
    pub unsupported_version: String,
}
/// Replace policy data when filling in your package.
pub fn policy() -> Result<Policy, String> {
    kyubi_source_process::data::toml(
        "policy.toml",
        include_str!("../../../connectors/template-source/policy.toml"),
    )
    .map_err(|e| e.to_string())
}
/// Declared far-side compatibility, separate from package version.
pub fn compatibility() -> Result<Compatibility, String> {
    kyubi_source_process::data::toml(
        "versions.toml",
        include_str!("../../../connectors/template-source/versions.toml"),
    )
    .map_err(|e| e.to_string())
}
/// Actual adapter form; replace fields in the adjacent descriptor.
pub fn declaration() -> Result<SetupAdapter, String> {
    kyubi_source_process::data::toml(
        "setup.toml",
        include_str!("../../../connectors/template-source/setup.toml"),
    )
    .map_err(|e| e.to_string())
}
/// Replace the sample point with protocol-derived addresses and encodings.
pub fn channel() -> Result<WireChannel, String> {
    Ok(WireChannel {
        settings: Default::default(),
        protocol: WireProtocol {
            namespace: policy()?.namespace,
        },
        address: "counter".into(),
        encoding: "u64be".into(),
    })
}
/// Standard inventory generation; this is not a new manifest format or registration.
pub fn manifest(path: String, sha256: String, bytes: u64) -> Result<AdapterManifest, String> {
    let mut manifest = AdapterManifest::native(
        declaration()?,
        PackageFile {
            path,
            sha256,
            bytes,
        },
        env!("CARGO_PKG_VERSION"),
        "source-v3",
        ResourceKind::Signals,
    )?;
    manifest.compatibility = compatibility()?;
    manifest.protocols = vec![policy()?.namespace];
    manifest.capabilities = vec![
        ReadCapability::Read,
        ReadCapability::Browse,
        ReadCapability::Setup,
    ];
    manifest.performance = Some(
        kyubi_source_process::data::toml(
            "rating.toml",
            include_str!("../../../connectors/template-source/rating.toml"),
        )
        .map_err(|e| e.to_string())?,
    );
    if let EntryPoint::Native { arguments, .. } = &mut manifest.entry {
        *arguments = [
            "--request-bytes",
            "{request_bytes}",
            "--reply-bytes",
            "{response_bytes}",
            "--json-depth",
            "{json_depth}",
        ]
        .map(Into::into)
        .into();
    }
    Ok(manifest)
}
/// Package-local mutable session. Replace this transport, not the host lifecycle.
#[derive(Default)]
pub struct Native {
    stream: Option<Framed<TcpStream, LinesCodec>>,
    peers: Vec<PeerVersion>,
    selected: Vec<WireChannel>,
}
impl Native {
    async fn dispatch(
        &mut self,
        operation: SourceOperation,
    ) -> Result<SourceResult, SourceFailure> {
        match operation {
            SourceOperation::Describe {} => Ok(SourceResult::Described {
                id: declaration().map_err(|_| SourceFailure::Configuration)?.id,
                version: env!("CARGO_PKG_VERSION").into(),
                capabilities: vec![
                    ReadCapability::Read,
                    ReadCapability::Browse,
                    ReadCapability::Setup,
                ],
                protocols: vec![
                    channel()
                        .map_err(|_| SourceFailure::Configuration)?
                        .protocol,
                ],
                credentials: vec![],
            }),
            SourceOperation::Validate { settings } => {
                declaration()
                    .map_err(|_| SourceFailure::Configuration)?
                    .validate_draft_details(&settings)
                    .map_err(|_| SourceFailure::Configuration)?;
                Ok(SourceResult::Validated {
                    report: SetupReport {
                        summary: "Settings accepted; not activated".into(),
                        details: vec![],
                    },
                })
            }
            SourceOperation::Open {
                settings, channels, ..
            } => {
                declaration()
                    .map_err(|_| SourceFailure::Configuration)?
                    .validate_draft_details(&settings)
                    .map_err(|_| SourceFailure::Configuration)?;
                let endpoint: std::net::SocketAddr = settings.values["endpoint"]
                    .parse()
                    .map_err(|_| SourceFailure::Configuration)?;
                if !endpoint.ip().is_loopback() {
                    return Err(SourceFailure::Configuration);
                }
                let policy = policy().map_err(|_| SourceFailure::Configuration)?;
                let socket = timeout(
                    Duration::from_millis(policy.timeout_ms.get()),
                    TcpStream::connect(endpoint),
                )
                .await
                .map_err(|_| SourceFailure::Unreachable)?
                .map_err(|_| SourceFailure::Unreachable)?;
                let mut stream = Framed::new(
                    socket,
                    LinesCodec::new_with_max_length(policy.frame_bytes.get()),
                );
                let hello = timeout(
                    Duration::from_millis(policy.timeout_ms.get()),
                    stream.next(),
                )
                .await
                .map_err(|_| SourceFailure::Unreachable)?
                .ok_or(SourceFailure::Disconnected)?
                .map_err(|_| SourceFailure::Budget)?;
                self.peers =
                    serde_json::from_str(&hello).map_err(|_| SourceFailure::Configuration)?;
                self.stream = Some(stream);
                self.selected = channels;
                Ok(SourceResult::Opened {
                    link: LinkState::Up,
                })
            }
            SourceOperation::Browse { cursor, limit } => {
                if cursor.is_some() || limit == 0 {
                    return Err(SourceFailure::Configuration);
                }
                Ok(SourceResult::Browsed {
                    channels: vec![channel().map_err(|_| SourceFailure::Configuration)?],
                    names: vec![],
                    issues: vec![],
                    next: None,
                    complete: true,
                })
            }
            SourceOperation::Read { limit } => {
                let policy = policy().map_err(|_| SourceFailure::Configuration)?;
                let stream = self.stream.as_mut().ok_or(SourceFailure::Disconnected)?;
                let payload = timeout(Duration::from_millis(policy.timeout_ms.get()), async {
                    stream
                        .send("read".to_owned())
                        .await
                        .map_err(|_| SourceFailure::Disconnected)?;
                    let line = stream
                        .next()
                        .await
                        .ok_or(SourceFailure::Disconnected)?
                        .map_err(|_| SourceFailure::Budget)?;
                    serde_json::from_str::<Vec<u8>>(&line).map_err(|_| SourceFailure::Configuration)
                })
                .await
                .map_err(|_| SourceFailure::Disconnected)??;
                let samples = self
                    .selected
                    .iter()
                    .take(limit)
                    .map(|channel| WireSample {
                        channel: channel.clone(),
                        payload: payload.clone(),
                        source_time_ms: None,
                        quality: Some(kyubi_core::QualityClass::Good.code()),
                        status: None,
                    })
                    .collect();
                Ok(SourceResult::Read { samples })
            }
            SourceOperation::StopIntake {} => Ok(SourceResult::IntakeStopped {}),
            SourceOperation::Close {} => {
                self.stream = None;
                Ok(SourceResult::Closed {})
            }
            _ => Err(SourceFailure::Unsupported),
        }
    }
}
#[async_trait]
impl Backend for Native {
    fn peer_versions(&self) -> Vec<PeerVersion> {
        self.peers.clone()
    }
    async fn handle(&mut self, operation: SourceOperation, _: RequestContext) -> SourceResult {
        self.dispatch(operation)
            .await
            .unwrap_or_else(|reason| SourceResult::Failed { reason })
    }
    async fn shutdown(&mut self) -> Result<(), SourceFailure> {
        self.stream = None;
        Ok(())
    }
}
/// Own loopback simulator. Replace it with your protocol's controlled fixture.
pub async fn simulate(listener: TcpListener, version: String) -> Result<(), String> {
    simulate_device(listener, version, Device::default()).await
}
/// Simulated device behaviour for the finding fixtures; defaults behave as before.
#[derive(Clone, Default)]
pub struct Device {
    /// Wait this long before greeting, milliseconds (a slow device).
    pub slow_ms: u64,
    /// Announce the greeting to this loopback address, if set.
    pub announce: Option<std::net::SocketAddr>,
}
/// Simulator with finding behaviour. Prints one `QUESTION from` line per connection,
/// so a fixture can prove a device was never asked.
pub async fn simulate_device(
    listener: TcpListener,
    version: String,
    device: Device,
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
    let greeting = serde_json::to_string(&vec![PeerVersion {
        label: compatibility()?.speaks[0].label.clone(),
        version: Some(version.clone()),
    }])
    .map_err(|e| e.to_string())?;
    if let Some(target) = device.announce {
        let local = listener.local_addr().map_err(|e| e.to_string())?;
        let socket = tokio::net::UdpSocket::bind((local.ip(), 0))
            .await
            .map_err(|e| e.to_string())?;
        let every = Duration::from_millis(policy.poll_ms.get());
        let greeting = greeting.clone();
        tokio::spawn(async move {
            loop {
                let _ = socket.send_to(greeting.as_bytes(), target).await;
                tokio::time::sleep(every).await;
            }
        });
    }
    loop {
        let (socket, peer) = listener.accept().await.map_err(|e| e.to_string())?;
        println!("QUESTION from {peer}");
        let hello = greeting.clone();
        let limit = policy.frame_bytes.get();
        let slow = Duration::from_millis(device.slow_ms);
        tokio::spawn(async move {
            tokio::time::sleep(slow).await;
            let mut stream = Framed::new(socket, LinesCodec::new_with_max_length(limit));
            if stream.send(hello).await.is_err() {
                return;
            }
            let mut value = 0_u64;
            while let Some(Ok(request)) = stream.next().await {
                if request != "read" {
                    break;
                }
                value = value.wrapping_add(1); // Fixture counter arithmetic, never a device write.
                let Ok(reply) = serde_json::to_string(&value.to_be_bytes().to_vec()) else {
                    break;
                };
                if stream.send(reply).await.is_err() {
                    break;
                }
            }
        });
    }
}
/// How this package finds devices, from the adjacent data file; replace with your
/// protocol's one gentle read-only question and announcements.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FindingData {
    /// The single port asked; never a sweep.
    pub ask_port: u16,
    /// Plain words for asking; `{port}` is filled in.
    pub ask: String,
    /// Where announcements arrive.
    pub listen_on: std::net::SocketAddr,
    /// Plain words for listening; `{port}` is filled in.
    pub listen: String,
}
/// Replace finding data in the adjacent connectors file, not in code.
pub fn finding() -> Result<FindingData, String> {
    kyubi_source_process::data::toml(
        "finding.toml",
        include_str!("../../../connectors/template-source/finding.toml"),
    )
    .map_err(|e| e.to_string())
}
fn greeting(address: std::net::IpAddr, text: &str) -> Option<kyubi_core::finding::Answer> {
    let peers: Vec<PeerVersion> = serde_json::from_str(text.trim()).ok()?;
    let peer = peers.first()?;
    let version = peer
        .version
        .clone()
        .unwrap_or_else(|| "not announced".into());
    let accepted = compatibility()
        .ok()?
        .speaks
        .iter()
        .any(|rule| rule.label == peer.label && rule.accepted.contains(&version));
    Some(kyubi_core::finding::Answer {
        address,
        what: format!("{} {version}", peer.label),
        fits: if accepted {
            format!(
                "greets as {} {version}, which this reader accepts",
                peer.label
            )
        } else {
            format!(
                "greets as {} {version}, a version this reader does not accept",
                peer.label
            )
        },
    })
}
/// Package-side finding. The template only finds on loopback.
pub struct Finding;
#[async_trait]
impl kyubi_core::finding::Finder for Finding {
    async fn declare(&mut self) -> Result<kyubi_core::finding::FindingDeclaration, SourceFailure> {
        let data = finding().map_err(|_| SourceFailure::Configuration)?;
        Ok(kyubi_core::finding::FindingDeclaration {
            ask: Some(kyubi_core::finding::Way {
                how: data.ask.replace("{port}", &data.ask_port.to_string()),
            }),
            listen: Some(kyubi_core::finding::Way {
                how: data.listen.replace("{port}", &data.listen_on.to_string()),
            }),
        })
    }
    async fn listen(
        &mut self,
        window_ms: u64,
        limit: usize,
    ) -> Result<Vec<kyubi_core::finding::Answer>, SourceFailure> {
        let data = finding().map_err(|_| SourceFailure::Configuration)?;
        if !data.listen_on.ip().is_loopback() {
            return Err(SourceFailure::Configuration);
        }
        let frame = policy()
            .map_err(|_| SourceFailure::Configuration)?
            .frame_bytes
            .get();
        let socket = tokio::net::UdpSocket::bind(data.listen_on)
            .await
            .map_err(|_| SourceFailure::Unreachable)?;
        let until = tokio::time::Instant::now() + Duration::from_millis(window_ms);
        let mut heard: Vec<kyubi_core::finding::Answer> = Vec::new();
        let mut buffer = vec![0_u8; frame];
        // Receive only; this socket never sends.
        while heard.len() < limit {
            let Ok(Ok((count, from))) =
                tokio::time::timeout_at(until, socket.recv_from(&mut buffer)).await
            else {
                break;
            };
            if !from.ip().is_loopback() || heard.iter().any(|a| a.address == from.ip()) {
                continue;
            }
            if let Some(answer) = std::str::from_utf8(&buffer[..count])
                .ok()
                .and_then(|text| greeting(from.ip(), text))
            {
                heard.push(answer);
            }
        }
        Ok(heard)
    }
    async fn ask(
        &mut self,
        address: std::net::IpAddr,
        wait_ms: u64,
    ) -> Result<Option<kyubi_core::finding::Answer>, SourceFailure> {
        if !address.is_loopback() {
            return Err(SourceFailure::Configuration);
        }
        let data = finding().map_err(|_| SourceFailure::Configuration)?;
        let frame = policy()
            .map_err(|_| SourceFailure::Configuration)?
            .frame_bytes
            .get();
        // One connection to one declared port; the greeting is read, nothing is written.
        let line = timeout(Duration::from_millis(wait_ms), async {
            let socket = TcpStream::connect((address, data.ask_port)).await.ok()?;
            let mut stream = Framed::new(socket, LinesCodec::new_with_max_length(frame));
            stream.next().await?.ok()
        })
        .await
        .ok()
        .flatten();
        Ok(line.and_then(|line| greeting(address, &line)))
    }
}
/// Standard server or disposable simulator; replace only package-specific behavior.
pub async fn run(args: &[String]) -> Result<(), String> {
    if args.first().is_some_and(|arg| arg == "--simulate") {
        let endpoint = args.get(1).ok_or("Missing simulator endpoint")?;
        let mut device = Device::default();
        for pair in args[2..].chunks(2) {
            match (pair[0].as_str(), pair.get(1)) {
                ("--slow-ms", Some(ms)) => device.slow_ms = ms.parse().map_err(|_| "Bad delay")?,
                ("--announce", Some(to)) => {
                    device.announce = Some(to.parse().map_err(|_| "Bad announce address")?)
                }
                _ => return Err("Unknown simulator option".into()),
            }
        }
        let listener = TcpListener::bind(endpoint)
            .await
            .map_err(|e| e.to_string())?;
        println!(
            "READY {}",
            listener.local_addr().map_err(|e| e.to_string())?
        );
        return simulate_device(listener, policy()?.fixture_version, device).await;
    }
    let limits: Limits = kyubi_source_process::server::arguments(args)?;
    if std::env::var_os(kyubi_core::finding::FINDING_ENV).is_some() {
        return kyubi_source_process::finding::serve(
            tokio::io::stdin(),
            tokio::io::stdout(),
            &mut Finding,
            limits,
        )
        .await
        .map_err(|e| e.to_string());
    }
    kyubi_source_process::server::serve(
        tokio::io::stdin(),
        tokio::io::stdout(),
        &mut Native::default(),
        limits,
    )
    .await
    .map_err(|e| e.to_string())
}
