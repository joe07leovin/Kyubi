//! Copy this package; replace loopback I/O and decoding with your protocol.
//! Keep the source server, bounded codec, declared budgets and shared qualification.
use async_trait::async_trait;
use futures_util::{SinkExt, StreamExt};
use kyubi_adapter_contract::{
    adapter::*, adapter_source::*, adapter_versions::*, connection_setup::*, operations::LinkState,
};
use kyubi_source_process::server::{Backend, Limits, RequestContext};
use tokio::{
    net::{TcpListener, TcpStream},
    time::{Duration, timeout},
};
use tokio_util::codec::{Framed, LinesCodec, LinesCodecError};
mod simulator_ledger;

/// Replace these fixture settings in the adjacent connectors policy, not in code.
#[derive(serde::Deserialize)]
pub struct Policy {
    /// Maximum replay token text bytes.
    pub position_bytes: std::num::NonZeroUsize,
    /// Number of items in the disposable replay fixture.
    pub queue_records: std::num::NonZeroU64,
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
/// Reviewed value layouts (`layouts.toml`) on the shared translation port: replace the table,
/// keep the language.
pub fn layouts() -> Result<kyubi_clr::layout::Layouts, String> {
    let bytes = policy()?.frame_bytes.get();
    kyubi_clr::layout::Layouts::new(
        kyubi_source_process::data::toml(
            "layouts.toml",
            include_str!("../../../connectors/template-source/layouts.toml"),
        )?,
        // Every bound is the package's own frame bound; a layout table is flat.
        &kyubi_clr::Limits {
            document_bytes: bytes,
            message_bytes: bytes,
            depth: 1,
            fields: bytes,
            channels: bytes,
            text_bytes: bytes,
        },
    )
    .map_err(|e| e.to_string())
}
/// The sample point: its address names its layout, which gives its encoding.
pub fn channel() -> Result<WireChannel, String> {
    const ADDRESS: &str = "counter";
    let layouts = layouts()?;
    let layout = layouts.get(ADDRESS).ok_or("Missing point layout")?;
    Ok(WireChannel {
        settings: Default::default(),
        protocol: WireProtocol {
            namespace: policy()?.namespace,
        },
        address: ADDRESS.into(),
        encoding: layout.encoding().name().into(),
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
    )
    .map_err(|error| error.to_string())?;
    manifest.compatibility = compatibility()?;
    manifest.protocols = vec![policy()?.namespace];
    manifest.capabilities = vec![
        ReadCapability::Read,
        ReadCapability::Browse,
        ReadCapability::Setup,
    ];
    manifest.position_bytes = Some(policy()?.position_bytes);
    manifest.capabilities.push(ReadCapability::SealedThrough);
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
    replay: bool,
    offered: Option<String>,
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
                    ReadCapability::SealedThrough,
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
                settings,
                channels,
                resume,
                ..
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
                .map_err(line_failure)?;
                self.peers =
                    serde_json::from_str(&hello).map_err(|_| SourceFailure::Configuration)?;
                self.replay = settings.values.get("replay").is_some_and(|v| v == "true");
                if self.replay && !channels.is_empty() {
                    if channels.len() != 1 {
                        return Err(SourceFailure::Configuration);
                    }
                    let position = resume.unwrap_or_else(|| "0".into());
                    queue_exchange(&mut stream, format!("resume:{position}")).await?;
                } else if resume.is_some() {
                    return Err(SourceFailure::Configuration);
                }
                let layouts = layouts().map_err(|_| SourceFailure::Configuration)?;
                if channels.iter().any(|c| {
                    layouts
                        .get(&c.address)
                        .is_none_or(|l| l.encoding().name() != c.encoding)
                }) {
                    return Err(SourceFailure::Configuration);
                }
                self.offered = None;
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
                        .send(if self.replay { "take" } else { "read" }.to_owned())
                        .await
                        .map_err(|_| SourceFailure::Disconnected)?;
                    let line = stream
                        .next()
                        .await
                        .ok_or(SourceFailure::Disconnected)?
                        .map_err(line_failure)?;
                    serde_json::from_str::<Vec<u8>>(&line).map_err(|_| SourceFailure::Configuration)
                })
                .await
                .map_err(|_| SourceFailure::Disconnected)??;
                if self.replay && payload.is_empty() {
                    return Ok(SourceResult::Read {
                        samples: Vec::new(),
                    });
                }
                // Each point's reviewed layout seals the value; a value that does not fit is
                // refused, never sealed.
                let layouts = layouts().map_err(|_| SourceFailure::Configuration)?;
                let samples = self
                    .selected
                    .iter()
                    .take(limit)
                    .map(|channel| {
                        Ok(WireSample {
                            channel: channel.clone(),
                            payload: layouts
                                .get(&channel.address)
                                .ok_or(SourceFailure::Configuration)?
                                .payload(&channel.address, &payload)
                                .map_err(|_| SourceFailure::Configuration)?,
                            source_time_ms: None,
                            quality: Some(kyubi_core::QualityClass::Good.code()),
                            status: None,
                        })
                    })
                    .collect::<Result<Vec<_>, SourceFailure>>()?;
                if self.replay {
                    let value = u64::from_be_bytes(
                        payload
                            .as_slice()
                            .try_into()
                            .map_err(|_| SourceFailure::Configuration)?,
                    );
                    let token = value.to_string();
                    self.offered = Some(token.clone());
                    Ok(SourceResult::Positioned {
                        batch: Box::new(SourceResult::Read { samples }),
                        token,
                    })
                } else {
                    Ok(SourceResult::Read { samples })
                }
            }
            SourceOperation::SealedThrough { token } => {
                if !self.replay || self.offered.as_ref() != Some(&token) {
                    return Err(SourceFailure::Configuration);
                }
                queue_exchange(
                    self.stream.as_mut().ok_or(SourceFailure::Disconnected)?,
                    format!("sealed:{token}"),
                )
                .await?;
                self.offered = None;
                Ok(SourceResult::SealedThrough {})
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
// A broken transport is recoverable; only an actually oversized frame exhausts the budget.
fn line_failure(error: LinesCodecError) -> SourceFailure {
    match error {
        LinesCodecError::MaxLineLengthExceeded => SourceFailure::Budget,
        LinesCodecError::Io(error) if error.kind() == std::io::ErrorKind::InvalidData => {
            SourceFailure::MalformedDocument
        }
        LinesCodecError::Io(_) => SourceFailure::Disconnected,
    }
}
async fn queue_exchange(
    stream: &mut Framed<TcpStream, LinesCodec>,
    request: String,
) -> Result<(), SourceFailure> {
    let policy = policy().map_err(|_| SourceFailure::Configuration)?;
    timeout(Duration::from_millis(policy.timeout_ms.get()), async {
        stream
            .send(request)
            .await
            .map_err(|_| SourceFailure::Disconnected)?;
        match stream.next().await {
            Some(Ok(reply)) if reply == "ok" => Ok(()),
            Some(Ok(_)) => Err(SourceFailure::Configuration),
            Some(Err(error)) => Err(line_failure(error)),
            None => Err(SourceFailure::Disconnected),
        }
    })
    .await
    .map_err(|_| SourceFailure::Disconnected)?
}
/// Own loopback simulator. Replace it with your protocol's controlled fixture.
pub async fn simulate(listener: TcpListener, version: String) -> Result<(), String> {
    if !listener
        .local_addr()
        .map_err(|e| e.to_string())?
        .ip()
        .is_loopback()
    {
        return Err("Template simulator requires loopback".into());
    }
    let policy = policy()?;
    let confirmed = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let witness = std::sync::Arc::new(std::sync::Mutex::new(
        simulator_ledger::Witness::environment()?,
    ));
    loop {
        let (socket, _) = listener.accept().await.map_err(|e| e.to_string())?;
        let hello = serde_json::to_string(&vec![
            PeerVersion {
                label: compatibility()?.speaks[0].label.clone(),
                version: Some(version.clone()),
            },
            PeerVersion {
                label: POSITION_LABEL.into(),
                version: Some(POSITION_VERSION.into()),
            },
        ])
        .map_err(|e| e.to_string())?;
        let limit = policy.frame_bytes.get();
        let confirmed = confirmed.clone();
        let queue_records = policy.queue_records.get();
        let witness = witness.clone();
        tokio::spawn(async move {
            let mut stream = Framed::new(socket, LinesCodec::new_with_max_length(limit));
            if stream.send(hello).await.is_err() {
                return;
            }
            let mut value = 0_u64;
            while let Some(Ok(request)) = stream.next().await {
                if let Some(token) = request.strip_prefix("resume:") {
                    let Ok(position) = token.parse::<u64>() else {
                        break;
                    };
                    if position > queue_records
                        || position < confirmed.load(std::sync::atomic::Ordering::SeqCst)
                    {
                        break;
                    }
                    value = position;
                    confirmed.store(position, std::sync::atomic::Ordering::SeqCst);
                    if stream.send("ok".to_owned()).await.is_err() {
                        break;
                    }
                    continue;
                }
                if let Some(token) = request.strip_prefix("sealed:") {
                    let Ok(position) = token.parse::<u64>() else {
                        break;
                    };
                    if position != value.saturating_add(1) || position > queue_records {
                        break;
                    }
                    value = position;
                    confirmed.store(value, std::sync::atomic::Ordering::SeqCst);
                    if stream.send("ok".to_owned()).await.is_err() {
                        break;
                    }
                    continue;
                }
                if request == "confirmed" {
                    if stream
                        .send(
                            confirmed
                                .load(std::sync::atomic::Ordering::SeqCst)
                                .to_string(),
                        )
                        .await
                        .is_err()
                    {
                        break;
                    }
                    continue;
                }
                if request == "take" {
                    let payload = if value < queue_records {
                        (value + 1).to_be_bytes().to_vec()
                    } else {
                        vec![]
                    };
                    let Ok(reply) = serde_json::to_string(&payload) else {
                        break;
                    };
                    if stream.send(reply).await.is_err() {
                        break;
                    }
                    if value < queue_records {
                        record_sent(&witness, value + 1, true);
                    }
                    continue;
                }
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
                record_sent(&witness, value, false);
            }
        });
    }
}
fn record_sent(
    witness: &std::sync::Mutex<Option<simulator_ledger::Witness>>,
    value: u64,
    queue: bool,
) {
    let outcome = witness
        .lock()
        .map_err(|_| "Simulator witness lock failed".to_owned())
        .and_then(|mut witness| {
            witness
                .as_mut()
                .map_or(Ok(()), |w| w.sent(value, queue).map_err(|e| e.to_string()))
        });
    if let Err(cause) = outcome {
        // Only the explicitly instrumented disposable simulator reaches this path.
        // A measurement failure ends the fixture; it must never look like a pass.
        eprintln!("Simulator witness failed: {cause}");
        std::process::exit(1);
    }
}
/// Standard server or disposable simulator; replace only package-specific behavior.
pub async fn run(args: &[String]) -> Result<(), String> {
    if args.first().is_some_and(|arg| arg == "--simulate") {
        let endpoint = args.get(1).ok_or("Missing simulator endpoint")?;
        let listener = TcpListener::bind(endpoint)
            .await
            .map_err(|e| e.to_string())?;
        println!(
            "READY {}",
            listener.local_addr().map_err(|e| e.to_string())?
        );
        return simulate(listener, policy()?.fixture_version).await;
    }
    let limits: Limits = kyubi_source_process::server::arguments(args)?;
    kyubi_source_process::server::serve(
        tokio::io::stdin(),
        tokio::io::stdout(),
        &mut Native::default(),
        limits,
    )
    .await
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod transport_errors {
    use super::*;
    #[test]
    fn reset_is_retryable_and_an_oversized_frame_remains_a_budget_failure() {
        assert_eq!(
            line_failure(LinesCodecError::Io(std::io::Error::from(
                std::io::ErrorKind::ConnectionReset
            ))),
            SourceFailure::Disconnected
        );
        assert_eq!(
            line_failure(LinesCodecError::Io(std::io::Error::from(
                std::io::ErrorKind::InvalidData
            ))),
            SourceFailure::MalformedDocument
        );
        assert_eq!(
            line_failure(LinesCodecError::MaxLineLengthExceeded),
            SourceFailure::Budget
        );
    }
}
