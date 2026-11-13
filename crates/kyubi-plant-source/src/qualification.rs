//! Explicit fixture composition around the unchanged source conformance exercise.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use kyubi_core::{
    adapter::AdapterManifest,
    adapter_capabilities::{SourceContext, SourceDefinition},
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
struct Process(Child);
impl Drop for Process {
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
fn expand(text: &str, vars: &BTreeMap<&str, String>) -> String {
    vars.iter().fold(text.to_owned(), |text, (name, value)| {
        text.replace(&format!("{{{name}}}"), value)
    })
}
/// Review/install the real artifact, compose explicit synthetic credentials, and run
/// the existing shared outage/rate/capability suite against a real reference WAL.
pub async fn run(
    binary: &Path,
    manifest: impl Fn(String, String, u64) -> Result<AdapterManifest, String>,
    smoke: &Path,
) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let cases = conformance::case_document();
    let document: toml::Value = toml::from_str(&std::fs::read_to_string(smoke).unwrap()).unwrap();
    let case = &document["case"][0];
    let id = case["id"].as_str().unwrap();
    let python = std::env::var_os("KYUBI_TEST_PLUGIN_PYTHON").unwrap_or_else(|| "python3".into());
    let mut vars = BTreeMap::from([
        ("root", root.display().to_string()),
        ("python", python.to_string_lossy().into_owned()),
        ("port", "0".into()),
        ("work", dir.path().display().to_string()),
        ("suffix", if cfg!(windows) { ".exe" } else { "" }.into()),
    ]);
    let argv = case["simulator_command"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| expand(v.as_str().unwrap(), &vars))
        .collect::<Vec<_>>();
    let mut peer = Process(
        Command::new(&argv[0])
            .args(&argv[1..])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut line = String::new();
    BufReader::new(peer.0.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    vars.insert(
        "endpoint",
        line.trim().strip_prefix("READY ").unwrap().into(),
    );
    let installed = conformance::install_native(dir.path(), binary, manifest).unwrap();
    let mut settings = installed.package.manifest.setup.initial_draft().unwrap();
    for (k, v) in case["settings"].as_table().unwrap() {
        settings
            .values
            .insert(k.clone(), expand(v.as_str().unwrap(), &vars));
    }
    let mut credentials = CredentialValues::new();
    for field in &installed.package.manifest.credentials {
        credentials.insert(
            field.field.clone(),
            SecretValue::new("fixture".into(), field.value_max_bytes).unwrap(),
        );
    }
    let mut policy: SourcePolicy =
        toml::from_str(kyubi_config::installed_sources::DEFAULTS).unwrap();
    policy.interval_ms = u64::try_from(case["policy"]["interval_ms"].as_integer().unwrap())
        .unwrap()
        .try_into()
        .unwrap();
    policy.outage_heartbeat_ms = cases["outage_heartbeat_ms"]
        .as_u64()
        .unwrap()
        .try_into()
        .unwrap();
    let base = kyubi_config::bootstrap_policy().unwrap();
    let definition = SourceDefinition {
        connection: InstalledConnection {
            id: id.into(),
            adapter: installed.package.manifest.id.clone(),
            version: installed.package.manifest.version.clone(),
            digest: installed.package.digest.clone(),
            runtime: None,
            resource: kyubi_core::adapter::ResourceKind::Signals,
            enabled: true,
            settings,
            channels: case["channels"].clone().try_into().unwrap(),
            policy: policy.clone(),
        },
        runtime_profile: None,
        security: base.security,
    };
    let artifact = installed.artifact.clone();
    let package = installed.package.clone();
    let admission =
        Arc::new(kyubi_process::Admission::new(base.runtime.max_source_workers).unwrap());
    let factory = Factory::new(move |_, _, _| {
        Host::new(
            kyubi_process::ProcessSpec {
                executable: artifact.clone(),
                arguments: vec![
                    "--request-bytes".into(),
                    policy.request_bytes.to_string().into(),
                    "--reply-bytes".into(),
                    policy.response_bytes.to_string().into(),
                    "--json-depth".into(),
                    policy.json_depth.to_string().into(),
                ],
                environment: BTreeMap::new(),
            },
            package.clone(),
            Limits {
                request_timeout_ms: policy.request_timeout_ms,
                close_timeout_ms: policy.close_timeout_ms,
                request_bytes: policy.request_bytes,
                response_bytes: policy.response_bytes,
                io_buffer_bytes: policy.io_buffer_bytes,
                channels: policy.channels,
                values: policy.values,
                payload_bytes: policy.payload_bytes,
                cursor_bytes: policy.cursor_bytes,
            },
            admission.clone(),
        )
        .map(|host| host.with_credentials(credentials.clone()))
        .map_err(|_| SourceError::Configuration("fixture host".into()))
    });
    let log = LogId::raw(EdgeId::new("plant-protocol-qualification").unwrap());
    let alarms = Arc::new(Alarms);
    let configuration = kyubi_wal::WalConfig::builder(
        dir.path().join("wal"),
        log.clone(),
        kyubi_wal::LogMode::Sealing,
        alarms.clone(),
    )
    .policy(base.storage)
    .build()
    .unwrap();
    let mut wal = kyubi_wal::WalWriter::<kyubi_wal::Sealing>::open(configuration.clone())
        .await
        .unwrap();
    let report = conformance::exercise(
        &factory,
        &definition,
        SourceContext {
            lifecycle: Some(SourceLifecycle {
                by: ActorId::new("qualification").unwrap(),
                device: DeviceId::new(id).unwrap(),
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
        },
        &mut wal,
        conformance::Policy {
            outage: conformance::OutageFixture {
                program: python.into(),
                proxy: root.join("crates/kyubi-source-process/tests/fixtures/outage_proxy.py"),
                marker: dir.path().join("outage"),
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
    let head = wal.head();
    wal.close().await.unwrap();
    assert_eq!(
        kyubi_wal::WalReader::open_detached(configuration)
            .unwrap()
            .durable_head()
            .unwrap(),
        head
    );
}
