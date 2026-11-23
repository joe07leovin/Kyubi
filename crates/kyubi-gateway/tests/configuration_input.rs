//! Normal read-only gateway entry point over disposable configuration and policy state.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use kyubi_adapter_contract::configuration::*;
use kyubi_core::{ActorId, TimestampMs};
use std::{
    num::NonZeroUsize,
    path::Path,
    process::{Command, Output},
};

fn describe(config: &Path, database: Option<&Path>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_kyubi-gateway"));
    command.arg("--config").arg(config).arg("--describe");
    if let Some(path) = database {
        command.arg("--settings-database").arg(path);
    }
    command.output().unwrap()
}
/// The fixture package executable cargo built beside this test.
fn fixture_executable() -> std::path::PathBuf {
    let directory = std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .to_owned();
    std::fs::read_dir(&directory)
        .unwrap()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| {
                    name.starts_with("fixture_package-")
                        && (path.extension().is_none() || name.ends_with(".exe"))
                })
        })
        .max_by_key(|path| std::fs::metadata(path).unwrap().modified().unwrap())
        .expect("build the fixture package target too: cargo test -p kyubi-gateway")
}
/// Install the driver and intake fixture packages once per root through the
/// real review and install transaction; returns the two pins.
fn packages(root: &Path) -> (serde_json::Value, serde_json::Value) {
    use kyubi_config::packages::qualification::{install_candidate, native_candidate};
    let pins = root.join("fixture-pins.json");
    if let Ok(bytes) = std::fs::read(&pins) {
        return serde_json::from_slice(&bytes).unwrap();
    }
    let executable = fixture_executable();
    let install =
        |name: &str,
         argument: &str,
         manifest: fn(
            String,
            String,
            u64,
        )
            -> Result<kyubi_adapter_contract::adapter::AdapterManifest, String>| {
            let candidate = root.join(name);
            native_candidate(&candidate, &executable, |path, sha, bytes| {
                let mut manifest = manifest(path.clone(), sha, bytes)?;
                manifest.entry = kyubi_adapter_contract::adapter::EntryPoint::Native {
                    artifact: path,
                    arguments: vec![argument.into()],
                };
                Ok(manifest)
            })
            .unwrap();
            let installed = install_candidate(&root.join("packages"), &candidate).unwrap();
            serde_json::json!({"adapter": installed.package.manifest.id,
            "version": installed.package.manifest.version, "digest": installed.package.digest})
        };
    let driver = install(
        "driver-candidate",
        "--serve-driver",
        kyubi_opcua_write::package::manifest,
    );
    let mut intake = install(
        "intake-candidate",
        "--serve-intake",
        kyubi_command_mqtt::package::manifest,
    );
    intake["settings"] = serde_json::json!({"broker_host": "127.0.0.1", "broker_port": 1883});
    std::fs::write(&pins, serde_json::to_vec(&(&driver, &intake)).unwrap()).unwrap();
    (driver, intake)
}
fn fixture(root: &Path) -> Vec<u8> {
    let (driver, intake) = packages(root);
    toml::to_string(&serde_json::json!({
        "edge": "input-check",
        "write_dir": root.join("write"), "raw_dir": root.join("raw"),
        "packages": root.join("packages"), "driver_dir": root.join("pki"),
        "kill_switch": root.join("kill"),
        "acknowledge_insecure_simulator": true,
        "gateway_user": "gateway", "username": "env:KYUBI_DISPOSABLE_USERNAME", "password": "env:KYUBI_DISPOSABLE_PASSWORD",
        "requesters": ["requester"], "approvers": ["approver"],
        "driver": driver, "intake": intake,
        "points": [{
            "alias": "point", "device": "opc-plc",
            "endpoint": "opc.tcp://127.0.0.1:50000",
            "address": "nsu=http://microsoft.com/Opc/OpcPlc/ReferenceTest;s=Scalar_Static_Int16",
            "minimum": -100, "maximum": 100, "max_step": 10,
            "ttl_ms": 1000, "observation_age_ms": 1000,
            "write_timeout_ms": 1000, "confirmation_timeout_ms": 1000
        }]
    }))
    .unwrap()
    .into_bytes()
}
#[test]
fn describe_consumes_reviewed_byte_budget_and_preserves_digest_after_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("gateway.toml");
    let bytes = fixture(dir.path());
    std::fs::write(&config, &bytes).unwrap();
    let old = describe(&config, None);
    assert!(
        old.status.success(),
        "{}",
        String::from_utf8_lossy(&old.stderr)
    );
    let path = dir.path().join("settings.db");
    let mut policy = kyubi_config::bootstrap_policy().unwrap();
    policy.runtime.runtime_input_max_bytes = NonZeroUsize::new(bytes.len() - 1).unwrap();
    let mut store = kyubi_config::Database::open(&path, policy, TimestampMs::new(1)).unwrap();
    let initial = store.snapshot().unwrap();
    drop(store);
    let refused = describe(&config, Some(&path));
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("byte budget"));
    policy.runtime.runtime_input_max_bytes = NonZeroUsize::new(bytes.len()).unwrap();
    store = kyubi_config::Database::open(&path, policy, TimestampMs::new(2)).unwrap();
    let updated = store
        .update(
            initial.revision,
            policy,
            ActorId::new("input-check").unwrap(),
            TimestampMs::new(2),
        )
        .unwrap();
    assert_eq!(
        store.update(
            initial.revision,
            policy,
            ActorId::new("stale-editor").unwrap(),
            TimestampMs::new(3)
        ),
        Err(ConfigurationError::Stale)
    );
    drop(store);
    let admitted = describe(&config, Some(&path));
    assert!(
        admitted.status.success(),
        "{}",
        String::from_utf8_lossy(&admitted.stderr)
    );
    assert_eq!(admitted.stdout, old.stdout);
    assert_eq!(std::fs::read(&config).unwrap(), bytes);
    assert_eq!(
        kyubi_config::Database::read(&path)
            .unwrap()
            .snapshot()
            .unwrap(),
        updated
    );
    for effect in ["write", "raw", "pki", "kill"] {
        assert!(!dir.path().join(effect).exists());
    }
}
#[test]
fn describe_rejects_selected_missing_or_corrupt_store_instead_of_using_defaults() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("gateway.toml");
    std::fs::write(&config, fixture(dir.path())).unwrap();
    let database = dir.path().join("settings.db");
    assert!(!describe(&config, Some(&database)).status.success());
    assert!(!database.exists());
    let corrupt = b"disposable invalid database";
    std::fs::write(&database, corrupt).unwrap();
    assert!(!describe(&config, Some(&database)).status.success());
    assert_eq!(std::fs::read(&database).unwrap(), corrupt);
    assert!(!dir.path().join("write").exists());
}
#[test]
fn describe_never_echoes_invalid_input_and_rejects_nonregular_missing_or_non_utf8() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("invalid.toml");
    for bytes in [
        b"edge = 'redaction-canary'\nedge = 'redaction-canary'\n".as_slice(),
        b"edge = ['redaction-canary']\n",
        b"\xff\xfegateway-canary",
    ] {
        std::fs::write(&config, bytes).unwrap();
        let result = describe(&config, None);
        assert!(!result.status.success());
        let message = String::from_utf8_lossy(&result.stderr);
        assert!(!message.contains("canary"), "{message}");
        assert!(!message.contains("edge ="), "{message}");
        assert_eq!(std::fs::read(&config).unwrap(), bytes);
    }
    assert!(!describe(dir.path(), None).status.success());
    assert!(
        !describe(&dir.path().join("missing.toml"), None)
            .status
            .success()
    );
}

