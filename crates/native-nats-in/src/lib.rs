//! NATS JetStream consume-in installed source. Reads the messages an existing stream
//! keeps through one ephemeral pull consumer per session with `ack_policy: none`, so
//! nothing is ever acknowledged to the server. The read position (the last stream
//! sequence handed to the host) is stored only when the host asks for the next read,
//! and a new session replays from it: it may repeat after a crash, it never skips.
use kyubi_core::{
    adapter::*, adapter_source::WireChannel, adapter_versions::*, connection_setup::*,
    credentials::CredentialDeclaration,
};
use kyubi_source_process::server::Limits;
use tokio::net::TcpListener;

pub mod jetstream;
pub mod simulator;
pub mod source;

pub use source::Native;

/// Package budgets from the adjacent connectors policy, not from code.
#[derive(Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    /// Package-owned address namespace.
    pub namespace: String,
    /// Worker threads for the package process and the simulator.
    pub runtime_threads: std::num::NonZeroUsize,
    /// Longest accepted protocol control line.
    pub line_bytes: std::num::NonZeroUsize,
    /// Largest message read from the server.
    pub message_bytes: std::num::NonZeroUsize,
    /// Header budget on top of one message.
    pub header_bytes: std::num::NonZeroUsize,
    /// Connect, API answer and single-frame deadline, milliseconds.
    pub timeout_ms: std::num::NonZeroU64,
    /// Most messages one pull asks for.
    pub pull_batch: std::num::NonZeroUsize,
    /// Pull long-poll wait, milliseconds.
    pub pull_ms: std::num::NonZeroU64,
    /// Delay before reconnecting after loss, milliseconds.
    pub retry_ms: std::num::NonZeroU64,
    /// Idle time after which the server removes the session's consumer, milliseconds.
    pub inactive_threshold_ms: std::num::NonZeroU64,
    /// Largest message forwarded as a reading, bytes.
    pub max_value_bytes: std::num::NonZeroUsize,
    /// Bound of one stored read position, bytes.
    pub position_bytes: std::num::NonZeroUsize,
    /// Most subjects returned by discovery.
    pub browse_subjects: std::num::NonZeroUsize,
    /// Version the simulator announces.
    pub fixture_version: String,
    /// Version the negative fixture announces; it must be refused.
    pub unsupported_version: String,
    /// Name of the simulated stream.
    pub simulator_stream: String,
    /// Storage kind (`file` or `memory`) of the stream the fixture publisher creates.
    pub simulator_stream_storage: String,
    /// Replicas of the stream the fixture publisher creates.
    pub simulator_stream_replicas: u64,
    /// CONNECT name of the fixture publisher.
    pub simulator_client_name: String,
    /// Subject patterns the simulated stream captures.
    pub simulator_capture: Vec<String>,
    /// Subjects the simulator appends a counter to.
    pub simulator_subjects: Vec<String>,
    /// Unselected subject appended alongside, so per-subject sequences are not contiguous.
    pub simulator_other_subject: String,
    /// Simulator append period, milliseconds.
    pub simulator_period_ms: std::num::NonZeroU64,
    /// Messages the simulated stream keeps before deleting the oldest.
    pub simulator_retained: std::num::NonZeroUsize,
    /// Largest publish the simulator accepts (announced as max_payload).
    pub simulator_max_payload: std::num::NonZeroUsize,
}
/// Package policy data.
pub fn policy() -> Result<Policy, String> {
    kyubi_source_process::data::toml(
        "policy.toml",
        include_str!("../../../connectors/native-nats-in/policy.toml"),
    )
    .map_err(|e| e.to_string())
}
/// Declared far-side compatibility, separate from package version.
pub fn compatibility() -> Result<Compatibility, String> {
    kyubi_source_process::data::toml(
        "versions.toml",
        include_str!("../../../connectors/native-nats-in/versions.toml"),
    )
    .map_err(|e| e.to_string())
}
/// Connection settings form.
pub fn declaration() -> Result<SetupAdapter, String> {
    kyubi_source_process::data::toml(
        "setup.toml",
        include_str!("../../../connectors/native-nats-in/setup.toml"),
    )
    .map_err(|e| e.to_string())
}
/// Credential requirements for the optional login.
pub fn credentials() -> Result<Vec<CredentialDeclaration>, String> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct File {
        credentials: Vec<CredentialDeclaration>,
    }
    kyubi_source_process::data::toml::<File>(
        "credentials.toml",
        include_str!("../../../connectors/native-nats-in/credentials.toml"),
    )
    .map(|file| file.credentials)
    .map_err(|e| e.to_string())
}
/// Read capabilities this package implements.
pub fn capabilities() -> Vec<ReadCapability> {
    vec![
        ReadCapability::Read,
        ReadCapability::SealedThrough,
        ReadCapability::Subscribe,
        ReadCapability::Browse,
        ReadCapability::Setup,
    ]
}
/// A channel for one exact subject with an operator-declared encoding.
pub fn channel(subject: &str, encoding: &str) -> Result<WireChannel, String> {
    Ok(WireChannel {
        settings: Default::default(),
        protocol: kyubi_core::adapter_source::WireProtocol {
            namespace: policy()?.namespace,
        },
        address: subject.into(),
        encoding: encoding.into(),
    })
}
/// Standard inventory generation for the exact built artifact.
pub fn manifest(path: String, sha256: String, bytes: u64) -> Result<AdapterManifest, String> {
    let mut manifest = AdapterManifest::native(
        declaration()?,
        PackageFile {
            path,
            sha256,
            bytes,
        },
        env!("CARGO_PKG_VERSION"),
        "source-v4",
        ResourceKind::Signals,
    )?;
    manifest.format_version = CREDENTIAL_PACKAGE_VERSION;
    manifest.compatibility = compatibility()?;
    manifest.protocols = vec![policy()?.namespace];
    manifest.capabilities = capabilities();
    manifest.position_bytes = Some(policy()?.position_bytes);
    manifest.credentials = credentials()?;
    manifest.performance = Some(
        kyubi_source_process::data::toml(
            "rating.toml",
            include_str!("../../../connectors/native-nats-in/rating.toml"),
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
    manifest.validate_credentials()?;
    Ok(manifest)
}
/// Package server; `--simulate <addr>` runs the loopback JetStream simulator, and
/// `--publish <addr> <deadline-seconds>` runs only its fixture publisher against a real
/// server (creating the fixture stream there first).
pub async fn run(args: &[String]) -> Result<(), String> {
    let policy = policy()?;
    match args.first().map(String::as_str) {
        Some("--simulate") => {
            let listener = TcpListener::bind(args.get(1).ok_or("Missing simulator endpoint")?)
                .await
                .map_err(|e| e.to_string())?;
            let simulator = simulator::Simulator::from_policy(&policy);
            let _counter = simulator.spawn_counter(&policy);
            println!(
                "READY {}",
                listener.local_addr().map_err(|e| e.to_string())?
            );
            simulator
                .serve(listener, &policy, policy.fixture_version.clone())
                .await
        }
        Some("--publish") => {
            let endpoint = args.get(1).ok_or("Missing server endpoint")?;
            let deadline: u64 = args
                .get(2)
                .ok_or("Missing deadline seconds")?
                .parse()
                .map_err(|_| "Invalid deadline seconds")?;
            simulator::publish(endpoint, &policy, std::time::Duration::from_secs(deadline)).await
        }
        _ => {
            let limits: Limits = kyubi_source_process::server::arguments(args)?;
            kyubi_source_process::server::serve(
                tokio::io::stdin(),
                tokio::io::stdout(),
                &mut Native::from_environment()?,
                limits,
            )
            .await
            .map_err(|e| e.to_string())
        }
    }
}
