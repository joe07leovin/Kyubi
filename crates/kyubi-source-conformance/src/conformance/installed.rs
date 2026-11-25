//! Data-driven package qualification. Adapter fixtures supply this file's input;
//! the same library suite and this runner contain no implementation dispatch.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use crate::conformance;
use futures_util::StreamExt;
use kyubi_adapter_contract::{adapter_capabilities::SourceDefinition, adapter_source::*};
use kyubi_core::TimeSpan;
use kyubi_core::{
    Alarm, AlarmSink, EdgeId, LogId, LogReplay, Record, RunId, SeqId, SourceError, TimestampMs,
};
use kyubi_source_process::{Factory, Host, Limits};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    num::{NonZeroU64, NonZeroUsize},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Cases {
    history_window_ms: NonZeroU64,
    outage_ms: NonZeroU64,
    outage_poll_ms: NonZeroU64,
    outage_heartbeat_ms: NonZeroU64,
    deadline_ms: NonZeroU64,
    pages: NonZeroUsize,
    batch: NonZeroUsize,
    cases: Vec<Case>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    #[serde(default)]
    replay: Option<SourceDefinition>,
    #[serde(default)]
    candidate: Option<PathBuf>,
    #[serde(default)]
    fixture_credentials: BTreeMap<String, String>,
    state: PathBuf,
    edge: String,
    definition: SourceDefinition,
    history: Option<[i64; 2]>,
}
struct Alarms;
impl AlarmSink for Alarms {
    fn raise(&self, _: Alarm) {}
}
#[derive(Debug)]
struct Links;
impl kyubi_adapter_contract::operations::LinkObserver for Links {
    fn link(&self, _: kyubi_adapter_contract::operations::LinkState) {}
}