#[tokio::test]
async fn describe_pins_a_verified_workspace_and_exposes_its_captured_driver_policy() {
    use kyubi_adapter_contract::connection_setup::ConfigurationSettingsOwner as _;
    use kyubi_config::workspace_snapshot::{bundles_dir, digest, revision_digest};
    use kyubi_context_contract::context_audit::{ApprovedBy, MappingChange, Provenance};
    use kyubi_core::{EdgeId, LogId, LogStore as _, Record};
    use kyubi_opcua_common::write_settings::WriteSettingsOwner;
    use kyubi_wal::{LogMode, Sealing, WalConfig, WalWriter};
    use std::sync::Arc;
    struct Quiet;
    impl kyubi_core::AlarmSink for Quiet {
        fn raise(&self, _: kyubi_core::Alarm) {}
    }
    let dir = tempfile::tempdir().unwrap();
    let gateway = dir.path().join("gateway.toml");
    std::fs::write(&gateway, fixture(dir.path())).unwrap();
    let before = describe(&gateway, None);
    assert!(before.status.success());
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
    let collection=serde_json::to_vec(&serde_json::json!({"version":1,"config_digest":digest(base_bytes),"devices":[],"component_settings":[draft]})).unwrap();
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
    .plaintext("test fixture")
    .build()
    .unwrap();
    let mut writer = WalWriter::<Sealing>::open(config).await.unwrap();
    writer
        .append(vec![
            Record::of(&MappingChange {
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
            })
            .unwrap(),
        ])
        .await
        .unwrap();
    writer.close().await.unwrap();
    let selected = || {
        Command::new(env!("CARGO_BIN_EXE_kyubi-gateway"))
            .arg("--config")
            .arg(&gateway)
            .arg("--workspace-config")
            .arg(&base)
            .arg("--workspace-store")
            .arg(&store)
            .arg("--describe")
            .output()
            .unwrap()
    };
    let active = selected();
    assert!(
        active.status.success(),
        "{}",
        String::from_utf8_lossy(&active.stderr)
    );
    let description: serde_json::Value = serde_json::from_slice(&active.stdout).unwrap();
    assert_eq!(
        description["operatingPolicy"]["settings"]["point"]["disconnect_timeout_ms"],
        7
    );
    assert_eq!(
        description["operatingPolicy"]["settings"]["point"]["sdk"]["max_incoming_chunk_size"],
        24576
    );
    assert_eq!(description["operatingPolicy"]["revision"], revision);
    assert_ne!(
        description["policyDigest"],
        serde_json::from_slice::<serde_json::Value>(&before.stdout).unwrap()["policyDigest"]
    );
    assert_eq!(selected().stdout, active.stdout);
    std::fs::write(&base, b"changed").unwrap();
    assert!(!selected().status.success());
    std::fs::write(&base, base_bytes).unwrap();
    std::fs::write(folder.join("mapping.csv"), b"tampered").unwrap();
    assert!(!selected().status.success());
    assert!(!dir.path().join("write").exists());
    assert!(!dir.path().join("raw").exists());
    assert!(!dir.path().join("pki").exists());
}

