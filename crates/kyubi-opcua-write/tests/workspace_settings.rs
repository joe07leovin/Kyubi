//! Reviewed OPC UA driver settings reach the gateway through the package's own
//! settings owner: the gateway pins them, binds them into its digest and never
//! interprets them.
#![allow(clippy::unwrap_used)]
use kyubi_config::workspace_snapshot::{bundles_dir, digest, revision_digest};
use kyubi_core::connection_setup::ConfigurationSettingsOwner as _;
use kyubi_core::{
    ActorId, ApprovedBy, EdgeId, LogId, LogStore as _, MappingChange, Provenance, Record,
    TimestampMs,
};
use kyubi_opcua_common::write_settings::WriteSettingsOwner;
use kyubi_wal::{LogMode, Sealing, WalConfig, WalWriter};
use std::sync::Arc;

struct Quiet;
impl kyubi_core::AlarmSink for Quiet {
    fn raise(&self, _: kyubi_core::Alarm) {}
}

#[tokio::test]
async fn reviewed_workspace_settings_are_pinned_into_the_policy_digest() {
    let dir = tempfile::tempdir().unwrap();
    let install = dir.path().join("install");
    std::fs::create_dir_all(&install).unwrap();
    let installed = kyubi_gateway::conformance::install_native(
        &install,
        std::path::Path::new(env!("CARGO_BIN_EXE_kyubi-opcua-write")),
        kyubi_opcua_write::manifest,
    )
    .unwrap();
    let gateway = dir.path().join("gateway.toml");
    let document = serde_json::json!({
        "edge": "input-check",
        "write_dir": dir.path().join("write"), "raw_dir": dir.path().join("raw"),
        "data_dir": dir.path().join("data"), "packages_dir": installed.state,
        "kill_switch": dir.path().join("kill"), "acknowledge_insecure_simulator": true,
        "broker_host": "127.0.0.1", "broker_port": 1883, "gateway_user": "gateway",
        "username": "env:KYUBI_DISPOSABLE_USERNAME", "password": "env:KYUBI_DISPOSABLE_PASSWORD",
        "requesters": ["requester"], "approvers": ["approver"],
        "writers": [{"package": installed.package.manifest.id, "digest": installed.package.digest}],
        "points": [{
            "alias": "point", "package": installed.package.manifest.id, "device": "plc",
            "endpoint": "opc.tcp://127.0.0.1:50000",
            "address": "nsu=urn:kyubi:fixture;s=Scalar_Static_Int16",
            "minimum": -100, "maximum": 100, "max_step": 10,
            "ttl_ms": 1000, "observation_age_ms": 1000,
            "write_timeout_ms": 1000, "confirmation_timeout_ms": 1000
        }]
    });
    std::fs::write(&gateway, toml::to_string(&document).unwrap()).unwrap();
    let policy = kyubi_config::bootstrap_policy().unwrap();
    let load = || kyubi_gateway::config::Config::load(&gateway, &policy);
    let before = load().await.unwrap().describe().unwrap();
    assert!(before.get("operatingPolicy").is_none());
    let base = dir.path().join("channels.toml");
    let base_bytes = b"[edge]\nid='input-check'\n";
    std::fs::write(&base, base_bytes).unwrap();
    let store = dir.path().join("mapping.csv");
    let folder = bundles_dir(&store).join("0001");
    std::fs::create_dir_all(&folder).unwrap();
    let mut draft = WriteSettingsOwner.read("").unwrap();
    draft
        .values
        .insert("disconnect_timeout_ms".into(), "7".into());
    draft
        .values
        .insert("sdk_max_incoming_chunk_size".into(), "24576".into());
    let collection = serde_json::to_vec(&serde_json::json!({"version":1,"config_digest":digest(base_bytes),"devices":[],"component_settings":[draft]})).unwrap();
    let mapping = b"mapping fixture";
    std::fs::write(folder.join("mapping.csv"), mapping).unwrap();
    std::fs::write(folder.join("collection.json"), &collection).unwrap();
    std::fs::write(bundles_dir(&store).join("current"), "0001\n").unwrap();
    let revision = revision_digest(mapping, None, &collection);
    let config = WalConfig::builder(
        dir.path().join("mapping-history"),
        LogId::mapping(EdgeId::new("input-check").unwrap()),
        LogMode::Sealing,
        Arc::new(Quiet),
    )
    .build()
    .unwrap();
    let mut writer = WalWriter::<Sealing>::open(config).await.unwrap();
    writer
        .append(vec![Record::MappingChange(MappingChange {
            by: ActorId::new("fixture-reviewer").unwrap(),
            at: TimestampMs::new(1),
            file: "fixture".into(),
            added: 0,
            changed: 0,
            removed: 0,
            approved: ApprovedBy::default(),
            provenance: Some(Provenance {
                transaction: "fixture".into(),
                bundle: "0001".into(),
                digest: revision.clone(),
            }),
        })])
        .await
        .unwrap();
    writer.close().await.unwrap();
    let selected = || async {
        let mut config = load().await?;
        config.select_workspace(&base, &store, &policy).await?;
        config.describe()
    };
    let active = selected().await.unwrap();
    let settings = &active["operatingPolicy"]["packages"]["native-opcua-write"];
    assert_eq!(settings["disconnect_timeout_ms"], 7);
    assert_eq!(settings["sdk"]["max_incoming_chunk_size"], 24576);
    assert_eq!(active["operatingPolicy"]["revision"], revision);
    assert_ne!(active["policyDigest"], before["policyDigest"]);
    assert_eq!(selected().await.unwrap(), active);
    std::fs::write(&base, b"changed").unwrap();
    assert!(selected().await.is_err());
    std::fs::write(&base, base_bytes).unwrap();
    std::fs::write(folder.join("mapping.csv"), b"tampered").unwrap();
    assert!(selected().await.is_err());
    for effect in ["write", "raw", "data", "kill"] {
        assert!(!dir.path().join(effect).exists(), "{effect}");
    }
}