/// Run the same capability/WAL/outage checks for caller-supplied fixture cases.
pub async fn qualify_cases(bytes: &[u8]) {
    let cases: Cases = serde_json::from_slice(bytes).unwrap();
    assert!(
        !cases.cases.is_empty(),
        "An empty case list is not qualification"
    );
    let policy = kyubi_config::bootstrap_policy().unwrap();
    for mut case in cases.cases {
        case.definition.connection.policy.outage_heartbeat_ms = cases.outage_heartbeat_ms;
        assert!(
            case.state
                .canonicalize()
                .unwrap()
                .starts_with(std::env::temp_dir().canonicalize().unwrap()),
            "Qualification state must be a disposable temporary fixture"
        );
        if let Some(candidate) = &case.candidate {
            super::install_candidate(&case.state, candidate).unwrap();
        }
        let storage = tempfile::Builder::new()
            .prefix("source-qualification-")
            .tempdir_in(&case.state)
            .unwrap();
        let state = case.state;
        let edge = EdgeId::new(&case.edge).unwrap();
        let factory = factory_with_credentials(state, edge, policy, case.fixture_credentials);
        let log = LogId::raw(EdgeId::new("source-reference-wal").unwrap());
        let alarms = Arc::new(Alarms);
        let configuration = kyubi_wal::WalConfig::builder(
            storage.path(),
            log.clone(),
            kyubi_wal::LogMode::Sealing,
            alarms.clone(),
        )
        .policy(policy.storage)
        .plaintext("test fixture")
        .build()
        .unwrap();
        let mut writer = kyubi_wal::WalWriter::<kyubi_wal::Sealing>::open(configuration.clone())
            .await
            .unwrap();
        let outcome = conformance::exercise(
            &factory,
            &case.definition,
            reference_context(&case.definition, log),
            &mut writer,
            conformance::Policy {
                outage: conformance::OutageFixture {
                    program: std::env::var_os("KYUBI_TEST_PLUGIN_PYTHON")
                        .expect("qualification needs its explicit fixture interpreter")
                        .into(),
                    proxy: PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                        .join("../kyubi-source-process/tests/fixtures/outage_proxy.py"),
                    marker: storage.path().join("outage-control"),
                    duration: Duration::from_millis(cases.outage_ms.get()),
                    poll: Duration::from_millis(cases.outage_poll_ms.get()),
                },
                deadline: Duration::from_millis(cases.deadline_ms.get()),
                pages: cases.pages,
                batch: cases.batch,
                history_span: case
                    .history
                    .map(|[start, end]| TimeSpan {
                        start: TimestampMs::new(start),
                        end: TimestampMs::new(end),
                    })
                    .or_else(|| {
                        let end = i64::try_from(
                            std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .unwrap()
                                .as_millis(),
                        )
                        .unwrap();
                        Some(TimeSpan {
                            start: TimestampMs::new(
                                end - i64::try_from(cases.history_window_ms.get()).unwrap(),
                            ),
                            end: TimestampMs::new(end),
                        })
                    }),
            },
        )
        .await;
        let report = match outcome {
            Ok(report) => report,
            Err(error) => {
                let evidence = storage.keep();
                let _ = writer.close().await;
                panic!(
                    "Shared source qualification failed: {error}; WAL evidence: {}",
                    evidence.display()
                );
            }
        };
        let host = factory
            .host(
                &case.definition.instance(),
                Some(&case.definition.connection.settings),
                kyubi_source_process::InvocationPurpose::Collect,
            )
            .unwrap();
        if host
            .qualification_package()
            .manifest
            .position_bytes
            .is_some()
        {
            let replay = case
                .replay
                .as_ref()
                .expect("A sealed-through package must supply its replayable fixture definition");
            assert_eq!(
                replay.connection.id, case.definition.connection.id,
                "Replay fixture must retain connection ownership"
            );
            assert_eq!(
                replay.connection.adapter,
                case.definition.connection.adapter
            );
            assert_eq!(replay.connection.digest, case.definition.connection.digest);
            let context = reference_context(replay, writer.log().clone());
            tokio::time::timeout(
                Duration::from_millis(cases.deadline_ms.get()),
                conformance::exercise_replay(&factory, replay, context, &mut writer, None),
            )
            .await
            .expect("Replay qualification timed out")
            .expect("Replay qualification failed");
        } else {
            assert!(
                case.replay.is_none(),
                "Replay fixture supplied for an undeclared capability"
            );
        }
        let head = writer.head();
        writer.close().await.unwrap();
        // Reopen from files through the independent reader: no source session,
        // mutable writer cache or unsealed pipe receipt can satisfy this check.
        let reader = kyubi_wal::WalReader::open_detached(configuration).unwrap();
        assert_eq!(reader.durable_head().unwrap(), head);
        let mut values = 0u64;
        let mut records = reader.replay(SeqId::FIRST);
        while let Some(record) = records.next().await {
            if matches!(record.unwrap().record(), Record::RawPayload(_)) {
                values += 1;
            }
        }
        assert!(values >= report.sealed_values);
        assert!(report.sealed_values > 0);
        assert_eq!(
            report.outage_gaps,
            case.definition.connection.channels.len()
        );
        assert!(report.outage_heartbeats > 0);
        if case.history.is_some() {
            assert!(
                report.historical > 0,
                "Reference fixture declares existing history"
            );
        }
    }
}

/// Fixture policy document shared by copied package templates.
pub fn case_document() -> serde_json::Value {
    let mut value: serde_json::Value =
        serde_json::from_str(include_str!("../../../../testdata/source-conformance.json")).unwrap();
    value.as_object_mut().unwrap().remove("mixed");
    value.as_object_mut().unwrap().remove("request_timeout_ms");
    value
}

