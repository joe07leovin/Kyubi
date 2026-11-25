//! Fixture composition only: use the existing installer and qualify_cases unchanged.
#![cfg(feature = "test-support")]
#![allow(clippy::unwrap_used, clippy::expect_used)]
use kyubi_adapter_contract::{
    adapter::AdapterManifest,
    adapter_capabilities::SourceDefinition,
    adapter_source::WireChannel,
    installed_sources::{InstalledConnection, SourcePolicy},
};
use std::{
    io::{BufRead, BufReader},
    path::Path,
    process::{Child, Command, Stdio},
};
struct Producer(Child);
impl Drop for Producer {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
/// Own a format-specific sender and compose the copied template case. All
/// installation, host resolution, fault injection and WAL checks stay in 018's helper.
pub async fn fixture(
    binary: &Path,
    manifest: impl Fn(String, String, u64) -> Result<AdapterManifest, String>,
    simulator: &Path,
    channels: Vec<WireChannel>,
    poll_ms: std::num::NonZeroU64,
) {
    let mut command = Command::new(
        std::env::var_os("KYUBI_TEST_PLUGIN_PYTHON").expect("explicit fixture interpreter"),
    );
    command.arg(simulator);
    with_simulator(
        binary,
        manifest,
        command,
        channels,
        poll_ms,
        |settings, endpoint| {
            settings.values.insert("listen".into(), endpoint.into());
            settings.values.insert("token".into(), String::new());
            settings
                .values
                .insert("unauthenticated_loopback".into(), "true".into());
        },
    )
    .await;
}
/// The same composition for any push source: `simulator` gets a free loopback port as
/// its last argument and prints `READY <endpoint>`; `configure` points the settings at it.
pub async fn with_simulator(
    binary: &Path,
    manifest: impl Fn(String, String, u64) -> Result<AdapterManifest, String>,
    mut simulator: Command,
    channels: Vec<WireChannel>,
    poll_ms: std::num::NonZeroU64,
    configure: impl FnOnce(&mut kyubi_adapter_contract::connection_setup::SetupDraft, &str),
) {
    let directory = tempfile::tempdir().unwrap();
    let installation =
        kyubi_source_conformance::conformance::install_native(directory.path(), binary, manifest)
            .unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let mut sender = Producer(
        simulator
            .arg(port.to_string())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut ready = String::new();
    BufReader::new(sender.0.stdout.take().unwrap())
        .read_line(&mut ready)
        .unwrap();
    assert!(ready.starts_with("READY "));
    let mut settings = installation.package.manifest.setup.initial_draft().unwrap();
    configure(&mut settings, ready.trim().strip_prefix("READY ").unwrap());
    let mut policy: SourcePolicy =
        toml::from_str(kyubi_config::installed_sources::DEFAULTS).unwrap();
    policy.interval_ms = poll_ms;
    let definition = SourceDefinition {
        connection: InstalledConnection {
            id: installation.package.manifest.id.clone(),
            adapter: installation.package.manifest.id.clone(),
            version: installation.package.manifest.version.clone(),
            digest: installation.package.digest.clone(),
            runtime: None,
            resource: kyubi_adapter_contract::adapter::ResourceKind::Signals,
            enabled: true,
            settings,
            channels,
            policy,
        },
        runtime_profile: None,
        security: kyubi_config::bootstrap_policy().unwrap().security,
    };
    // Exercise the existing installed host path before the storage-dependent
    // portion, so an overlay guard cannot hide launch/credential/shape errors.
    let factory = kyubi_source_conformance::conformance::installed_factory(
        installation.state.clone(),
        kyubi_core::EdgeId::new("push-source-fixture").unwrap(),
        kyubi_config::bootstrap_policy().unwrap(),
    );
    kyubi_adapter_contract::adapter_capabilities::BrowseFactory::browse(&factory, &definition)
        .await
        .expect("installed package must resolve, open and Browse");
    let mut cases = kyubi_source_conformance::conformance::case_document();
    cases["cases"] = serde_json::json!([{"state":installation.state,"edge":"push-source-fixture","definition":definition,"replay":definition,"history":null}]);
    kyubi_source_conformance::conformance::qualify_cases(&serde_json::to_vec(&cases).unwrap())
        .await;
}