const ADDRESS: &str = "nsu=http://microsoft.com/Opc/OpcPlc/ReferenceTest;s=Scalar_Static_Int16";
use std::process::Command;
/// Explicit failure rehearsal only; ordinary scoped gates do not start Docker.
#[tokio::test]
async fn configured_broker_dispatch_uses_reviewed_settings() {
    use kyubi_core::command_execution::{ExecutionEvent, ExecutionResult};
    use kyubi_core::source_lifecycle::{
        SourceHistory, SourceLifecycle, SourceTransition, source_origin,
    };
    use kyubi_core::{
        DeviceId, EdgeId, Hash32, Limit, LogId, LogStore as _, MonoNs, Payload, QualityClass,
        RawReading, Record, RunId, SourceQuality,
    };
    use kyubi_wal::{LogMode, Sealing, WalConfig, WalReader, WalWriter};
    use std::{
        process::Stdio,
        sync::Arc,
        time::{Duration, Instant, SystemTime, UNIX_EPOCH},
    };
    use tokio::io::AsyncReadExt as _;
    let (Some(broker), Some(gateway_binary)) = (
        std::env::var_os("KYUBI_TEST_WRITE_OWNER_BROKER"),
        std::env::var_os("KYUBI_TEST_GATEWAY_BINARY"),
    ) else {
        eprintln!(
            "Explicit broker dispatch rehearsal not selected; no runtime qualification claimed."
        );
        return;
    };
    let root = std::path::PathBuf::from(std::env::var_os("KYUBI_TEST_WRITE_OWNER_OUT").unwrap());
    assert!(
        !root.exists(),
        "Failure rehearsal requires a new disposable directory"
    );
    std::fs::create_dir_all(&root).unwrap();
    let credentials =
        std::path::PathBuf::from(std::env::var_os("KYUBI_TEST_WRITE_OWNER_CREDENTIALS").unwrap());
    kyubi_fs::owner_only(&credentials).unwrap();
    let passwords: serde_json::Value =
        serde_json::from_slice(&std::fs::read(credentials).unwrap()).unwrap();
    let kyubi = std::env::var_os("KYUBI_TEST_KYUBI_BINARY").unwrap();
    let broker_port = std::env::var("KYUBI_TEST_WRITE_OWNER_BROKER_PORT")
        .unwrap()
        .parse::<u16>()
        .unwrap();
    let edge = EdgeId::new("write-owner-runtime-check").unwrap();
    let peer = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("opc.tcp://{}", peer.local_addr().unwrap());
    let hello = tokio::spawn(async move {
        let (mut socket, _) = peer.accept().await.unwrap();
        let mut header = [0; 8];
        socket.read_exact(&mut header).await.unwrap();
        assert_eq!(&header[..4], b"HELF");
        let len = u32::from_le_bytes(header[4..8].try_into().unwrap()) as usize;
        assert!(len < 1024);
        let mut body = vec![0; len - header.len()];
        socket.read_exact(&mut body).await.unwrap();
        // No ACK/channel/endpoints response is ever supplied: Write is impossible.
        body
    });
    let base = root.join("channels.toml");
    let state = root.join("state");
    std::fs::write(&base,toml::to_string(&serde_json::json!({"edge":{"id":edge.as_str(),"state_dir":state,"log_dir":root.join("raw")},"opcua":{"device":[]}})).unwrap()).unwrap();
    let candidate = root.join("driver.toml");
    let invoke = |args: &[&str]| {
        let result = Command::new(&kyubi)
            .arg("--config")
            .arg(&base)
            .args(args)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        String::from_utf8(result.stdout).unwrap()
    };
    invoke(&[
        "workspace",
        "settings",
        "export",
        "--owner",
        "kyubi-opcua-write-native",
        "--out",
        candidate.to_str().unwrap(),
    ]);
    let edited = std::fs::read_to_string(&candidate)
        .unwrap()
        .replace(
            "disconnect_timeout_ms = \"500\"",
            "disconnect_timeout_ms = \"7\"",
        )
        .replace(
            "sdk_max_incoming_chunk_size = \"65535\"",
            "sdk_max_incoming_chunk_size = \"24576\"",
        );
    std::fs::write(&candidate, edited).unwrap();
    let review = invoke(&[
        "workspace",
        "settings",
        "apply",
        candidate.to_str().unwrap(),
    ]);
    std::fs::write(root.join("settings-review.log"), &review).unwrap();
    let review = review
        .lines()
        .find_map(|line| line.strip_prefix("Settings review: "))
        .unwrap();
    invoke(&[
        "workspace",
        "settings",
        "apply",
        candidate.to_str().unwrap(),
        "--confirm",
        review,
    ]);
    let config = root.join("gateway.toml");
    let install = root.join("install");
    std::fs::create_dir_all(&install).unwrap();
    let installed = kyubi_gateway::conformance::install_native(
        &install,
        std::path::Path::new(env!("CARGO_BIN_EXE_kyubi-opcua-write")),
        kyubi_opcua_write::manifest,
    )
    .unwrap();
    let document = serde_json::json!({
        "edge": edge.as_str(),
        "write_dir": root.join("write"), "raw_dir": root.join("raw"),
        "data_dir": root.join("data"), "packages_dir": installed.state,
        "kill_switch": root.join("kill"), "acknowledge_insecure_simulator": true,
        "broker_host": "127.0.0.1", "broker_port": broker_port, "gateway_user": "gateway",
        "username": "env:KYUBI_DISPOSABLE_USERNAME", "password": "env:KYUBI_DISPOSABLE_PASSWORD",
        "requesters": ["requester"], "approvers": ["approver"],
        "writers": [{"package": installed.package.manifest.id, "digest": installed.package.digest}],
        "points": [{
            "alias": "point", "package": installed.package.manifest.id, "device": "opc-plc",
            "endpoint": endpoint.clone(), "address": ADDRESS,
            "minimum": -100, "maximum": 100, "max_step": 10,
            "ttl_ms": 30000, "observation_age_ms": 60000,
            "write_timeout_ms": 1000, "confirmation_timeout_ms": 1000
        }]
    });
    std::fs::write(&config, toml::to_string(&document).unwrap()).unwrap();
    std::fs::write(root.join("kill"), "off\n").unwrap();
    let store = state.join("mapping.csv");
    let args = [
        "--config",
        config.to_str().unwrap(),
        "--workspace-config",
        base.to_str().unwrap(),
        "--workspace-store",
        store.to_str().unwrap(),
    ];
    let described = Command::new(&gateway_binary)
        .args(args)
        .arg("--describe")
        .output()
        .unwrap();
    assert!(
        described.status.success(),
        "{}",
        String::from_utf8_lossy(&described.stderr)
    );
    std::fs::write(root.join("captured-policy.json"), &described.stdout).unwrap();
    let described: serde_json::Value = serde_json::from_slice(&described.stdout).unwrap();
    assert_eq!(
        described["operatingPolicy"]["settings"]["disconnect_timeout_ms"],
        7
    );
    assert_eq!(
        described["operatingPolicy"]["settings"]["sdk"]["max_incoming_chunk_size"],
        24576
    );
    struct Quiet;
    impl kyubi_core::AlarmSink for Quiet {
        fn raise(&self, _: kyubi_core::Alarm) {}
    }
    let now = || {
        TimestampMs::new(
            i64::try_from(
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_millis(),
            )
            .unwrap(),
        )
    };
    let raw_config = WalConfig::builder(
        root.join("raw"),
        LogId::raw(edge.clone()),
        LogMode::Sealing,
        Arc::new(Quiet),
    )
    .build()
    .unwrap();
    let mut raw = WalWriter::<Sealing>::open(raw_config).await.unwrap();
    let opened = raw
        .append(vec![Record::SourceLifecycle(SourceLifecycle {
            by: ActorId::new("fixture-source").unwrap(),
            device: DeviceId::new("opc-plc").unwrap(),
            origin: source_origin("opcua", &endpoint),
            selected: Hash32::from_bytes([1; 32]),
            history: SourceHistory::ThisEpoch,
            at: now(),
            transition: SourceTransition::Opened,
        })])
        .await
        .unwrap()[0]
        .id();
    raw.append(vec![Record::RawPayload(RawReading {
        channel: kyubi_core::SourceChannel {
            device: DeviceId::new("opc-plc").unwrap(),
            adapter: kyubi_opcua_write::declaration().unwrap().namespace,
            address: kyubi_core::ChannelAddress::new(ADDRESS).unwrap(),
            encoding: kyubi_core::PayloadEncoding::I16Be,
        },
        payload: Payload::from(42_i16.to_be_bytes().to_vec()),
        run: RunId::new(opened.get()),
        t_wall: now(),
        t_mono: MonoNs::new(1),
        t_origin: None,
        source_id: None,
        source_quality: Some(SourceQuality {
            class: QualityClass::Good,
            native: Some(0),
        }),
        late: None,
    })])
    .await
    .unwrap();
    raw.close().await.unwrap();
    struct OwnedChild(std::process::Child);
    impl Drop for OwnedChild {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let log_path = root.join("gateway.log");
    let log = std::fs::File::create(&log_path).unwrap();
    let mut gateway = OwnedChild(
        Command::new(&gateway_binary)
            .args(args)
            .env("KYUBI_DISPOSABLE_USERNAME", "gateway")
            .env(
                "KYUBI_DISPOSABLE_PASSWORD",
                passwords["gateway"].as_str().unwrap(),
            )
            .stdout(Stdio::from(log.try_clone().unwrap()))
            .stderr(Stdio::from(log))
            .spawn()
            .unwrap(),
    );
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        assert!(
            gateway.0.try_wait().unwrap().is_none(),
            "Gateway exited; inspect disposable gateway.log"
        );
        let logged = Command::new("docker")
            .arg("logs")
            .arg(&broker)
            .output()
            .unwrap();
        let logs = String::from_utf8_lossy(&logged.stdout).to_string()
            + &String::from_utf8_lossy(&logged.stderr);
        if logs.contains("kyubi-command/write-owner-runtime-check/+/+") {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "Gateway did not subscribe to fixture broker"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let publish = |actor: &str, action: &str, body: serde_json::Value| {
        let result = Command::new("docker")
            .arg("exec")
            .arg(&broker)
            .args([
                "mosquitto_pub",
                "-h",
                "127.0.0.1",
                "-p",
                "1883",
                "-q",
                "1",
                "-u",
                actor,
                "-P",
            ])
            .arg(passwords[actor].as_str().unwrap())
            .args([
                "-t",
                &format!("kyubi-command/{edge}/{actor}/{action}"),
                "-m",
                &body.to_string(),
            ])
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "Fixture publication failed (credentials are not logged)"
        );
    };
    let issued = now().get();
    let id = "sdk-runtime-check";
    publish(
        "requester",
        "request",
        serde_json::json!({"id":id,"target":"point","value":43,"issued_at_ms":issued,"expires_at_ms":issued+30_000,"policy_digest":described["policyDigest"],"reason":"SDK failure rehearsal"}),
    );
    loop {
        let log = std::fs::read_to_string(&log_path).unwrap();
        if log
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .any(|line| line["id"] == id && line["state"] == "Pending")
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "Request did not become durably Pending"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    publish(
        "approver",
        "approve",
        serde_json::json!({"id":id,"policy_digest":described["policyDigest"]}),
    );
    let hello = tokio::time::timeout(Duration::from_secs(10), hello)
        .await
        .unwrap()
        .unwrap();
    let receive = u32::from_le_bytes(hello[4..8].try_into().unwrap());
    assert_eq!(receive, 24576);
    std::fs::write(root.join("native-hello.bin"), hello).unwrap();
    loop {
        let log = std::fs::read_to_string(&log_path).unwrap();
        if log
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .any(|line| {
                line["id"] == id && (line["state"] == "Failed" || line["state"] == "Uncertain")
            })
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "Failure outcome was not durably reported"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    // Deliberate owned-process failure, followed by existing WAL recovery on disposable state.
    drop(gateway);
    let write_config = WalConfig::builder(
        root.join("write"),
        LogId::write(edge),
        LogMode::Sealing,
        Arc::new(Quiet),
    )
    .build()
    .unwrap();
    let writer = WalWriter::<Sealing>::open(write_config.clone())
        .await
        .unwrap();
    let policy = kyubi_config::bootstrap_policy().unwrap();
    let replay = kyubi_command::CommandCoordinator::open(
        writer,
        kyubi_command::LedgerLimits::within(policy.gateway.ledger_capacity.get(), 10_000).unwrap(),
    )
    .await
    .unwrap();
    replay.into_store().close().await.unwrap();
    let reader = WalReader::open_detached(write_config).unwrap();
    let rows = reader
        .rows_since_blocking(None, Limit::new(100).unwrap())
        .unwrap();
    assert!(
        rows.iter()
            .any(|row| matches!(row.record(),Record::CommandAudit(audit) if audit.is_approved()))
    );
    assert!(rows.iter().any(|row|matches!(row.record(),Record::CommandExecution(record) if matches!(record.event(),ExecutionEvent::Result {outcome:ExecutionResult::NotSent|ExecutionResult::Uncertain,..}))));
    assert!(!rows.iter().any(|row|matches!(row.record(),Record::CommandExecution(record) if matches!(record.event(),ExecutionEvent::Confirmed {..}|ExecutionEvent::Result {outcome:ExecutionResult::Accepted(_),..}))));
    let head = reader.durable_head().unwrap().unwrap();
    std::fs::write(root.join("evidence.txt"),format!("Hello receive buffer: {receive}\nWrite audit records: {}\nAcknowledged head: {} {}\nIndependent approval and failure verified; no Write service was possible.\n",rows.len(),head.id().get(),head.hash())).unwrap();
    println!(
        "Verified normal CLI/file review -> MQTT request and independent approval -> native Hello {receive}; write audit head {} {}. Disposable evidence: {}",
        head.id().get(),
        head.hash(),
        root.display()
    );
}