/// Construct the same reviewed host factory for positive and negative fixture checks.
pub fn installed_factory(
    state: PathBuf,
    edge: EdgeId,
    policy: kyubi_adapter_contract::configuration::ConfigurationPolicy,
) -> Factory {
    factory_with_credentials(state, edge, policy, BTreeMap::new())
}
pub(super) fn factory_with_credentials(
    state: PathBuf,
    edge: EdgeId,
    policy: kyubi_adapter_contract::configuration::ConfigurationPolicy,
    fixture_credentials: BTreeMap<String, String>,
) -> Factory {
    let admission =
        Arc::new(kyubi_process::Admission::new(policy.runtime.max_source_workers).unwrap());
    Factory::new(move |instance, settings, _| {
        let prepare = || -> Result<Host, String> {
            let launch = kyubi_config::installed_sources::resolve_instance(
                &state,
                instance,
                policy.packages,
                policy.packages.executable_bytes,
            )?;
            let mut credentials = kyubi_credentials::CredentialValues::new();
            for field in &launch.package.manifest.credentials {
                if settings
                    .and_then(|s| s.values.get(&field.field))
                    .is_some_and(|r| !r.is_empty())
                {
                    let value = fixture_credentials
                        .get(&field.field)
                        .ok_or("Fixture credentials must be explicit case data")?;
                    credentials.insert(
                        field.field.clone(),
                        kyubi_credentials::SecretValue::new(value.clone(), field.value_max_bytes)
                            .map_err(|_| "Invalid fixture credential")?,
                    );
                }
            }
            let directory = state
                .join("adapter-data")
                .join(&launch.package.manifest.id)
                .join(&instance.id);
            let mut environment =
                kyubi_config::installed_sources::environment(&directory.join("temporary"))?;
            environment.insert(COLLECTOR_ID_ENV.into(), edge.as_str().into());
            environment.insert(SOURCE_ID_ENV.into(), instance.id.as_str().into());
            environment.insert(DATA_DIRECTORY_ENV.into(), directory.into_os_string());
            environment.insert(
                SECURITY_POLICY_ENV.into(),
                serde_json::to_string(&instance.security)
                    .map_err(|_| "Cannot encode reference security policy")?
                    .into(),
            );
            environment.insert(
                MANIFEST_BYTES_ENV.into(),
                policy.packages.document_bytes.to_string().into(),
            );
            let p = &instance.policy;
            Host::new(
                kyubi_process::ProcessSpec {
                    executable: launch.executable,
                    arguments: launch.arguments,
                    environment: environment
                        .into_iter()
                        .chain(launch.data_environment)
                        .collect(),
                },
                launch.package,
                Limits {
                    request_timeout_ms: p.request_timeout_ms,
                    close_timeout_ms: p.close_timeout_ms,
                    request_bytes: p.request_bytes,
                    response_bytes: p.response_bytes,
                    io_buffer_bytes: p.io_buffer_bytes,
                    channels: p.channels,
                    values: p.values,
                    payload_bytes: p.payload_bytes,
                    cursor_bytes: p.cursor_bytes,
                },
                admission.clone(),
            )
            .map(|host| host.with_credentials(credentials))
            .map_err(|_| "Cannot prepare reference package host".into())
        };
        prepare()
            .map_err(|_| SourceError::Configuration("Reference package preparation failed".into()))
    })
}

/// Common host provenance for disposable source qualification.
pub fn reference_context(
    definition: &kyubi_adapter_contract::adapter_capabilities::SourceDefinition,
    log: LogId,
) -> kyubi_adapter_contract::adapter_capabilities::SourceContext {
    let alarms = Arc::new(Alarms);
    kyubi_adapter_contract::adapter_capabilities::SourceContext {
        position: None,
        lifecycle: Some(kyubi_core::source_lifecycle::SourceLifecycle {
            by: kyubi_core::ActorId::new("qualification").unwrap(),
            device: kyubi_core::DeviceId::new(&definition.connection.id).unwrap(),
            origin: kyubi_core::Hash32::from_bytes([1; 32]),
            selected: kyubi_core::Hash32::from_bytes([2; 32]),
            history: kyubi_core::source_lifecycle::SourceHistory::Legacy,
            at: TimestampMs::new(0),
            transition: kyubi_core::source_lifecycle::SourceTransition::Opened,
        }),
        run: RunId::new(7),
        last_seen: BTreeMap::new(),
        observer: Arc::new(Links),
        log,
        alarms,
    }
}
