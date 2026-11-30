//! The installed OPC UA driver package through the gateway's own path:
//! reviewed install, the pinned resolver, the write-v2 pipe.
#![allow(clippy::unwrap_used)]
use kyubi_adapter_contract::adapter_write::DriverOpen;
use kyubi_command_contract::command::{CommandId, CommandRequest};
use kyubi_command_contract::write::{
    NativeWrite, NotSentReason, WriteDriver, WriteOutcome, WriteTimeout,
};
use kyubi_write_process::host::{OpenError, PackageDriver};

const ADDRESS: &str = "nsu=http://microsoft.com/Opc/OpcPlc/ReferenceTest;s=Scalar_Static_Int16";

#[tokio::test(flavor = "multi_thread")]
async fn the_installed_driver_takes_reviewed_settings_and_refuses_what_its_profile_refuses() {
    let root = tempfile::tempdir().unwrap();
    // The point's state folder, as the gateway makes it: the package keeps its fence there.
    std::fs::create_dir_all(root.path().join("pki")).unwrap();
    let installed = kyubi_config::packages::qualification::install_native(
        root.path(),
        std::path::Path::new(env!("CARGO_BIN_EXE_kyubi-opcua-write")),
        kyubi_opcua_write::package::manifest,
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
    let adapter = declaration.adapter.clone().unwrap();
    let closed = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    let device = kyubi_command_contract::testing::target().device.to_string();
    let open = |endpoint: String, document: Option<&str>| DriverOpen {
        device: device.clone(),
        address: ADDRESS.into(),
        endpoint,
        state: root.path().join("pki").display().to_string(),
        acknowledge_insecure: true,
        document: document.map(str::to_owned),
        saved: None,
        encoding: None,
        secrets: Default::default(),
    };
    let endpoint = format!("opc.tcp://127.0.0.1:{closed}");
    // No document: the frozen historical policy, reported for the digest.
    let (mut driver, legacy) = PackageDriver::open(
        spec.clone(),
        declaration.clone(),
        open(endpoint.clone(), None),
    )
    .await
    .unwrap();
    assert!(legacy.contains("disconnect_timeout_ms"), "{legacy}");
    // A document's own table is the reviewed policy.
    let (_, reviewed) = PackageDriver::open(
        spec.clone(),
        declaration.clone(),
        open(endpoint.clone(), Some("[edge]\nid = 'x'\n")),
    )
    .await
    .unwrap();
    assert!(reviewed.contains("disconnect_timeout_ms"));
    // The far side is down: nothing is sent.
    let fixture = kyubi_command_contract::testing::request("o-1");
    let mut target = fixture.target().clone();
    target.adapter = adapter.clone();
    target.address = kyubi_core::ChannelAddress::new(ADDRESS).unwrap();
    let request = CommandRequest::new(
        CommandId::new("o-1").unwrap(),
        target,
        5,
        fixture.context().clone(),
    )
    .unwrap();
    let outcome = driver
        .write(&NativeWrite::from_request(
            &request,
            WriteTimeout::from_millis(2_000).unwrap(),
        ))
        .await;
    assert!(
        matches!(
            outcome,
            WriteOutcome::NotSent(NotSentReason::NotConnected) | WriteOutcome::Uncertain
        ),
        "{outcome:?}"
    );
    // What the simulator profile refuses is refused at open, with its reason.
    for (endpoint, document) in [
        ("opc.tcp://10.0.0.1:4840".to_owned(), None),
        (endpoint.clone(), Some("not toml [")),
        (endpoint, Some("[opcua_write]\ndisconnect_timeout_ms = 0\n")),
    ] {
        let refused =
            PackageDriver::open(spec.clone(), declaration.clone(), open(endpoint, document))
                .await
                .unwrap_err();
        assert!(matches!(refused, OpenError::Refused(_)), "{refused:?}");
    }
}