#[test]
fn ordinary_gateway_toml_cannot_supply_internal_verified_operating_state() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("gateway.toml");
    let mut bytes = b"resolved_operating = 'unreviewed-policy-canary'\n".to_vec();
    bytes.extend_from_slice(&fixture(dir.path()));
    std::fs::write(&path, bytes).unwrap();
    let result = describe(&path, None);
    assert!(!result.status.success());
    assert!(!String::from_utf8_lossy(&result.stderr).contains("canary"));
}

/// Explicit failure rehearsal only; ordinary scoped gates do not start Docker.
#[ignore = "broker dispatch rehearsal; run python tools/checks.py tests rehearsals with fixture settings"]
#[tokio::test]
async fn configured_broker_dispatch_uses_reviewed_settings() {
    use kyubi_command_contract::command_execution::{ExecutionEvent, ExecutionResult};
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
    let broker = std::env::var_os("KYUBI_TEST_WRITE_OWNER_BROKER")
        .unwrap_or_else(|| panic!("set KYUBI_TEST_WRITE_OWNER_BROKER for this explicit rehearsal"));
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
    let mut document: toml::Value =
        toml::from_str(std::str::from_utf8(&fixture(&root)).unwrap()).unwrap();
    document["edge"] = toml::Value::String(edge.to_string());
    document["intake"]["settings"]["broker_port"] = toml::Value::Integer(i64::from(broker_port));
    document["points"][0]["endpoint"] = toml::Value::String(endpoint.clone());
    document["points"][0]["observation_age_ms"] = toml::Value::Integer(60_000);
    document["points"][0]["ttl_ms"] = toml::Value::Integer(30_000);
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
    let described = Command::new(env!("CARGO_BIN_EXE_kyubi-gateway"))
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
        described["operatingPolicy"]["settings"]["point"]["disconnect_timeout_ms"],
        7
    );
    assert_eq!(
        described["operatingPolicy"]["settings"]["point"]["sdk"]["max_incoming_chunk_size"],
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
    .plaintext("test fixture")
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
        channel: kyubi_command_contract::testing::target(),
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
        Command::new(env!("CARGO_BIN_EXE_kyubi-gateway"))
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
    .plaintext("test fixture")
    .build()
    .unwrap();
    let writer = WalWriter::<Sealing>::open(write_config.clone())
        .await
        .unwrap();
    let policy = kyubi_config::bootstrap_policy().unwrap();
    let replay = kyubi_command::CommandCoordinator::open(
        writer,
        kyubi_command::LedgerLimits::new(policy.gateway.ledger_capacity.get()).unwrap(),
    )
    .await
    .unwrap();
    replay.into_store().close().await.unwrap();
    let reader = WalReader::open_detached(write_config).unwrap();
    let rows = reader
        .rows_since_blocking(None, Limit::new(100).unwrap())
        .unwrap();
    assert!(rows.iter().any(|row| {
        row.record()
            .open::<kyubi_command_contract::command::CommandAudit>()
            .is_some_and(|audit| audit.is_ok_and(|audit| audit.is_approved()))
    }));
    assert!(rows.iter().any(|row| {
        row.record()
            .open::<kyubi_command_contract::command_execution::CommandExecutionRecord>()
            .is_some_and(|record| {
                record.is_ok_and(|record| {
                    matches!(
                        record.event(),
                        ExecutionEvent::Result {
                            outcome: ExecutionResult::NotSent | ExecutionResult::Uncertain,
                            ..
                        }
                    )
                })
            })
    }));
    assert!(!rows.iter().any(|row| {
        row.record()
            .open::<kyubi_command_contract::command_execution::CommandExecutionRecord>()
            .is_some_and(|record| {
                record.is_ok_and(|record| {
                    matches!(
                        record.event(),
                        ExecutionEvent::Confirmed { .. }
                            | ExecutionEvent::Result {
                                outcome: ExecutionResult::Accepted(_),
                                ..
                            }
                    )
                })
            })
    }));
    let head = reader.durable_head().unwrap().unwrap();
    std::fs::write(root.join("evidence.txt"),format!("Hello receive buffer: {receive}\nWrite audit records: {}\nAcknowledged head: {} {}\nIndependent approval and failure verified; no Write service was possible.\n",rows.len(),head.id().get(),head.hash())).unwrap();
    println!(
        "Verified normal CLI/file review -> MQTT request and independent approval -> native Hello {receive}; write audit head {} {}. Disposable evidence: {}",
        head.id().get(),
        head.hash(),
        root.display()
    );
}
