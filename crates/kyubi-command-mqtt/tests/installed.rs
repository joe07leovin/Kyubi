//! The installed intake package through the gateway's own path: reviewed
//! install, the pinned resolver and the intake-v1 pipe.
#![allow(clippy::unwrap_used)]
use kyubi_adapter_contract::adapter_write::IntakeOpen;
use kyubi_write_process::host::{IntakeEvent, OpenError, PackageIntake};
use std::num::NonZeroUsize;
use std::time::Duration;

fn open(settings: &str) -> IntakeOpen {
    IntakeOpen {
        edge: "intake-check".into(),
        client: "intake-check-gateway".into(),
        username: "gateway".into(),
        password: "secret-canary".into(),
        settings: settings.into(),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_installed_intake_reports_a_down_broker_and_refuses_bad_settings() {
    let root = tempfile::tempdir().unwrap();
    let installed = kyubi_config::packages::qualification::install_native(
        root.path(),
        std::path::Path::new(env!("CARGO_BIN_EXE_kyubi-command-mqtt")),
        kyubi_command_mqtt::package::manifest,
    )
    .unwrap();
    let manifest = &installed.package.manifest;
    let launch = kyubi_config::installed_sources::resolve_native(
        &installed.state,
        &manifest.id,
        &manifest.version,
        &installed.package.digest,
        kyubi_config::bootstrap_policy().unwrap().packages,
    )
    .unwrap();
    let spec = kyubi_process::ProcessSpec {
        executable: launch.executable,
        arguments: launch.arguments,
        environment: launch.data_environment,
        checked: launch.checked,
    };
    let declaration = manifest.command.clone().unwrap();
    let closed = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    // Nothing listens: the package opens, then reports the transport down
    // (once per reconnect wait), and keeps trying by itself.
    let settings =
        format!("broker_host = '127.0.0.1'\nbroker_port = {closed}\nreconnect_ms = 50\n");
    let mut intake = PackageIntake::open(
        spec.clone(),
        declaration.clone(),
        open(&settings),
        NonZeroUsize::MIN,
    )
    .await
    .unwrap();
    for _ in 0..2 {
        let event = tokio::time::timeout(Duration::from_secs(5), intake.next())
            .await
            .unwrap();
        assert_eq!(event, Some(IntakeEvent::Down));
    }
    for settings in [
        "broker_host = 'broker.example'\nbroker_port = 1883\n",
        "broker_host = '127.0.0.1'\nbroker_port = 1883\nunknown = 1\n",
        "broker_host = '127.0.0.1'\nbroker_port = 1883\ntopics = { request = 'a/#', result = 'b' }\n",
        "not toml [",
    ] {
        let refused = PackageIntake::open(
            spec.clone(),
            declaration.clone(),
            open(settings),
            NonZeroUsize::MIN,
        )
        .await
        .unwrap_err();
        assert!(matches!(refused, OpenError::Refused(_)), "{refused:?}");
        assert!(!refused.to_string().contains("secret-canary"));
    }
}
