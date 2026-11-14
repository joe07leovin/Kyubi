//! Kafka consume-in installed source. A hand-written, read-only fetch client:
//! it never joins a consumer group and never commits an offset, so nothing is
//! acknowledged to the far side. The read position of every topic partition is kept in
//! the package data directory and moved only when the host asks for the next read, so
//! it may repeat after a crash and never skips. Records gone before they were read
//! (retention, compaction) and lost connections are reported as loss.
use kyubi_core::{adapter::*, adapter_versions::*, connection_setup::*};
use kyubi_source_process::server::Limits;
use tokio::net::TcpListener;

pub mod client;
pub mod simulator;
pub mod source;
pub mod wire;

pub use source::Native;

/// Package budgets from the adjacent connectors policy, not from code.
#[derive(Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    /// Package-owned address namespace.
    pub namespace: String,
    /// Worker threads for the package process and the simulator.
    pub runtime_threads: std::num::NonZeroUsize,
    /// Largest Kafka frame accepted in either direction, bytes.
    pub frame_bytes: std::num::NonZeroUsize,
    /// Connect and request deadline, excluding the fetch wait, milliseconds.
    pub timeout_ms: std::num::NonZeroU64,
    /// Fetch long-poll wait, milliseconds.
    pub max_wait_ms: std::num::NonZeroU32,
    /// Whole-fetch byte budget requested from a broker.
    pub max_bytes: std::num::NonZeroU32,
    /// Per-partition byte budget requested from a broker.
    pub partition_max_bytes: std::num::NonZeroU32,
    /// Delay before reconnecting after loss, milliseconds.
    pub retry_ms: std::num::NonZeroU64,
    /// Metadata refresh interval, milliseconds.
    pub metadata_refresh_ms: std::num::NonZeroU64,
    /// Largest reading payload forwarded (record object or value), bytes.
    pub max_value_bytes: std::num::NonZeroUsize,
    /// Bound of one stored partition position, bytes.
    pub position_bytes: std::num::NonZeroUsize,
    /// Most topics returned by discovery.
    pub browse_topics: std::num::NonZeroUsize,
    /// Topics the loopback simulator serves.
    pub simulator_topics: Vec<String>,
    /// Simulator append period per topic, milliseconds.
    pub simulator_period_ms: std::num::NonZeroU64,
    /// Records the simulator keeps per topic before deleting the oldest.
    pub simulator_retained: std::num::NonZeroUsize,
}
/// Package policy data.
pub fn policy() -> Result<Policy, String> {
    kyubi_source_process::data::toml(
        "policy.toml",
        include_str!("../../../connectors/native-kafka-in/policy.toml"),
    )
    .map_err(|e| e.to_string())
}
/// Declared far-side compatibility, separate from package version.
pub fn compatibility() -> Result<Compatibility, String> {
    kyubi_source_process::data::toml(
        "versions.toml",
        include_str!("../../../connectors/native-kafka-in/versions.toml"),
    )
    .map_err(|e| e.to_string())
}
/// Connection settings form.
pub fn declaration() -> Result<SetupAdapter, String> {
    kyubi_source_process::data::toml(
        "setup.toml",
        include_str!("../../../connectors/native-kafka-in/setup.toml"),
    )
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
/// A channel for one topic (all its partitions) with an operator-declared encoding:
/// `json` for the default `record` payload; `bytes`, `utf8` or `json` for `value`.
pub fn channel(
    topic: &str,
    encoding: &str,
) -> Result<kyubi_core::adapter_source::WireChannel, String> {
    Ok(kyubi_core::adapter_source::WireChannel {
        settings: Default::default(),
        protocol: kyubi_core::adapter_source::WireProtocol {
            namespace: policy()?.namespace,
        },
        address: topic.into(),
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
        "source-v3",
        ResourceKind::Signals,
    )?;
    manifest.compatibility = compatibility()?;
    manifest.protocols = vec![policy()?.namespace];
    manifest.capabilities = capabilities();
    manifest.position_bytes = Some(policy()?.position_bytes);
    manifest.performance = Some(
        kyubi_source_process::data::toml(
            "rating.toml",
            include_str!("../../../connectors/native-kafka-in/rating.toml"),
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
/// Package server, or `--simulate <addr> [topic...]` for the loopback broker.
pub async fn run(args: &[String]) -> Result<(), String> {
    if args.first().is_some_and(|arg| arg == "--simulate") {
        let endpoint = args.get(1).ok_or("Missing simulator endpoint")?;
        let listener = TcpListener::bind(endpoint)
            .await
            .map_err(|e| e.to_string())?;
        let policy = policy()?;
        let topics = if args.len() > 2 {
            args[2..].to_vec()
        } else {
            policy.simulator_topics.clone()
        };
        println!(
            "READY {}",
            listener.local_addr().map_err(|e| e.to_string())?
        );
        return simulator::simulate(listener, topics).await;
    }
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
