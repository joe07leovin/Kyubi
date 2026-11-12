//! Data-driven package qualification. Adapter fixtures supply this file's input;
//! the same library suite and this runner contain no implementation dispatch.
#![allow(clippy::unwrap_used)]
use futures_util::StreamExt;
use kyubi_core::{
    Alarm, AlarmSink, EdgeId, LogId, LogReplay, Record, RunId, SeqId, SourceError, TimeSpan,
    TimestampMs, adapter_capabilities::SourceDefinition, adapter_source::*,
};
use kyubi_source_process::{Factory, Host, Limits, conformance};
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
impl kyubi_core::operations::LinkObserver for Links {
    fn link(&self, _: kyubi_core::operations::LinkState) {}
}

#[tokio::test]
async fn installed_packages_pass_the_same_capability_and_wal_rate_contract() {
    let Some(file) = std::env::var_os("KYUBI_SOURCE_CONFORMANCE_CASES") else {
        eprintln!("NOT QUALIFIED: provide disposable installed-package reference cases");
        return;
    };
    let cases: Cases = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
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
        let storage = tempfile::Builder::new()
            .prefix("source-qualification-")
            .tempdir_in(&case.state)
            .unwrap();
        let state = case.state;
        let edge = EdgeId::new(&case.edge).unwrap();
        let admission =
            Arc::new(kyubi_process::Admission::new(policy.runtime.max_source_workers).unwrap());
        let factory = Factory::new(move |instance, settings, _| {
            let prepare = || -> Result<Host, String> {
                let launch = kyubi_config::installed_sources::resolve_instance(
                    &state,
                    instance,
                    policy.packages,
                    policy.packages.executable_bytes,
                )?;
                if launch
                    .package
                    .manifest
                    .credentials
                    .iter()
                    .any(|credential| {
                        settings
                            .and_then(|draft| draft.values.get(&credential.field))
                            .is_some_and(|value| !value.is_empty())
                    })
                {
                    return Err("This reference fixture must not resolve user credentials".into());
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
                        environment,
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
                .map_err(|_| "Cannot prepare reference package host".into())
            };
            prepare().map_err(|_| {
                SourceError::Configuration("Reference package preparation failed".into())
            })
        });
        let log = LogId::raw(EdgeId::new("source-reference-wal").unwrap());
        let alarms = Arc::new(Alarms);
        let configuration = kyubi_wal::WalConfig::builder(
            storage.path(),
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
        let outcome = conformance::exercise(
            &factory,
            &case.definition,
            kyubi_core::adapter_capabilities::SourceContext {
                lifecycle: Some(kyubi_core::source_lifecycle::SourceLifecycle {
                    by: kyubi_core::ActorId::new("qualification").unwrap(),
                    device: kyubi_core::DeviceId::new(&case.definition.connection.id).unwrap(),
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
            },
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
