//! Real child-process conformance with a disposable interpreter fixture.
#![allow(clippy::unwrap_used)]
use kyubi_adapter_contract::{
    adapter::InstalledAdapter,
    adapter_source::{WireChannel, WireProtocol},
    connection_setup::SetupDraft,
};
use kyubi_core::DeviceId;
use kyubi_process::{Admission, ProcessSpec};
use kyubi_source_process::{Error, Host, Limits};
use std::{
    collections::BTreeMap,
    num::{NonZeroU64, NonZeroUsize},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct FixtureTiming {
    live_response_ms: NonZeroU64,
    startup_delay_ms: NonZeroU64,
}
fn fixture_timing() -> FixtureTiming {
    kyubi_config::input::parse_toml(include_str!("../fixtures/timing.toml")).unwrap()
}
fn source_policy() -> kyubi_adapter_contract::installed_sources::SourcePolicy {
    kyubi_config::input::parse_toml(include_str!(
        "../../../../config/source-process-defaults.toml"
    ))
    .unwrap()
}
fn qualification_deadline() -> Duration {
    #[derive(serde::Deserialize)]
    struct Timing {
        deadline_seconds: u64,
    }
    let timing: Timing =
        kyubi_config::input::parse_toml(include_str!("../../../../tools/smoke/settings.toml"))
            .unwrap();
    Duration::from_secs(timing.deadline_seconds)
}

fn fixture(mode: &str) -> Option<(Host, Arc<Admission>)> {
    fixture_environment(mode, BTreeMap::new())
}
fn fixture_environment(
    mode: &str,
    environment: BTreeMap<std::ffi::OsString, std::ffi::OsString>,
) -> Option<(Host, Arc<Admission>)> {
    fixture_with_admission(
        mode,
        environment,
        Arc::new(Admission::new(NonZeroUsize::new(1).unwrap()).unwrap()),
    )
}
fn fixture_with_admission(
    mode: &str,
    environment: BTreeMap<std::ffi::OsString, std::ffi::OsString>,
    pool: Arc<Admission>,
) -> Option<(Host, Arc<Admission>)> {
    let executable = std::env::var_os("KYUBI_TEST_PLUGIN_PYTHON")
        .unwrap_or_else(|| panic!("set KYUBI_TEST_PLUGIN_PYTHON to the fixture Python executable"));
    let nz = |n| NonZeroUsize::new(n).unwrap();
    let limits = Limits {
        request_timeout_ms: source_policy().request_timeout_ms,
        close_timeout_ms: NonZeroU64::new(1000).unwrap(),
        request_bytes: nz(4096),
        response_bytes: nz(4096),
        io_buffer_bytes: nz(17),
        channels: nz(8),
        values: nz(8),
        payload_bytes: nz(64),
        cursor_bytes: nz(128),
    };
    let mut package: InstalledAdapter=serde_json::from_value(serde_json::json!({
        "digest":"11".repeat(32),"bytes":1,"manifest":{
            "format_version":1,"id":"source-fixture","version":"1.0.0","publisher":"Fixture only",
            "contract":"source-v3","protocols":["fixture"],"platforms":["portable"],"resources":"signals","capabilities":["read","browse"],
            "setup":{"device_identity":[{"field":"endpoint","kind":"network_host"}],"id":"source-fixture","label":"Fixture","description":"Not a network adapter",
                "fields":[{"id":"endpoint","label":"Endpoint","help":"Fixture","required":true,"max_bytes":128,"kind":{"type":"text"}}],"actions":[]},
            "entry":{"kind":"runtime","runtime":"fixture-python","artifact":"source.py","arguments":[]},
            "files":[{"path":"source.py","sha256":"22".repeat(32),"bytes":1}]
        }
    })).unwrap();
    package.manifest.performance = Some(
        serde_json::from_str(include_str!("../../../../testdata/source-rating.json")).unwrap(),
    );
    if mode.starts_with("position-") || mode == "capabilities-events-position" {
        package
            .manifest
            .capabilities
            .push(kyubi_adapter_contract::adapter::ReadCapability::SealedThrough);
        package.manifest.position_bytes = NonZeroUsize::new(8);
        package.manifest.compatibility.speaks.push(
            kyubi_adapter_contract::adapter_versions::VersionRule {
                label: kyubi_adapter_contract::adapter_source::POSITION_LABEL.into(),
                accepted: vec![kyubi_adapter_contract::adapter_source::POSITION_VERSION.into()],
                minimum: None,
                maximum: None,
            },
        );
    }
    if mode.starts_with("capabilities-events") {
        package
            .manifest
            .capabilities
            .push(kyubi_adapter_contract::adapter::ReadCapability::Subscribe);
    }
    if mode == "capabilities-qualification" {
        package.manifest.performance = Some(
            serde_json::from_str(include_str!("../../../../testdata/source-rating.json")).unwrap(),
        );
    }
    if mode.starts_with("capabilities") {
        package.manifest.capabilities.extend([
            kyubi_adapter_contract::adapter::ReadCapability::History,
            kyubi_adapter_contract::adapter::ReadCapability::Setup,
        ]);
        package.manifest.setup.actions.push(
            kyubi_adapter_contract::connection_setup::SetupAction {
                intent: None,
                id: "prepare".into(),
                label: "Fixture preparation".into(),
            },
        );
    }
    let host = Host::new(
        ProcessSpec {
            executable: PathBuf::from(executable),
            arguments: vec![
                "-I".into(),
                PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                    .join("tests/fixtures/source.py")
                    .into_os_string(),
                mode.into(),
            ],
            environment,
            checked: Vec::new(),
        },
        package,
        limits,
        pool.clone(),
    )
    .unwrap();
    Some((host, pool))
}
fn selected() -> WireChannel {
    WireChannel {
        settings: Default::default(),
        protocol: WireProtocol {
            namespace: "fixture".into(),
        },
        address: "channel:é".into(),
        encoding: "u64be".into(),
    }
}
fn settings() -> SetupDraft {
    SetupDraft {
        adapter: "source-fixture".into(),
        values: BTreeMap::from([("endpoint".into(), "fixture://local".into())]),
    }
}

fn capability_definition() -> kyubi_adapter_contract::adapter_capabilities::SourceDefinition {
    use kyubi_adapter_contract::{adapter_capabilities::SourceDefinition, installed_sources::*};
    let nz = |n| NonZeroUsize::new(n).unwrap();
    let ms = |n| NonZeroU64::new(n).unwrap();
    let defaults = source_policy();
    SourceDefinition {
        connection: InstalledConnection {
            resource: kyubi_adapter_contract::adapter::ResourceKind::Signals,
            id: "independent-device".into(),
            adapter: "source-fixture".into(),
            version: "1.0.0".into(),
            digest: "11".repeat(32),
            runtime: None,
            enabled: true,
            settings: settings(),
            channels: vec![selected()],
            policy: SourcePolicy {
                readiness: Default::default(),
                device_address: Some("fixture://local".into()),
                recovery: defaults.recovery,
                interval_ms: ms(1),
                read_cap_interval_ms: None,
                onboarding: None,
                reconnect_ms: ms(1),
                outage_heartbeat_ms: ms(1),
                request_timeout_ms: defaults.request_timeout_ms,
                close_timeout_ms: ms(1000),
                request_bytes: nz(4096),
                response_bytes: nz(4096),
                io_buffer_bytes: nz(17),
                channels: nz(8),
                values: nz(8),
                payload_bytes: nz(64),
                cursor_bytes: nz(128),
                json_depth: nz(16),
            },
        },
        runtime_profile: None,
        security: kyubi_adapter_contract::configuration::SecurityPolicy {
            validity_days: std::num::NonZeroU32::new(1).unwrap(),
            certificate_bytes: nz(4096),
        },
    }
}

fn capability_factory(mode: &'static str) -> Option<kyubi_source_process::Factory> {
    capability_factory_environment(mode, BTreeMap::new())
}
fn capability_factory_environment(
    mode: &'static str,
    environment: BTreeMap<std::ffi::OsString, std::ffi::OsString>,
) -> Option<kyubi_source_process::Factory> {
    fixture(mode)?;
    // One shared process budget for the two concurrent capability sessions.
    // A new pool per call would miss factory-level serialization/admission bugs.
    let admission = Arc::new(Admission::new(NonZeroUsize::new(2).unwrap()).unwrap());
    Some(kyubi_source_process::Factory::new(move |_, _, _| {
        fixture_with_admission(mode, environment.clone(), admission.clone())
            .map(|p| p.0)
            .ok_or_else(|| {
                kyubi_core::SourceError::Configuration("fixture runtime unavailable".into())
            })
    }))
}

fn source_context() -> kyubi_adapter_contract::adapter_capabilities::SourceContext {
    struct IgnoreAlarms;
    impl kyubi_core::AlarmSink for IgnoreAlarms {
        fn raise(&self, _: kyubi_core::Alarm) {}
    }
    #[derive(Debug)]
    struct Observe;
    impl kyubi_adapter_contract::operations::LinkObserver for Observe {
        fn link(&self, _: kyubi_adapter_contract::operations::LinkState) {}
    }
    kyubi_adapter_contract::adapter_capabilities::SourceContext {
        position: None,
        lifecycle: None,
        run: kyubi_core::RunId::new(7),
        last_seen: BTreeMap::new(),
        observer: Arc::new(Observe),
        log: kyubi_core::LogId::raw(kyubi_core::EdgeId::new("fixture").unwrap()),
        alarms: Arc::new(IgnoreAlarms),
    }
}

#[tokio::test]
async fn source_diagnostics_use_host_scope_without_confusing_process_admission_with_device_health()
{
    use futures_util::StreamExt;
    use kyubi_adapter_contract::{
        adapter_capabilities::SourceFactory,
        operations::{LinkObserver, LinkState},
    };
    use kyubi_core::{AlarmSink, SourceEvent};
    use std::sync::Mutex;
    #[derive(Debug, Default)]
    struct Links(Mutex<Vec<LinkState>>);
    impl LinkObserver for Links {
        fn link(&self, state: LinkState) {
            self.0.lock().unwrap().push(state);
        }
    }
    #[derive(Default)]
    struct Alarms(Mutex<Vec<kyubi_core::Alarm>>);
    impl AlarmSink for Alarms {
        fn raise(&self, alarm: kyubi_core::Alarm) {
            self.0.lock().unwrap().push(alarm);
        }
    }
    let Some(factory) = capability_factory("capabilities-events-notices") else {
        return;
    };
    let links = Arc::new(Links::default());
    let alarms = Arc::new(Alarms::default());
    let mut context = source_context();
    let host_log = kyubi_core::LogId::raw(kyubi_core::EdgeId::new("host-authority").unwrap());
    context.log = host_log.clone();
    context.alarms = alarms.clone();
    context.observer = links.clone();
    let definition = capability_definition();
    let mut source = factory.source(&definition, context).unwrap();
    source.connect().await.unwrap();
    assert!(!links.0.lock().unwrap().contains(&LinkState::Up));
    let (stop, stopped) = tokio::sync::oneshot::channel();
    let mut events = source.run(Box::pin(async move {
        let _ = stopped.await;
    }));
    assert!(
        matches!(events.next().await.unwrap().unwrap(),SourceEvent::Gap(gap) if gap.cause==kyubi_core::GapCause::Disconnected)
    );
    let connection = events.next().await.unwrap().unwrap_err();
    assert!(!connection.is_terminal());
    let overflow = events.next().await.unwrap().unwrap_err();
    assert!(!overflow.is_terminal());
    assert!(matches!(
        events.next().await.unwrap().unwrap(),
        SourceEvent::Gap(_)
    ));
    assert!(matches!(
        events.next().await.unwrap().unwrap(),
        SourceEvent::Reading(_)
    ));
    assert!(links.0.lock().unwrap().contains(&LinkState::Up));
    {
        let alarms = alarms.0.lock().unwrap();
        assert_eq!(alarms.len(), 1);
        assert!(
            matches!(&alarms[0].location, kyubi_core::AlarmSite::Device { log, device }
            if log == &host_log && device.as_str() == definition.connection.id)
        );
        assert!(
            matches!(&alarms[0].kind, kyubi_core::AlarmKind::ServerCertificateRejected { file, .. }
            if file == "public-certificate.der")
        );
    }
    stop.send(()).unwrap();
    assert!(matches!(
        events.next().await.unwrap().unwrap(),
        SourceEvent::Reading(_)
    ));
    assert!(events.next().await.is_none());
}

#[tokio::test]
async fn a_package_that_stops_before_answering_says_how_and_why() {
    let Some((host, _)) = fixture("stops-before-describe") else {
        return;
    };
    let Err(error) = host.start().await else {
        panic!("a stopped package cannot start a session");
    };
    let text = error.to_string();
    assert!(text.contains("exit code 7"), "{text}");
    assert!(
        text.contains(r"cannot open C:\certs\ca.pem: access is denied"),
        "{text}"
    );
}

#[tokio::test]
async fn subscription_drains_ready_batches_without_polling_delay() {
    use futures_util::StreamExt;
    use kyubi_adapter_contract::adapter_capabilities::SourceFactory;
    use kyubi_core::SourceEvent;
    let Some(factory) = capability_factory("capabilities-events") else {
        return;
    };
    let mut definition = capability_definition();
    definition.connection.policy.interval_ms = NonZeroU64::new(2000).unwrap();
    let mut source = factory.source(&definition, source_context()).unwrap();
    source.connect().await.unwrap();
    let (stop, stopped) = tokio::sync::oneshot::channel();
    let mut events = source.run(Box::pin(async move {
        let _ = stopped.await;
    }));
    assert!(matches!(
        events.next().await.unwrap().unwrap(),
        SourceEvent::Gap(_)
    ));
    assert!(matches!(
        events.next().await.unwrap().unwrap(),
        SourceEvent::Reading(_)
    ));
    // The next package batch is ready: snapshot polling must not throttle it.
    assert!(matches!(
        tokio::time::timeout(Duration::from_millis(500), events.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap(),
        SourceEvent::Gap(_)
    ));
    stop.send(()).unwrap();
    while let Some(event) = events.next().await {
        event.unwrap();
    }
}

#[tokio::test]
async fn capability_subscription_preserves_gaps_and_drains_inflight_and_queued_data_on_stop() {
    use futures_util::StreamExt;
    use kyubi_adapter_contract::adapter_capabilities::SourceFactory;
    use kyubi_core::SourceEvent;
    let directory = tempfile::tempdir().unwrap();
    let marker = directory.path().join("read-started");
    let release = directory.path().join("release-read");
    let environment = BTreeMap::from([
        (
            "KYUBI_TEST_READ_STARTED".into(),
            marker.clone().into_os_string(),
        ),
        (
            "KYUBI_TEST_READ_RELEASE".into(),
            release.clone().into_os_string(),
        ),
    ]);
    let Some(factory) =
        capability_factory_environment("capabilities-events-read-delay", environment)
    else {
        return;
    };
    let mut source = factory
        .source(&capability_definition(), source_context())
        .unwrap();
    source.connect().await.unwrap();
    // The first RPC deliberately finishes after shutdown. Its admitted data and
    // the final queue contents must both reach the consumer before close.
    let poll = kyubi_source_process::conformance::case_document()["outage_poll_ms"]
        .as_u64()
        .unwrap();
    let (stop, stopped) = tokio::sync::oneshot::channel();
    let signal = tokio::spawn(async move {
        while !marker.exists() {
            tokio::time::sleep(Duration::from_millis(poll)).await;
        }
        // Notify independently: intake intentionally waits for the admitted RPC.
        let _ = stop.send(());
        std::fs::write(release, []).unwrap();
    });
    let mut events = source.run(Box::pin(async move {
        let _ = stopped.await;
    }));
    let all = tokio::time::timeout(Duration::from_secs(5), async {
        let mut all = Vec::new();
        while let Some(event) = events.next().await {
            all.push(event.unwrap());
        }
        all
    })
    .await
    .unwrap();
    signal.await.unwrap();
    assert_eq!(all.len(), 3);
    assert!(matches!(&all[0], SourceEvent::Gap(g) if g.cause == kyubi_core::GapCause::Overflow));
    assert!(
        matches!(&all[1], SourceEvent::Reading(r) if r.payload.as_bytes() == 7u64.to_be_bytes())
    );
    assert!(
        matches!(&all[2], SourceEvent::Reading(r) if r.payload.as_bytes() == 99u64.to_be_bytes())
    );
}

#[tokio::test]
async fn capability_subscription_admits_lossless_type_change_only_on_the_selected_address() {
    use futures_util::StreamExt;
    use kyubi_adapter_contract::adapter_capabilities::SourceFactory;
    use kyubi_core::SourceEvent;
    let Some(factory) = capability_factory("capabilities-events-type-change") else {
        return;
    };
    let mut source = factory
        .source(&capability_definition(), source_context())
        .unwrap();
    source.connect().await.unwrap();
    let (stop, stopped) = tokio::sync::oneshot::channel();
    let mut events = source.run(Box::pin(async move {
        let _ = stopped.await;
    }));
    assert!(matches!(
        events.next().await.unwrap().unwrap(),
        SourceEvent::Gap(_)
    ));
    let SourceEvent::Reading(reading) = events.next().await.unwrap().unwrap() else {
        panic!("expected reading");
    };
    assert_eq!(reading.channel.address.as_str(), selected().address);
    assert_eq!(reading.channel.encoding, kyubi_core::PayloadEncoding::F64Be);
    assert_eq!(reading.payload.as_bytes(), 2.5f64.to_be_bytes());
    stop.send(()).unwrap();
    assert!(matches!(
        events.next().await.unwrap().unwrap(),
        SourceEvent::Reading(_)
    ));
    assert!(events.next().await.is_none());
    for mode in [
        "capabilities-events-foreign-selected",
        "capabilities-events-invalid-gap",
    ] {
        let (host, _) = fixture(mode).unwrap();
        let mut session = host.start().await.unwrap();
        session
            .open(
                DeviceId::new("device-1").unwrap(),
                settings(),
                vec![selected()],
            )
            .await
            .unwrap();
        assert!(session.read_events().await.is_err());
        assert!(session.close().await.is_err());
    }
}

#[tokio::test]
async fn capability_factories_supply_owned_discovery_history_and_setup_sessions() {
    use kyubi_adapter_contract::adapter_capabilities::*;
    let Some(factory) = capability_factory("capabilities") else {
        return;
    };
    let definition = capability_definition();
    let mut browse = BrowseFactory::browse(&factory, &definition).await.unwrap();
    let page = browse.page(None).await.unwrap();
    assert_eq!(page.channels[0].0.address.as_str(), "s=fixture:exact");
    assert_eq!(page.channels[0].1.name, "adapter name");
    assert_eq!(page.channels[0].1.display_name, "Human browse label");
    assert_eq!(page.channels[0].1.path, vec!["source folder"]);
    assert_eq!(page.channels[0].1.hints.unit.as_deref(), Some("bar"));
    assert_eq!(page.channels[0].1.hints.range, Some([-1.5, 100.0]));
    assert_eq!(
        page.channels[0].1.properties["Source type"],
        "fixture scalar"
    );
    assert!(page.next.is_none());
    assert!(page.complete);
    browse.close().await.unwrap();
    let mut history = HistoryFactory::history(&factory, &definition)
        .await
        .unwrap();
    let page = history
        .read(HistoryQuery {
            channel: selected(),
            start_ms: 100,
            end_ms: 200,
            cursor: None,
        })
        .await
        .unwrap();
    assert_eq!(page.eligibility, HistoryEligibility::Supported);
    assert_eq!(page.samples[0].source_time_ms, Some(100));
    assert!(page.complete);
    history.close().await.unwrap();
    let mut setup = SetupFactory::setup(&factory, &definition.instance())
        .await
        .unwrap();
    assert_eq!(setup.declaration().id, "source-fixture");
    assert_eq!(
        setup.validate(settings()).await.unwrap().summary,
        "Fixture validation only"
    );
    let context = SetupContext {
        connection: definition.connection.id.clone(),
        actor: "tester".into(),
        configuration: "44".repeat(32),
        now_ms: 123,
    };
    let review = setup
        .review(settings(), "prepare".into(), context.clone())
        .await
        .unwrap();
    assert!(
        setup
            .confirm(
                settings(),
                "unknown-action".into(),
                context.clone(),
                review.digest.clone()
            )
            .await
            .is_err()
    );
    assert!(
        setup
            .confirm(
                settings(),
                "prepare".into(),
                SetupContext {
                    configuration: "invalid".into(),
                    ..context.clone()
                },
                review.digest.clone()
            )
            .await
            .is_err()
    );
    assert_eq!(
        setup
            .confirm(settings(), "prepare".into(), context, review.digest)
            .await
            .unwrap()
            .summary,
        "Fixture preparation confirmed"
    );
    setup.close().await.unwrap();
}

#[tokio::test]
async fn capability_discovery_preserves_issues_and_refuses_invalid_metadata_or_combined_page_overflow()
 {
    use kyubi_adapter_contract::adapter_capabilities::BrowseFactory;
    let Some(factory) = capability_factory("capabilities-browse-issues") else {
        return;
    };
    let definition = capability_definition();
    let mut session = factory.browse(&definition).await.unwrap();
    let page = session.page(None).await.unwrap();
    assert!(!page.complete);
    assert_eq!(page.issues.len(), 2);
    assert_eq!(page.issues[0].address.as_deref(), Some("opaque:restricted"));
    assert_eq!(page.issues[0].reason, "Read access denied");
    assert!(page.issues[1].address.is_none());
    session.close().await.unwrap();
    for mode in [
        "capabilities-browse-invalid-hints",
        "capabilities-browse-issue-budget",
    ] {
        let factory = capability_factory(mode).unwrap();
        let mut session = factory.browse(&definition).await.unwrap();
        assert!(session.page(None).await.is_err());
        assert!(
            session.close().await.is_err(),
            "invalid discovery is a terminal session failure"
        );
    }
}

#[tokio::test]
async fn capability_history_refuses_out_of_span_data_and_discovery_refuses_foreign_names() {
    use kyubi_adapter_contract::adapter_capabilities::*;
    let Some(factory) = capability_factory("capabilities-history-invalid") else {
        return;
    };
    let definition = capability_definition();
    let mut history = HistoryFactory::history(&factory, &definition)
        .await
        .unwrap();
    assert!(
        history
            .read(HistoryQuery {
                channel: selected(),
                start_ms: 100,
                end_ms: 200,
                cursor: None
            })
            .await
            .is_err()
    );
    assert!(
        history.close().await.is_err(),
        "a malformed reply closes the owned process session"
    );
    let factory = capability_factory("capabilities-invalid-name").unwrap();
    let mut browse = BrowseFactory::browse(&factory, &definition).await.unwrap();
    assert!(browse.page(None).await.is_err());
    assert!(
        browse.close().await.is_err(),
        "foreign discovery metadata closes the owned process session"
    );
}

#[tokio::test]
async fn capability_discovery_keeps_limit_evidence_and_refuses_contradictory_completion() {
    use kyubi_adapter_contract::adapter_capabilities::*;
    let Some(factory) = capability_factory("capabilities-browse-limited") else {
        return;
    };
    let definition = capability_definition();
    let mut browse = BrowseFactory::browse(&factory, &definition).await.unwrap();
    let page = browse.page(None).await.unwrap();
    assert_eq!(page.channels.len(), 1);
    assert!(page.next.is_none());
    assert!(
        !page.complete,
        "a declared traversal limit is not complete discovery"
    );
    browse.close().await.unwrap();
    let factory = capability_factory("capabilities-browse-contradictory").unwrap();
    let mut browse = BrowseFactory::browse(&factory, &definition).await.unwrap();
    assert!(browse.page(None).await.is_err());
    assert!(browse.close().await.is_err());
}

#[tokio::test]
async fn capability_history_stall_does_not_serialize_the_live_session() {
    use futures_util::StreamExt;
    use kyubi_adapter_contract::adapter_capabilities::*;
    use kyubi_core::RunId;
    #[derive(Debug)]
    struct Observe;
    impl kyubi_adapter_contract::operations::LinkObserver for Observe {
        fn link(&self, _: kyubi_adapter_contract::operations::LinkState) {}
    }
    let Some(factory) = capability_factory("capabilities-history-stall") else {
        return;
    };
    let definition = capability_definition();
    let mut live = SourceFactory::source(
        &factory,
        &definition,
        SourceContext {
            position: None,
            lifecycle: None,
            run: RunId::new(7),
            last_seen: BTreeMap::new(),
            observer: Arc::new(Observe),
            ..source_context()
        },
    )
    .unwrap();
    live.connect().await.unwrap();
    let mut history = HistoryFactory::history(&factory, &definition)
        .await
        .unwrap();
    let mut waiting = tokio::spawn(async move {
        history
            .read(HistoryQuery {
                channel: selected(),
                start_ms: 100,
                end_ms: 200,
                cursor: None,
            })
            .await
    });
    let mut events = live.run(Box::pin(std::future::pending()));
    tokio::select! {
        result = tokio::time::timeout(Duration::from_millis(fixture_timing().live_response_ms.get()), events.next()) =>
            assert!(matches!(result.unwrap(), Some(Ok(kyubi_core::SourceEvent::Reading(_))))),
        _ = &mut waiting => panic!("live collection was blocked until the separate history session timed out"),
    }
    assert!(waiting.await.unwrap().is_err());
}
async fn reaped(pool: &Admission) {
    tokio::time::timeout(Duration::from_secs(3), async {
        while pool.available() != 1 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
}
#[tokio::test]
async fn fixture_startup_uses_the_declared_exchange_budget_without_weakening_live_latency() {
    let timing = fixture_timing();
    assert!(timing.startup_delay_ms > timing.live_response_ms);
    assert!(timing.startup_delay_ms < source_policy().request_timeout_ms);
    let (host, pool) = fixture_environment(
        "valid",
        BTreeMap::from([(
            "KYUBI_TEST_STARTUP_DELAY_MS".into(),
            timing.startup_delay_ms.to_string().into(),
        )]),
    )
    .expect(
        "Set KYUBI_TEST_PLUGIN_PYTHON to a compatible Python executable for the startup regression",
    );
    let mut session = host.start().await.unwrap();
    session
        .open(
            DeviceId::new("startup-probe").unwrap(),
            settings(),
            vec![selected()],
        )
        .await
        .unwrap();
    session.close().await.unwrap();
    reaped(&pool).await;
}

#[tokio::test]
async fn real_source_process_has_bounded_lifecycle_exact_values_and_no_ambient_environment() {
    let Some((host, pool)) = fixture("valid") else {
        eprintln!("Set KYUBI_TEST_PLUGIN_PYTHON for real process conformance");
        return;
    };
    let mut session = host.start().await.unwrap();
    assert!(matches!(host.start().await, Err(Error::Admission(_))));
    session
        .open(
            DeviceId::new("device-1").unwrap(),
            settings(),
            vec![selected()],
        )
        .await
        .unwrap();
    let (channels, next) = session.browse(None).await.unwrap();
    assert_eq!(channels, vec![selected()]);
    assert_eq!(next, None);
    let values = session.read().await.unwrap();
    assert_eq!(values.len(), 1);
    assert_eq!(values[0].payload, vec![255; 8]);
    assert_eq!(values[0].source_time_ms, Some(123));
    session.close().await.unwrap();
    assert_eq!(pool.available(), 1);
    assert!(matches!(session.read().await, Err(Error::Phase)));
}
#[tokio::test]
async fn bad_correlation_unknown_selection_encoding_and_oversize_frames_close_the_session() {
    for mode in [
        "correlation",
        "version",
        "unselected",
        "encoding",
        "payload",
        "oversize",
    ] {
        let Some((host, pool)) = fixture(mode) else {
            return;
        };
        let mut session = host.start().await.unwrap();
        session
            .open(
                DeviceId::new("device-1").unwrap(),
                settings(),
                vec![selected()],
            )
            .await
            .unwrap();
        assert!(session.read().await.is_err(), "{mode}");
        assert!(matches!(session.read().await, Err(Error::Phase)), "{mode}");
        reaped(&pool).await;
    }
}

#[tokio::test]
async fn repeated_updates_for_one_selected_channel_are_preserved_without_coalescing() {
    let Some((host, pool)) = fixture("repeat") else {
        return;
    };
    let mut session = host.start().await.unwrap();
    session
        .open(
            DeviceId::new("device-1").unwrap(),
            settings(),
            vec![selected()],
        )
        .await
        .unwrap();
    let values = session.read().await.unwrap();
    assert_eq!(values.len(), 2);
    assert_eq!(values[0].payload, vec![255; 8]);
    assert_eq!(values[1].payload, vec![0; 8]);
    assert_eq!(values[1].source_time_ms, Some(124));
    session.close().await.unwrap();
    reaped(&pool).await;
}

#[tokio::test]
async fn close_reply_does_not_hide_an_unsuccessful_child_exit() {
    let Some((host, pool)) = fixture("exit") else {
        return;
    };
    let mut session = host.start().await.unwrap();
    session
        .open(
            DeviceId::new("device-1").unwrap(),
            settings(),
            vec![selected()],
        )
        .await
        .unwrap();
    assert!(matches!(session.close().await, Err(Error::Io)));
    assert!(matches!(session.read().await, Err(Error::Phase)));
    reaped(&pool).await;
}
#[tokio::test]
async fn cancelling_an_exchange_terminates_and_reaps_before_readmission() {
    let Some((host, pool)) = fixture("stall") else {
        return;
    };
    let mut session = host.start().await.unwrap();
    session
        .open(
            DeviceId::new("device-1").unwrap(),
            settings(),
            vec![selected()],
        )
        .await
        .unwrap();
    assert!(
        tokio::time::timeout(Duration::from_millis(30), session.read())
            .await
            .is_err()
    );
    assert!(matches!(session.read().await, Err(Error::Phase)));
    reaped(&pool).await;
    drop(session);
    let replacement = host.start().await.unwrap();
    drop(replacement);
    reaped(&pool).await;
}

#[tokio::test]
async fn source_port_drains_admitted_batch_before_shutdown_and_preserves_times() {
    use futures_util::StreamExt;
    use kyubi_core::{RunId, Source, SourceEvent};
    use kyubi_source_process::{Polling, ProcessSource};
    let Some((host, pool)) = fixture("repeat") else {
        return;
    };
    let mut source = ProcessSource::new(
        host,
        DeviceId::new("device-1").unwrap(),
        settings(),
        vec![selected()],
        RunId::new(7),
        Polling {
            interval_ms: NonZeroU64::new(10).unwrap(),
            reconnect_ms: NonZeroU64::new(10).unwrap(),
            outage_heartbeat_ms: NonZeroU64::new(10).unwrap(),
        },
    )
    .unwrap();
    source.connect().await.unwrap();
    let (stop, stopped) = tokio::sync::oneshot::channel();
    let mut events = source.run(Box::pin(async {
        let _ = stopped.await;
    }));
    let first = events.next().await.unwrap().unwrap();
    let SourceEvent::Reading(first) = first else {
        panic!("expected admitted reading");
    };
    assert_eq!(first.payload.as_bytes(), &[255; 8]);
    assert_eq!(first.run, RunId::new(7));
    assert_eq!(first.t_origin.unwrap().get(), 123);
    stop.send(()).unwrap();
    let second = events.next().await.unwrap().unwrap();
    let SourceEvent::Reading(second) = second else {
        panic!("expected drained reading");
    };
    assert_eq!(second.payload.as_bytes(), &[0; 8]);
    assert_eq!(second.t_origin.unwrap().get(), 124);
    assert!(events.next().await.is_none());
    drop(events);
    reaped(&pool).await;
}

#[tokio::test]
async fn source_port_rejects_bad_correlation_with_gap_and_terminal_error() {
    use futures_util::StreamExt;
    use kyubi_core::{GapCause, RunId, Source, SourceEvent};
    use kyubi_source_process::{Polling, ProcessSource};
    let Some((host, pool)) = fixture("correlation") else {
        return;
    };
    let mut source = ProcessSource::new(
        host,
        DeviceId::new("device-1").unwrap(),
        settings(),
        vec![selected()],
        RunId::new(7),
        Polling {
            interval_ms: NonZeroU64::new(10).unwrap(),
            reconnect_ms: NonZeroU64::new(10).unwrap(),
            outage_heartbeat_ms: NonZeroU64::new(10).unwrap(),
        },
    )
    .unwrap();
    source.connect().await.unwrap();
    let mut events = source.run(Box::pin(std::future::pending()));
    assert!(
        matches!(events.next().await.unwrap().unwrap(),SourceEvent::Gap(gap) if gap.cause==GapCause::Disconnected)
    );
    assert!(events.next().await.unwrap().unwrap_err().is_terminal());
    assert!(events.next().await.is_none());
    drop(events);
    reaped(&pool).await;
}

#[tokio::test]
async fn source_port_cancels_stalled_read_without_a_spurious_configuration_error() {
    use futures_util::StreamExt;
    use kyubi_core::{RunId, Source};
    use kyubi_source_process::{Polling, ProcessSource};
    let Some((host, pool)) = fixture("stall") else {
        return;
    };
    let mut source = ProcessSource::new(
        host,
        DeviceId::new("device-1").unwrap(),
        settings(),
        vec![selected()],
        RunId::new(7),
        Polling {
            interval_ms: NonZeroU64::new(10).unwrap(),
            reconnect_ms: NonZeroU64::new(10).unwrap(),
            outage_heartbeat_ms: NonZeroU64::new(10).unwrap(),
        },
    )
    .unwrap();
    source.connect().await.unwrap();
    let mut events = source.run(Box::pin(tokio::time::sleep(Duration::from_millis(20))));
    assert!(
        tokio::time::timeout(Duration::from_secs(2), events.next())
            .await
            .unwrap()
            .is_none()
    );
    drop(events);
    reaped(&pool).await;
}

#[tokio::test]
async fn source_port_reconnects_after_real_child_exit_and_keeps_gap_evidence() {
    use futures_util::StreamExt;
    use kyubi_core::{GapCause, RunId, Source, SourceEvent};
    use kyubi_source_process::{Polling, ProcessSource};
    let dir = tempfile::tempdir().unwrap();
    let Some((host, pool)) = fixture_environment(
        "disconnect-once",
        BTreeMap::from([(
            "KYUBI_TEST_DISCONNECT_MARKER".into(),
            dir.path().join("marker").into_os_string(),
        )]),
    ) else {
        return;
    };
    let mut source = ProcessSource::new(
        host,
        DeviceId::new("device-1").unwrap(),
        settings(),
        vec![selected()],
        RunId::new(7),
        Polling {
            interval_ms: NonZeroU64::new(10).unwrap(),
            reconnect_ms: NonZeroU64::new(10).unwrap(),
            outage_heartbeat_ms: NonZeroU64::new(10).unwrap(),
        },
    )
    .unwrap();
    source.connect().await.unwrap();
    let (stop, stopped) = tokio::sync::oneshot::channel();
    let mut events = source.run(Box::pin(async {
        let _ = stopped.await;
    }));
    let mut gaps = 0;
    let mut errors = 0;
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            match events.next().await.unwrap() {
                Ok(SourceEvent::Gap(gap)) => {
                    assert_eq!(gap.cause, GapCause::Disconnected);
                    gaps += 1;
                }
                Err(error) => {
                    assert!(!error.is_terminal());
                    errors += 1;
                }
                Ok(SourceEvent::Reading(reading)) => {
                    assert_eq!(reading.payload.as_bytes(), &[255; 8]);
                    break;
                }
                Ok(_) => panic!("unexpected event"),
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(gaps, 1, "reconnect must not emit a second gap");
    assert!(errors >= 1);
    stop.send(()).unwrap();
    assert!(events.next().await.is_none());
    drop(events);
    reaped(&pool).await;
}

#[tokio::test]
async fn source_port_restart_emits_prior_reading_downtime_before_new_values() {
    use futures_util::StreamExt;
    use kyubi_core::{GapCause, RunId, Source, SourceEvent, TimestampMs};
    use kyubi_source_process::{Polling, ProcessSource};
    let Some((host, pool)) = fixture("normal") else {
        return;
    };
    let device = DeviceId::new("device-1").unwrap();
    let channel = selected().source_channel(&device).unwrap().id();
    let prior = TimestampMs::new(123);
    let mut source = ProcessSource::new(
        host,
        device,
        settings(),
        vec![selected()],
        RunId::new(8),
        Polling {
            interval_ms: NonZeroU64::new(10).unwrap(),
            reconnect_ms: NonZeroU64::new(10).unwrap(),
            outage_heartbeat_ms: NonZeroU64::new(10).unwrap(),
        },
    )
    .unwrap()
    .with_last_seen(BTreeMap::from([(channel, prior)]))
    .unwrap();
    source.connect().await.unwrap();
    let mut events = source.run(Box::pin(std::future::ready(())));
    assert!(
        matches!(events.next().await.unwrap().unwrap(), SourceEvent::Gap(gap) if gap.cause == GapCause::Downtime && gap.last_seen == prior)
    );
    assert!(events.next().await.is_none());
    drop(events);
    reaped(&pool).await;
}

const CREDENTIAL_CANARY: &str = "fixture-r4-token-value-for-conformance";
fn credential_fixture(
    mode: &str,
    secret: &str,
    marker: Option<&std::path::Path>,
    request_bytes: usize,
) -> Option<(Host, Arc<Admission>)> {
    use kyubi_credentials::SecretValue;
    let executable = std::env::var_os("KYUBI_TEST_PLUGIN_PYTHON")
        .unwrap_or_else(|| panic!("set KYUBI_TEST_PLUGIN_PYTHON to the fixture Python executable"));
    let nz = |n| NonZeroUsize::new(n).unwrap();
    let package: InstalledAdapter=serde_json::from_value(serde_json::json!({
        "digest":"11".repeat(32), "bytes":1, "manifest": {
            "format_version":2,"id":"credential-source-fixture","version":"2.0.0","publisher":"fixture only",
            "contract":"source-v4","protocols":["fixture"],"platforms":["portable"],"resources":"signals","capabilities":["read"],
            "credentials":[{"field":"token","purpose":"token","value_max_bytes":512}],
            "setup":{"id":"credential-source-fixture","label":"Credential fixture","description":"Not a production driver",
                "fields":[{"id":"token","label":"Token","help":"Reference","required":true,"max_bytes":128,"kind":{"type":"reference"}}],"actions":[]},
            "entry":{"kind":"runtime","runtime":"fixture-python","artifact":"credential_source.py","arguments":[]},
            "files":[{"path":"credential_source.py","sha256":"22".repeat(32),"bytes":1}]
        }
    })).unwrap();
    let pool = Arc::new(Admission::new(nz(1)).unwrap());
    let host = Host::new(
        ProcessSpec {
            executable: executable.into(),
            arguments: vec![
                "-I".into(),
                PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                    .join("tests/fixtures/credential_source.py")
                    .into_os_string(),
                mode.into(),
            ],
            environment: marker
                .map(|p| {
                    BTreeMap::from([("KYUBI_TEST_OPEN_MARKER".into(), p.as_os_str().to_owned())])
                })
                .unwrap_or_default(),
            checked: Vec::new(),
        },
        package,
        Limits {
            request_timeout_ms: source_policy().request_timeout_ms,
            close_timeout_ms: NonZeroU64::new(1000).unwrap(),
            request_bytes: nz(request_bytes),
            response_bytes: nz(4096),
            io_buffer_bytes: nz(17),
            channels: nz(8),
            values: nz(8),
            payload_bytes: nz(64),
            cursor_bytes: nz(128),
        },
        pool.clone(),
    )
    .unwrap()
    .with_credentials(BTreeMap::from([(
        "token".into(),
        SecretValue::new(secret.into(), nz(512)).unwrap(),
    )]));
    Some((host, pool))
}
fn credential_settings() -> SetupDraft {
    SetupDraft {
        adapter: "credential-source-fixture".into(),
        values: BTreeMap::from([("token".into(), "env:KYUBI_CREDENTIAL_FIXTURE".into())]),
    }
}

#[tokio::test]
async fn credentials_v2_delivers_private_open_and_reuses_captured_snapshot_after_reconnect() {
    let Some((host, pool)) = credential_fixture("valid", CREDENTIAL_CANARY, None, 4096) else {
        return;
    };
    for _ in 0..2 {
        let mut session = host.start().await.unwrap();
        assert!(matches!(host.start().await, Err(Error::Admission(_))));
        session
            .open(
                DeviceId::new("credential-device").unwrap(),
                credential_settings(),
                vec![selected()],
            )
            .await
            .unwrap();
        let samples = session.read().await.unwrap();
        assert_eq!(samples[0].payload, 42u64.to_be_bytes());
        session.close().await.unwrap();
        drop(session);
        reaped(&pool).await;
    }
}

#[tokio::test]
async fn credentials_v2_wrong_identity_or_declaration_never_receives_open() {
    for mode in ["identity", "declarations"] {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("unexpected-open");
        let Some((host, pool)) = credential_fixture(mode, CREDENTIAL_CANARY, Some(&marker), 4096)
        else {
            return;
        };
        assert!(matches!(host.start().await, Err(Error::Protocol)));
        reaped(&pool).await;
        assert!(!marker.exists());
    }
}

#[tokio::test]
async fn credentials_v2_failed_authentication_and_frame_budget_are_redacted_and_reaped() {
    for (secret, budget) in [("wrong-fixture-canary", 4096), (CREDENTIAL_CANARY, 128)] {
        let Some((host, pool)) = credential_fixture("valid", secret, None, budget) else {
            return;
        };
        let mut session = host.start().await.unwrap();
        let failure = session
            .open(
                DeviceId::new("credential-device").unwrap(),
                credential_settings(),
                vec![selected()],
            )
            .await
            .unwrap_err();
        assert!(matches!(
            failure,
            Error::Budget
                | Error::Rejected(
                    kyubi_adapter_contract::adapter_source::SourceFailure::Authentication
                )
        ));
        assert!(!format!("{failure:?} {failure}").contains(secret));
        drop(session);
        reaped(&pool).await;
    }
}

#[tokio::test]
async fn credentials_v2_cancelled_private_open_reaps_and_cannot_reuse_session() {
    let Some((host, pool)) = credential_fixture("stall", CREDENTIAL_CANARY, None, 4096) else {
        return;
    };
    let mut session = host.start().await.unwrap();
    assert!(
        tokio::time::timeout(
            Duration::from_millis(30),
            session.open(
                DeviceId::new("credential-device").unwrap(),
                credential_settings(),
                vec![selected()]
            )
        )
        .await
        .is_err()
    );
    assert!(matches!(session.read().await, Err(Error::Phase)));
    drop(session);
    reaped(&pool).await;
}

#[tokio::test]
async fn repeated_source_loss_is_one_gap_then_bounded_heartbeats_and_one_recovery() {
    use futures_util::StreamExt;
    use kyubi_core::{
        RunId, Source, SourceEvent,
        source_lifecycle::{SourceHistory, SourceLifecycle, SourceTransition},
    };
    let Some((host, pool)) = fixture("capabilities-events-outage") else {
        return;
    };
    let mut source = kyubi_source_process::ProcessSource::new(
        host,
        DeviceId::new("device-1").unwrap(),
        settings(),
        vec![selected()],
        RunId::new(7),
        kyubi_source_process::Polling {
            interval_ms: 10.try_into().unwrap(),
            reconnect_ms: 10.try_into().unwrap(),
            outage_heartbeat_ms: 50.try_into().unwrap(),
        },
    )
    .unwrap()
    .with_lifecycle(Some(SourceLifecycle {
        by: kyubi_core::ActorId::new("fixture").unwrap(),
        device: DeviceId::new("device-1").unwrap(),
        origin: kyubi_core::Hash32::from_bytes([1; 32]),
        selected: kyubi_core::Hash32::from_bytes([2; 32]),
        history: SourceHistory::Legacy,
        at: kyubi_core::TimestampMs::new(0),
        transition: SourceTransition::Opened,
    }));
    source.connect().await.unwrap();
    let (stop, stopped) = tokio::sync::oneshot::channel();
    let mut events = source.run(Box::pin(async {
        let _ = stopped.await;
    }));
    let started = std::time::Instant::now();
    let mut gaps = 0;
    let mut beats = 0;
    let mut recovered = 0;
    tokio::time::timeout(Duration::from_secs(5), async {
        while let Some(event) = events.next().await {
            match event.unwrap() {
                SourceEvent::Gap(gap) if gap.cause == kyubi_core::GapCause::Silence => gaps += 1,
                SourceEvent::Gap(gap) => assert_eq!(gap.cause, kyubi_core::GapCause::Overflow),
                SourceEvent::Lifecycle(event) => {
                    event.validate().unwrap();
                    match event.transition {
                        SourceTransition::StillDown {
                            cause, attempts, ..
                        } => {
                            assert_eq!(cause, kyubi_core::GapCause::Silence);
                            assert!(attempts > 0);
                            beats += 1;
                        }
                        SourceTransition::Recovered { .. } => recovered += 1,
                        _ => panic!("unexpected transition"),
                    }
                }
                SourceEvent::Reading(_) => break,
                _ => panic!("unexpected event"),
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(gaps, 1);
    assert!(beats > 0 && beats <= started.elapsed().as_millis() / 50 + 1);
    assert_eq!(recovered, 1);
    stop.send(()).unwrap();
    while let Some(event) = events.next().await {
        assert!(!matches!(event.unwrap(), SourceEvent::Lifecycle(_)));
    }
    drop(events);
    reaped(&pool).await;
}

#[tokio::test]
async fn shared_qualification_requires_a_real_process_outage_and_sealed_recovery() {
    use kyubi_source_process::conformance;
    let Some(factory) = capability_factory("capabilities-qualification") else {
        return;
    };
    let directory = tempfile::tempdir().unwrap();
    let mut context = source_context();
    let mut definition = capability_definition();
    definition.connection.policy.outage_heartbeat_ms = 50.try_into().unwrap();
    context.lifecycle = Some(kyubi_core::source_lifecycle::SourceLifecycle {
        by: kyubi_core::ActorId::new("qualification").unwrap(),
        device: DeviceId::new(&definition.connection.id).unwrap(),
        origin: kyubi_core::Hash32::from_bytes([1; 32]),
        selected: kyubi_core::Hash32::from_bytes([2; 32]),
        history: kyubi_core::source_lifecycle::SourceHistory::Legacy,
        at: kyubi_core::TimestampMs::new(0),
        transition: kyubi_core::source_lifecycle::SourceTransition::Opened,
    });
    let config = kyubi_wal::WalConfig::builder(
        directory.path().join("wal"),
        context.log.clone(),
        kyubi_wal::LogMode::Sealing,
        context.alarms.clone(),
    )
    .plaintext("test fixture")
    .build()
    .unwrap();
    let mut writer = kyubi_wal::WalWriter::<kyubi_wal::Sealing>::open(config.clone())
        .await
        .unwrap();
    let report = conformance::exercise(
        &factory,
        &definition,
        context,
        &mut writer,
        conformance::Policy {
            deadline: qualification_deadline(),
            pages: 10.try_into().unwrap(),
            batch: 8.try_into().unwrap(),
            history_span: Some(kyubi_core::TimeSpan {
                start: kyubi_core::TimestampMs::new(100),
                end: kyubi_core::TimestampMs::new(200),
            }),
            outage: conformance::OutageFixture {
                program: std::env::var_os("KYUBI_TEST_PLUGIN_PYTHON").unwrap().into(),
                proxy: PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                    .join("tests/fixtures/outage_proxy.py"),
                marker: directory.path().join("outage-control"),
                duration: Duration::from_millis(200),
                poll: Duration::from_millis(10),
            },
        },
    )
    .await
    .unwrap();
    assert_eq!(report.outage_gaps, 1);
    assert!(report.outage_heartbeats > 0);
    writer.close().await.unwrap();
    use futures_util::StreamExt;
    use kyubi_core::{LogReplay, Record, SeqId};
    let reader = kyubi_wal::WalReader::open_detached(config).unwrap();
    let mut records = reader.replay(SeqId::FIRST);
    let mut gaps = 0;
    let mut recovered = 0;
    while let Some(envelope) = records.next().await {
        match envelope.unwrap().record() {
            Record::DataGap(gap)
                if matches!(
                    gap.cause,
                    kyubi_core::GapCause::Disconnected | kyubi_core::GapCause::Silence
                ) =>
            {
                gaps += 1
            }
            Record::SourceLifecycle(life)
                if matches!(
                    life.transition,
                    kyubi_core::source_lifecycle::SourceTransition::Recovered { .. }
                ) =>
            {
                recovered += 1
            }
            _ => {}
        }
    }
    assert_eq!(gaps, 1);
    assert_eq!(recovered, 1);
}

#[tokio::test]
async fn partial_recovery_restores_status_and_the_next_outage_keeps_the_missing_gap() {
    use futures_util::StreamExt;
    use kyubi_adapter_contract::operations::{LinkObserver, LinkState};
    use kyubi_core::{
        Source, SourceEvent,
        source_lifecycle::{SourceHistory, SourceLifecycle, SourceTransition},
    };
    use std::sync::Mutex;
    #[derive(Debug, Default)]
    struct Links {
        link: Mutex<Option<LinkState>>,
        since: Mutex<Option<kyubi_core::TimestampMs>>,
    }
    impl LinkObserver for Links {
        fn link(&self, value: LinkState) {
            *self.link.lock().unwrap() = Some(value);
        }
        fn outage_since(&self, value: Option<kyubi_core::TimestampMs>) {
            *self.since.lock().unwrap() = value;
        }
    }
    let Some((host, pool)) = fixture("capabilities-events-partial") else {
        return;
    };
    let device = DeviceId::new("device-1").unwrap();
    let returning = selected();
    let mut missing = selected();
    missing.address = "never-returns".into();
    let missing_id = missing.source_channel(&device).unwrap().id();
    let links = Arc::new(Links::default());
    let mut source = kyubi_source_process::ProcessSource::new(
        host,
        device.clone(),
        settings(),
        vec![returning, missing],
        kyubi_core::RunId::new(7),
        kyubi_source_process::Polling {
            interval_ms: 10.try_into().unwrap(),
            reconnect_ms: 10.try_into().unwrap(),
            outage_heartbeat_ms: 50.try_into().unwrap(),
        },
    )
    .unwrap()
    .with_link_observer(links.clone())
    .with_lifecycle(Some(SourceLifecycle {
        by: kyubi_core::ActorId::new("fixture").unwrap(),
        device,
        origin: kyubi_core::Hash32::from_bytes([1; 32]),
        selected: kyubi_core::Hash32::from_bytes([2; 32]),
        history: SourceHistory::Legacy,
        at: kyubi_core::TimestampMs::new(0),
        transition: SourceTransition::Opened,
    }));
    source.connect().await.unwrap();
    let (stop, stopped) = tokio::sync::oneshot::channel();
    let mut events = source.run(Box::pin(async {
        let _ = stopped.await;
    }));
    let mut gaps = Vec::new();
    let mut recovered = 0;
    tokio::time::timeout(Duration::from_secs(5), async {
        while let Some(event) = events.next().await {
            match event.unwrap() {
                SourceEvent::Gap(gap) => gaps.push(gap),
                SourceEvent::Lifecycle(life) => match life.transition {
                    SourceTransition::Recovered { .. } => {
                        recovered += 1;
                        assert_eq!(*links.link.lock().unwrap(), Some(LinkState::Up));
                        assert!(links.since.lock().unwrap().is_none());
                    }
                    SourceTransition::StillDown { .. } => assert!(
                        recovered == 0 || (recovered == 1 && gaps.len() == 3),
                        "heartbeats are allowed only during an open source outage"
                    ),
                    _ => {}
                },
                SourceEvent::Reading(_) if recovered == 2 => break,
                _ => {}
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(recovered, 2);
    assert_eq!(gaps.len(), 3);
    assert_eq!(gaps.iter().filter(|g| g.channel == missing_id).count(), 1);
    stop.send(()).unwrap();
    while events.next().await.is_some() {}
    drop(events);
    reaped(&pool).await;
}

#[tokio::test]
async fn oversized_position_is_refused_with_its_cause() {
    let (host, _pool) = fixture("position-oversized").expect("supported Python must be configured");
    let mut session = host.start().await.unwrap();
    session
        .open(
            DeviceId::new("fixture").unwrap(),
            settings(),
            vec![selected()],
        )
        .await
        .unwrap();
    let error = session.read_events().await.err().unwrap().to_string();
    assert!(error.contains("exceeds declared byte budget"), "{error}");
}
#[tokio::test]
async fn malformed_position_is_refused_with_its_cause() {
    for mode in ["position-empty", "position-control"] {
        let (host, _pool) = fixture(mode).expect("supported Python must be configured");
        let mut session = host.start().await.unwrap();
        session
            .open(
                DeviceId::new("fixture").unwrap(),
                settings(),
                vec![selected()],
            )
            .await
            .unwrap();
        let error = session.read_events().await.err().unwrap().to_string();
        assert!(
            error.contains("empty") || error.contains("control characters"),
            "{error}"
        );
    }
}

#[tokio::test]
async fn positioned_subscription_confirms_before_stop_and_after_final_drain_before_close() {
    let (host, _pool) =
        fixture("capabilities-events-position").expect("supported Python must be configured");
    let mut session = host.start().await.unwrap();
    session
        .open(
            DeviceId::new("fixture").unwrap(),
            settings(),
            vec![selected()],
        )
        .await
        .unwrap();
    let batch = session.read_events().await.unwrap();
    let token = batch.position.unwrap();
    assert!(session.stop_intake().await.is_err());
    assert!(session.read_events().await.is_err());
    session.sealed_through(token.clone()).await.unwrap();
    assert!(session.sealed_through(token).await.is_err());
    session.stop_intake().await.unwrap();
    let batch = session.read_events().await.unwrap();
    assert!(batch.finished);
    assert!(session.close().await.is_err());
    session
        .sealed_through(batch.position.unwrap())
        .await
        .unwrap();
    session.close().await.unwrap();
}

#[tokio::test]
async fn malformed_position_is_terminal_in_the_normal_source_path() {
    use futures_util::StreamExt;
    use kyubi_adapter_contract::adapter_capabilities::SourceFactory;
    let factory =
        capability_factory("position-empty").expect("supported Python must be configured");
    let definition = capability_definition();
    let mut source = factory.source(&definition, source_context()).unwrap();
    source.connect().await.unwrap();
    let mut events = source.run(Box::pin(std::future::pending()));
    loop {
        if let Err(error) = events.next().await.unwrap() {
            assert!(
                error.is_terminal(),
                "Malformed tokens must need correction, not reconnect: {error}"
            );
            assert!(
                std::error::Error::source(&error)
                    .unwrap()
                    .to_string()
                    .contains("empty"),
                "{error}"
            );
            break;
        }
    }
}

fn controlled_factory(
    mode: &'static str,
    environment: BTreeMap<std::ffi::OsString, std::ffi::OsString>,
    controls: kyubi_adapter_contract::fault_control::FaultControls,
) -> kyubi_source_process::Factory {
    let pool = Arc::new(Admission::new(NonZeroUsize::new(2).unwrap()).unwrap());
    kyubi_source_process::Factory::new(move |_, _, _| {
        fixture_with_admission(mode, environment.clone(), pool.clone())
            .map(|p| p.0)
            .ok_or_else(|| kyubi_core::SourceError::Configuration("fixture unavailable".into()))
    })
    .with_fault_controls(controls)
}
fn fast_controls() -> kyubi_adapter_contract::fault_control::FaultControls {
    kyubi_adapter_contract::fault_control::FaultControls {
        min_read_interval_ms: control_ms(10),
        max_fault_wait_ms: control_ms(40),
        malformed_retry_ms: control_ms(120),
        restart_limit_per_hour: std::num::NonZeroU32::new(2).unwrap(),
        ..Default::default()
    }
}

#[tokio::test]
async fn host_controls_refuse_a_profile_below_the_floor_without_clamping() {
    use kyubi_adapter_contract::adapter_capabilities::SourceFactory;
    let factory = controlled_factory("repeat", BTreeMap::new(), fast_controls());
    let mut definition = capability_definition();
    assert_eq!(definition.connection.policy.interval_ms.get(), 1);
    let error = match factory.source(&definition, source_context()) {
        Ok(_) => panic!("below-floor profile accepted"),
        Err(e) => e,
    };
    assert!(
        format!("{error}: {}", std::error::Error::source(&error).unwrap())
            .contains("below host minimum 10 ms")
    );
    assert_eq!(definition.connection.policy.interval_ms.get(), 1);
    definition.connection.policy.interval_ms = control_ms(20);
    assert!(factory.source(&definition, source_context()).is_ok());
}

fn control_ms(value: u64) -> NonZeroU64 {
    NonZeroU64::new(value).unwrap()
}

#[tokio::test]
async fn host_controls_fifty_process_connections_share_one_device_budget() {
    use futures_util::StreamExt;
    use kyubi_adapter_contract::adapter_capabilities::SourceFactory;
    let pool = Arc::new(Admission::new(NonZeroUsize::new(50).unwrap()).unwrap());
    let factory = kyubi_source_process::Factory::new(move |_, _, _| {
        fixture_with_admission("repeat", BTreeMap::new(), pool.clone())
            .map(|p| p.0)
            .ok_or_else(|| kyubi_core::SourceError::Configuration("fixture unavailable".into()))
    })
    .with_fault_controls(fast_controls());
    let mut sources = Vec::new();
    for n in 0..50 {
        let mut definition = capability_definition();
        definition.connection.id = format!("connection-{n}");
        definition.connection.policy.interval_ms = control_ms(10);
        definition.connection.policy.device_address = None;
        definition.connection.settings.values.insert(
            "endpoint".into(),
            if n % 2 == 0 {
                "tcp://PLC.Example.:502/path"
            } else {
                "plc.example:123"
            }
            .into(),
        );
        let mut source = factory.source(&definition, source_context()).unwrap();
        source.connect().await.unwrap();
        sources.push(source);
    }
    let start = tokio::time::Instant::now();
    futures_util::future::join_all(sources.iter_mut().map(|source| async {
        let mut events = source.run(Box::pin(std::future::pending()));
        assert!(matches!(
            events.next().await.unwrap().unwrap(),
            kyubi_core::SourceEvent::Reading(_)
        ));
    }))
    .await;
    assert!(start.elapsed() >= Duration::from_millis(490));
}

#[test]
fn host_controls_hostile_intervals_are_refused_without_rewriting() {
    let baseline = capability_definition().connection.policy;
    let host = kyubi_config::bootstrap_policy().unwrap();
    for interval in [
        serde_json::json!(0),
        serde_json::json!(-1),
        serde_json::json!(1),
        serde_json::json!(u64::MAX),
    ] {
        let mut value = serde_json::to_value(&baseline).unwrap();
        value["interval_ms"] = interval;
        let refused = serde_json::from_value::<
            kyubi_adapter_contract::installed_sources::SourcePolicy,
        >(value)
        .map(|p| {
            p.validate(host.admission).is_err()
                || host.fault_controls.validate_source("hostile", &p).is_err()
        })
        .unwrap_or(true);
        assert!(refused);
    }
}

#[derive(Debug, Default)]
struct RetryStatus(std::sync::Mutex<Vec<(Option<String>, Option<kyubi_core::TimestampMs>)>>);
impl kyubi_adapter_contract::operations::LinkObserver for RetryStatus {
    fn link(&self, _: kyubi_adapter_contract::operations::LinkState) {}
    fn retry(&self, cause: Option<&str>, next: Option<kyubi_core::TimestampMs>) {
        self.0
            .lock()
            .unwrap()
            .push((cause.map(str::to_owned), next));
    }
}
#[tokio::test]
async fn host_controls_malformed_data_seals_one_failed_record_and_retries_later() {
    terminal_fault_recovers("malformed-once").await;
    terminal_fault_recovers("wrong-protocol-once").await;
}
async fn terminal_fault_recovers(mode: &'static str) {
    use futures_util::StreamExt;
    use kyubi_adapter_contract::adapter_capabilities::SourceFactory;
    use kyubi_core::{SourceEvent, source_lifecycle::*};
    let dir = tempfile::tempdir().unwrap();
    let factory = controlled_factory(
        mode,
        BTreeMap::from([(
            "KYUBI_TEST_DISCONNECT_MARKER".into(),
            dir.path().join("marker").into_os_string(),
        )]),
        fast_controls(),
    );
    let mut definition = capability_definition();
    definition.connection.policy.interval_ms = control_ms(10);
    let status = Arc::new(RetryStatus::default());
    let mut context = source_context();
    context.observer = status.clone();
    context.lifecycle = Some(SourceLifecycle {
        by: kyubi_core::ActorId::new("test").unwrap(),
        device: DeviceId::new(&definition.connection.id).unwrap(),
        origin: kyubi_core::Hash32::from_bytes([1; 32]),
        selected: kyubi_core::Hash32::from_bytes([2; 32]),
        history: SourceHistory::Legacy,
        at: kyubi_core::TimestampMs::new(0),
        transition: SourceTransition::Opened,
    });
    let log = context.log.clone();
    let mut store = kyubi_core::testing::InMemoryLogStore::new(log);
    let mut source = factory.source(&definition, context).unwrap();
    source.connect().await.unwrap();
    let (stop, stopped) = tokio::sync::oneshot::channel();
    let mut events = source.run(Box::pin(async {
        let _ = stopped.await;
    }));
    let mut failures = 0;
    let mut failed_at = None;
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            match events.next().await.unwrap() {
                Err(e) => {
                    assert!(matches!(e, kyubi_core::SourceError::MalformedData(_)));
                    failed_at = Some(tokio::time::Instant::now());
                }
                Ok(SourceEvent::Lifecycle(event))
                    if matches!(event.transition, SourceTransition::ReadFailed { .. }) =>
                {
                    failures += 1;
                    kyubi_core::LogStore::append(
                        &mut store,
                        vec![kyubi_core::Record::SourceLifecycle(event)],
                    )
                    .await
                    .unwrap();
                }
                Ok(SourceEvent::Reading(_)) => {
                    assert!(failed_at.unwrap().elapsed() >= Duration::from_millis(120));
                    break;
                }
                Ok(_) => {}
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(failures, 1);
    let samples = status.0.lock().unwrap().clone();
    assert!(samples.iter().any(|(cause, next)| {
        cause
            .as_ref()
            .is_some_and(|s| s.contains("MalformedDocument") || s.contains("protocol mismatch"))
            && next.is_some()
    }));
    assert_eq!(samples.last().unwrap(), &(None, None));
    let _ = stop.send(());
    while let Some(event) = events.next().await {
        event.unwrap();
    }
}

#[tokio::test]
async fn host_controls_crash_loop_stops_at_the_hourly_restart_limit() {
    use futures_util::StreamExt;
    use kyubi_adapter_contract::adapter_capabilities::SourceFactory;
    let factory = controlled_factory("crash-always", BTreeMap::new(), fast_controls());
    let mut definition = capability_definition();
    definition.connection.policy.interval_ms = control_ms(10);
    let status = Arc::new(RetryStatus::default());
    let mut context = source_context();
    context.observer = status.clone();
    let mut source = factory.source(&definition, context).unwrap();
    source.connect().await.unwrap();
    let mut events = source.run(Box::pin(std::future::pending()));
    let mut crashes = 0;
    let mut stopped = 0;
    tokio::time::timeout(Duration::from_secs(5), async {
        while let Some(event) = events.next().await {
            match event {
                Err(kyubi_core::SourceError::ProcessCrashed(_)) => crashes += 1,
                Err(error) => {
                    assert!(error.is_terminal());
                    assert!(
                        std::error::Error::source(&error)
                            .unwrap()
                            .to_string()
                            .contains("2 per hour")
                    );
                    stopped += 1;
                }
                Ok(_) => {}
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(crashes, 3); // Initial child and exactly two allowed restarts.
    assert_eq!(stopped, 1);
    let samples = status.0.lock().unwrap();
    assert!(
        samples
            .last()
            .unwrap()
            .0
            .as_ref()
            .unwrap()
            .contains("source stopped")
    );
    assert!(samples.last().unwrap().1.is_none());
}

#[tokio::test]
async fn host_controls_hundred_transient_failures_keep_one_outage_and_recover_all_readings() {
    use futures_util::StreamExt;
    use kyubi_adapter_contract::adapter_capabilities::SourceFactory;
    use kyubi_core::SourceEvent;
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("attempts");
    let controls = kyubi_adapter_contract::fault_control::FaultControls {
        min_read_interval_ms: control_ms(1),
        max_fault_wait_ms: control_ms(4),
        ..fast_controls()
    };
    let factory = controlled_factory(
        "down-hundred",
        BTreeMap::from([(
            "KYUBI_TEST_DISCONNECT_MARKER".into(),
            marker.clone().into_os_string(),
        )]),
        controls,
    );
    let mut definition = capability_definition();
    definition.connection.policy.interval_ms = control_ms(1);
    definition.connection.policy.outage_heartbeat_ms = control_ms(60000);
    let mut source = factory.source(&definition, source_context()).unwrap();
    source.connect().await.unwrap();
    let (stop, stopped) = tokio::sync::oneshot::channel();
    let mut events = source.run(Box::pin(async {
        let _ = stopped.await;
    }));
    // Counted, not timed: the hundred failures each give at most a bounded number of events
    // (one gap for the whole outage, retry errors); the first reading ends the walk.
    let mut gaps = 0;
    let mut seen = 0_usize;
    loop {
        seen += 1;
        assert!(
            seen < 100 * 10,
            "the source neither recovered nor stopped after {seen} events"
        );
        match events.next().await.unwrap() {
            Ok(SourceEvent::Gap(_)) => gaps += 1,
            Ok(SourceEvent::Reading(r)) => {
                assert_eq!(r.payload.as_bytes(), &[255; 8]);
                break;
            }
            Err(e) => assert!(!e.is_terminal()),
            Ok(_) => {}
        }
    }
    assert_eq!(gaps, 1);
    assert_eq!(std::fs::read_to_string(marker).unwrap(), "100");
    let _ = stop.send(());
    while let Some(e) = events.next().await {
        e.unwrap();
    }
}

#[tokio::test]
async fn a_real_worker_reads_faster_while_onboarding_never_above_the_device_cap_then_at_the_normal_rate()
 {
    use futures_util::StreamExt;
    use kyubi_adapter_contract::{
        adapter_capabilities::SourceFactory, installed_sources::Onboarding,
    };
    use kyubi_core::SourceEvent;
    let factory = controlled_factory("repeat", BTreeMap::new(), fast_controls());
    let mut definition = capability_definition();
    // Normal: a read every 600 ms. Onboarding asks for 20 ms for four reads; this device
    // tolerates a read every 150 ms at most, so 150 ms is what it gets.
    definition.connection.policy.interval_ms = control_ms(600);
    definition.connection.policy.read_cap_interval_ms = Some(control_ms(150));
    definition.connection.policy.onboarding = Some(Onboarding {
        interval_ms: control_ms(20),
        reads: control_ms(4),
    });
    let mut source = factory.source(&definition, source_context()).unwrap();
    source.connect().await.unwrap();
    let (stop, stopped) = tokio::sync::oneshot::channel();
    let mut events = source.run(Box::pin(async move {
        let _ = stopped.await;
    }));
    // The fixture answers every read with two readings; the first carries source time 123.
    let mut reads = Vec::new();
    while reads.len() < 7 {
        let event = tokio::time::timeout(Duration::from_secs(20), events.next())
            .await
            .expect("the worker stopped reading")
            .unwrap()
            .unwrap();
        if let SourceEvent::Reading(reading) = event
            && reading.t_origin.map(kyubi_core::TimestampMs::get) == Some(123)
        {
            reads.push(std::time::Instant::now());
        }
    }
    stop.send(()).unwrap();
    while let Some(event) = events.next().await {
        event.unwrap();
    }
    let gaps: Vec<u128> = reads
        .windows(2)
        .map(|pair| pair[1].duration_since(pair[0]).as_millis())
        .collect();
    // Scheduling noise of a real child process: 30 ms either way.
    for (at, gap) in gaps.iter().enumerate() {
        if at < 3 {
            assert!(
                (120..450).contains(gap),
                "onboarding read {at}: {gap} ms, wanted the 150 ms cap; all gaps {gaps:?}"
            );
        } else {
            assert!(
                *gap >= 570,
                "read {at} after onboarding: {gap} ms, wanted the normal 600 ms; all gaps {gaps:?}"
            );
        }
    }
}

#[tokio::test]
async fn a_package_that_stops_early_is_shown_with_its_exit_and_what_it_said() {
    let Some((host, _pool)) = fixture("exit-early") else {
        return;
    };
    // Always kept (bounded by the shipped setting), so even the plain host says why.
    let plain = host.start().await.err().unwrap().to_string();
    assert!(
        plain.contains("the CA file /missing/ca.pem cannot be read"),
        "{plain}"
    );
    let (host, _pool) = fixture("exit-early").unwrap();
    let kept = host.keeping(NonZeroUsize::new(256).unwrap());
    let error = kept.start().await.err().unwrap();
    let text = error.to_string();
    assert!(text.contains("exit code 3"), "{text}");
    assert!(
        text.contains("the CA file /missing/ca.pem cannot be read"),
        "{text}"
    );
    // Still the failure it explains, for retry and terminal decisions.
    assert!(matches!(
        error.cause(),
        kyubi_source_process::Error::Io | kyubi_source_process::Error::Protocol
    ));
}
