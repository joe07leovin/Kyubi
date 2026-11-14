//! RabbitMQ consume-in installed source over AMQP 0-9-1. One channel is one
//! existing queue. Deliveries are acknowledged to the broker only when the host
//! asks for the next read, never earlier; whatever was not acknowledged when a
//! connection ends is redelivered by the broker. It may repeat after a crash,
//! it never skips.
use kyubi_core::{
    adapter::*, adapter_source::WireChannel, adapter_versions::Compatibility,
    connection_setup::SetupAdapter, credentials::CredentialDeclaration,
};
use kyubi_source_process::server::Limits;
use tokio::net::TcpListener;

/// The AMQP 0-9-1 codec shared with the RabbitMQ destination package.
pub use kyubi_amqp_common::amqp;
pub mod simulator;
pub mod source;

pub use source::{Native, REDELIVERED};

/// Package budgets and simulator settings from the adjacent policy file.
#[derive(Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    /// Maximum opaque sealed replay checkpoint bytes.
    pub position_bytes: std::num::NonZeroUsize,
    /// Package-owned channel namespace.
    pub namespace: String,
    /// Worker threads for the package process and the simulator.
    pub runtime_threads: std::num::NonZeroUsize,
    /// Largest AMQP frame accepted or sent, including framing.
    pub frame_bytes: std::num::NonZeroUsize,
    /// Connect, login, queue check and consume setup deadline, milliseconds.
    pub timeout_ms: std::num::NonZeroU64,
    /// Heartbeat seconds offered to the broker; 0 disables heartbeats.
    pub heartbeat_seconds: u16,
    /// How long close waits for the broker's close-ok, milliseconds.
    pub close_ms: std::num::NonZeroU64,
    /// Unacknowledged deliveries the broker may hand this source (basic.qos).
    pub prefetch: std::num::NonZeroU16,
    /// Longest wait inside one host read for the first delivery, milliseconds.
    pub pull_ms: std::num::NonZeroU64,
    /// Delay before reconnecting after a lost connection, milliseconds.
    pub retry_ms: std::num::NonZeroU64,
    /// Largest message body read off the connection, bytes.
    pub max_body_bytes: std::num::NonZeroUsize,
    /// Largest body kept as a reading; larger is an encode-failure gap, bytes.
    pub max_value_bytes: std::num::NonZeroUsize,
    /// Version the simulator announces.
    pub fixture_version: String,
    /// A version the package must refuse.
    pub unsupported_version: String,
    /// Queues the loopback simulator serves.
    pub simulator_queues: Vec<String>,
    /// Simulator counter period per queue, milliseconds.
    pub simulator_period_ms: std::num::NonZeroU64,
    /// Simulator delivery tick, milliseconds.
    pub simulator_tick_ms: std::num::NonZeroU64,
    /// Ready messages the simulator keeps per queue.
    pub simulator_retained: std::num::NonZeroUsize,
}
/// Package policy data.
pub fn policy() -> Result<Policy, String> {
    kyubi_source_process::data::toml(
        "policy.toml",
        include_str!("../../../connectors/native-rabbitmq-in/policy.toml"),
    )
    .map_err(|e| e.to_string())
}
/// Declared far-side compatibility, separate from package version.
pub fn compatibility() -> Result<Compatibility, String> {
    kyubi_source_process::data::toml(
        "versions.toml",
        include_str!("../../../connectors/native-rabbitmq-in/versions.toml"),
    )
    .map_err(|e| e.to_string())
}
/// Connection settings form.
pub fn declaration() -> Result<SetupAdapter, String> {
    kyubi_source_process::data::toml(
        "setup.toml",
        include_str!("../../../connectors/native-rabbitmq-in/setup.toml"),
    )
    .map_err(|e| e.to_string())
}
/// Credential requirements of the password login.
pub fn credentials() -> Result<Vec<CredentialDeclaration>, String> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct File {
        credentials: Vec<CredentialDeclaration>,
    }
    kyubi_source_process::data::toml::<File>(
        "credentials.toml",
        include_str!("../../../connectors/native-rabbitmq-in/credentials.toml"),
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
        ReadCapability::Setup,
    ]
}
/// A channel for one existing queue with an operator-declared encoding.
pub fn channel(queue: &str, encoding: &str) -> Result<WireChannel, String> {
    Ok(WireChannel {
        settings: Default::default(),
        protocol: kyubi_core::adapter_source::WireProtocol {
            namespace: policy()?.namespace,
        },
        address: queue.into(),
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
            include_str!("../../../connectors/native-rabbitmq-in/rating.toml"),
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
/// Package server, or `--simulate <addr> [queue...]` for the loopback broker.
pub async fn run(args: &[String]) -> Result<(), String> {
    if args.first().is_some_and(|arg| arg == "--simulate") {
        let endpoint = args.get(1).ok_or("Missing simulator endpoint")?;
        let listener = TcpListener::bind(endpoint)
            .await
            .map_err(|e| e.to_string())?;
        let policy = policy()?;
        let queues = if args.len() > 2 {
            args[2..].to_vec()
        } else {
            policy.simulator_queues.clone()
        };
        let simulator = simulator::Simulator::new(&queues, policy.simulator_retained.get());
        let counter = simulator.spawn_counter(std::time::Duration::from_millis(
            policy.simulator_period_ms.get(),
        ));
        println!(
            "READY {}",
            listener.local_addr().map_err(|e| e.to_string())?
        );
        let served = simulator
            .serve(
                listener,
                policy.fixture_version,
                policy.frame_bytes.get(),
                std::time::Duration::from_millis(policy.simulator_tick_ms.get()),
            )
            .await;
        counter.abort();
        return served;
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
