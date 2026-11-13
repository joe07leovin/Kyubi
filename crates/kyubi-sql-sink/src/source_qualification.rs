//! Fixture composition around the unchanged source conformance exercise, with explicit test credentials.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use kyubi_core::{
    adapter::AdapterManifest,
    adapter_capabilities::{SourceContext, SourceDefinition},
    adapter_source::*,
    credentials::{CredentialValues, SecretValue},
    installed_sources::{InstalledConnection, SourcePolicy},
    source_lifecycle::*,
    *,
};
use kyubi_source_process::{Factory, Host, Limits, conformance};
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader},
    path::Path,
    process::{Child, Command, Stdio},
    sync::Arc,
    time::Duration,
};
struct Owned(Child);
impl Drop for Owned {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
struct Alarms;
impl AlarmSink for Alarms {
    fn raise(&self, _: Alarm) {}
}
#[derive(Debug)]
struct Links;
impl operations::LinkObserver for Links {
    fn link(&self, _: operations::LinkState) {}
}
fn expand(value: &str, variables: &BTreeMap<&str, String>) -> String {
    let mut out = value.to_owned();
    for (name, replacement) in variables {
        out = out.replace(&format!("{{{name}}}"), replacement);
    }
    out
}
/// Install a genuine native artifact and call the unchanged fault/rate/WAL qualification.
/// The fixture never resolves real environment credentials; values are explicit synthetic inputs.
pub async fn qualify(
    binary: &Path,
    manifest: impl Fn(String, String, u64) -> Result<AdapterManifest, String>,
    smoke: &Path,
    case_id: &str,
) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let directory = tempfile::tempdir().unwrap();
    let document: toml::Value = toml::from_str(&std::fs::read_to_string(smoke).unwrap()).unwrap();
    let case = document["case"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"].as_str() == Some(case_id))
        .unwrap();
    let python = std::env::var_os("KYUBI_TEST_PLUGIN_PYTHON").unwrap_or_else(|| "python3".into());
    let mut variables = BTreeMap::from([
        ("root", root.display().to_string()),
        ("work", directory.path().display().to_string()),
        ("python", python.to_string_lossy().into_owned()),
        ("port", "0".into()),
        (
            "receipts",
            directory
                .path()
                .join("receipts.jsonl")
                .display()
                .to_string(),
        ),
        ("suffix", if cfg!(windows) { ".exe" } else { "" }.into()),
    ]);
    let argv = case["simulator_command"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| expand(v.as_str().unwrap(), &variables))
        .collect::<Vec<_>>();
    let mut owned = Owned(
        Command::new(&argv[0])
            .args(&argv[1..])
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap(),
    );
    let mut ready = String::new();
    BufReader::new(owned.0.stdout.take().unwrap())
        .read_line(&mut ready)
        .unwrap();
    let endpoint = ready.trim().strip_prefix("READY ").unwrap();
    variables.insert("endpoint", endpoint.into());
    if let Some((_, port)) = endpoint.rsplit_once(':') {
        variables.insert("port", port.into());
    }
    let installed = conformance::install_native(directory.path(), binary, manifest).unwrap();
    let mut settings = installed.package.manifest.setup.initial_draft().unwrap();
    for (key, value) in case["settings"].as_table().unwrap() {
        settings
            .values
            .insert(key.clone(), expand(value.as_str().unwrap(), &variables));
    }
    let mut secrets = CredentialValues::new();
    for field in &installed.package.manifest.credentials {
        if settings
            .values
            .get(&field.field)
            .is_some_and(|v| !v.is_empty())
        {
            secrets.insert(
                field.field.clone(),
                SecretValue::new(
                    if field.field == "username" {
                        "source_reader"
                    } else {
                        "fixture-secret"
                    }
                    .into(),
                    field.value_max_bytes,
                )
                .unwrap(),
            );
        }
    }
    let channels: Vec<WireChannel> = case["channels"].clone().try_into().unwrap();
    let policy = kyubi_config::bootstrap_policy().unwrap();
    let cases = conformance::case_document();
    let mut source_policy: SourcePolicy =
        toml::from_str(kyubi_config::installed_sources::DEFAULTS).unwrap();
    source_policy.interval_ms = u64::try_from(case["policy"]["interval_ms"].as_integer().unwrap())
        .unwrap()
        .try_into()
        .unwrap();
    source_policy.outage_heartbeat_ms = cases["outage_heartbeat_ms"]
        .as_u64()
        .unwrap()
        .try_into()
        .unwrap();
    let definition = SourceDefinition {
        connection: InstalledConnection {
            id: case_id.into(),
            adapter: installed.package.manifest.id.clone(),
            version: installed.package.manifest.version.clone(),
            digest: installed.package.digest.clone(),
            runtime: None,
            resource: kyubi_core::adapter::ResourceKind::Signals,
            enabled: true,
            settings,
            channels,
            policy: source_policy.clone(),
        },
        runtime_profile: None,
        security: policy.security,
    };
    let state = installed.state.clone();
    let artifact = installed.artifact.clone();
    let package = installed.package.clone();
    let admission =
        Arc::new(kyubi_process::Admission::new(policy.runtime.max_source_workers).unwrap());
    let factory = Factory::new(move |instance, _, _| {
        let data = state.join("adapter-data").join(&instance.id);
        let mut environment = kyubi_config::installed_sources::environment(&data.join("temporary"))
            .map_err(|_| SourceError::Configuration("fixture environment".into()))?;
        environment.insert(DATA_DIRECTORY_ENV.into(), data.into_os_string());
        let spec = kyubi_process::ProcessSpec {
            executable: artifact.clone(),
            arguments: vec![
                "--request-bytes".into(),
                source_policy.request_bytes.to_string().into(),
                "--reply-bytes".into(),
                source_policy.response_bytes.to_string().into(),
                "--json-depth".into(),
                source_policy.json_depth.to_string().into(),
            ],
            environment,
        };
        Host::new(
            spec,
            package.clone(),
            Limits {
                request_timeout_ms: source_policy.request_timeout_ms,
                close_timeout_ms: source_policy.close_timeout_ms,
                request_bytes: source_policy.request_bytes,
                response_bytes: source_policy.response_bytes,
                io_buffer_bytes: source_policy.io_buffer_bytes,
                channels: source_policy.channels,
                values: source_policy.values,
                payload_bytes: source_policy.payload_bytes,
                cursor_bytes: source_policy.cursor_bytes,
            },
            admission.clone(),
        )
        .map(|h| h.with_credentials(secrets.clone()))
        .map_err(|_| SourceError::Configuration("fixture host".into()))
    });
    let log = LogId::raw(EdgeId::new("poll-source-qualification").unwrap());
    let alarms = Arc::new(Alarms);
    let configuration = kyubi_wal::WalConfig::builder(
        directory.path().join("wal"),
        log.clone(),
        kyubi_wal::LogMode::Sealing,
        alarms.clone(),
    )
    .policy(policy.storage)
    .build()
    .unwrap();
    let mut writer = kyubi_wal::WalWriter::<kyubi_wal::Sealing>::open(configuration.clone())
        .await
        .unwrap();
    let context = SourceContext {
        lifecycle: Some(SourceLifecycle {
            by: ActorId::new("qualification").unwrap(),
            device: DeviceId::new(case_id).unwrap(),
            origin: Hash32::from_bytes([1; 32]),
            selected: Hash32::from_bytes([2; 32]),
            history: SourceHistory::Legacy,
            at: TimestampMs::new(0),
            transition: SourceTransition::Opened,
        }),
        run: RunId::new(1),
        last_seen: BTreeMap::new(),
        observer: Arc::new(Links),
        log,
        alarms,
    };
    let report = conformance::exercise(
        &factory,
        &definition,
        context,
        &mut writer,
        conformance::Policy {
            outage: conformance::OutageFixture {
                program: python.into(),
                proxy: root.join("crates/kyubi-source-process/tests/fixtures/outage_proxy.py"),
                marker: directory.path().join("outage-control"),
                duration: Duration::from_millis(cases["outage_ms"].as_u64().unwrap()),
                poll: Duration::from_millis(cases["outage_poll_ms"].as_u64().unwrap()),
            },
            deadline: Duration::from_millis(cases["deadline_ms"].as_u64().unwrap()),
            pages: usize::try_from(cases["pages"].as_u64().unwrap())
                .unwrap()
                .try_into()
                .unwrap(),
            batch: usize::try_from(cases["batch"].as_u64().unwrap())
                .unwrap()
                .try_into()
                .unwrap(),
            history_span: None,
        },
    )
    .await
    .unwrap();
    assert!(report.sealed_values > 0);
    assert!(report.outage_gaps > 0);
    let head = writer.head();
    writer.close().await.unwrap();
    let reader = kyubi_wal::WalReader::open_detached(configuration).unwrap();
    assert_eq!(reader.durable_head().unwrap(), head);
}
