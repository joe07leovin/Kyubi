//! The front door against this engine: the shared contract suite unchanged, a page change
//! byte-identical to a workbook import, stale and hostile changes refused and audited, source
//! states with causes, and bounded pages under load.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::*;
use kyubi_base::cli::{MappingExportArgs, MappingFormat, MappingImportArgs};
use kyubi_core::{
    ChannelAddress, DeviceId, EdgeId, MonoNs, PayloadEncoding, QualityClass, RawReading, RunId,
    SourceChannel, SourceQuality,
};
use std::num::NonZeroUsize;
use tempfile::TempDir;

const AT: i64 = 1_763_400_000_000;
fn pinned() -> TimestampMs {
    TimestampMs::new(AT)
}

fn person(name: &str) -> api::Caller {
    api::Caller {
        person: Some(api::Name::new(name).unwrap()),
        role: Some(api::Name::new("operator").unwrap()),
    }
}

fn budget() -> api::ReadBudget {
    api::ReadBudget {
        calls: NonZeroUsize::new(4).unwrap(),
        items: NonZeroUsize::new(256).unwrap(),
        bytes: NonZeroUsize::new(1 << 20).unwrap(),
    }
}

/// A configuration of the test's own; never the repository's config/ or data/.
fn config_in(dir: &Path) -> PathBuf {
    config_with(dir, &["isa95-isa88", "isa51"])
}

/// A configuration in `dir` with the schema `packs`.
fn config_with(dir: &Path, packs: &[&str]) -> PathBuf {
    let path = dir.join("channels.toml");
    std::fs::write(
        &path,
        crate::context_fixture::with_schema(
            &format!(
                "[edge]\nid='edge-test'\nstate_dir={:?}\nlog_dir={:?}\n",
                dir.join("state").display().to_string(),
                dir.join("log").display().to_string()
            ),
            packs,
            &[("enterprise", "gis"), ("site", "pbg")],
        ),
    )
    .unwrap();
    path
}

/// The demo plant exported by the pre-fill and stored as it came: every row unsure.
fn stored_prefill(dir: &Path) -> PathBuf {
    stored_prefill_with(dir, config_in(dir))
}

/// The demo plant exported by the pre-fill and stored under `config`.
fn stored_prefill_with(dir: &Path, config: PathBuf) -> PathBuf {
    let file = dir.join("first.csv");
    kyubi_base::commands::mapping_export::run(
        &kyubi_base::role::RolePorts::default(),
        &config,
        &MappingExportArgs {
            device: None,
            demo_plant: true,
            edge: None,
            format: Some(MappingFormat::Csv),
            out: Some(file.clone()),
            keep: None,
        },
        |_, _| panic!("the demo export starts no package"),
    )
    .unwrap();
    import(&config, &file, "setup");
    config
}

fn import(config: &Path, file: &Path, by: &str) {
    kyubi_base::commands::mapping_import::run_with_clock(
        &kyubi_base::role::RolePorts::default(),
        config,
        &MappingImportArgs {
            allow_unprotected: false,
            file: file.to_owned(),
            yes: true,
            into: None,
            demo_plant: true,
            by: Some(by.to_owned()),
            edge: None,
        },
        &mut std::io::empty(),
        &mut std::io::sink(),
        &mut std::io::sink(),
        pinned,
    )
    .unwrap();
}

/// The role context a test's ports start from: no other role's ports, the site's log handles.
fn context(config: &Path) -> kyubi_base::role::Context {
    kyubi_base::role::Context {
        config: config.to_owned(),
        state: None,
        credentials: Arc::new(crate::credential_tests::provider()),
        owners: Default::default(),
        ports: Arc::default(),
        definitions: Arc::new(kyubi_collector::definitions_log::Writing::definitions(
            config,
        )),
        learning: Arc::new(kyubi_collector::learning_log::writing(config)),
    }
}

fn ports(config: &Path) -> Arc<Ports> {
    Ports::start_with(&context(config), pinned, true).unwrap()
}

fn unsure(ports: &Ports) -> api::UnsureView {
    match ports
        .look_now(
            api::LookQuery::Unsure {
                after: None,
                limit: NonZeroUsize::new(100).unwrap(),
            },
            budget(),
        )
        .unwrap()
    {
        api::LookReply::Unsure(view) => view,
        other => panic!("{other:?}"),
    }
}

/// Tags the check would accept as they stand.
fn confirmable(view: &api::UnsureView) -> Vec<api::TagRef> {
    let found: Vec<_> = view
        .page
        .items
        .iter()
        .filter(|t| t.problems.is_empty())
        .map(|t| t.tag.clone())
        .collect();
    assert!(found.len() >= 2, "the demo pre-fill has confirmable tags");
    found
}

fn confirm(tag: api::TagRef) -> api::MappingEdit {
    api::MappingEdit::Confirm {
        tag,
        evidence: String::new(),
        asked_at_ms: None,
    }
}

fn change(view: api::Digest, edit: api::MappingEdit) -> api::ContextChange {
    api::ContextChange {
        resource: api::ContextResource::Mapping,
        candidate: api::Artifact {
            id: api::Name::new("mapping").unwrap(),
            digest: view,
        },
        edit: Some(edit),
        relationship: None,
        language: None,
        register: None,
    }
}

async fn review(
    ports: &Ports,
    who: &api::Caller,
    c: api::ContextChange,
) -> Result<api::Digest, api::Error> {
    match api::Context::review(ports, who, c).await? {
        api::ReviewResult::Ready(r) => Ok(r.digest),
        api::ReviewResult::Job(_) => panic!("reviews are immediate"),
    }
}

async fn apply(
    ports: &Ports,
    who: &api::Caller,
    digest: api::Digest,
) -> Result<api::Progress, api::Error> {
    let job = api::Context::apply(
        ports,
        who,
        api::Apply {
            digest,
            approvals: vec![],
            signature: None,
        },
    )
    .await?;
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            match api::Jobs::progress(ports, who, &job).await {
                Ok(api::Progress::Queued) => tokio::time::sleep(Duration::from_millis(10)).await,
                other => return other,
            }
        }
    })
    .await
    .expect("the change did not finish")
}

/// Setup that seals with its own small runtime runs before the test's runtime starts.
fn run<F: std::future::Future>(test: F) -> F::Output {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(test)
}

fn mapping_bytes(config: &Path) -> Vec<u8> {
    let held =
        kyubi_collector::mapping_bundle::current(&kyubi_collector::state::store(config)).unwrap();
    std::fs::read(held.mapping).unwrap()
}

fn history(config: &Path) -> Vec<Vec<u8>> {
    let dir = kyubi_collector::mapping_history::dir_beside(&kyubi_collector::state::store(config));
    let reader = kyubi_collector::log_view::open(&dir, &Default::default()).unwrap();
    reader
        .rows_since_blocking(None, kyubi_core::Limit::new(1000).unwrap())
        .unwrap()
        .iter()
        .map(Envelope::to_bytes)
        .collect()
}

/// The sealed access log, read once the engine that wrote it has closed it: the explicit stop
/// seals every queued decision and closes the log before it returns, whoever else still holds
/// the ports (the mapping preparation or the rule-wait check, for a moment).
fn closed_access(config: &Path, ports: Arc<Ports>) -> Vec<AccessAudit> {
    ports.stop();
    drop(ports);
    access(config)
}

/// The stop signals the preparation worker before it joins it: a worker that has not begun
/// its steps when the stop comes takes none of them, so the join never waits for them.
#[test]
fn the_stop_signals_the_prepare_worker_before_joining_it() {
    let dir = TempDir::new().unwrap();
    let config = with_packs(dir.path());
    let (go, gate) = std::sync::mpsc::channel::<()>();
    let ports = Ports::start_with_access(
        &context(&config),
        pinned,
        true,
        AccessLog::start,
        move || {
            let _ = gate.recv();
        },
    )
    .unwrap();
    let stopping = {
        let ports = ports.clone();
        std::thread::spawn(move || ports.stop())
    };
    // The stop is given (its signal taken) before the stop joins the held worker.
    while !ports.stopping() {
        std::thread::yield_now();
    }
    drop(go);
    stopping.join().unwrap();
    assert_eq!(
        ports
            .prepare_steps
            .load(std::sync::atomic::Ordering::SeqCst),
        0,
        "the preparation went on after the stop"
    );
}

fn access(config: &Path) -> Vec<AccessAudit> {
    let dir = kyubi_collector::state::dir(config).join("access-log");
    let reader = kyubi_collector::log_view::open(&dir, &Default::default()).unwrap();

    reader
        .rows_since_blocking(None, kyubi_core::Limit::new(10_000).unwrap())
        .unwrap()
        .into_iter()
        .filter_map(|e| {
            e.record()
                .open::<kyubi_context_contract::access_audit::AccessAudit>()
                .map(Result::unwrap)
        })
        .collect()
}

#[test]
fn the_shared_contract_suite_runs_unchanged_against_the_real_engine() {
    let dir = TempDir::new().unwrap();
    let config = stored_prefill(dir.path());
    let ports = ports(&config);
    let screens = Screens::load(&config).unwrap();
    let plant = ports
        .look_now(
            api::LookQuery::Plant {
                parent: None,
                after: None,
                limit: NonZeroUsize::new(10).unwrap(),
            },
            budget(),
        )
        .unwrap();
    let cases = [
        api::conformance::LookCase {
            query: api::LookQuery::Screens {},
            expected: api::LookReply::Screens(api::ScreenSettings {
                refresh_ms: screens.refresh_ms,
                page_items: screens.page_items,
                stale_after_ms: screens.stale_after_ms,
                change_wait_ms: screens.change_wait_ms,
                card_values: screens.card_values,
                calls_at_once: budget().calls,
                notice_ms: screens.notice_ms,
                confirm_tags: screens.confirm_tags,
            }),
        },
        api::conformance::LookCase {
            query: api::LookQuery::Health {},
            expected: api::LookReply::Health(api::Health {
                state: api::HealthState::Healthy,
                at_ms: AT,
            }),
        },
        api::conformance::LookCase {
            query: api::LookQuery::Plant {
                parent: None,
                after: None,
                limit: NonZeroUsize::new(10).unwrap(),
            },
            expected: plant,
        },
    ];
    run(async {
        api::conformance::look(ports.as_ref(), &person("alice"), budget(), &cases)
            .await
            .unwrap();
        let never = api::Digest(kyubi_core::Hash32::from_bytes([7; 32]));
        api::conformance::unknown_context_review(ports.as_ref(), &person("alice"), never)
            .await
            .unwrap();
    });
}

#[test]
fn a_confirm_from_the_page_seals_the_same_bytes_as_the_same_confirm_from_the_workbook() {
    let (page, book) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let (page_config, book_config) = (stored_prefill(page.path()), stored_prefill(book.path()));
    assert_eq!(history(&page_config), history(&book_config));
    let ports = ports(&page_config);
    let view = unsure(&ports);
    let tag = confirmable(&view)[0].clone();
    let tester = person("tester");
    run(async {
        let digest = review(&ports, &tester, change(view.view, confirm(tag.clone())))
            .await
            .unwrap();
        assert_eq!(
            apply(&ports, &tester, digest).await.unwrap(),
            api::Progress::Complete { result: None }
        );
    });

    // The same answer typed into the exported workbook and imported under the same name.
    let schema = kyubi_collector::workspace::load(&book_config)
        .unwrap()
        .context
        .mapping_schema()
        .unwrap();
    let mut rows =
        kyubi_mapping_csv::read_mapping_with(&schema, &mapping_bytes(&book_config)).unwrap();
    for row in &mut rows {
        if row.device == tag.device && row.address == tag.address {
            row.status = "confirmed".into();
        }
    }
    let file = book
        .path()
        .join("drafts")
        .join(&Screens::load(&book_config).unwrap().change_file);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let metadata = kyubi_context::mapping_revision::ExportMetadata {
        base_digest: kyubi_collector::mapping_commit::head_digest(&kyubi_collector::state::store(
            &book_config,
        ))
        .unwrap(),
        captured_at: "2025-11-17T00:00:00Z".into(),
    };
    std::fs::write(
        &file,
        kyubi_mapping_csv::write_mapping_with_metadata(&schema, &rows, Some(&metadata)).unwrap(),
    )
    .unwrap();
    import(&book_config, &file, "tester");

    assert_eq!(mapping_bytes(&page_config), mapping_bytes(&book_config));
    let (sealed_page, sealed_book) = (history(&page_config), history(&book_config));
    assert_eq!(sealed_page.len(), 2);
    assert_eq!(sealed_page, sealed_book, "sealed history records differ");
    // The change's own access record was sealed before it was stored.
    assert!(
        closed_access(&page_config, ports)
            .iter()
            .any(|a| a.phase == "apply"
                && a.outcome == "change_requested"
                && a.person.as_deref() == Some("tester"))
    );
}

#[test]
fn unsure_cohorts_name_exactly_the_existing_review_group() {
    let dir = TempDir::new().unwrap();
    let config = stored_prefill(dir.path());
    let ports = ports(&config);
    let view = unsure(&ports);
    assert!(!view.page.items.is_empty());
    for tag in &view.page.items {
        let same: Vec<_> = view
            .page
            .items
            .iter()
            .filter(|other| other.cohort == tag.cohort)
            .collect();
        assert_eq!(same.len() as u64, tag.look_alikes + 1);
        assert_eq!(same[0].tag, tag.cohort);
    }
    // Read-only cohort inspection neither seals an import nor changes its revision.
    assert_eq!(unsure(&ports).view, view.view);
}

#[test]
fn a_change_on_a_stale_view_is_refused_with_its_reason_and_nothing_changes() {
    let dir = TempDir::new().unwrap();
    let config = stored_prefill(dir.path());
    let ports = ports(&config);
    let view = unsure(&ports);
    let first = confirmable(&view)[0].clone();
    let second = confirmable(&view)[1].clone();
    let alice = person("alice");
    // A view digest that is not the current one.
    let old = api::Digest(kyubi_core::Hash32::from_bytes([1; 32]));
    run(async {
        assert_eq!(
            review(&ports, &alice, change(old, confirm(first.clone()))).await,
            Err(api::Error::Conflict)
        );
        // Reviewed, then the mapping changes underneath before apply.
        let pending = review(&ports, &alice, change(view.view, confirm(first)))
            .await
            .unwrap();
        let other = review(&ports, &alice, change(view.view, confirm(second)))
            .await
            .unwrap();
        apply(&ports, &alice, other).await.unwrap();
        let before = (mapping_bytes(&config), history(&config));
        assert_eq!(
            apply(&ports, &alice, pending).await.unwrap(),
            api::Progress::Failed {
                error: api::Error::Conflict
            }
        );
        assert_eq!((mapping_bytes(&config), history(&config)), before);
        assert_eq!(
            api::Error::Conflict.to_string(),
            "The engine state changed; review again"
        );
    });
}

#[test]
fn hostile_changes_are_refused_and_audited_and_nothing_changes() {
    let dir = TempDir::new().unwrap();
    let config = stored_prefill(dir.path());
    let ports = ports(&config);
    let view = unsure(&ports);
    let tag = confirmable(&view)[0].clone();
    let (alice, mallory) = (person("alice"), person("mallory"));
    let before = (mapping_bytes(&config), history(&config));
    let missing = api::TagRef {
        device: "no-such-source".into(),
        address: "'; DROP TABLE mapping; --".into(),
    };
    run(async {
        assert_eq!(
            review(&ports, &alice, change(view.view, confirm(missing))).await,
            Err(api::Error::NotFound)
        );
        for (column, value, why) in [
            (
                "not-a-column".to_owned(),
                "x".to_owned(),
                api::Reason::LevelNotInSchema,
            ),
            (
                view.columns[0].column.clone(),
                "line\nbreak".to_owned(),
                api::Reason::ValueNotPlain,
            ),
            (
                view.columns[0].column.clone(),
                "x".repeat(10_000),
                api::Reason::ValueNotPlain,
            ),
        ] {
            let edit = api::MappingEdit::Correct {
                evidence: String::new(),
                tag: tag.clone(),
                cells: BTreeMap::from([(column, value)]),
            };
            assert_eq!(
                review(&ports, &alice, change(view.view, edit)).await,
                Err(api::Error::Refused(why))
            );
        }
        // A review is bound to its person and used once.
        let digest = review(&ports, &alice, change(view.view, confirm(tag)))
            .await
            .unwrap();
        assert_eq!(
            apply(&ports, &mallory, digest).await,
            Err(api::Error::UnknownReview)
        );
        assert_eq!(
            apply(&ports, &alice, digest).await,
            Err(api::Error::UnknownReview)
        );
        assert_eq!((mapping_bytes(&config), history(&config)), before);
        // Refusals reach the sealed access log through the audit port.
        api::AuditSink::record(
            ports.as_ref(),
            api::Audit {
                caller: api::Caller::anonymous(),
                group: None,
                phase: api::Phase::Transport,
                decision: api::AuditDecision::Refused {
                    error: api::Error::Unauthorized,
                },
            },
        )
        .unwrap();
    });
    let sealed = closed_access(&config, ports);
    assert!(
        sealed
            .iter()
            .any(|a| a.outcome == "refused.unauthorized" && a.person.is_none())
    );
}

fn write_status(config: &Path, sources: serde_json::Value, at: i64) {
    let state = kyubi_collector::state::dir(config);
    std::fs::create_dir_all(&state).unwrap();
    let snapshot = serde_json::json!({"version":1,"instance":1,"at_ms":at,"phase":"running",
        "sealed_values":0,"sealed_payload_bytes":0,"sealed_gaps":0,"values_rate":null,"payload_rate":null,
        "append_us":null,"worst_append_us":null,"append_failures":0,"storage":null,"raw_head":null,
        "decision":null,"sources":sources,"faces":[]});
    std::fs::write(
        state.join(kyubi_collector::operations::FILE),
        snapshot.to_string(),
    )
    .unwrap();
}

fn source(
    device: &str,
    link: &str,
    diagnostic: Option<&str>,
    next_try: Option<i64>,
    last: Option<i64>,
) -> serde_json::Value {
    serde_json::json!({"diagnostic":diagnostic,"next_try_ms":next_try,"device":device,"peer_versions":[],
        "down_since_ms":diagnostic.map(|_| AT - 1000),"sealed_through_ms":null,"epoch":1,
        "link":{"state":link,"at_ms":AT},"received_values":3,"payload_bytes":6,"last_received_ms":last})
}

#[test]
fn a_stopped_source_shows_with_its_cause_and_an_old_sample_is_never_shown_as_live() {
    let dir = TempDir::new().unwrap();
    let config = stored_prefill(dir.path());
    let ports = ports(&config);
    let sources = |ports: &Ports| match ports
        .look_now(api::LookQuery::Sources {}, budget())
        .unwrap()
    {
        api::LookReply::Sources(v) => v,
        other => panic!("{other:?}"),
    };
    assert!(sources(&ports).sources.is_empty());
    write_status(
        &config,
        serde_json::json!([
            source("press-1", "up", None, None, Some(AT - 10)),
            source(
                "press-2",
                "down",
                Some("connection refused"),
                Some(AT + 5000),
                Some(AT - 2000)
            ),
            source("press-3", "failed", Some("package exited"), None, None),
            source("press-4", "up", None, None, Some(AT - 3_600_000)),
        ]),
        AT,
    );
    let view = sources(&ports);
    assert_eq!(view.overview.runtimes, 2);
    let states: Vec<_> = view
        .sources
        .iter()
        .map(|s| (s.source.as_str(), s.state, s.cause.as_deref()))
        .collect();
    assert_eq!(
        states,
        [
            ("press-1", api::SourceState::Up, None),
            (
                "press-2",
                api::SourceState::Retrying,
                Some("connection refused")
            ),
            ("press-3", api::SourceState::Stopped, Some("package exited")),
            ("press-4", api::SourceState::Stale, None),
        ]
    );
    // A status sample from an hour ago says nothing about now.
    write_status(
        &config,
        serde_json::json!([source("press-1", "up", None, None, Some(AT))]),
        AT - 3_600_000,
    );
    assert_eq!(sources(&ports).sources[0].state, api::SourceState::Unknown);
}

#[test]
fn site_assignment_is_explicit_and_storage_keeps_its_own_capacity_and_observation_time() {
    let dir = TempDir::new().unwrap();
    let config = stored_prefill(dir.path());
    let screens = format!(
        "{}\n[site]\nid='assigned-site'\nlabel='Assigned site'\npurpose='Packaging'\n",
        include_str!("../../../config/screens.toml")
    );
    std::fs::write(dir.path().join("screens.toml"), screens).unwrap();
    write_status(&config, serde_json::json!([]), AT);
    let path = kyubi_collector::state::dir(&config).join(kyubi_collector::operations::FILE);
    let mut status: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    status["storage"] = serde_json::json!({"at_ms":AT-1000,"wal_segment_bytes":1200,"total_bytes":1073741824,"free_bytes":1000000,"available_bytes":900000,"unavailable":null});
    std::fs::write(path, status.to_string()).unwrap();
    let ports = ports(&config);
    let api::LookReply::Sources(view) = ports
        .look_now(api::LookQuery::Sources {}, budget())
        .unwrap()
    else {
        panic!("source view expected")
    };
    assert_eq!(view.overview.site.unwrap().id, "assigned-site");
    assert_eq!(view.overview.log_bytes, Some(1200));
    assert_eq!(view.overview.capacity_bytes, Some(1073741824));
    assert_eq!(view.overview.storage_at_ms, Some(AT - 1000));
    assert_eq!(view.overview.needs_naming, unsure(&ports).total);
    assert_eq!(view.overview.missing, unsure(&ports).total);
    assert!(view.overview.command_help["install"].contains("--trust-code"));
    assert!(view.overview.command_help["source"].contains("--adapter"));
}

fn channel(i: usize) -> SourceChannel {
    SourceChannel {
        device: DeviceId::new("press-1").unwrap(),
        adapter: "fixture".into(),
        address: ChannelAddress::new(format!("D:{i}")).unwrap(),
        encoding: PayloadEncoding::U16Be,
    }
}

fn reading(i: usize, value: u16, quality: Option<QualityClass>) -> Record {
    Record::RawPayload(RawReading {
        channel: channel(i),
        payload: value.to_be_bytes().to_vec().into(),
        run: RunId::new(1),
        t_wall: TimestampMs::new(AT),
        t_mono: MonoNs::new(1),
        t_origin: None,
        source_id: None,
        source_quality: quality.map(|class| SourceQuality {
            class,
            native: None,
        }),
        late: None,
    })
}

async fn seal(config: &Path, records: Vec<Record>) {
    let dir = kyubi_collector::log_view::log_dir(config, None);
    std::fs::create_dir_all(&dir).unwrap();
    let cfg = WalConfig::builder(
        &dir,
        LogId::raw(EdgeId::new("edge-test").unwrap()),
        LogMode::Sealing,
        Arc::new(kyubi_collector::log_view::NoAlarms),
    )
    .plaintext("test fixture")
    .build()
    .unwrap();
    let mut wal = WalWriter::<Sealing>::open(cfg).await.unwrap();
    for chunk in records.chunks(1000) {
        wal.append(chunk.to_vec()).await.unwrap();
    }
    wal.close().await.unwrap();
}

fn readings(ports: &Ports, after: Option<api::Name>, limit: usize) -> api::ReadingsView {
    match ports
        .look_now(
            api::LookQuery::Readings {
                source: None,
                after,
                limit: NonZeroUsize::new(limit).unwrap(),
            },
            budget(),
        )
        .unwrap()
    {
        api::LookReply::Readings(v) => v,
        other => panic!("{other:?}"),
    }
}

async fn readings_until(ports: &Ports, ready: impl Fn(&api::ReadingsView) -> bool) {
    tokio::time::timeout(Duration::from_secs(60), async {
        while !ready(&readings(ports, None, 1)) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the follower did not catch up");
}
async fn caught_up(ports: &Ports, total: u64) {
    readings_until(ports, |view| view.total >= total).await;
}

#[test]
fn latest_readings_show_value_quality_gap_and_the_meaning_once_mapped() {
    let dir = TempDir::new().unwrap();
    let config = stored_prefill(dir.path());
    run(async {
        let ports = ports(&config);
        *ports.tracker.names.write().unwrap() =
            Arc::new(kyubi_collector::log_view::Names::with_meaning(
                &channel(1),
                "press-1/oil/temperature",
                Some("degC"),
                &[channel(2)],
            ));
        seal(
            &config,
            vec![
                reading(1, 10, Some(QualityClass::Good)),
                reading(1, 11, Some(QualityClass::Uncertain)),
                reading(2, 20, None),
                Record::DataGap(kyubi_core::DataGap {
                    channel: channel(2).id(),
                    cause: kyubi_core::GapCause::Disconnected,
                    last_seen: TimestampMs::new(AT - 5),
                    detected_at: TimestampMs::new(AT),
                    lost: None,
                }),
            ],
        )
        .await;
        caught_up(&ports, 2).await;
        let view = readings(&ports, None, 10);
        let first = &view.page.items[0];
        assert_eq!(first.point, "press-1 D:1");
        assert_eq!(first.meaning.as_deref(), Some("press-1/oil/temperature"));
        assert_eq!(first.unit.as_deref(), Some("degC"));
        assert_eq!(first.value.as_deref(), Some("11"));
        assert!(first.quality.is_some());
        let second = &view.page.items[1];
        assert_eq!(
            second.meaning, None,
            "an unmapped point keeps its source name only"
        );
        assert_eq!(second.value, None);
        assert_eq!(second.gap.as_ref().map(|g| g.last_seen_ms), Some(AT - 5));
    });
}

#[test]
fn source_pages_filter_by_identity_before_applying_the_cursor() {
    let dir = TempDir::new().unwrap();
    let config = stored_prefill(dir.path());
    run(async {
        let mut other = match reading(1, 33, None) {
            Record::RawPayload(value) => value,
            _ => unreachable!(),
        };
        other.channel.device = DeviceId::new("press-10").unwrap();
        seal(
            &config,
            vec![
                reading(1, 11, None),
                reading(2, 22, None),
                Record::RawPayload(other),
            ],
        )
        .await;
        let ports = ports(&config);
        caught_up(&ports, 3).await;
        let first = ports
            .readings(Some("press-1"), None, NonZeroUsize::MIN)
            .unwrap();
        assert_eq!(first.total, 2);
        assert_eq!(first.page.items[0].source.as_deref(), Some("press-1"));
        let next = ports
            .readings(Some("press-1"), first.page.next.as_ref(), NonZeroUsize::MIN)
            .unwrap();
        assert_eq!(next.page.items.len(), 1);
        assert_eq!(next.page.items[0].value.as_deref(), Some("22"));
        assert!(next.page.next.is_none());
        assert_eq!(
            ports
                .readings(Some("'; DROP TABLE points; --"), None, NonZeroUsize::MIN)
                .unwrap()
                .total,
            0
        );
    });
}

#[test]
fn machines_follow_the_selected_owner_level_and_parent_without_measure_leaves() {
    let dir = TempDir::new().unwrap();
    let config = config_in(dir.path());
    let mut channels = kyubi_collector::workspace::load(&config).unwrap();
    channels.context.pack.owner_level = Some("company-owner".into());
    let parent = api::PlantNode {
        id: api::Name::new("place").unwrap(),
        label: "Custom place".into(),
        level: Some("company-place".into()),
        class: None,
        children: 1,
        measures: 1,
    };
    let owner = api::PlantNode {
        id: api::Name::new("owner").unwrap(),
        label: "Press".into(),
        level: Some("company-owner".into()),
        class: Some("press".into()),
        children: 1,
        measures: 1,
    };
    let leaf = api::PlantNode {
        id: api::Name::new("leaf").unwrap(),
        label: "Temperature".into(),
        level: None,
        class: None,
        children: 0,
        measures: 1,
    };
    let nodes = HashMap::from([
        (parent.id.clone(), (parent.clone(), None)),
        (owner.id.clone(), (owner.clone(), Some(parent))),
        (leaf.id.clone(), (leaf, Some(owner.clone()))),
    ]);
    // Its signals come from two sources; each is named once.
    let row = |device: &str, address: &str| RawMappingRow {
        device: device.into(),
        address: address.into(),
        ..RawMappingRow::default()
    };
    let rows = vec![
        row("press-b", "D:1"),
        row("press-a", "D:2"),
        row("press-b", "D:3"),
    ];
    let bindings = HashMap::from([(owner.id.clone(), vec![0, 1, 2])]);
    let machines = views::machine_inventory(&nodes, &channels, &bindings, &rows, &HashMap::new());
    assert_eq!(machines.len(), 1);
    assert_eq!(
        machines[0].sources,
        vec!["press-a".to_owned(), "press-b".to_owned()]
    );
    assert_eq!(machines[0].node.id, owner.id);
    assert_eq!(machines[0].place, "Custom place");
    assert_eq!(machines[0].kind.as_deref(), Some("press"));
    assert_eq!(machines[0].schema, channels.context.pack.id);
    channels.context.pack.owner_level = None;
    assert!(
        views::machine_inventory(&nodes, &channels, &bindings, &rows, &HashMap::new()).is_empty()
    );
}

#[test]
fn a_confirmed_measure_is_joined_by_tag_with_its_parent_unit_and_latest_value() {
    let dir = TempDir::new().unwrap();
    let config = stored_prefill(dir.path());
    let ports = ports(&config);
    let view = unsure(&ports);
    let stored = ports.prepared().unwrap();
    let tag = view
        .page
        .items
        .iter()
        .find(|item| {
            item.problems.is_empty()
                && stored.rows.iter().any(|row| {
                    row.device == item.tag.device
                        && row.address == item.tag.address
                        && row.uom == "degC"
                })
        })
        .unwrap()
        .tag
        .clone();
    run(async {
        let digest = review(
            &ports,
            &person("operator"),
            change(view.view, confirm(tag.clone())),
        )
        .await
        .unwrap();
        assert_eq!(
            apply(&ports, &person("operator"), digest).await.unwrap(),
            api::Progress::Complete { result: None }
        );
        let mut value = match reading(1, 41, Some(QualityClass::Good)) {
            Record::RawPayload(value) => value,
            _ => unreachable!(),
        };
        value.channel.device = DeviceId::new(&tag.device).unwrap();
        value.channel.address = ChannelAddress::new(&tag.address).unwrap();
        seal(&config, vec![Record::RawPayload(value)]).await;
        caught_up(&ports, 1).await;
        let prepared = ports.prepared().unwrap();
        assert_eq!(prepared.machines.len(), 1);
        let owner = &prepared.machines[0];
        let owner_view = ports
            .measures(&owner.node.id, None, NonZeroUsize::MIN)
            .unwrap();
        assert_eq!(owner_view.machine.as_deref(), Some(owner));
        let api::LookReply::Machines(inventory) = ports
            .look_now(
                api::LookQuery::Machines {
                    after: None,
                    limit: NonZeroUsize::MIN,
                },
                budget(),
            )
            .unwrap()
        else {
            panic!("machine inventory expected")
        };
        assert_eq!(inventory.total, 1);
        assert_eq!(inventory.page.items[0].node.id, owner.node.id);
        assert!(inventory.page.next.is_none());
        // Where it comes from, and its newest reading.
        assert_eq!(inventory.page.items[0].sources, vec![tag.device.clone()]);
        let last = inventory.page.items[0].last.as_ref().unwrap();
        assert_eq!(last.value.as_deref(), Some("41"));
        assert_eq!(last.address.as_deref(), Some(tag.address.as_str()));
        let leaf = prepared
            .nodes
            .iter()
            .find(|(_, (node, _))| node.children == 0)
            .unwrap()
            .0;
        let measures = ports.measures(leaf, None, NonZeroUsize::MIN).unwrap();
        assert!(measures.parent.is_some());
        assert_eq!(measures.total, 1);
        assert_eq!(measures.page.items[0].tag, tag);
        assert_eq!(measures.page.items[0].unit.as_deref(), Some("°C"));
        assert_eq!(
            measures.page.items[0]
                .reading
                .as_ref()
                .unwrap()
                .value
                .as_deref(),
            Some("41")
        );
        assert_eq!(
            measures.page.items[0]
                .reading
                .as_ref()
                .unwrap()
                .source
                .as_deref(),
            Some(tag.device.as_str())
        );
        assert!(matches!(
            ports.measures(
                &api::Name::new("not-a-node").unwrap(),
                None,
                NonZeroUsize::MIN
            ),
            Err(api::Error::NotFound)
        ));
    });
}

#[test]
fn reviewed_profiles_expose_declared_addresses_and_versions_but_no_settings_or_credentials() {
    use kyubi_adapter_contract::{adapter::*, connection_setup::*, installed_sources::*};
    let dir = TempDir::new().unwrap();
    let config = stored_prefill(dir.path());
    let mut channels = kyubi_collector::workspace::load(&config).unwrap();
    let artifact = dir.path().join("fixture.bin");
    std::fs::write(&artifact, b"metadata fixture, never executed").unwrap();
    let candidate = dir.path().join("candidate");
    kyubi_config::packages::qualification::native_candidate(
        &candidate,
        &artifact,
        |path, sha256, bytes| {
            let setup = SetupAdapter {
                id: "independent-fixture".into(),
                label: "Independent transport".into(),
                description: "Metadata only".into(),
                device_identity: vec![kyubi_adapter_contract::device_identity::Part {
                    field: "endpoint".into(),
                    kind: kyubi_adapter_contract::device_identity::Kind::NetworkHost,
                    first_before: None,
                }],
                actions: vec![],
                fields: vec![
                    SetupField {
                        essential: None,
                        draft: None,
                        id: "endpoint".into(),
                        label: "Endpoint".into(),
                        help: "Address".into(),
                        required: true,
                        max_bytes: 256.try_into().unwrap(),
                        kind: SetupValueKind::Endpoint,
                        default: None,
                        apply: None,
                    },
                    SetupField {
                        essential: None,
                        draft: None,
                        id: "credential".into(),
                        label: "Credential".into(),
                        help: "Reference only".into(),
                        required: false,
                        max_bytes: 256.try_into().unwrap(),
                        kind: SetupValueKind::Reference,
                        default: None,
                        apply: None,
                    },
                ],
            };
            let mut manifest = AdapterManifest::native(
                setup,
                PackageFile {
                    path,
                    sha256,
                    bytes,
                },
                "1.2.3",
                "source-v3",
                ResourceKind::Signals,
            )
            .unwrap();
            manifest.protocols = vec!["independent-transport".into()];
            manifest.capabilities = vec![ReadCapability::Read];
            manifest.performance = Some(
                serde_json::from_str(include_str!("../../../testdata/source-rating.json")).unwrap(),
            );
            Ok(manifest)
        },
    )
    .unwrap();
    let installed = kyubi_config::packages::qualification::install_candidate(
        &kyubi_collector::state::dir(&config),
        &candidate,
    )
    .unwrap();
    let connection = InstalledConnection {
        id: "source-a".into(),
        resource: ResourceKind::Signals,
        adapter: installed.package.manifest.id.clone(),
        version: "1.2.3".into(),
        digest: installed.package.digest,
        runtime: None,
        enabled: true,
        channels: vec![],
        settings: SetupDraft {
            adapter: installed.package.manifest.id,
            values: BTreeMap::from([
                ("endpoint".into(), "custom://127.0.0.1:1234/source".into()),
                ("credential".into(), "env:DO_NOT_EXPOSE".into()),
            ]),
        },
        policy: toml::from_str(kyubi_config::installed_sources::DEFAULTS).unwrap(),
    };
    channels.installed.connections = vec![connection.clone()];
    let profiles = views::profiles(
        &config,
        &channels,
        kyubi_collector::settings::bootstrap().packages,
        &HashMap::new(),
    )
    .unwrap();
    let metadata = &profiles["source-a"];
    assert_eq!(metadata.adapter, "independent-fixture");
    assert_eq!(metadata.version, "1.2.3");
    assert_eq!(
        metadata.address.as_deref(),
        Some("custom://127.0.0.1:1234/source")
    );
    let text = serde_json::to_string(&metadata).unwrap();
    assert!(!text.contains("DO_NOT_EXPOSE"));
    assert!(!text.contains("credential"));
    for (hostile, address) in [
        ("https://person:password@example.test", None),
        ("https://example.test?token=secret", Some("example.test")),
        ("https://example.test#secret", Some("example.test")),
    ] {
        channels.installed.connections[0]
            .settings
            .values
            .insert("endpoint".into(), hostile.into());
        assert_eq!(
            views::profiles(
                &config,
                &channels,
                kyubi_collector::settings::bootstrap().packages,
                &HashMap::new()
            )
            .unwrap()["source-a"]
                .address
                .as_deref(),
            address
        );
    }
    channels.installed.connections = vec![connection];
    channels.installed.connections[0].resource = ResourceKind::Sink;
    channels.installed.connections[0].enabled = false;
    let overview = ports(&config)
        .overview(None, &channels, &profiles, budget())
        .unwrap();
    assert_eq!(overview.outputs[0].id, "source-a");
    assert!(overview.outputs[0].state.is_none());
    assert!(overview.capacity_bytes.is_none());
    // A held output (hole 41) reaches the screens as its state and its reason, through the
    // same status snapshot every output's state travels in.
    let reason = "source-a was signed on a form this version of Kyubi does not have: sign it again";
    let snapshot = kyubi_adapter_contract::operations::Snapshot {
        storage: None,
        version: 1,
        instance: kyubi_core::SeqId::FIRST,
        at: kyubi_core::TimestampMs::new(10),
        phase: kyubi_adapter_contract::operations::Phase::Running,
        sealed_values: 0,
        sealed_payload_bytes: 0,
        sealed_gaps: 0,
        values_rate: None,
        payload_rate: None,
        append: None,
        worst_append: None,
        append_failures: 0,
        raw_head: None,
        sources: vec![],
        decision: None,
        faces: vec![kyubi_adapter_contract::operations::FaceStatus {
            peer_versions: vec![],
            name: "source-a".into(),
            broker: None,
            link: None,
            acknowledged: None,
            backlog_records: None,
            puback: None,
            puback_at: None,
            down_since: Some(kyubi_core::TimestampMs::new(7)),
            diagnostic: Some(reason.into()),
            state: Some(
                kyubi_adapter_contract::operations::DestinationState::Held {
                    cause: reason.into(),
                    next_check: std::time::Duration::from_secs(60),
                }
                .word()
                .into(),
            ),
            next_try: None,
            sizes: None,
            unchecked: Vec::new(),
        }],
    };
    let held = ports(&config)
        .overview(Some(&snapshot), &channels, &profiles, budget())
        .unwrap();
    assert_eq!(held.outputs[0].state.as_deref(), Some("held"));
    assert_eq!(held.outputs[0].cause.as_deref(), Some(reason));
    // When this hold began, so the screens tell a later hold of the same output from this one.
    assert_eq!(held.outputs[0].down_since_ms, Some(7));
    assert!(
        !serde_json::to_string(&overview)
            .unwrap()
            .contains("DO_NOT_EXPOSE")
    );
}

#[test]
fn twenty_thousand_points_and_two_thousand_unsure_tags_stay_bounded_and_fast() {
    let dir = TempDir::new().unwrap();
    let config = stored_prefill(dir.path());
    // 2,000 unsure tags in the stored mapping.
    let schema = kyubi_collector::workspace::load(&config)
        .unwrap()
        .context
        .mapping_schema()
        .unwrap();
    let mut rows = kyubi_mapping_csv::read_mapping_with(&schema, &mapping_bytes(&config)).unwrap();
    let template = rows[0].clone();
    rows.clear();
    for i in 0..2000 {
        let mut row = template.clone();
        row.address = format!("{}-{i}", template.address);
        row.tag_name = format!("TT{i}_PV");
        rows.push(row);
    }
    let file = dir.path().join("many.csv");
    let metadata = kyubi_context::mapping_revision::ExportMetadata {
        base_digest: kyubi_collector::mapping_commit::head_digest(&kyubi_collector::state::store(
            &config,
        ))
        .unwrap(),
        captured_at: "2025-11-17T00:00:00Z".into(),
    };
    std::fs::write(
        &file,
        kyubi_mapping_csv::write_mapping_with_metadata(&schema, &rows, Some(&metadata)).unwrap(),
    )
    .unwrap();
    import(&config, &file, "setup");
    run(async {
        seal(&config, (0..20_000).map(|i| reading(i, 1, None)).collect()).await;
        let ports = ports(&config);
        caught_up(&ports, 20_000).await;
        // Work is counted in items visited (points, mapping rows), so the bound is the site's
        // size, never this machine's speed: each look visits each point and row a fixed
        // number of times, and no look re-reads the log.
        const POINTS: u64 = 20_000;
        const ROWS: u64 = 2_000;
        let before = ports.visited();
        let api::LookReply::Sources(overview) = ports
            .look_now(api::LookQuery::Sources {}, budget())
            .unwrap()
        else {
            panic!("source overview expected")
        };
        assert!(overview.overview.missing >= 20_000);
        let spent = ports.visited() - before;
        // The mapping prepared once (ROWS), then each row and each point twice.
        assert!(
            spent <= 3 * ROWS + 2 * POINTS + ROWS,
            "overview visited {spent}"
        );
        let limit = Screens::load(&config).unwrap().page_items.get();
        let mut after = None;
        let mut seen = 0;
        let mut pages = 0_u64;
        let before = ports.visited();
        loop {
            let one = ports.visited();
            let page = readings(&ports, after, limit);
            // One pass over the points per page, no more.
            assert!(
                ports.visited() - one <= POINTS,
                "a page visited {}",
                ports.visited() - one
            );
            assert!(page.page.items.len() <= limit);
            seen += page.page.items.len();
            pages += 1;
            after = page.page.next;
            if after.is_none() {
                break;
            }
        }
        assert_eq!(seen, 20_000);
        assert!(ports.visited() - before <= pages * POINTS);
        let one = ports.visited();
        let view = unsure(&ports);
        // The unsure list and the page: never the points.
        assert!(
            ports.visited() - one <= 2 * ROWS + 100,
            "unsure visited {}",
            ports.visited() - one
        );
        assert_eq!(view.total, 2000);
        assert_eq!(view.page.items.len(), 100);
        // TT0_PV .. TT1999_PV share one shape: one click confirms them all.
        assert_eq!(view.page.items[0].look_alikes, 1999);
        let over = ports.look_now(
            api::LookQuery::Unsure {
                after: None,
                limit: NonZeroUsize::new(257).unwrap(),
            },
            budget(),
        );
        assert_eq!(over, Err(api::Error::Budget));
    });
}

async fn http(address: std::net::SocketAddr, request: String) -> String {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut reply = Vec::new();
    let _ = stream.read_to_end(&mut reply).await;
    String::from_utf8_lossy(&reply).into_owned()
}

fn post(path: &str, token: Option<&str>, body: &str) -> String {
    format!(
        "POST {path} HTTP/1.1\r\nHost: local\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{}\r\n{body}",
        body.len(),
        token.map_or(String::new(), |t| format!("Authorization: Bearer {t}\r\n"))
    )
}

#[test]
fn hostile_calls_through_the_real_door_are_refused_audited_and_change_nothing() {
    let dir = TempDir::new().unwrap();
    let config = stored_prefill(dir.path());
    let ports = ports(&config);
    let view = unsure(&ports);
    let before = (mapping_bytes(&config), history(&config));
    let mut settings = kyubi_front_door::settings::Settings::bundled().unwrap();
    settings.enabled = true;
    settings.bind = "127.0.0.1:0".parse().unwrap();
    for identity in &mut settings.identities {
        identity.reference = "test:front-door".into();
    }
    let token = crate::credential_tests::CANARY;
    run(async {
        let server = kyubi_front_door::Server::bind(
            settings,
            ports.engine(),
            std::sync::Arc::new(crate::credential_tests::provider()),
        )
        .await
        .unwrap();
        let address = server.local_addr().unwrap();
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        let task = tokio::spawn(server.serve(async {
            let _ = stopped.await;
        }));
        let look = r#"{"operation":"unsure","after":null,"limit":10}"#;
        let missing = serde_json::json!({
            "resource": "mapping",
            "candidate": {"id": "mapping", "digest": view.view},
            "edit": {"edit": "confirm", "tag": {"device": "nowhere", "address": "../../etc/passwd"}}
        })
        .to_string();
        for (request, status) in [
            (post("/v1/look", None, look), "401"),
            (
                post("/v1/look", Some("forged-token-0123456789"), look),
                "401",
            ),
            (post("/v1/look", Some(token), "{not json"), "400"),
            (
                // A client using 100-continue waits for permission to send its oversized body.
                format!(
                    "POST /v1/context/review HTTP/1.1\r\nHost: local\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: 70000\r\nExpect: 100-continue\r\nConnection: close\r\n\r\n"
                ),
                "413",
            ),
            (post("/v1/context/review", Some(token), &missing), "404"),
            (
                post(
                    "/v1/context/apply",
                    Some(token),
                    r#"{"digest":"0000000000000000000000000000000000000000000000000000000000000000","approvals":[]}"#,
                ),
                "409",
            ),
        ] {
            let reply = http(address, request).await;
            assert!(
                reply.starts_with(&format!("HTTP/1.1 {status}")),
                "{status}: {reply}"
            );
            assert!(!reply.contains(token), "a reply never echoes a token");
        }
        let ok = http(address, post("/v1/look", Some(token), look)).await;
        assert!(ok.starts_with("HTTP/1.1 200"), "{ok}");
        let _ = stop.send(());
        task.await.unwrap().unwrap();
    });
    assert_eq!((mapping_bytes(&config), history(&config)), before);
    let sealed = closed_access(&config, ports);
    let refused = sealed
        .iter()
        .filter(|a| a.outcome.starts_with("refused."))
        .count();
    assert!(refused >= 6, "every refusal is sealed: {sealed:?}");
    assert!(sealed.iter().all(|a| !a.outcome.contains(token)));
}

#[path = "front_door_setup_tests.rs"]
mod setup;

/// The shipped packs copied beside the configuration and selected, so a test may change them.
fn with_packs(dir: &Path) -> PathBuf {
    let config = stored_prefill(dir);
    let shipped = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for folder in ["patterns", "units"] {
        std::fs::create_dir_all(dir.join(folder)).unwrap();
        for entry in std::fs::read_dir(shipped.join("context").join(folder)).unwrap() {
            let entry = entry.unwrap();
            std::fs::copy(entry.path(), dir.join(folder).join(entry.file_name())).unwrap();
        }
    }
    let settings = std::fs::read_to_string(shipped.join("config/naming-evidence.toml")).unwrap();
    std::fs::write(
        dir.join("naming-evidence.toml"),
        format!(
            "{settings}pump = \"drawing\"\n[patterns]\ndirectory = \"patterns\"\npacks = [\"process\"]\n[units]\ndirectory = \"units\"\npacks = [\"common\"]\n"
        ),
    )
    .unwrap();
    config
}

const DEMO: &str = "nsu=urn:demo:plant/;s=";

fn demo_reading(name: &str, second: i64, value: u16) -> Record {
    Record::RawPayload(RawReading {
        channel: SourceChannel {
            device: DeviceId::new("demo-plant").unwrap(),
            adapter: "fixture".into(),
            address: ChannelAddress::new(format!("{DEMO}{name}")).unwrap(),
            encoding: PayloadEncoding::U16Be,
        },
        payload: value.to_be_bytes().to_vec().into(),
        run: RunId::new(1),
        t_wall: TimestampMs::new(AT - 500_000 + second * 1000),
        t_mono: MonoNs::new(1),
        t_origin: None,
        source_id: None,
        source_quality: None,
        late: None,
    })
}

fn named<'a>(view: &'a api::UnsureView, name: &str) -> &'a api::UnsureTag {
    view.page
        .items
        .iter()
        .find(|t| t.name == name)
        .unwrap_or_else(|| panic!("{name} is not in the view"))
}

const RUNNING: &str = "Salts Area.U200.P-205.Running";
const SPEED: &str = "Salts Area.U200.P-205.Speed";
const SPARE: &str = "Plant_Spare_01";
const COUNTER: &str = "Diag.Counter";

#[test]
fn behaviour_names_tags_on_the_page_and_a_confirmation_carries_its_evidence() {
    let dir = TempDir::new().unwrap();
    let config = with_packs(dir.path());
    run(async {
        let mut records = Vec::new();
        for second in 0..400_i64 {
            let flip = u16::from(second % 100 >= 50);
            records.push(demo_reading(RUNNING, second, flip));
            // Out of step with the run signal, so the two are not the same tag twice.
            records.push(demo_reading(
                SPEED,
                second,
                u16::from((25..75).contains(&(second % 100))),
            ));
            records.push(demo_reading(SPARE, second, flip));
            records.push(demo_reading(COUNTER, second, 7));
        }
        seal(&config, records).await;
        let ports = ports(&config);
        caught_up(&ports, 4).await;
        let view = unsure(&ports);
        assert_eq!(view.evidence[0].id, "injected-signal");
        assert!(
            view.evidence
                .iter()
                .any(|e| e.id == "requested-start" && e.needs_shift)
        );

        // No name clue for the measure: behaviour reads it, with its reason in words. Its name
        // places it nowhere the schema accepts, so it is not offered to confirm: it is
        // incomplete and says what is missing.
        let spare = named(&view, SPARE);
        assert_eq!(
            (
                spare.state.as_str(),
                spare.unknown.as_str(),
                spare.confidence.as_str()
            ),
            ("unknown", "incomplete", "High")
        );
        assert!(
            spare.problems.iter().any(|p| p.starts_with("Missing: ")),
            "{:?}",
            spare.problems
        );
        assert!(
            spare
                .guess
                .iter()
                .any(|c| c.column == "Measures" && c.value == "state")
        );
        assert!(
            spare.reason.contains("only ever reads 0 or 1"),
            "{}",
            spare.reason
        );
        assert!(spare.shifted_at_ms.is_some());
        // Name and behaviour agree: weighed together.
        let running = named(&view, RUNNING);
        assert_eq!(
            (running.machine.as_str(), running.unknown.as_str()),
            ("P-205", "")
        );
        // The name says speed, the values say on or off: said plainly, nobody wins silently.
        let speed = named(&view, SPEED);
        assert_eq!(
            (speed.unknown.as_str(), speed.confidence.as_str()),
            ("conflict", "Low")
        );
        assert!(
            speed.reason.contains("speed") && speed.reason.contains("state"),
            "{}",
            speed.reason
        );
        assert_eq!(speed.proposed, "");
        // It never moved: the name's guess stands and a person is asked to make it move.
        let counter = named(&view, COUNTER);
        assert!(counter.ask.contains("Start it"), "{}", counter.ask);

        let tester = person("tester");
        let tag = running.tag.clone();
        let shifted = running.shifted_at_ms.unwrap();
        let confirm_with = |evidence: &str, asked_at_ms: Option<i64>| api::MappingEdit::Confirm {
            tag: tag.clone(),
            evidence: evidence.into(),
            asked_at_ms,
        };
        // No evidence, an unknown kind, a kind weaker than a pump's minimum, a start that was
        // not asked for or not seen afterwards: each refused at review, nothing stored.
        let before = history(&config);
        for edit in [
            confirm_with("", None),
            confirm_with("made-up'; DROP TABLE x;--", None),
            confirm_with("two-people", None),
            confirm_with("requested-start", None),
            confirm_with("requested-start", Some(shifted + 1)),
            api::MappingEdit::Reject {
                tag: tag.clone(),
                reason: " ".into(),
            },
            api::MappingEdit::ConfirmSure {
                machine: "no-such-machine".into(),
                evidence: "drawing".into(),
            },
            api::MappingEdit::Maintenance {
                machine: "P-205".into(),
            },
        ] {
            let refused = review(&ports, &tester, change(view.view, edit.clone())).await;
            assert!(refused.is_err(), "{edit:?}");
        }
        assert_eq!(history(&config), before);

        // Started on request and seen moving after the request.
        let digest = review(
            &ports,
            &tester,
            change(view.view, confirm_with("requested-start", Some(shifted))),
        )
        .await
        .unwrap();
        assert_eq!(
            apply(&ports, &tester, digest).await.unwrap(),
            api::Progress::Complete { result: None }
        );
        assert_eq!(
            history(&config).len(),
            before.len() + 1,
            "one sealed mapping change"
        );
        let stored = ports.prepared().unwrap();
        let row = stored
            .rows
            .iter()
            .find(|r| r.source_name() == RUNNING)
            .unwrap();
        assert_eq!(row.cell("name_state"), "confirmed");
        assert_eq!(row.cell("name_evidence"), "requested-start");
        assert!(row.cell("name_baseline").contains("mean"));
        let view = unsure(&ports);
        assert!(view.page.items.iter().all(|t| t.name != RUNNING));

        // Work on the pump: its confirmed name comes back for a new look, with the reason.
        let digest = review(
            &ports,
            &tester,
            change(
                view.view,
                api::MappingEdit::Maintenance {
                    machine: "P-205".into(),
                },
            ),
        )
        .await
        .unwrap();
        apply(&ports, &tester, digest).await.unwrap();
        let view = unsure(&ports);
        let again = named(&view, RUNNING);
        assert_eq!(again.state, "to_reconfirm");
        assert!(again.reason.contains("Work was done"), "{}", again.reason);
        let digest = review(
            &ports,
            &tester,
            change(view.view, confirm_with("drawing", None)),
        )
        .await
        .unwrap();
        apply(&ports, &tester, digest).await.unwrap();
        assert!(unsure(&ports).page.items.iter().all(|t| t.name != RUNNING));

        // The same answers on the command line, scored against a key.
        let key = dir.path().join("key.csv");
        std::fs::write(
            &key,
            format!(
                "demo-plant,{DEMO}{SPARE},signal_property,state\ndemo-plant,{DEMO}{SPEED},signal_property,speed\ndemo-plant,{DEMO}{COUNTER},signal_property,count\n"
            ),
        )
        .unwrap();
        let mut out = Vec::new();
        kyubi_collector::behaviour::report(&config, Some(&key), &mut out, &Default::default())
            .unwrap();
        let out = String::from_utf8(out).unwrap();
        assert!(out.contains("1600 sealed records read"), "{out}");
        assert!(out.contains("right 1, wrong 0, unknown 2"), "{out}");
        assert!(
            out.lines()
                .any(|l| l.starts_with("right") && l.contains(SPARE)),
            "{out}"
        );

        // A changed pack is taken without a restart and changes the answer.
        std::fs::write(
            dir.path().join("patterns/site.toml"),
            "id = \"site\"\n[[shapes]]\nid = \"two-state\"\nwhy = \"Site rule.\"\nwhen = [{ number = \"distinct\", max = 2.0 }, { number = \"changes\", min = 1.0 }]\nsupports = [{ field = \"signal_property\", value = \"position\", yes = 30.0 }]\n",
        )
        .unwrap();
        let settings = dir.path().join("naming-evidence.toml");
        let text = std::fs::read_to_string(&settings).unwrap();
        std::fs::write(
            &settings,
            text.replace("[\"process\"]", "[\"process\", \"site\"]"),
        )
        .unwrap();
    });
    // The pack selection is a setting read at start; the pack files are swapped while running.
    run(async {
        let ports = ports(&config);
        caught_up(&ports, 4).await;
        let spare = named(&unsure(&ports), SPARE).clone();
        assert!(
            spare.guess.iter().any(|c| c.value == "position"),
            "{spare:?}"
        );
        let site = dir.path().join("patterns/site.toml");
        let text = std::fs::read_to_string(&site).unwrap();
        std::fs::write(
            &site,
            text.replace("position", "state")
                .replace("Site rule.", "Changed while running."),
        )
        .unwrap();
        tokio::time::timeout(Duration::from_secs(60), async {
            loop {
                if named(&unsure(&ports), SPARE)
                    .reason
                    .contains("Changed while running.")
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .expect("the changed pack was not taken while running");
    });
}

#[test]
fn with_no_pack_behaviour_says_nothing_and_everything_else_works_as_before() {
    let dir = TempDir::new().unwrap();
    let config = stored_prefill(dir.path());
    run(async {
        seal(
            &config,
            (0..200)
                .map(|s| demo_reading(SPARE, s, u16::from(s % 40 >= 20)))
                .collect(),
        )
        .await;
        let ports = ports(&config);
        caught_up(&ports, 1).await;
        let view = unsure(&ports);
        assert!(view.evidence.is_empty());
        let spare = named(&view, SPARE);
        assert_eq!((spare.proposed.as_str(), spare.ask.as_str()), ("", ""));
        assert!(spare.questions.is_empty());
        assert!(!spare.guess.iter().any(|c| c.column == "Measures"));
        let mut out = Vec::new();
        kyubi_collector::behaviour::report(&config, None, &mut out, &Default::default()).unwrap();
        let out = String::from_utf8(out).unwrap();
        assert!(out.contains("unknown (no_clue)"), "{out}");
    });
}

fn running_reading(ports: &Ports) -> Option<api::ReadingView> {
    readings(ports, None, 100)
        .page
        .items
        .into_iter()
        .find(|r| r.point.contains("P-205.Running"))
}

async fn until(what: &str, mut holds: impl FnMut() -> bool) {
    tokio::time::timeout(Duration::from_secs(60), async {
        while !holds() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("never happened: {what}"));
}

#[test]
fn a_name_sent_back_for_a_new_look_keeps_sealing_its_readings_flagged_and_none_is_dropped() {
    let dir = TempDir::new().unwrap();
    let config = with_packs(dir.path());
    run(async {
        let batch = |from: i64| -> Vec<Record> {
            (from..from + 100)
                .map(|second| demo_reading(RUNNING, second, u16::from(second % 40 >= 20)))
                .collect()
        };
        let at = |second: i64| AT - 500_000 + second * 1000;
        let tester = person("tester");
        let ports = ports(&config);

        // Never confirmed: read, sealed, flagged, no meaning.
        seal(&config, batch(0)).await;
        until("the first readings are seen", || {
            running_reading(&ports).is_some_and(|r| r.at_ms == Some(at(99)))
        })
        .await;
        let reading = running_reading(&ports).unwrap();
        assert!(
            reading.unconfirmed && reading.meaning.is_none(),
            "{reading:?}"
        );

        // Confirmed: the flag goes, the meaning comes.
        let view = unsure(&ports);
        let tag = named(&view, RUNNING).tag.clone();
        let digest = review(
            &ports,
            &tester,
            change(
                view.view,
                api::MappingEdit::Confirm {
                    tag,
                    evidence: "drawing".into(),
                    asked_at_ms: None,
                },
            ),
        )
        .await
        .unwrap();
        apply(&ports, &tester, digest).await.unwrap();
        seal(&config, batch(100)).await;
        until("the confirmed name reaches the readings", || {
            running_reading(&ports)
                .is_some_and(|r| !r.unconfirmed && r.meaning.is_some() && r.at_ms == Some(at(199)))
        })
        .await;

        // Work on the pump: back for a new look. Still mapped, still read and sealed, flagged.
        let view = unsure(&ports);
        let digest = review(
            &ports,
            &tester,
            change(
                view.view,
                api::MappingEdit::Maintenance {
                    machine: "P-205".into(),
                },
            ),
        )
        .await
        .unwrap();
        apply(&ports, &tester, digest).await.unwrap();
        seal(&config, batch(200)).await;
        until("the flag returns while readings keep coming", || {
            running_reading(&ports)
                .is_some_and(|r| r.unconfirmed && r.meaning.is_some() && r.at_ms == Some(at(299)))
        })
        .await;
        let reading = running_reading(&ports).unwrap();
        assert_eq!(
            reading.value.as_deref(),
            Some("0"),
            "the latest value, not a held one"
        );
        assert_eq!(named(&unsure(&ports), RUNNING).state, "to_reconfirm");

        // Nothing dropped, doubled or reordered across the three states: the sealed log holds
        // every reading once, in order, and still verifies.
        let log = kyubi_collector::log_view::log_dir(&config, None);
        let sealed: Vec<i64> = kyubi_collector::log_view::open(&log, &Default::default())
            .unwrap()
            .rows_since_blocking(None, kyubi_core::Limit::new(1000).unwrap())
            .unwrap()
            .iter()
            .filter_map(|envelope| match envelope.record() {
                Record::RawPayload(r) if r.channel.address.as_str().ends_with(RUNNING) => {
                    Some(r.t_wall.get())
                }
                _ => None,
            })
            .collect();
        assert_eq!(sealed, (0..300).map(at).collect::<Vec<_>>());
        let mut verified = Vec::new();
        kyubi_collector::log_view::verify_to(
            &log,
            &mut verified,
            &kyubi_collector::engine_ports::Quiet,
            &Default::default(),
        )
        .unwrap();
        // And the value profiler read all of them too.
        let mut out = Vec::new();
        kyubi_collector::behaviour::report(&config, None, &mut out, &Default::default()).unwrap();
        assert!(
            String::from_utf8(out)
                .unwrap()
                .contains("300 sealed records read")
        );
    });
}

#[test]
fn a_taken_port_stops_only_the_door_says_why_once_and_status_shows_it() {
    let dir = tempfile::tempdir().unwrap();
    let config = stored_prefill(dir.path());
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let mut settings = kyubi_front_door::settings::Settings::bundled().unwrap();
    settings.enabled = true;
    settings.bind = taken.local_addr().unwrap();
    for identity in &mut settings.identities {
        identity.reference = "test:front-door".into();
    }
    let backend = crate::backend::Backend::new(pinned);
    let context = context(&config);
    let door = Box::new(crate::Prepared {
        backend: backend.clone(),
        settings,
        config: config.clone(),
        credentials: std::sync::Arc::new(crate::credential_tests::provider()),
        context: context.clone(),
        endpoint: std::sync::Arc::default(),
    });
    let state = dir.path().join("role-state");
    std::fs::create_dir_all(&state).unwrap();
    let stop = tokio_util::sync::CancellationToken::new();
    let carried_on = run(async {
        use kyubi_base::role::Service as _;
        let stop_backend = tokio_util::sync::CancellationToken::new();
        let running = backend
            .prepare(&context)
            .unwrap()
            .unwrap()
            .start(stop_backend.clone())
            .await
            .unwrap();
        kyubi_base::role::start(
            "the web front door".into(),
            door,
            stop.clone(),
            state.clone(),
        )
        .await;
        // The caller (collection) is still running after the door failed.
        tokio::task::yield_now().await;
        assert!(
            backend.ports(&config).is_ok(),
            "bind failure stopped the backend"
        );
        let carried_on = !stop.is_cancelled();
        stop_backend.cancel();
        running.await.unwrap();
        carried_on
    });
    assert!(carried_on);
    let stopped = kyubi_base::role::stopped(&state);
    let reason = &stopped["the web front door"];
    assert!(reason.starts_with("cannot start:"), "{reason}");
    assert_eq!(stopped.len(), 1);
}

fn trend(
    ports: &Ports,
    signals: Vec<api::SignalRef>,
    from_ms: i64,
    to_ms: i64,
    points: usize,
) -> Result<api::TrendView, api::Error> {
    ports
        .look_now(
            api::LookQuery::Trend {
                signals,
                from_ms,
                to_ms,
                points: NonZeroUsize::new(points).unwrap(),
            },
            budget(),
        )
        .map(|reply| match reply {
            api::LookReply::Trend(view) => view,
            other => panic!("{other:?}"),
        })
}

fn signal_ref(i: usize) -> api::SignalRef {
    api::SignalRef {
        source: "press-1".into(),
        address: format!("D:{i}"),
    }
}

#[test]
fn writes_are_answered_from_the_gateway_settings_and_its_write_log_read_only() {
    use kyubi_command_contract::command::{
        CommandAudit, CommandContext, CommandId, CommandRequest,
    };
    let dir = TempDir::new().unwrap();
    let config = stored_prefill(dir.path());
    // Without a gateway on this box: no points, nothing waiting.
    let bare = TempDir::new().unwrap();
    let none = ports(&stored_prefill(bare.path()));
    let api::LookReply::Writes(empty) = none.look_now(api::LookQuery::Writes {}, budget()).unwrap()
    else {
        panic!("not a writes reply");
    };
    assert!(empty.points.is_empty() && empty.waiting.is_empty() && empty.last.is_empty());
    // A gateway beside the configuration, its write log in its own folder.
    let write_dir = dir.path().join("gateway-write");
    let screens = include_str!("../../../config/screens.toml")
        .replace("gateway = \"\"", "gateway = \"gateway.toml\"");
    std::fs::write(config.parent().unwrap().join("screens.toml"), screens).unwrap();
    std::fs::write(
        config.parent().unwrap().join("gateway.toml"),
        format!(
            "edge = \"edge-test\"\nwrite_dir = {:?}\npassword = \"env:NEVER_SHOWN\"\n[[points]]\nalias = \"speed-sp\"\ndevice = \"pump-1\"\nendpoint = \"127.0.0.1:1883\"\naddress = \"pump-1/speed_sp\"\nminimum = -100\nmaximum = 100\nmax_step = 10\nttl_ms = 600000\nobservation_age_ms = 60000\nwrite_timeout_ms = 5000\nconfirmation_timeout_ms = 5000\n",
            write_dir.display().to_string()
        ),
    )
    .unwrap();
    run(async {
        std::fs::create_dir_all(&write_dir).unwrap();
        let cfg = WalConfig::builder(
            &write_dir,
            LogId::write(EdgeId::new("edge-test").unwrap()),
            LogMode::Sealing,
            Arc::new(kyubi_collector::log_view::NoAlarms),
        )
        .plaintext("test fixture")
        .build()
        .unwrap();
        let mut wal = WalWriter::<Sealing>::open(cfg).await.unwrap();
        let request = CommandRequest::new(
            CommandId::new("w-1").unwrap(),
            SourceChannel {
                device: DeviceId::new("pump-1").unwrap(),
                adapter: "kyubi-sparkplug-write".into(),
                address: ChannelAddress::new("pump-1/speed_sp").unwrap(),
                encoding: PayloadEncoding::I16Be,
            },
            -5,
            CommandContext {
                by: kyubi_core::ActorId::new("consumer-a").unwrap(),
                issued_at: TimestampMs::new(AT - 1_000),
                received_at: TimestampMs::new(AT - 1_000),
                expires_at: TimestampMs::new(AT + 60_000),
                reason: "slow down for the change-over".into(),
                policy: kyubi_core::Hash32::from_bytes([7; 32]),
            },
        )
        .unwrap();
        wal.append(vec![Record::of(&CommandAudit::requested(request)).unwrap()])
            .await
            .unwrap();
        wal.close().await.unwrap();
        let ports = ports(&config);
        let view = tokio::time::timeout(Duration::from_secs(60), async {
            loop {
                let api::LookReply::Writes(view) =
                    ports.look_now(api::LookQuery::Writes {}, budget()).unwrap()
                else {
                    panic!("not a writes reply");
                };
                if !view.waiting.is_empty() {
                    break view;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the write log was not followed");
        assert_eq!(view.points.len(), 1);
        assert_eq!(
            (view.points[0].minimum, view.points[0].maximum),
            (api::Number(-100.0), api::Number(100.0))
        );
        // No signed approval policy is sealed in this log: nobody may approve yet.
        assert_eq!(view.approvers, 0);
        assert_eq!(view.waiting[0].value, api::Number(-5.0));
        assert_eq!(view.waiting[0].by, "consumer-a");
        assert!(
            !serde_json::to_string(&view)
                .unwrap()
                .contains("NEVER_SHOWN")
        );
    });
}

#[test]
fn flows_and_the_log_account_are_answered_from_the_sealed_log() {
    let dir = TempDir::new().unwrap();
    let config = stored_prefill(dir.path());
    run(async {
        let ports = ports(&config);
        // Two minutes of readings, 10 a second, up to the door's clock.
        let records: Vec<Record> = (0..1200_i64)
            .map(|n| {
                let mut record = reading(1, 1, None);
                if let Record::RawPayload(r) = &mut record {
                    r.t_wall = TimestampMs::new(AT - 120_000 + n * 100);
                }
                record
            })
            .collect();
        seal(&config, records).await;
        let view = tokio::time::timeout(Duration::from_secs(60), async {
            loop {
                let api::LookReply::Flows(view) =
                    ports.look_now(api::LookQuery::Flows {}, budget()).unwrap()
                else {
                    panic!("not a flows reply");
                };
                if view
                    .sources
                    .first()
                    .is_some_and(|s| s.last_reading_ms == Some(AT - 100))
                {
                    break view;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the flows read side did not follow the log");
        let source = &view.sources[0];
        assert_eq!(source.source, channel(1).device.as_str());
        // The shipped window is 60 s: 600 readings in it.
        assert_eq!((source.window_readings, source.window_s), (600, 60));
        assert_eq!((source.reconnects_24h, source.gaps_24h), (0, 0));
        assert_eq!(view.at_ms, AT);
        assert_eq!(view.not_tracked, 0);
        // The same follower keeps the log's own account.
        let api::LookReply::Kept(kept) = ports.look_now(api::LookQuery::Kept {}, budget()).unwrap()
        else {
            panic!("not a kept reply");
        };
        assert_eq!(kept.records, 1200);
        assert_eq!(
            kept.kinds,
            vec![api::KeptKind {
                kind: "RawPayload".into(),
                records: 1200
            }]
        );
        assert_eq!(kept.head.map(|h| h.id), Some(1200));
        assert_eq!(kept.check, api::ChainCheck::Holds { from: 1 });
    });
}

#[test]
fn trend_history_is_answered_from_the_sealed_log_and_hostile_queries_are_refused() {
    let dir = TempDir::new().unwrap();
    let config = stored_prefill(dir.path());
    run(async {
        let ports = ports(&config);
        // An hour of readings of D:1 once a minute, values 0..60; one bad reading not kept.
        let mut records: Vec<Record> = (0..60_u16)
            .map(|minute| {
                let mut record = reading(1, minute, None);
                if let Record::RawPayload(r) = &mut record {
                    r.t_wall = TimestampMs::new(AT - 3_600_000 + i64::from(minute) * 60_000);
                }
                record
            })
            .collect();
        records.push(reading(1, 999, Some(QualityClass::Bad)));
        seal(&config, records).await;
        tokio::time::timeout(Duration::from_secs(60), async {
            while ports.trend.signals() < 1 {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the trend read side did not follow the log");
        // The reading view names the signal the trend asks for.
        caught_up(&ports, 1).await;
        let latest = readings(&ports, None, 10);
        assert_eq!(latest.page.items[0].address.as_deref(), Some("D:1"));
        let view = tokio::time::timeout(Duration::from_secs(60), async {
            loop {
                let view =
                    trend(&ports, vec![signal_ref(1)], AT - 3_600_000, AT + 60_000, 60).unwrap();
                if view.series[0].buckets.iter().map(|b| b.5).sum::<u32>() >= 60 {
                    break view;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the hour was not followed");
        let series = &view.series[0];
        assert_eq!(series.signal, signal_ref(1));
        assert_eq!(series.width_ms, 60_000);
        assert_eq!(series.buckets.len(), 60);
        let max = series.buckets.iter().map(|b| b.2).fold(f64::MIN, f64::max);
        assert_eq!(max, 59.0, "the bad reading is not a trend value");
        // Hostile or impossible queries: refused with the API's fixed words, nothing run.
        let refused =
            |signals, from, to, points| trend(&ports, signals, from, to, points).unwrap_err();
        assert_eq!(refused(vec![], AT - 1, AT, 10), api::Error::InvalidRequest);
        assert_eq!(
            refused(vec![signal_ref(1)], AT, AT - 1, 10),
            api::Error::InvalidRequest
        );
        assert_eq!(
            refused(vec![signal_ref(1)], i64::MIN, i64::MAX, 10),
            api::Error::Budget
        );
        assert_eq!(
            refused(vec![signal_ref(1)], AT - 1, AT, 1_000_000),
            api::Error::Budget
        );
        assert_eq!(
            refused((0..100).map(signal_ref).collect(), AT - 1, AT, 10),
            api::Error::Budget
        );
        assert_eq!(
            refused(vec![signal_ref(77)], AT - 1, AT, 10),
            api::Error::NotFound
        );
        let hostile = api::SignalRef {
            source: "press-1\n'; DROP TABLE x; --".into(),
            address: "../../etc".into(),
        };
        assert_eq!(
            refused(vec![hostile], AT - 1, AT, 10),
            api::Error::InvalidRequest
        );
    });
}

#[path = "front_door_ask_setup_tests.rs"]
mod ask_setup_tests;
#[path = "front_door_declared_tests.rs"]
mod declared_tests;
#[path = "front_door_packages_tests.rs"]
mod packages_tests;
#[path = "front_door_rules_tests.rs"]
mod rules;
#[path = "front_door_schemas_tests.rs"]
mod schemas;

fn documents(ports: &Ports, search: Option<&str>) -> api::DocumentsView {
    match ports
        .look_now(
            api::LookQuery::Documents {
                search: search.map(str::to_owned),
                limit: NonZeroUsize::new(50).unwrap(),
            },
            budget(),
        )
        .unwrap()
    {
        api::LookReply::Documents(view) => view,
        _ => panic!("not a documents reply"),
    }
}

fn documents_kept(ports: &Ports, count: usize) -> api::DocumentsView {
    for _ in 0..600 {
        let view = documents(ports, None);
        if view.documents.len() >= count {
            return view;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("the documents were not kept");
}

#[test]
fn documents_in_the_folder_are_kept_encrypted_searched_and_confirmed_through_the_context_port() {
    let dir = tempfile::tempdir().unwrap();
    let config = config_in(dir.path());
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/documents");
    // Without data keys nothing is kept: documents are kept only encrypted.
    let folder = dir.path().join("documents");
    std::fs::create_dir_all(folder.join("dexpi")).unwrap();
    std::fs::create_dir_all(folder.join("datasheets")).unwrap();
    std::fs::copy(
        fixtures.join("pumping-a1.dexpi.xml"),
        folder.join("dexpi/pumping-a1.dexpi.xml"),
    )
    .unwrap();
    {
        let ports = ports(&config);
        let mut view = documents(&ports, None);
        for _ in 0..600 {
            if !view.refused.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
            view = documents(&ports, None);
        }
        assert!(view.documents.is_empty());
        assert!(
            view.refused[0].reason.contains("data keys"),
            "{:?}",
            view.refused
        );
    }
    let keys = kyubi_collector::at_rest::keys(&config);
    kyubi_security::keys::KeyProvider::issue_recovery(&keys).unwrap();
    kyubi_security::keyring::KeyRing::open_or_create(
        &kyubi_collector::at_rest::ring_file(&config),
        &keys,
        NonZeroUsize::new(1 << 20).unwrap(),
        AT,
    )
    .unwrap();
    std::fs::copy(
        fixtures.join("p101-datasheet.pdf"),
        folder.join("datasheets/p101-datasheet.pdf"),
    )
    .unwrap();
    // The same bytes under another name are one version.
    std::fs::copy(
        fixtures.join("p101-datasheet.pdf"),
        folder.join("datasheets/copy.pdf"),
    )
    .unwrap();
    let version;
    {
        let ports = ports(&config);
        let view = documents_kept(&ports, 2);
        // The drawing's own class words are shown as the dictionary's concepts, by number;
        // a word the dictionary did not take from that publication stays as written.
        let said = |subject: &str| {
            view.documents
                .iter()
                .flat_map(|d| &d.findings)
                .find(|f| f.kind == "machine" && f.subject == subject)
                .unwrap_or_else(|| panic!("no machine finding for {subject}"))
                .clone()
        };
        let tank = said("T-100");
        assert_eq!(tank.value, "Tank");
        let meaning = tank.meaning.expect("the dictionary names a tank");
        assert_eq!(meaning.label, "Tank");
        assert_eq!(
            Some(meaning.id),
            ports
                .prepared()
                .unwrap()
                .dictionary
                .as_ref()
                .and_then(|d| d.concept_named_by("dexpi", "Tank"))
                .map(|found| found.0.get())
        );
        assert_eq!(view.documents.len(), 2, "{:?}", view.documents);
        let sheet = view
            .documents
            .iter()
            .find(|d| d.kind == "datasheet")
            .unwrap();
        version = sheet.version.clone();
        assert!(
            sheet
                .findings
                .iter()
                .any(|f| f.kind == "alarm" && f.page == 2)
        );
        assert!(sheet.decision.is_none());
        // Kept encrypted: the stored file does not hold the text.
        let stored = std::fs::read(
            dir.path()
                .join("state/documents")
                .join(format!("{version}.kyd")),
        )
        .unwrap();
        assert!(!String::from_utf8_lossy(&stored).contains("Centrifugal"));
        // Search through the Look names the page.
        let found = documents(&ports, Some("when do alarms sound for high temperatures"));
        assert_eq!(
            (found.passages[0].version.as_str(), found.passages[0].page),
            (version.as_str(), 2)
        );
        // Confirm through review and apply; a stale view is refused.
        let who = person("engineer");
        let change = |digest| api::ContextChange {
            resource: api::ContextResource::Model,
            candidate: api::Artifact {
                id: api::Name::new(format!("documents.confirm.{version}")).unwrap(),
                digest,
            },
            edit: None,
            relationship: None,
            language: None,
            register: None,
        };
        run(async {
            let reviewed = review(&ports, &who, change(sheet.digest)).await.unwrap();
            assert!(matches!(
                apply(&ports, &who, reviewed).await,
                Ok(api::Progress::Complete { .. })
            ));
            assert_eq!(
                review(&ports, &who, change(sheet.digest)).await,
                Err(api::Error::Conflict)
            );
        });
        let decided = documents(&ports, None);
        let sheet = decided
            .documents
            .iter()
            .find(|d| d.version == version)
            .unwrap();
        assert_eq!(
            sheet
                .decision
                .as_ref()
                .map(|d| (d.confirmed, d.by.as_str())),
            Some((true, "engineer"))
        );
    }
    // A restart rebuilds the read side from the documents log and the index from the store.
    let ports = ports(&config);
    let view = documents(&ports, Some("when do alarms sound for high temperatures"));
    assert_eq!(view.documents.len(), 2);
    let sheet = view
        .documents
        .iter()
        .find(|d| d.version == version)
        .unwrap();
    assert!(
        sheet.decision.as_ref().is_some_and(|d| d.confirmed),
        "{sheet:?}"
    );
    assert_eq!(view.passages[0].page, 2);
}

#[test]
fn two_versions_uploaded_under_one_name_are_both_kept_across_a_restart() {
    // Audit N04: an acknowledged upload is kept (its bytes encrypted by digest, a receipt
    // until it is sealed), whatever comes after it under the same name and whenever the
    // engine stops.
    use api::Uploads as _;
    use base64::Engine as _;
    let dir = tempfile::tempdir().unwrap();
    let config = config_in(dir.path());
    crate::ask_setup::data_keys(&config);
    let upload = |bytes: &[u8]| api::DocumentUpload {
        name: "example shift note.txt".into(),
        kind: None,
        from: None,
        content: base64::engine::general_purpose::STANDARD.encode(bytes),
    };
    let first = b"2026-11-22 06:00 EXAMPLE shift note: pump A started\n";
    let second = b"2026-11-22 06:00 EXAMPLE shift note: pump A started, then stopped\n";
    let before = ports(&config);
    let (a, b) = run(async {
        let who = person("engineer");
        (
            before.upload(&who, upload(first)).await.unwrap(),
            before.upload(&who, upload(second)).await.unwrap(),
        )
    });
    assert_ne!(a.version, b.version);
    // Stopped straight after both were acknowledged; started again on the same site once the
    // first engine's stop has closed its logs.
    stop(before);
    let after = ports(&config);
    // One entry per name, its newest version first, with how many versions are kept.
    // A receipt goes on the engine's turn after its version is sealed.
    let receipts = kyubi_collector::state::dir(&config).join("documents-uploads");
    let waiting = || receipts.read_dir().is_ok_and(|mut d| d.next().is_some());
    let mut kept = None;
    for _ in 0..600 {
        let view = documents(&after, None);
        if let Some(entry) = view
            .documents
            .iter()
            .find(|d| d.name == "example shift note.txt" && d.versions == 2)
            && !waiting()
        {
            kept = Some(entry.version.clone());
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let newest = kept.unwrap_or_else(|| {
        panic!("the two versions were not both kept, or a sealed one's receipt was left")
    });
    assert!(newest == a.version || newest == b.version);
    let ring = crate::front_door_documents::ring(&config).unwrap();
    let store = kyubi_documents::store::Store::open(
        &kyubi_collector::state::dir(&config).join("documents"),
    )
    .unwrap();
    assert_eq!(&store.get(&ring, &a.version).unwrap()[..], &first[..]);
    assert_eq!(&store.get(&ring, &b.version).unwrap()[..], &second[..]);
}

#[test]
fn stored_versions_count_toward_admission_after_restart_before_receipts_are_replayed() {
    use api::Uploads as _;
    use base64::Engine as _;

    let dir = tempfile::tempdir().unwrap();
    let config = config_in(dir.path());
    crate::ask_setup::data_keys(&config);
    let mut limits = kyubi_documents::Settings::shipped().unwrap();
    limits.documents = 1;
    std::fs::write(
        config.with_file_name("documents.toml"),
        toml::to_string(&limits).unwrap(),
    )
    .unwrap();

    // A previous process kept a version on disk before it published its receipt.
    let state = kyubi_collector::state::dir(&config);
    let ring = crate::front_door_documents::ring(&config).unwrap();
    let store = kyubi_documents::store::Store::open(&state.join("documents")).unwrap();
    let first = b"2026-11-22 06:01 EXAMPLE first note\n";
    let (kept, _) = store.put(&ring, first).unwrap();

    let door = ports(&config);
    let next = b"2026-11-22 06:02 EXAMPLE second note\n";
    let upload = api::DocumentUpload {
        name: "second.txt".to_owned(),
        kind: None,
        from: None,
        content: base64::engine::general_purpose::STANDARD.encode(next),
    };
    assert_eq!(
        run(door.upload(&person("engineer"), upload)),
        Err(api::Error::Budget)
    );
    assert_eq!(store.versions().unwrap(), vec![kept.clone()]);
    assert_eq!(&store.get(&ring, &kept).unwrap()[..], first);
    let receipt = format!("{}.json", kyubi_documents::version(next));
    assert!(!state.join("documents-uploads").join(receipt).exists());
}

#[test]
fn uploads_past_the_documents_limit_are_refused_and_nothing_is_stored_for_them() {
    // Audit N04: kept and waiting versions stay within the documents limit (2 here).
    use api::Uploads as _;
    use base64::Engine as _;
    let dir = tempfile::tempdir().unwrap();
    let config = config_in(dir.path());
    crate::ask_setup::data_keys(&config);
    let shipped = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config/documents.toml"),
    )
    .unwrap();
    let limited: String = shipped
        .lines()
        .map(|l| {
            if l.starts_with("documents =") {
                "documents = 2"
            } else {
                l
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    std::fs::write(config.with_file_name("documents.toml"), limited).unwrap();
    let door = ports(&config);
    let upload = |n: u8| api::DocumentUpload {
        name: format!("example note {n}.txt"),
        kind: None,
        from: None,
        content: base64::engine::general_purpose::STANDARD
            .encode(format!("2026-11-22 06:0{n} EXAMPLE note {n}\n")),
    };
    let who = person("engineer");
    let (first, second, third) = run(async {
        (
            door.upload(&who, upload(1)).await,
            door.upload(&who, upload(2)).await,
            door.upload(&who, upload(3)).await,
        )
    });
    assert!(first.is_ok() && second.is_ok(), "{first:?} {second:?}");
    assert_eq!(third, Err(api::Error::Budget));
    let version = kyubi_documents::version(b"2026-11-22 06:03 EXAMPLE note 3\n");
    let state = kyubi_collector::state::dir(&config);
    assert!(
        !state
            .join("documents")
            .join(format!("{version}.kyd"))
            .exists()
    );
    assert!(
        !state
            .join("documents-uploads")
            .join(format!("{version}.json"))
            .exists()
    );
}

#[test]
fn a_receipt_that_will_never_seal_goes_and_one_that_may_waits_both_shown() {
    // Audit N04: a receipt never holds a place in the queue unseen.
    let dir = tempfile::tempdir().unwrap();
    let config = config_in(dir.path());
    crate::ask_setup::data_keys(&config);
    let state = kyubi_collector::state::dir(&config);
    let receipts = state.join("documents-uploads");
    std::fs::create_dir_all(&receipts).unwrap();
    let ring = crate::front_door_documents::ring(&config).unwrap();
    let store = kyubi_documents::store::Store::open(&state.join("documents")).unwrap();
    // Stored, but no reader takes it as what its receipt says (text called a datasheet).
    let text = b"EXAMPLE plain words, not a datasheet\n";
    let (refusing, _) = store.put(&ring, text).unwrap();
    // Not in the store at all (a lost or unreadable copy): it may come back, so it waits.
    let missing = kyubi_documents::version(b"EXAMPLE bytes never stored\n");
    for (version, name, kind) in [
        (&refusing, "example called a datasheet.pdf", "datasheet"),
        (&missing, "example lost.txt", "logbook"),
    ] {
        std::fs::write(
            receipts.join(format!("{version}.json")),
            format!(
                "{{\"version\":\"{version}\",\"name\":\"{name}\",\"kind\":\"{kind}\",\"at_ms\":1}}"
            ),
        )
        .unwrap();
    }
    let door = ports(&config);
    let mut shown = None;
    for _ in 0..600 {
        let view = documents(&door, None);
        let said = |name: &str, word: &str| {
            view.refused
                .iter()
                .any(|r| r.name == name && r.reason.starts_with(word))
        };
        if said("example called a datasheet.pdf", "refused:")
            && said("example lost.txt", "waiting:")
            && !receipts.join(format!("{refusing}.json")).exists()
        {
            shown = Some(view);
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let view = shown.unwrap_or_else(|| panic!("{:?}", documents(&door, None).refused));
    assert!(view.documents.is_empty());
    // The one that may still seal keeps its receipt.
    assert!(receipts.join(format!("{missing}.json")).exists());
}

#[test]
fn an_upload_without_data_keys_is_refused_and_nothing_is_kept() {
    // Audit N03: no plaintext staging copy while the site cannot encrypt.
    use api::Uploads as _;
    use base64::Engine as _;
    let dir = tempfile::tempdir().unwrap();
    let config = config_in(dir.path());
    let ports = ports(&config);
    let refused = run(async {
        ports
            .upload(
                &person("engineer"),
                api::DocumentUpload {
                    name: "example note.txt".into(),
                    kind: None,
                    from: None,
                    content: base64::engine::general_purpose::STANDARD
                        .encode(b"EXAMPLE shift note: seal water valve left open"),
                },
            )
            .await
    });
    assert_eq!(refused, Err(api::Error::Refused(api::Reason::NoDataKeys)));
    // On Windows the active log writer exclusively locks its files.
    closed_access(&config, ports);
    let mut folders = vec![dir.path().to_path_buf()];
    while let Some(at) = folders.pop() {
        for entry in std::fs::read_dir(&at).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let bytes = std::fs::read(&path).unwrap();
                assert!(
                    !bytes.windows(10).any(|w| w == b"seal water"),
                    "{} holds the refused upload",
                    path.display()
                );
            }
        }
    }
}

#[test]
fn one_upload_flow_files_a_document_where_it_belongs_and_takes_over_ask_attachments() {
    use api::Uploads as _;
    use base64::Engine as _;
    let dir = tempfile::tempdir().unwrap();
    let config = config_in(dir.path());
    let keys = kyubi_collector::at_rest::keys(&config);
    kyubi_security::keys::KeyProvider::issue_recovery(&keys).unwrap();
    kyubi_security::keyring::KeyRing::open_or_create(
        &kyubi_collector::at_rest::ring_file(&config),
        &keys,
        NonZeroUsize::new(1 << 20).unwrap(),
        AT,
    )
    .unwrap();
    // The ask-setup lane's attachments: content-addressed by SHA-256 with an index of names;
    // one is damaged (its bytes do not hash to its name).
    let uploads = dir.path().join("state/uploads");
    std::fs::create_dir_all(&uploads).unwrap();
    let log = b"2026-11-21 06:10 P-101 tripped on high temperature\n".to_vec();
    let digest = kyubi_documents::version(&log);
    std::fs::write(uploads.join(&digest), &log).unwrap();
    std::fs::write(uploads.join("ab".repeat(32)), b"not what its name says").unwrap();
    std::fs::write(
        uploads.join("index.jsonl"),
        format!("{{\"digest\":\"{digest}\",\"name\":\"night shift.txt\",\"size\":51}}\n"),
    )
    .unwrap();
    let ports = ports(&config);
    let sheet = std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/documents/p101-datasheet.pdf"),
    )
    .unwrap();
    let upload = |name: &str, bytes: &[u8]| api::DocumentUpload {
        name: name.into(),
        kind: None,
        from: None,
        content: base64::engine::general_purpose::STANDARD.encode(bytes),
    };
    let who = person("engineer");
    let taken = run(async {
        // A name with a folder, or a file no reader takes, is refused; nothing is kept.
        assert_eq!(
            ports.upload(&who, upload("../escape.pdf", &sheet)).await,
            Err(api::Error::InvalidRequest)
        );
        assert_eq!(
            ports
                .upload(&who, upload("photo.jpg", b"\xff\xd8\xff"))
                .await,
            Err(api::Error::InvalidRequest)
        );
        ports
            .upload(&who, upload("pump p101.pdf", &sheet))
            .await
            .unwrap()
    });
    assert_eq!((taken.kind.as_str(), taken.known), ("datasheet", false));
    let note = b"2026-11-22 07:00 EXAMPLE shift note: seal water valve left open\n";
    let noted = run(async {
        ports
            .upload(&who, upload("example note.txt", note))
            .await
            .unwrap()
    });
    let view = documents_kept(&ports, 3);
    // Audit N03: nothing Kyubi keeps holds an upload or an attachment in plaintext, the
    // attachment an earlier version left in plaintext included; the documents stay readable.
    assert!(!uploads.join(&digest).exists());
    let ring = crate::front_door_documents::ring(&config).unwrap();
    let store = kyubi_documents::store::Store::open(
        &kyubi_collector::state::dir(&config).join("documents"),
    )
    .unwrap();
    assert_eq!(&store.get(&ring, &noted.version).unwrap()[..], &note[..]);
    assert_eq!(&store.get(&ring, &digest).unwrap()[..], &log[..]);
    // The attachment is adopted by its digest under its indexed name; the damaged one is not.
    let adopted = view.documents.iter().find(|d| d.version == digest).unwrap();
    assert_eq!(
        (adopted.name.as_str(), adopted.kind.as_str()),
        ("night shift.txt", "logbook")
    );
    assert!(
        view.refused
            .iter()
            .any(|r| r.reason.contains("do not match"))
    );
    // The same bytes again are known, not stored twice.
    let again = run(async {
        ports
            .upload(&who, upload("again.pdf", &sheet))
            .await
            .unwrap()
    });
    assert!(again.known);
    // Filing is proposed, and sealed only when a person confirms.
    let document = view
        .documents
        .iter()
        .find(|d| d.version == taken.version)
        .unwrap();
    assert!(document.proposed.contains(&"kind:datasheet".to_owned()));
    assert!(document.links.is_empty());
    let change = api::ContextChange {
        resource: api::ContextResource::Model,
        candidate: api::Artifact {
            id: api::Name::new(format!("documents.confirm.{}", taken.version)).unwrap(),
            digest: document.digest,
        },
        edit: None,
        relationship: None,
        language: None,
        register: None,
    };
    run(async {
        let reviewed = review(&ports, &who, change).await.unwrap();
        let applied = apply(&ports, &who, reviewed).await;
        assert!(
            matches!(applied, Ok(api::Progress::Complete { .. })),
            "{applied:?}"
        );
    });
    let filed = documents(&ports, None);
    let document = filed
        .documents
        .iter()
        .find(|d| d.version == taken.version)
        .unwrap();
    assert!(document.links.contains(&"kind:datasheet".to_owned()));
    assert!(document.proposed.is_empty());
    let documents_closed = ports.documents.closed().unwrap();
    closed_access(&config, ports);
    let _ = documents_closed.recv();
    let mut folders = vec![dir.path().to_path_buf()];
    while let Some(at) = folders.pop() {
        for entry in std::fs::read_dir(&at).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|x| x == "seg") {
                // Log segments: an encrypted site's logs are sealed through the process's
                // at-rest cipher (kyubi_collector::at_rest), which this test does not install.
                continue;
            } else {
                let bytes = std::fs::read(&path)
                    .unwrap_or_else(|e| panic!("cannot scan {}: {e}", path.display()));
                for phrase in [
                    &b"seal water valve left open"[..],
                    b"tripped on high temperature",
                ] {
                    assert!(
                        !bytes.windows(phrase.len()).any(|w| w == phrase),
                        "{} holds {:?} in plaintext",
                        path.display(),
                        String::from_utf8_lossy(phrase)
                    );
                }
            }
        }
    }
}

#[test]
fn a_model_is_trained_approved_through_review_and_apply_and_used_only_then_and_kept_sealed() {
    let dir = TempDir::new().unwrap();
    let config = stored_prefill(dir.path());
    let packs = config.parent().unwrap().join("learning");
    std::fs::create_dir_all(&packs).unwrap();
    std::fs::write(
        packs.join("energy.toml"),
        "id = \"energy\"\nlabel = \"Energy\"\ndescription = \"Power from speed and load\"\nkind = \"linear\"\ninputs = [\"speed\", \"load\"]\ntarget = \"power\"\n[settings]\nepochs = 80\nrate = 0.01\n",
    )
    .unwrap();
    std::fs::write(
        packs.join("range.toml"),
        "id = \"range\"\nlabel = \"Range\"\ndescription = \"Speed range\"\nkind = \"normal-range\"\ninputs = [\"speed\"]\n",
    )
    .unwrap();
    let bindings = || {
        HashMap::from([
            (("press-1".to_owned(), "D:1".to_owned()), "speed".to_owned()),
            (("press-1".to_owned(), "D:2".to_owned()), "load".to_owned()),
            (("press-1".to_owned(), "D:3".to_owned()), "power".to_owned()),
        ])
    };
    let wait_for = |ports: &Ports, ready: &dyn Fn(&api::LearningView) -> bool| {
        let deadline = std::time::Instant::now() + Duration::from_secs(60);
        loop {
            let view = ports.learning_view().unwrap();
            if ready(&view) {
                return view;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the learning engine did not follow"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    let alice = person("alice");
    let change =
        |view: &api::LearningView, resource, id: &str, change| api::LearningChangeRequest {
            resource,
            candidate: api::Artifact {
                id: api::Name::new(id).unwrap(),
                digest: view.view,
            },
            change,
        };
    run(async {
        let records: Vec<Record> = (0..400_u16)
            .flat_map(|n| {
                let speed = n % 50;
                let load = (n * 7) % 23;
                [
                    reading(1, speed, None),
                    reading(2, load, None),
                    reading(3, 2 * speed + 3 * load + 5, None),
                ]
            })
            .collect();
        seal(&config, records).await;
        let ports = ports(&config);
        let _ = ports.prepared();
        ports.reads.bind(bindings());
        let view = wait_for(&ports, &|v| {
            v.packs.iter().any(|p| p.id == "energy" && p.samples >= 400)
        });
        // A range pack is not trained; a model pack is, through review and apply.
        let not_a_model = change(
            &view,
            api::LearningResource::Pack,
            "range",
            api::LearningChange::Train {},
        );
        assert_eq!(
            api::Learning::review(&*ports, &alice, not_a_model)
                .await
                .unwrap_err(),
            api::Error::InvalidRequest
        );
        let train = change(
            &view,
            api::LearningResource::Pack,
            "energy",
            api::LearningChange::Train {},
        );
        let api::ReviewResult::Ready(reviewed) =
            api::Learning::review(&*ports, &alice, train).await.unwrap()
        else {
            panic!("reviews are immediate");
        };
        let job = api::Learning::apply(
            &*ports,
            &alice,
            api::Apply {
                digest: reviewed.digest,
                approvals: vec![],
                signature: None,
            },
        )
        .await
        .unwrap();
        wait_job(&ports, &alice, &job).await;
        let view = ports.learning_view().unwrap();
        let version = view
            .packs
            .iter()
            .find(|p| p.id == "energy")
            .unwrap()
            .versions[0]
            .clone();
        assert!(version.held_out_fit > 0.99, "{version:?}");
        // Not usable before a person approves it.
        let usable = |ports: &Ports| {
            ports
                .reads
                .with_learning(|l| l.engine.usable(&version.id).map(|_| ()))
                .unwrap()
        };
        assert_eq!(usable(&ports), Err(kyubi_learning::Refused::NotApproved));
        let approve = change(
            &view,
            api::LearningResource::Model,
            &version.id,
            api::LearningChange::Approve {},
        );
        let api::ReviewResult::Ready(reviewed) =
            api::Learning::review(&*ports, &alice, approve.clone())
                .await
                .unwrap()
        else {
            panic!("reviews are immediate");
        };
        let job = api::Learning::apply(
            &*ports,
            &alice,
            api::Apply {
                digest: reviewed.digest,
                approvals: vec![],
                signature: None,
            },
        )
        .await
        .unwrap();
        wait_job(&ports, &alice, &job).await;
        assert_eq!(usable(&ports), Ok(()));
        // A change made on the older view is refused.
        assert_eq!(
            api::Learning::review(&*ports, &alice, approve)
                .await
                .unwrap_err(),
            api::Error::Conflict
        );
        stop(ports);
        // Started again: the version and its decision come back from the learning log.
        let again = super::Ports::start_with(&context(&config), pinned, true).unwrap();
        let _ = again.prepared();
        again.reads.bind(bindings());
        let view = wait_for(&again, &|v| {
            v.packs
                .iter()
                .any(|p| p.id == "energy" && !p.versions.is_empty())
        });
        let kept = &view
            .packs
            .iter()
            .find(|p| p.id == "energy")
            .unwrap()
            .versions[0];
        assert_eq!(kept.id, version.id);
        assert_eq!(
            kept.decision.as_ref().map(|d| (d.approved, d.by.as_str())),
            Some((true, "alice"))
        );
        assert_eq!(usable(&again), Ok(()));
    });
}

async fn wait_job(ports: &Ports, who: &api::Caller, job: &api::JobHandle) {
    let finished = tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            match api::Jobs::progress(ports, who, job).await {
                Ok(api::Progress::Queued | api::Progress::Running { .. }) => {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                other => return other,
            }
        }
    })
    .await
    .expect("the change did not finish");
    assert_eq!(finished, Ok(api::Progress::Complete { result: None }));
}
fn name_groups(ports: &Ports) -> api::NameGroupsView {
    match ports
        .look_now(
            api::LookQuery::NameGroups {
                limit: NonZeroUsize::new(100).unwrap(),
            },
            budget(),
        )
        .unwrap()
    {
        api::LookReply::NameGroups(view) => view,
        other => panic!("{other:?}"),
    }
}

#[test]
fn sure_names_are_accepted_together_exactly_as_shown_and_unknown_ones_wait_biggest_machine_first() {
    let dir = TempDir::new().unwrap();
    let config = with_packs(dir.path());
    run(async {
        let mut records = Vec::new();
        for second in 0..400_i64 {
            let flip = u16::from(second % 100 >= 50);
            records.push(demo_reading(RUNNING, second, flip));
            records.push(demo_reading(
                SPEED,
                second,
                u16::from((25..75).contains(&(second % 100))),
            ));
            records.push(demo_reading(SPARE, second, flip));
            records.push(demo_reading(COUNTER, second, 7));
        }
        seal(&config, records).await;
        let ports = ports(&config);
        caught_up(&ports, 4).await;
        let groups = name_groups(&ports);
        assert_eq!(groups.sure_at_percent, 80, "the process pack's high mark");
        // Names every pattern matched are Sure, with what each would become in the preview.
        let sure = &groups.sure;
        assert_eq!(sure.by, api::GroupBy::Sure);
        let pressure = sure
            .preview
            .iter()
            .find(|t| t.name == "Salts Area.U200.P-205.Discharge Pressure")
            .unwrap_or_else(|| panic!("{sure:?}"));
        assert!(pressure.proposed.contains("P-205"), "{pressure:?}");
        // The rest with a proposal are Likely, by machine when no other name shares a pattern.
        assert!(
            groups
                .likely
                .iter()
                .any(|g| g.by == api::GroupBy::Machine && g.label == "P-205")
        );
        // The speed whose values say on or off has no proposal, and the spare whose proposal
        // leaves its machine empty: both wait, one at a time.
        for name in [SPEED, SPARE] {
            assert!(groups.unknown.iter().any(|t| t.name == name), "{name}");
        }
        let sizes: Vec<u64> = groups.unknown.iter().map(|t| t.machine_tags).collect();
        assert!(
            sizes.windows(2).all(|w| w[0] >= w[1]),
            "biggest machine first: {sizes:?}"
        );
        assert!(groups.unknown_total as usize >= groups.unknown.len());

        let tester = person("tester");
        let accept =
            |count: u64, digest: api::Digest, from: Option<i64>| api::MappingEdit::ConfirmGroup {
                key: "sure".into(),
                count,
                digest,
                evidence: "drawing".into(),
                fix_past_from: from,
            };
        // A group that is not the one shown (another count, another digest, a key that is not
        // there), or a past fixed from a time not yet come: refused, nothing stored.
        let before = history(&config);
        let other = api::Digest(kyubi_core::Hash32::from_bytes([7; 32]));
        for edit in [
            accept(sure.count + 1, sure.digest, None),
            accept(sure.count, other, None),
            accept(sure.count, sure.digest, Some(AT + 86_400_000)),
            api::MappingEdit::ConfirmGroup {
                key: "p:nothing".into(),
                count: 1,
                digest: sure.digest,
                evidence: "drawing".into(),
                fix_past_from: None,
            },
        ] {
            assert!(
                review(&ports, &tester, change(groups.view, edit.clone()))
                    .await
                    .is_err(),
                "{edit:?}"
            );
        }
        assert_eq!(history(&config), before);
        // Exactly as shown: every Sure tag confirmed, in one sealed mapping change.
        let digest = review(
            &ports,
            &tester,
            change(groups.view, accept(sure.count, sure.digest, None)),
        )
        .await
        .unwrap();
        assert_eq!(
            apply(&ports, &tester, digest).await.unwrap(),
            api::Progress::Complete { result: None }
        );
        // Which tags it covered, sealed first; then the one mapping change that stores them.
        assert_eq!(history(&config).len(), before.len() + 2);
        let dir =
            kyubi_collector::mapping_history::dir_beside(&kyubi_collector::state::store(&config));
        let owners: kyubi_core::KindOwners = std::sync::Arc::new(kyubi_context::owners());
        let reader = kyubi_collector::log_view::open(&dir, &owners).unwrap();
        let sealed = reader
            .rows_since_blocking(None, kyubi_core::Limit::new(1000).unwrap())
            .unwrap();
        let confirmed = sealed[before.len()]
            .record()
            .open::<kyubi_context::names_confirmed::NamesConfirmed>()
            .unwrap()
            .unwrap();
        assert_eq!(
            (confirmed.by.as_str(), confirmed.group.as_str()),
            ("tester", "Sure")
        );
        assert_eq!(confirmed.tags.len() as u64, sure.count);
        assert!(sure.preview.iter().all(|t| {
            confirmed
                .tags
                .contains(&(t.tag.device.clone(), t.tag.address.clone()))
        }));
        assert_eq!(confirmed.fix_past_from, None);
        assert!(
            sealed[before.len() + 1]
                .record()
                .open::<kyubi_context::names_confirmed::NamesConfirmed>()
                .is_none(),
            "the mapping change follows"
        );
        let stored = ports.prepared().unwrap();
        for shown in &sure.preview {
            let row = stored
                .rows
                .iter()
                .find(|r| r.device == shown.tag.device && r.address == shown.tag.address)
                .unwrap();
            assert_eq!(row.cell("name_state"), "confirmed", "{}", shown.name);
        }
        assert_eq!(name_groups(&ports).sure.count, 0, "nothing Sure is left");
    });
}
#[path = "front_door_writes_tests.rs"]
mod writes;

/// Ask the data on this engine: the query is on record (who, the digest of its exact text) and
/// its text kept before it runs; it reads this engine's own read sides with the caller's rights.
#[test]
fn a_query_over_the_data_is_sealed_and_kept_before_it_runs() {
    use api::{AskData as _, DataQuery as _};
    let dir = TempDir::new().unwrap();
    let config = stored_prefill(dir.path());
    let ports = ports(&config);
    let limits =
        kyubi_data_sql::Limits::parse(include_str!("../../../config/data-query.toml")).unwrap();
    let views =
        kyubi_data_sql::Views::parse(include_str!("../../../config/data-views.toml"), &limits)
            .unwrap();
    let data = crate::front_door_data::DataJobs::new(
        ports.clone(),
        views,
        limits,
        Arc::new(crate::credential_tests::provider()),
        8,
    );
    let sql = "SELECT count(*) AS points FROM readings";
    let answer = run(async {
        let job = data
            .run(
                &person("tester"),
                api::DataQueryRequest { sql: sql.into() },
                budget(),
            )
            .await
            .unwrap();
        // Another person's answer is not theirs to see.
        assert_eq!(
            data.answer(&person("other"), &job).await.unwrap_err(),
            api::Error::NotFound
        );
        loop {
            let answer = data.answer(&person("tester"), &job).await.unwrap();
            if answer.state != api::DataQueryState::Running {
                break answer;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    });
    assert_eq!(answer.state, api::DataQueryState::Ready, "{answer:?}");
    assert_eq!(answer.columns, vec!["points"]);
    // No reading is sealed in this fixture yet: the count is a real 0, and the view was read.
    assert_eq!(answer.rows, vec![vec![api::DataValue::Integer(0)]]);
    assert_eq!(answer.views[0].view, "readings");
    // A hostile one is on record too, and refused, never run.
    let refused = run(async {
        let job = data
            .run(
                &person("tester"),
                api::DataQueryRequest {
                    sql: "DELETE FROM readings".into(),
                },
                budget(),
            )
            .await
            .unwrap();
        loop {
            let answer = data.answer(&person("tester"), &job).await.unwrap();
            if answer.state != api::DataQueryState::Running {
                break answer;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    });
    assert_eq!(refused.state, api::DataQueryState::Refused);
    assert!(refused.refused.unwrap().contains("only a SELECT"));
    // With no Ask set up, drafting says so.
    let draft = run(async {
        let job = data
            .start(
                &person("tester"),
                api::AskSentence {
                    sentence: "How many points?".into(),
                    attachments: vec![],
                },
            )
            .await
            .unwrap();
        loop {
            let draft = data.draft(&person("tester"), &job).await.unwrap();
            if draft.state != api::AskState::Drafting {
                break draft;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    });
    assert_eq!(draft.state, api::AskState::Failed);
    assert!(draft.problem.unwrap().contains("not set up"));
    let digest = answer.digest.0.to_string();
    let kept = kyubi_collector::state::dir(&config)
        .join("data-queries")
        .join(format!("{digest}.sql"));
    assert_eq!(std::fs::read_to_string(kept).unwrap(), sql);
    drop(data);
    let sealed = closed_access(&config, ports);
    assert!(
        sealed
            .iter()
            .any(|a| a.outcome == format!("data_query.{digest}")
                && a.person.as_deref() == Some("tester")
                && a.phase == "read"),
        "{sealed:?}"
    );
    assert_eq!(
        sealed
            .iter()
            .filter(|a| a.outcome.starts_with("data_query."))
            .count(),
        2
    );
}

fn syntax(ports: &Ports, text: &str, context: api::SyntaxContext) -> api::SyntaxView {
    match ports
        .look_now(
            api::LookQuery::SyntaxCheck {
                text: text.to_owned(),
                context,
                cursor: text.len(),
            },
            budget(),
        )
        .unwrap()
    {
        api::LookReply::Syntax(view) => view,
        other => panic!("{other:?}"),
    }
}

#[test]
fn syntax_check_reads_a_tag_against_the_places_grammar_and_completes_real_names() {
    let dir = TempDir::new().unwrap();
    let config = stored_prefill(dir.path());
    let ports = ports(&config);
    let tag = syntax(&ports, "TIC-1@", api::SyntaxContext::Setup);
    assert_eq!(tag.grammar, "isa-5.1-tags");
    assert_eq!(tag.tokens[0].meaning.as_deref(), Some("temperature"));
    let error = &tag.diagnostics[0];
    assert_eq!(
        (error.severity, error.start, error.end),
        (api::SyntaxSeverity::Error, 5, 6)
    );
    // The model's own tags are its names: a prefix of one is completed to it.
    let real = unsure(&ports).page.items[0].name.clone();
    let prefix: String = real.chars().take(2).collect();
    let next = syntax(&ports, &prefix, api::SyntaxContext::Setup);
    assert!(
        next.suggestions
            .iter()
            .any(|s| s.offer == "name" && s.insert == real),
        "{real}: {:?}",
        next.suggestions
    );
    // Rules and Ask read free text: a unit written another way is said, with the fix.
    let rule = syntax(&ports, "when it is above 6 KPA", api::SyntaxContext::Rule);
    assert_eq!(rule.grammar, "names-in-text");
    assert_eq!(rule.diagnostics[0].severity, api::SyntaxSeverity::Info);
    assert_eq!(rule.diagnostics[0].fix.as_deref(), Some("kPa"));
    // A site's own grammar beside its configuration is used for the place its settings name.
    let shipped = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../syntax/packs/isa-5.1-tags.toml"),
    )
    .unwrap();
    std::fs::create_dir_all(config.with_file_name("syntax")).unwrap();
    std::fs::write(
        config.with_file_name("syntax").join("site-tags.toml"),
        shipped.replace("name = \"isa-5.1-tags\"", "name = \"site-tags\""),
    )
    .unwrap();
    std::fs::write(
        config.with_file_name("syntax.toml"),
        std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../kyubi-syntax/syntax.toml"),
        )
        .unwrap()
        .replace("setup = \"isa-5.1-tags\"", "setup = \"site-tags\""),
    )
    .unwrap();
    assert_eq!(
        syntax(&ports, "TT-1", api::SyntaxContext::Setup).grammar,
        "site-tags"
    );
    // A broken site pack is refused, never half read.
    std::fs::write(
        config.with_file_name("syntax").join("site-tags.toml"),
        "name = 1",
    )
    .unwrap();
    assert_eq!(
        ports.look_now(
            api::LookQuery::SyntaxCheck {
                text: "TT-1".into(),
                context: api::SyntaxContext::Setup,
                cursor: 0,
            },
            budget(),
        ),
        Err(api::Error::Unavailable)
    );
}

/// A front door that can seal the context hub's kinds, as the program's composition root does.
fn hub_ports(config: &Path) -> Arc<Ports> {
    let owners: kyubi_core::KindOwners = Arc::new(kyubi_context_contract::owners());
    let context = kyubi_base::role::Context {
        owners,
        ..context(config)
    };
    Ports::start_with(&context, pinned, true).unwrap()
}

fn why(ports: &Ports, tag: &api::TagRef) -> api::WhyView {
    match ports
        .look_now(
            api::LookQuery::Why {
                subject: api::WhySubject {
                    kind: "tag".into(),
                    id: format!("{}\t{}", tag.device, tag.address),
                },
            },
            budget(),
        )
        .unwrap()
    {
        api::LookReply::Why(view) => view,
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_context_hub_takes_the_patterns_guess_then_a_persons_confirmation_wins_and_survives_a_restart()
 {
    let dir = TempDir::new().unwrap();
    let config = with_packs(dir.path());
    let tester = person("tester");
    let tag = {
        let ports = hub_ports(&config);
        let view = unsure(&ports);
        let tag = named(&view, RUNNING).tag.clone();
        // The naming pattern's guess is evidence: decided, from syntax, with its reason.
        let before = why(&ports, &tag);
        let placement = before
            .claims
            .iter()
            .find(|c| c.claim == "placement")
            .expect("the guess is evidence");
        assert_eq!(placement.standing, "decided");
        assert_eq!(placement.evidence[0].source, "syntax");
        // A person confirms it on a page: the hub seals it with who, and it wins.
        run(async {
            let digest = review(
                &ports,
                &tester,
                change(
                    view.view,
                    api::MappingEdit::Confirm {
                        tag: tag.clone(),
                        evidence: "drawing".into(),
                        asked_at_ms: None,
                    },
                ),
            )
            .await
            .unwrap();
            apply(&ports, &tester, digest).await.unwrap();
        });
        let after = why(&ports, &tag);
        let placement = after
            .claims
            .iter()
            .find(|c| c.claim == "placement")
            .unwrap();
        assert_eq!(
            (placement.standing.as_str(), placement.why.as_str()),
            ("confirmed", "confirmed by tester")
        );
        assert!(
            placement
                .evidence
                .iter()
                .any(|e| e.source == "person" && e.by.as_deref() == Some("tester"))
        );
        tag
    };
    // A new front door rebuilds the hub from its sealed log: the same decision.
    let again = hub_ports(&config);
    let placement = why(&again, &tag)
        .claims
        .into_iter()
        .find(|c| c.claim == "placement")
        .unwrap();
    assert_eq!(placement.standing, "confirmed");
    let api::LookReply::EvidenceConflicts(conflicts) = again
        .look_now(
            api::LookQuery::EvidenceConflicts {
                after: None,
                limit: NonZeroUsize::new(10).unwrap(),
            },
            budget(),
        )
        .unwrap()
    else {
        panic!("conflicts expected")
    };
    assert_eq!(
        conflicts.total as usize,
        conflicts.page.items.len().max(conflicts.total as usize)
    );
    // A subject that is neither a tag nor an asset is refused.
    assert_eq!(
        again.look_now(
            api::LookQuery::Why {
                subject: api::WhySubject {
                    kind: "planet".into(),
                    id: "x".into()
                }
            },
            budget()
        ),
        Err(api::Error::InvalidRequest)
    );
}

fn why_of(ports: &Ports, kind: &str, id: &str) -> api::WhyView {
    match ports
        .look_now(
            api::LookQuery::Why {
                subject: api::WhySubject {
                    kind: kind.into(),
                    id: id.into(),
                },
            },
            budget(),
        )
        .unwrap()
    {
        api::LookReply::Why(view) => view,
        other => panic!("{other:?}"),
    }
}

/// Each producer's adapter: what it makes of the producer's output reaches the hub through the
/// one port, from its own source, and is there after a restart (sealed).
#[test]
fn every_producers_evidence_reaches_the_hub_through_its_adapter_and_is_sealed() {
    use kyubi_context_contract::evidence::{Subject, SubjectKind};
    let dir = TempDir::new().unwrap();
    let config = with_packs(dir.path());
    let settings = kyubi_context_hub::Settings::shipped();
    let tag = {
        let ports = hub_ports(&config);
        let view = unsure(&ports);
        let tag = named(&view, RUNNING).tag.clone();
        let subject = format!("{}\t{}", tag.device, tag.address);
        // syntax: the naming pattern's guess, through `from_guess` on the next look.
        let syntax = why_of(&ports, "tag", &subject);
        assert!(
            syntax
                .claims
                .iter()
                .any(|c| c.evidence.iter().any(|e| e.source == "syntax")),
            "{syntax:?}"
        );
        // maths: a behaviour proposal for the tag.
        let maths = hub::from_behaviour(
            hub::tag_subject(&tag.device, &tag.address),
            "running",
            "high",
            &settings,
            AT,
        )
        .unwrap();
        // documents: a finding about an asset.
        let pump = Subject {
            kind: SubjectKind::Asset,
            id: "P-205".into(),
        };
        let documents =
            hub::from_finding(pump.clone(), "unit", "bar", "medium", 3, &settings, AT).unwrap();
        // learning: a relation learned between two signals.
        let learning =
            hub::from_relation(pump, "P-205/speed", "predicts", "low", &settings, AT).unwrap();
        ports.hub_submit(vec![maths, documents, learning]).unwrap();
        let tag_why = why_of(&ports, "tag", &subject);
        let typed = tag_why.claims.iter().find(|c| c.claim == "type").unwrap();
        assert_eq!(
            (typed.value.as_str(), typed.evidence[0].source.as_str()),
            ("running", "maths")
        );
        let asset = why_of(&ports, "asset", "P-205");
        let sources: Vec<(&str, &str)> = asset
            .claims
            .iter()
            .flat_map(|c| {
                c.evidence
                    .iter()
                    .map(move |e| (c.claim.as_str(), e.source.as_str()))
            })
            .collect();
        assert_eq!(sources, [("unit", "documents"), ("relation", "learning")]);
        tag
    };
    // Sealed: a new front door rebuilds them from the hub's log.
    let again = hub_ports(&config);
    let asset = why_of(&again, "asset", "P-205");
    assert_eq!(asset.claims.len(), 2);
    let typed = why_of(&again, "tag", &format!("{}\t{}", tag.device, tag.address));
    assert!(
        typed
            .claims
            .iter()
            .any(|c| c.claim == "type" && c.value == "running")
    );
    // Conflicts are paged within the screen's budget.
    assert_eq!(
        again.look_now(
            api::LookQuery::EvidenceConflicts {
                after: None,
                limit: NonZeroUsize::new(257).unwrap()
            },
            budget()
        ),
        Err(api::Error::Budget)
    );
}

fn tag_pattern(
    ports: &Ports,
    pattern: Option<api::NamePattern>,
    show: api::TagShow,
) -> api::TagPatternView {
    match ports
        .look_now(
            api::LookQuery::TagPattern {
                pattern,
                show,
                search: None,
                after: None,
                limit: NonZeroUsize::new(100).unwrap(),
            },
            budget(),
        )
        .unwrap()
    {
        api::LookReply::TagPattern(view) => view,
        other => panic!("{other:?}"),
    }
}

/// The demo plant's 18 channels, named as a Dublin PLC would name them (16 by one pattern,
/// two that are not), imported as the site's mapping; nothing placed yet.
fn dublin_names(dir: &Path) -> PathBuf {
    let config = stored_prefill(dir);
    let schema = kyubi_collector::workspace::load(&config)
        .unwrap()
        .context
        .mapping_schema()
        .unwrap();
    let mut rows = kyubi_mapping_csv::read_mapping_with(&schema, &mapping_bytes(&config)).unwrap();
    // The demo plant's 18 configured channels, renamed as a Dublin PLC would name them.
    let mut names = Vec::new();
    // Machine numbers are the site's: P101 is one machine, in one area.
    for (area, from) in [("PK1", 101), ("PK2", 201)] {
        for machine in from..from + 4 {
            for (signal, unit) in [("SPD", "rpm"), ("PRS", "bar")] {
                names.push((format!("DUB-{area}-U1-P{machine}-{signal}"), unit));
            }
        }
    }
    names.push(("FLOW_TOTAL_1".into(), "m3"));
    names.push(("TMP_AMB".into(), "Cel"));
    assert_eq!(rows.len(), names.len());
    for (row, (name, unit)) in rows.iter_mut().zip(&names) {
        row.tag_name.clone_from(name);
        row.uom = (*unit).to_owned();
        "pump".clone_into(&mut row.equipment_class);
    }
    let file = dir.join("pattern.csv");
    let metadata = kyubi_context::mapping_revision::ExportMetadata {
        base_digest: kyubi_collector::mapping_commit::head_digest(&kyubi_collector::state::store(
            &config,
        ))
        .unwrap(),
        captured_at: "2025-11-17T00:00:00Z".into(),
    };
    std::fs::write(
        &file,
        kyubi_mapping_csv::write_mapping_with_metadata(&schema, &rows, Some(&metadata)).unwrap(),
    )
    .unwrap();
    import(&config, &file, "setup");
    config
}

#[test]
fn site_tags_reads_the_naming_pattern_places_all_that_fit_as_one_group_and_undoes_it() {
    let dir = TempDir::new().unwrap();
    let config = dublin_names(dir.path());
    let ports = ports(&config);
    let first = tag_pattern(&ports, None, api::TagShow::Waiting);
    assert_eq!(
        (first.total, first.waiting, first.fit, first.misfit),
        (18, 18, 16, 2)
    );
    assert_eq!(first.positions.len(), 5);
    assert_eq!(
        first.positions[4]
            .values
            .iter()
            .find(|v| v.value == "SPD")
            .unwrap()
            .unit
            .as_deref(),
        Some("rpm")
    );
    // Kyubi preselects the level it proposes for each position; the person confirms or changes.
    assert!(
        first
            .pattern
            .positions
            .iter()
            .zip(&first.positions)
            .all(|(chosen, read)| Some(&chosen.role) == read.proposal.as_ref().map(|p| &p.role)),
        "each position starts at its proposal"
    );
    // The person's meanings: what fits is placed where its name says.
    let mut pattern = first.pattern.clone();
    for (position, level) in
        pattern
            .positions
            .iter_mut()
            .zip(["site", "area", "unit", "equipment", "signal"])
    {
        position.role = level.into();
    }
    pattern.positions[0]
        .meanings
        .insert("DUB".into(), "Dublin".into());
    let view = tag_pattern(&ports, Some(pattern.clone()), api::TagShow::Fit);
    let row = view
        .rows
        .items
        .iter()
        .find(|r| r.name == "DUB-PK1-U1-P101-SPD")
        .unwrap();
    assert_eq!(row.place.first().map(String::as_str), Some("Dublin"));
    assert_eq!(row.why, "fits pattern");
    let evidence = view
        .evidence
        .iter()
        .find(|e| !e.needs_shift)
        .map(|e| e.id.clone())
        .unwrap_or_default();
    let place = |count: u64, digest: api::Digest| api::MappingEdit::Place {
        fix_past_from: None,
        pattern: pattern.clone(),
        tags: vec![],
        count,
        digest,
        cells: Default::default(),
        evidence: evidence.clone(),
    };
    let tester = person("tester");
    run(async {
        // Not exactly the tags shown: refused, nothing stored.
        let before = history(&config);
        assert_eq!(
            review(
                &ports,
                &tester,
                change(view.view, place(view.fit + 1, view.fit_digest))
            )
            .await,
            Err(api::Error::Conflict)
        );
        assert_eq!(history(&config), before);
        let reviewed = review(
            &ports,
            &tester,
            change(view.view, place(view.fit, view.fit_digest)),
        )
        .await
        .unwrap();
        assert_eq!(
            apply(&ports, &tester, reviewed).await.unwrap(),
            api::Progress::Complete { result: None }
        );
        // One sealed group, then the one mapping change.
        assert_eq!(history(&config).len(), before.len() + 2);
        let after = tag_pattern(&ports, Some(pattern.clone()), api::TagShow::Placed);
        assert_eq!((after.placed, after.waiting, after.fit), (16, 2, 0));
        assert!(
            after
                .rows
                .items
                .iter()
                .all(|r| r.placed && r.place.first().map(String::as_str) == Some("Dublin"))
        );
        // Undo as a group: the tags wait again.
        let undo = api::MappingEdit::Unplace {
            tags: after.rows.items.iter().map(|r| r.tag.clone()).collect(),
        };
        let reviewed = review(&ports, &tester, change(after.view, undo))
            .await
            .unwrap();
        assert_eq!(
            apply(&ports, &tester, reviewed).await.unwrap(),
            api::Progress::Complete { result: None }
        );
        let undone = tag_pattern(&ports, Some(pattern.clone()), api::TagShow::Waiting);
        assert_eq!((undone.placed, undone.waiting), (0, 18));
    });
}

#[test]
fn a_confirmed_machine_shows_where_it_sits_what_it_is_and_which_rules_its_signals_answer() {
    let dir = TempDir::new().unwrap();
    let config = stored_prefill(dir.path());
    let ports = ports(&config);
    let view = unsure(&ports);
    let stored = ports.prepared().unwrap();
    let tag = view
        .page
        .items
        .iter()
        .find(|item| {
            item.problems.is_empty()
                && stored.rows.iter().any(|row| {
                    row.device == item.tag.device
                        && row.address == item.tag.address
                        && row.uom == "degC"
                })
        })
        .unwrap()
        .tag
        .clone();
    run(async {
        let digest = review(
            &ports,
            &person("operator"),
            // A tank's temperature: "tank can have temperature", "tank is a vessel" (ONT-001).
            change(
                view.view,
                api::MappingEdit::Correct {
                    tag: tag.clone(),
                    cells: BTreeMap::from([
                        ("equipment_class".to_owned(), "tank".to_owned()),
                        ("signal_property".to_owned(), "temperature".to_owned()),
                    ]),
                    evidence: String::new(),
                },
            ),
        )
        .await
        .unwrap();
        assert_eq!(
            apply(&ports, &person("operator"), digest).await.unwrap(),
            api::Progress::Complete { result: None }
        );
    });
    let prepared = ports.prepared().unwrap();
    let owner = prepared.machines[0].clone();
    // The machine carries its rows' kind (it used to sit only on the signal's node).
    assert_eq!(owner.kind.as_deref(), Some("tank"));
    let api::LookReply::Relationships(seen) = ports
        .look_now(
            api::LookQuery::Relationships {
                machine: owner.node.id.clone(),
            },
            budget(),
        )
        .unwrap()
    else {
        panic!("relationships answers relationships");
    };
    assert_eq!(seen.machine.id, owner.node.id);
    // "part of": its place first, up to the top of the plant tree.
    assert_eq!(
        seen.part_of.first().map(|n| n.label.as_str()),
        Some(owner.place.as_str())
    );
    assert!(seen.part_of.iter().all(|n| n.level.is_some()));
    // "is a": its own kind first, then what the packs say it is a kind of.
    assert_eq!(seen.is_a, ["tank", "vessel"]);
    // The kind's rules from the packs; the confirmed signal answers one of them.
    assert!(!seen.rules.is_empty());
    assert!(
        seen.rules
            .iter()
            .all(|r| !r.sentence.is_empty() && !r.measures.is_empty())
    );
    assert!(
        seen.rules
            .iter()
            .any(|r| r.found.iter().any(|f| f.tag == tag)),
        "{:#?}",
        seen.rules
    );
    // How a SQL output lays the model out: entities with their references.
    assert!(seen.tables.iter().any(|t| !t.references.is_empty()));
    // No relation between machines is confirmed yet; the packs declare "feeds".
    assert!(seen.links_out.is_empty() && seen.links_in.is_empty());
    assert!(
        seen.link_kinds
            .iter()
            .any(|k| k.forward == "feeds" && k.back == "fed by")
    );
    // An unknown machine is not found.
    assert_eq!(
        ports
            .look_now(
                api::LookQuery::Relationships {
                    machine: api::Name::new("n000").unwrap(),
                },
                budget(),
            )
            .err(),
        Some(api::Error::NotFound)
    );
}

#[test]
fn a_site_without_its_own_vocabulary_has_no_proposals_waiting_rather_than_a_refusal() {
    let dir = TempDir::new().unwrap();
    let config = stored_prefill(dir.path());
    let ports = ports(&config);
    assert_eq!(
        ports.look_now(api::LookQuery::KindProposals {}, budget()),
        Ok(api::LookReply::KindProposals(api::KindProposalsView {
            total: 0,
            items: Vec::new(),
        }))
    );
}

fn link_proposals(ports: &Ports) -> api::LinkProposalsView {
    match ports
        .look_now(api::LookQuery::LinkProposals {}, budget())
        .unwrap()
    {
        api::LookReply::LinkProposals(view) => view,
        _ => panic!("proposals answer proposals"),
    }
}

fn relationships_of(ports: &Ports, machine: &api::Name) -> api::RelationshipsView {
    match ports
        .look_now(
            api::LookQuery::Relationships {
                machine: machine.clone(),
            },
            budget(),
        )
        .unwrap()
    {
        api::LookReply::Relationships(view) => *view,
        _ => panic!("relationships answer relationships"),
    }
}

fn link_change(digest: api::Digest, change: api::RelationshipChange) -> api::ContextChange {
    api::ContextChange {
        resource: api::ContextResource::Model,
        candidate: api::Artifact {
            id: api::Name::new("relationships").unwrap(),
            digest,
        },
        edit: None,
        relationship: Some(change),
        language: None,
        register: None,
    }
}

fn confirm_two_machines(ports: &Ports) {
    // Two machines in the confirmed model: confirm clean tags until two machines hold one.
    let view = unsure(ports);
    let clean: Vec<api::TagRef> = view
        .page
        .items
        .iter()
        .filter(|item| item.problems.is_empty())
        .map(|item| item.tag.clone())
        .collect();
    for tag in clean {
        if ports.prepared().unwrap().machines.len() >= 2 {
            break;
        }
        let now = unsure(ports);
        // Its place confirmed as shown (a guessed place is not in the sealed context).
        let p = ports.prepared().unwrap();
        let row = p
            .rows
            .iter()
            .find(|r| r.device == tag.device && r.address == tag.address)
            .unwrap();
        let mut cells: BTreeMap<String, String> = p
            .context
            .pack
            .levels
            .as_deref()
            .unwrap_or_default()
            .iter()
            .map(|l| l.field.clone().unwrap_or_else(|| l.id.clone()))
            .filter(|f| !row.cell(f).is_empty())
            .map(|f| (f.clone(), row.cell(&f).to_owned()))
            .collect();
        cells.insert("equipment_class".to_owned(), "tank".to_owned());
        run(async {
            if let Ok(digest) = review(
                ports,
                &person("operator"),
                change(
                    now.view,
                    api::MappingEdit::Correct {
                        tag,
                        cells,
                        evidence: String::new(),
                    },
                ),
            )
            .await
            {
                apply(ports, &person("operator"), digest).await.unwrap();
            }
        });
    }
}

#[test]
fn a_kept_drawing_is_drawn_whole_with_its_ties_and_symbols_before_anyone_confirms_it() {
    use api::Uploads as _;
    use base64::Engine as _;
    let dir = TempDir::new().unwrap();
    let config = stored_prefill(dir.path());
    crate::ask_setup::data_keys(&config);
    let ports = ports(&config);
    let fixture = std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../testdata/documents/branched-return.dexpi.xml"),
    )
    .unwrap();
    let version = run(ports.upload(
        &person("engineer"),
        api::DocumentUpload {
            name: "branched.dexpi.xml".into(),
            kind: Some("dexpi".into()),
            from: None,
            content: base64::engine::general_purpose::STANDARD.encode(&fixture),
        },
    ))
    .unwrap()
    .version;
    let whole = shown(&ports, &version);
    // A list page smaller than the drawing still shows all of it, so it can be confirmed: the
    // page bounds how many documents, not what is in one.
    let small = match ports
        .look_now(
            api::LookQuery::Documents {
                search: None,
                limit: NonZeroUsize::new(2).unwrap(),
            },
            budget(),
        )
        .unwrap()
    {
        api::LookReply::Documents(view) => view,
        _ => panic!("not a documents reply"),
    };
    let one = small
        .documents
        .iter()
        .find(|d| d.version == version)
        .unwrap();
    assert!(whole.findings.len() > 2);
    assert_eq!(one.findings.len(), whole.findings.len());
    assert_eq!(one.not_shown, 0);
    let drawing = match ports
        .look_now(
            api::LookQuery::DocumentDrawing {
                version: version.clone(),
            },
            budget(),
        )
        .unwrap()
    {
        api::LookReply::DocumentDrawing(view) => view,
        _ => panic!("a drawing answers a drawing"),
    };
    // Every item carries its tag (under its name), unless only the tag is known.
    let tag = |n: &api::DrawingNodeView| n.tag.clone().unwrap_or_else(|| n.name.clone());
    let tags: std::collections::BTreeSet<_> = drawing.nodes.iter().map(tag).collect();
    assert_eq!(
        tags,
        ["LT-12", "P-10", "T-10", "T-12", "V-11"]
            .map(String::from)
            .into()
    );
    let by_tag = |wanted: &str| drawing.nodes.iter().find(|n| tag(n) == wanted).unwrap();
    assert_eq!(by_tag("T-12").name, "Receiver tank");
    // A drawing that gives no name shows what the item is, in the dictionary's words, never a
    // bare tag.
    let t10 = by_tag("T-10");
    assert_eq!(t10.tag.as_deref(), Some("T-10"));
    assert_eq!(t10.name, "Tank");
    assert_eq!(by_tag("LT-12").name, "Instrument");
    // Four pipes and the instrument on its tank, each as the dictionary names the link.
    let links: Vec<_> = drawing.ties.iter().map(|t| t.link.as_str()).collect();
    assert_eq!(
        links.iter().filter(|l| **l == "feeds").count(),
        4,
        "{links:?}"
    );
    assert_eq!(
        links.iter().filter(|l| **l == "attached to").count(),
        1,
        "{links:?}"
    );
    // Every tie runs in square corners; every item has a cleared symbol (its own or the pack's
    // fallback); a tank is drawn as a tank.
    for tie in &drawing.ties {
        assert!(tie.points.len() >= 2);
        assert!(
            tie.points
                .windows(2)
                .all(|p| p[0][0] == p[1][0] || p[0][1] == p[1][1])
        );
    }
    assert!(drawing.nodes.iter().all(|n| {
        n.symbol
            .as_deref()
            .is_some_and(|s| s.starts_with("data:image/svg+xml;base64,"))
    }));
    let symbol = |wanted: &str| by_tag(wanted).symbol.clone();
    assert_eq!(symbol("T-10"), symbol("T-12"));
    assert_ne!(symbol("T-10"), symbol("P-10"));
    assert_eq!(t10.kind.as_deref(), Some("Tank"));
    assert_eq!(drawing.left_out, 0);
    // A version nobody kept is not found.
    assert_eq!(
        ports
            .look_now(
                api::LookQuery::DocumentDrawing {
                    version: "ab".repeat(32)
                },
                budget()
            )
            .err(),
        Some(api::Error::NotFound)
    );
    stop(ports);
}

#[test]
fn confirming_a_drawing_approves_its_pipes_as_the_confirmers_own_claims() {
    use api::Uploads as _;
    use base64::Engine as _;
    let dir = TempDir::new().unwrap();
    let config = stored_prefill(dir.path());
    crate::ask_setup::data_keys(&config);
    let ports = ports(&config);
    confirm_two_machines(&ports);
    let machines = ports.prepared().unwrap().machines.clone();
    let (a, b) = (&machines[0].node, &machines[1].node);
    let xml = format!(
        "<PlantModel><Equipment ID='a' TagName='{}'/><Equipment ID='b' TagName='{}'/><Connection ID='out' FromID='a' ToID='b'/><Connection ID='return' FromID='b' ToID='a'/></PlantModel>",
        a.label, b.label
    );
    let version = run(ports.upload(
        &person("engineer"),
        api::DocumentUpload {
            name: "example.dexpi.xml".into(),
            kind: Some("dexpi".into()),
            from: None,
            content: base64::engine::general_purpose::STANDARD.encode(xml.as_bytes()),
        },
    ))
    .unwrap()
    .version;
    let doc = shown(&ports, &version);
    // Confirmed through the screen's decision: the drawing's two connections are approved
    // with it, by the person who confirmed it; none waits on its own.
    ports
        .decide_document(&version, true, "engineer", doc.digest, 1234)
        .unwrap();
    assert_eq!(ports.confirmed_links().unwrap().len(), 2);
    assert_eq!(link_proposals(&ports).total, 0);
    let claims: Vec<String> = ports
        .hub_links()
        .unwrap()
        .into_iter()
        .map(|(_, value)| value)
        .collect();
    assert_eq!(claims, vec!["confirmed".to_owned(); 2]);
    // Confirming again approves nothing twice.
    assert_eq!(
        ports
            .approve_drawn_links(&version, "engineer", 1235)
            .unwrap(),
        0
    );
    assert_eq!(ports.confirmed_links().unwrap().len(), 2);
    stop(ports);
}

#[test]
fn filed_connections_wait_for_individual_relationship_decisions() {
    use api::Uploads as _;
    use base64::Engine as _;
    let dir = TempDir::new().unwrap();
    let config = stored_prefill(dir.path());
    crate::ask_setup::data_keys(&config);
    let ports = ports(&config);
    confirm_two_machines(&ports);
    let machines = ports.prepared().unwrap().machines.clone();
    let (a, b) = (&machines[0].node, &machines[1].node);
    let xml = format!(
        "<PlantModel><Equipment ID='a' TagName='{}'/><Equipment ID='b' TagName='{}'/><Connection ID='out' FromID='a' ToID='b'/><Connection ID='return' FromID='b' ToID='a'/></PlantModel>",
        a.label, b.label
    );
    let version = run(ports.upload(
        &person("engineer"),
        api::DocumentUpload {
            name: "example.dexpi.xml".into(),
            kind: Some("dexpi".into()),
            from: None,
            content: base64::engine::general_purpose::STANDARD.encode(xml.as_bytes()),
        },
    ))
    .unwrap()
    .version;
    let doc = shown(&ports, &version);
    assert_eq!(
        doc.proposed
            .iter()
            .filter(|k| k.starts_with("item-machine:"))
            .count(),
        2
    );
    assert!(link_proposals(&ports).items.is_empty());
    ports
        .documents
        .decide(
            &version,
            true,
            "engineer",
            doc.digest,
            1234,
            &ports.filing_targets(),
        )
        .unwrap();
    let mut waiting = link_proposals(&ports);
    for _ in 0..1200 {
        if waiting.total == 2 {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
        waiting = link_proposals(&ports);
    }
    assert_eq!(waiting.total, 2);
    assert!(ports.confirmed_links().unwrap().is_empty());
    for approve in [false, true] {
        let item = waiting
            .items
            .iter()
            .find(|item| {
                if approve {
                    item.from.id == a.id
                } else {
                    item.from.id == b.id
                }
            })
            .unwrap();
        assert!(item.why.contains(&version));
        assert!(item.why.contains(if approve {
            "Connection out"
        } else {
            "Connection return"
        }));
        assert_eq!(item.relation, "feeds");
        // A no says why: a reason a link takes, else it is refused before anything waits.
        let because = |reason: &str| api::Because {
            reason: reason.into(),
            note: Some("drawn twice on the sheet".into()),
        };
        let asked = |approve: bool, because: Option<api::Because>| {
            link_change(
                waiting.digest,
                api::RelationshipChange::DecideRelationship {
                    proposal: item.id.clone(),
                    approve,
                    because,
                },
            )
        };
        if !approve {
            for wrong in [
                asked(false, Some(because("because"))),
                // A reason that asks for the right value is not a plain no.
                asked(false, Some(because("wrong_kind"))),
                // A yes takes no reason.
                asked(true, Some(because("not_connected"))),
            ] {
                assert_eq!(
                    run(review(&ports, &person("engineer"), wrong)).err(),
                    Some(api::Error::InvalidRequest)
                );
            }
        }
        let change = asked(approve, (!approve).then(|| because("not_connected")));
        run(async {
            let digest = review(&ports, &person("engineer"), change).await.unwrap();
            apply(&ports, &person("engineer"), digest).await.unwrap();
        });
        waiting = link_proposals(&ports);
    }
    assert_eq!(waiting.total, 0);
    assert_eq!(ports.confirmed_links().unwrap().len(), 1);
    // The no is sealed as the engineer's own claim, beside the yes.
    let claims: Vec<String> = ports
        .hub_links()
        .unwrap()
        .into_iter()
        .map(|(_, value)| value)
        .collect();
    assert!(claims.iter().any(|v| v == "refused"), "{claims:?}");
    assert!(claims.iter().any(|v| v == "confirmed"), "{claims:?}");
    assert_eq!(relationships_of(&ports, &a.id).links_out[0].node.id, b.id);
    stop(ports);
    let reopened = self::ports(&config);
    shown(&reopened, &version);
    assert_eq!(link_proposals(&reopened).total, 0);
}

#[test]
fn a_tie_proposes_the_link_its_own_word_names_and_an_unknown_word_proposes_nothing() {
    use api::Uploads as _;
    use base64::Engine as _;
    let dir = TempDir::new().unwrap();
    let config = stored_prefill(dir.path());
    crate::ask_setup::data_keys(&config);
    let ports = ports(&config);
    confirm_two_machines(&ports);
    let machines = ports.prepared().unwrap().machines.clone();
    let (a, b) = (&machines[0].node, &machines[1].node);
    // Two associations in the exchange schema's own words: one the dictionary's sources name
    // as a link kind, one that says only that two items have to do with each other.
    let xml = format!(
        "<PlantModel><Equipment ID='a' TagName='{}'><Association Type='is upstream of' ItemID='b'/></Equipment>\
         <Equipment ID='b' TagName='{}'><Association Type='is associated with' ItemID='a'/></Equipment></PlantModel>",
        a.label, b.label
    );
    let version = run(ports.upload(
        &person("engineer"),
        api::DocumentUpload {
            name: "ties.dexpi.xml".into(),
            kind: Some("dexpi".into()),
            from: None,
            content: base64::engine::general_purpose::STANDARD.encode(xml.as_bytes()),
        },
    ))
    .unwrap()
    .version;
    let doc = shown(&ports, &version);
    // Both are kept as written; the screen is told what each means, by number, or nothing.
    let view = documents(&ports, None);
    let tie = |word: &str| {
        view.documents
            .iter()
            .flat_map(|d| &d.findings)
            .find(|f| f.relation.as_deref() == Some(word))
            .unwrap_or_else(|| panic!("no tie written {word:?}"))
            .clone()
    };
    let feeds = ports
        .prepared()
        .unwrap()
        .dictionary
        .as_ref()
        .and_then(|d| {
            d.concept_ids.id(
                kyubi_context::dictionary_pack::ConceptGroup::LinkKind,
                "feeds",
            )
        })
        .unwrap();
    let upstream = tie("is upstream of");
    assert_eq!(
        upstream.meaning.map(|m| (m.id, m.label)),
        Some((feeds.get(), "feeds".to_owned()))
    );
    assert_eq!(tie("is associated with").meaning, None);
    ports
        .documents
        .decide(
            &version,
            true,
            "engineer",
            doc.digest,
            1234,
            &ports.filing_targets(),
        )
        .unwrap();
    let mut waiting = link_proposals(&ports);
    for _ in 0..1200 {
        if waiting.total > 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
        waiting = link_proposals(&ports);
    }
    // One proposal, for the word the dictionary names; the other word proposes no link.
    assert_eq!(waiting.total, 1);
    let item = &waiting.items[0];
    assert_eq!(item.relation, "feeds");
    assert_eq!((&item.from.id, &item.to.id), (&a.id, &b.id));
    assert!(item.why.contains("Association b"), "{}", item.why);
    stop(ports);
}

#[test]
fn a_proposed_relation_waits_for_a_person_and_once_approved_is_in_the_graph_and_the_context() {
    let dir = TempDir::new().unwrap();
    let config = stored_prefill(dir.path());
    let ports = ports(&config);
    confirm_two_machines(&ports);
    let machines = ports.prepared().unwrap().machines.clone();
    assert!(machines.len() >= 2, "two machines confirmed");
    let (a, b) = (machines[0].node.clone(), machines[1].node.clone());
    // Ask's draft from a sentence, with the packs' words, either way round.
    let draft = ports
        .link_draft(&format!("{} feeds {}", a.label, b.label))
        .unwrap();
    assert_eq!(
        (
            draft.from.id.clone(),
            draft.relation.as_str(),
            draft.to.id.clone()
        ),
        (a.id.clone(), "feeds", b.id.clone())
    );
    let back = ports
        .link_draft(&format!("The {} is fed by {}.", b.label, a.label))
        .unwrap();
    assert_eq!((back.from.id, back.to.id), (a.id.clone(), b.id.clone()));
    assert_eq!(
        ports
            .link_draft(&format!("{} pours into {}", a.label, b.label))
            .err(),
        Some(api::Error::InvalidRequest),
        "words the packs do not declare draft nothing"
    );
    let start = link_proposals(&ports);
    assert_eq!(start.total, 0);
    let propose = |relation: &str| api::RelationshipChange::ProposeRelationship {
        from: a.id.clone(),
        relation: relation.to_owned(),
        to: b.id.clone(),
        why: "the drawing shows the line".to_owned(),
    };
    run(async {
        // A relation the packs do not declare is refused at review.
        assert_eq!(
            review(
                &ports,
                &person("operator"),
                link_change(start.digest, propose("pours into"))
            )
            .await
            .err(),
            Some(api::Error::InvalidRequest)
        );
        let reviewed = review(
            &ports,
            &person("operator"),
            link_change(start.digest, propose("feeds")),
        )
        .await
        .unwrap();
        assert_eq!(
            apply(&ports, &person("operator"), reviewed).await.unwrap(),
            api::Progress::Complete { result: None }
        );
    });
    // It waits: a decision for a person; nothing is confirmed yet.
    let waiting = link_proposals(&ports);
    assert_eq!(waiting.total, 1);
    let proposal = waiting.items[0].clone();
    assert_eq!(
        (proposal.word.as_str(), proposal.by.as_str()),
        ("feeds", "operator")
    );
    assert_eq!(relationships_of(&ports, &a.id).proposed.len(), 1);
    assert!(relationships_of(&ports, &a.id).links_out.is_empty());
    run(async {
        // The same again is refused while it waits; a change on an older list too.
        assert_eq!(
            review(
                &ports,
                &person("operator"),
                link_change(waiting.digest, propose("feeds"))
            )
            .await
            .err(),
            Some(api::Error::Conflict)
        );
        assert_eq!(
            review(
                &ports,
                &person("engineer"),
                link_change(
                    start.digest,
                    api::RelationshipChange::DecideRelationship {
                        proposal: proposal.id.clone(),
                        approve: true,
                        because: None,
                    },
                ),
            )
            .await
            .err(),
            Some(api::Error::Conflict)
        );
        let reviewed = review(
            &ports,
            &person("engineer"),
            link_change(
                waiting.digest,
                api::RelationshipChange::DecideRelationship {
                    proposal: proposal.id.clone(),
                    approve: true,
                    because: None,
                },
            ),
        )
        .await
        .unwrap();
        assert_eq!(
            apply(&ports, &person("engineer"), reviewed).await.unwrap(),
            api::Progress::Complete { result: None }
        );
    });
    assert_eq!(link_proposals(&ports).total, 0);
    // The graph: a feeds b, b is fed by a, in the packs' words.
    let out = relationships_of(&ports, &a.id).links_out;
    assert_eq!(
        (out.len(), out[0].word.as_str(), out[0].node.id.clone()),
        (1, "feeds", b.id.clone())
    );
    let into = relationships_of(&ports, &b.id).links_in;
    assert_eq!(
        (into.len(), into[0].word.as_str(), into[0].node.id.clone()),
        (1, "fed by", a.id.clone())
    );
    // Sealed in the context hub as a person's confirmation, with who and why.
    let links = ports.confirmed_links().unwrap();
    assert_eq!(links.len(), 1);
    let held = ports.hub_links().unwrap();
    assert_eq!(held.len(), 1);
    // The context the collector seals holds it: a row of the pack's flow shape.
    // (The fixture's rows keep the pre-fill's guess marks; read as certain here, since what is
    // checked is the relation, not how the places were confirmed.)
    let p = ports.prepared().unwrap();
    let mut rows = p.rows.clone();
    for row in &mut rows {
        row.guessed.clear();
    }
    let context = kyubi_context::context_mapping::snapshot_with_links(
        &p.context,
        &p.configured,
        &rows,
        &links,
        "v".into(),
        1,
    )
    .unwrap();
    assert_eq!(
        context.things.iter().filter(|t| t.entity == "flow").count(),
        1
    );
    // Removing it goes the same way: proposed, waiting for a person, then approved.
    let remove = |from: &api::Name, to: &api::Name| api::RelationshipChange::RemoveRelationship {
        from: from.clone(),
        relation: "feeds".to_owned(),
        to: to.clone(),
        why: "the line was cut at the last shutdown".to_owned(),
    };
    let before = link_proposals(&ports);
    run(async {
        // Only a confirmed relation can be removed.
        assert_eq!(
            review(
                &ports,
                &person("operator"),
                link_change(before.digest, remove(&b.id, &a.id))
            )
            .await
            .err(),
            Some(api::Error::NotFound)
        );
        let reviewed = review(
            &ports,
            &person("operator"),
            link_change(before.digest, remove(&a.id, &b.id)),
        )
        .await
        .unwrap();
        assert_eq!(
            apply(&ports, &person("operator"), reviewed).await.unwrap(),
            api::Progress::Complete { result: None }
        );
    });
    let waiting = link_proposals(&ports);
    assert_eq!((waiting.total, waiting.items[0].remove), (1, true));
    // While it waits the relation stands.
    assert_eq!(relationships_of(&ports, &a.id).links_out.len(), 1);
    run(async {
        let reviewed = review(
            &ports,
            &person("engineer"),
            link_change(
                waiting.digest,
                api::RelationshipChange::DecideRelationship {
                    proposal: waiting.items[0].id.clone(),
                    approve: true,
                    because: None,
                },
            ),
        )
        .await
        .unwrap();
        assert_eq!(
            apply(&ports, &person("engineer"), reviewed).await.unwrap(),
            api::Progress::Complete { result: None }
        );
    });
    // Gone from the graph both ways and from the confirmed set; the hub keeps who removed it.
    assert!(relationships_of(&ports, &a.id).links_out.is_empty());
    assert!(relationships_of(&ports, &b.id).links_in.is_empty());
    assert!(ports.confirmed_links().unwrap().is_empty());
    assert_eq!(ports.hub_links().unwrap()[0].1, "removed");
    let gone = kyubi_context::context_mapping::snapshot_with_links(
        &p.context,
        &p.configured,
        &rows,
        &ports.confirmed_links().unwrap(),
        "v".into(),
        1,
    )
    .unwrap();
    assert_eq!(gone.things.iter().filter(|t| t.entity == "flow").count(), 0);
    // And it can be proposed again.
    run(async {
        assert!(
            review(
                &ports,
                &person("operator"),
                link_change(link_proposals(&ports).digest, propose("feeds"))
            )
            .await
            .is_ok()
        );
    });
}

/// A source set up and running whose points were never offered to name: its points enter the
/// naming queue (unsure rows), the syntax engine reads their pattern, and nothing is added twice.
#[test]
fn every_configured_point_without_a_row_is_offered_to_name() {
    let dir = TempDir::new().unwrap();
    let config = config_in(dir.path());
    let ports = ports(&config);
    assert_eq!(unsure(&ports).total, 0);
    let added = ports.name_candidates("setup").unwrap() as u64;
    let offered = unsure(&ports).total;
    assert_eq!(added, offered);
    let channels = kyubi_collector::workspace::load(&config).unwrap();
    let configured = kyubi_base::mapping_import::configured_channels(&channels, true).unwrap();
    assert_eq!(offered, configured.len() as u64);
    assert_eq!(ports.name_candidates("setup").unwrap(), 0, "added twice");
    let pattern = tag_pattern(&ports, None, api::TagShow::All);
    assert!(pattern.total > 0, "{pattern:?}");
}

fn register_map(ports: &Ports) -> api::RegisterMapView {
    match ports
        .look_now(
            api::LookQuery::RegisterMap {
                limit: NonZeroUsize::new(50).unwrap(),
            },
            budget(),
        )
        .unwrap()
    {
        api::LookReply::RegisterMap(view) => view,
        _ => panic!("not a register map reply"),
    }
}

/// A register list in the documents folder proposes its rows; a person confirms one, changes
/// one, declines one, and keeps the confirmed ones as a pack; all of it sealed and rebuilt.
#[test]
fn register_proposals_are_confirmed_changed_and_kept_as_a_pack() {
    let dir = tempfile::tempdir().unwrap();
    let config = config_in(dir.path());
    let keys = kyubi_collector::at_rest::keys(&config);
    kyubi_security::keys::KeyProvider::issue_recovery(&keys).unwrap();
    kyubi_security::keyring::KeyRing::open_or_create(
        &kyubi_collector::at_rest::ring_file(&config),
        &keys,
        NonZeroUsize::new(1 << 20).unwrap(),
        AT,
    )
    .unwrap();
    let folder = dir.path().join("documents/registers");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("EXAMPLE-EM3.csv"),
        "Register,Description,Data type,Unit,Word order\n30001,Voltage L1-N,FLOAT32,V,ABCD\n30007,Current L1,FLOAT32,A,CDAB\n40001,Spare,UINT16,,\n",
    )
    .unwrap();
    // A meter at unit 1 already read: its voltage register is sealed in the raw log.
    run(seal(
        &config,
        vec![Record::RawPayload(RawReading {
            channel: SourceChannel {
                device: DeviceId::new("EXAMPLE-meter").unwrap(),
                adapter: "modbus".into(),
                address: ChannelAddress::new("1/input/0/float32/ABCD").unwrap(),
                encoding: PayloadEncoding::F32Be,
            },
            payload: 230.5f32.to_be_bytes().to_vec().into(),
            run: RunId::new(1),
            t_wall: TimestampMs::new(AT),
            t_mono: MonoNs::new(1),
            t_origin: None,
            source_id: None,
            source_quality: Some(SourceQuality {
                class: QualityClass::Good,
                native: None,
            }),
            late: None,
        })],
    ));
    let ports = ports(&config);
    let mut view = register_map(&ports);
    for _ in 0..600 {
        if view.proposals.len() == 3 && view.proposals.iter().any(|p| p.reading.is_some()) {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
        view = register_map(&ports);
    }
    assert_eq!(view.proposals.len(), 3, "{view:?}");
    assert!(
        view.proposals
            .iter()
            .all(|p| p.state == "proposed" && p.document == "EXAMPLE-EM3.csv")
    );
    // The latest value comes from the readings read side, by the point it names.
    let voltage = view
        .proposals
        .iter()
        .find(|p| p.name == "Voltage L1-N")
        .unwrap();
    let reading = voltage.reading.as_ref().unwrap();
    assert_eq!(
        (
            reading.source.as_str(),
            reading.address.as_str(),
            reading.value.as_deref(),
            reading.unit.as_deref()
        ),
        (
            "EXAMPLE-meter",
            "1/input/0/float32/ABCD",
            Some("230.5"),
            Some("V")
        )
    );
    assert!(reading.quality.is_some() && reading.at_ms.is_some());
    assert!(
        view.proposals
            .iter()
            .find(|p| p.name == "Current L1")
            .unwrap()
            .reading
            .is_none(),
        "nothing reads it"
    );
    let id = |name: &str| {
        view.proposals
            .iter()
            .find(|p| p.name == name)
            .unwrap()
            .id
            .clone()
    };
    let who = person("engineer");
    let change = |id: String, register: Option<api::RegisterEdit>| api::ContextChange {
        resource: api::ContextResource::Model,
        candidate: api::Artifact {
            id: api::Name::new(id).unwrap(),
            digest: api::Digest(kyubi_core::Hash32::from_bytes([0; 32])),
        },
        edit: None,
        relationship: None,
        language: None,
        register,
    };
    run(async {
        // A pack before anything is confirmed is refused.
        assert_eq!(
            review(
                &ports,
                &who,
                change("registers.keep-pack.EXAMPLE-EM3".into(), None)
            )
            .await,
            Err(api::Error::InvalidRequest)
        );
        for c in [
            change(format!("registers.confirm.{}", id("Voltage L1-N")), None),
            change(
                format!("registers.change.{}", id("Current L1")),
                Some(api::RegisterEdit {
                    name: "Current L1".into(),
                    point: "input/6/float32/ABCD unit A".into(),
                }),
            ),
            change(format!("registers.decline.{}", id("Spare")), None),
            change("registers.keep-pack.EXAMPLE-EM3".into(), None),
        ] {
            let reviewed = review(&ports, &who, c).await.unwrap();
            assert!(matches!(
                apply(&ports, &who, reviewed).await,
                Ok(api::Progress::Complete { .. })
            ));
        }
        // A change without its point, or to an address nothing can read, is refused.
        assert_eq!(
            review(
                &ports,
                &who,
                change(format!("registers.change.{}", id("Spare")), None)
            )
            .await,
            Err(api::Error::InvalidRequest)
        );
        assert_eq!(
            review(
                &ports,
                &who,
                change(
                    format!("registers.change.{}", id("Spare")),
                    Some(api::RegisterEdit {
                        name: "Spare".into(),
                        point: "holding/70000/uint16".into()
                    })
                )
            )
            .await,
            Err(api::Error::InvalidRequest)
        );
    });
    let check = |view: api::RegisterMapView| {
        let state = |name: &str| {
            view.proposals
                .iter()
                .find(|p| p.name == name)
                .map(|p| (p.state.clone(), p.point.clone()))
                .unwrap()
        };
        assert_eq!(
            state("Voltage L1-N"),
            ("confirmed".into(), "input/0/float32/ABCD unit V".into())
        );
        assert_eq!(
            state("Current L1"),
            ("changed".into(), "input/6/float32/ABCD unit A".into())
        );
        assert_eq!(state("Spare").0, "declined");
        assert_eq!(view.packs, ["EXAMPLE-EM3"]);
    };
    check(register_map(&ports));
    stop(ports);
    // A restart rebuilds it from the documents log.
    let ports = self::ports(&config);
    let mut view = register_map(&ports);
    for _ in 0..600 {
        if !view.packs.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
        view = register_map(&ports);
    }
    check(view);
}

#[test]
fn language_review_page_matches_the_shared_contract() {
    let dir = TempDir::new().unwrap();
    let ports = ports(&stored_prefill(dir.path()));
    let contract: serde_json::Value =
        serde_json::from_str(include_str!("../../../web/src/api/contract.json")).unwrap();
    let query: api::LookQuery =
        serde_json::from_value(contract["language_terms_query"].clone()).unwrap();
    let api::LookReply::LanguageTerms(page) = ports.look_now(query, budget()).unwrap() else {
        panic!("expected language review page")
    };
    let sample: api::LanguageTermsPage =
        serde_json::from_value(contract["language_terms"].clone()).unwrap();
    assert_eq!(page.items, sample.items);
    assert_eq!(page.next, sample.next);
    let row = &page.items[0];
    let mut change = api::ContextChange {
        resource: api::ContextResource::Model,
        candidate: api::Artifact {
            id: api::Name::new("languages").unwrap(),
            digest: page.revision,
        },
        language: Some(api::LanguageDecision::LanguageAccept {
            language: "de".into(),
            row: api::ReviewedLanguageCandidate {
                id: row.id,
                digest: row.candidate_digests[0],
            },
        }),
        edit: None,
        relationship: None,
        register: None,
    };
    let caller = person("translator");
    assert!(matches!(
        ports.review_now(&caller, change.clone()),
        Ok(api::ReviewResult::Ready(_))
    ));
    change.candidate.digest = sample.revision;
    assert!(matches!(
        ports.review_now(&caller, change),
        Err(api::Error::Conflict)
    ));
}

#[test]
fn language_term_returns_the_exact_candidate_and_its_evidence() {
    let dir = TempDir::new().unwrap();
    let ports = ports(&stored_prefill(dir.path()));
    let expected: api::LanguageTermView =
        serde_json::from_str(include_str!("../../../testdata/language-term.json")).unwrap();
    for (tag, wording) in [
        (expected.language.as_str(), expected.wording.as_ref()),
        ("de-DE", None),
    ] {
        let query = api::LookQuery::LanguageTerm {
            language: tag.into(),
            id: expected.id,
        };
        let api::LookReply::LanguageTerm(reply) = ports.look_now(query, budget()).unwrap() else {
            panic!("expected language term")
        };
        assert_eq!(reply.language, tag);
        assert_eq!(reply.id, expected.id);
        assert_eq!(reply.wording.as_ref(), wording);
    }
}

/// Site › Tags on Sparkplug-style names (EXAMPLE values) with the naming and dictionary
/// packs: each position comes preselected at the level Kyubi proposes, with its
/// reason and confidence, and the measure position's values carry the dictionary's measure
/// and unit.
#[test]
fn site_tags_preselects_each_position_and_reads_the_measures() {
    let dir = TempDir::new().unwrap();
    // The fixture selects the naming and dictionary packs.
    let config = stored_prefill(dir.path());
    let schema = kyubi_collector::workspace::load(&config)
        .unwrap()
        .context
        .mapping_schema()
        .unwrap();
    let mut rows = kyubi_mapping_csv::read_mapping_with(&schema, &mapping_bytes(&config)).unwrap();
    let signals = [
        "PV",
        "busVoltage",
        "frequency",
        "actuDayRunTime",
        "pHValue",
        "PV",
    ];
    let machines = ["DEV1", "DEV2", "MAA2"];
    for (i, row) in rows.iter_mut().enumerate() {
        row.tag_name = format!(
            "Group/Site/PLC1/AREA3/{}/{}",
            machines[i % machines.len()],
            signals[i / machines.len() % signals.len()]
        );
        row.uom = String::new();
    }
    let file = dir.path().join("sparkplug.csv");
    let metadata = kyubi_context::mapping_revision::ExportMetadata {
        base_digest: kyubi_collector::mapping_commit::head_digest(&kyubi_collector::state::store(
            &config,
        ))
        .unwrap(),
        captured_at: "2025-11-17T00:00:00Z".into(),
    };
    std::fs::write(
        &file,
        kyubi_mapping_csv::write_mapping_with_metadata(&schema, &rows, Some(&metadata)).unwrap(),
    )
    .unwrap();
    import(&config, &file, "setup");
    let ports = ports(&config);
    let view = tag_pattern(&ports, None, api::TagShow::All);
    assert!(!view.levels.is_empty());
    let roles: Vec<&str> = view.positions.iter().map(|p| p.role.as_str()).collect();
    // A complete chain of the schema's levels, right-aligned (the first part is the site-wide
    // enterprise's one value).
    assert_eq!(roles, ["", "site", "area", "unit", "equipment", "signal"]);
    let chosen: Vec<&str> = view
        .pattern
        .positions
        .iter()
        .map(|p| p.role.as_str())
        .collect();
    assert_eq!(chosen, roles, "the proposal is preselected in the pattern");
    for position in &view.positions {
        let proposal = position.proposal.as_ref().unwrap();
        assert!(!proposal.reason.is_empty() && !proposal.confidence.is_empty());
    }
    let measure = |value: &str| {
        view.positions[5]
            .values
            .iter()
            .find(|v| v.value == value)
            .and_then(|v| v.measure.clone())
            .map(|m| (m.measure, m.unit))
    };
    assert_eq!(measure("frequency"), Some(("frequency".into(), None)));
    assert_eq!(measure("busVoltage"), Some(("voltage".into(), None)));
    assert_eq!(measure("pHValue"), Some(("ph".into(), Some("pH".into()))));
    assert_eq!(
        measure("actuDayRunTime").map(|m| m.0),
        Some("duration".into())
    );
    assert_eq!(measure("PV").map(|m| m.0), Some("reading".into()));
    assert!(view.positions[4].values.iter().all(|v| v.measure.is_none()));
}

/// The cloud walk's shape (EXAMPLE values): Sparkplug metrics named by their metric path, one
/// of them shorter. The proposed pattern, confirmed as it stands, places every tag that fits.
#[test]
fn site_tags_places_metric_paths_as_proposed() {
    let dir = TempDir::new().unwrap();
    // ISA-95 as the cloud walk chose it.
    let config = stored_prefill_with(dir.path(), config_with(dir.path(), &["isa95"]));
    let context = kyubi_collector::workspace::load(&config).unwrap().context;
    let schema = context.mapping_schema().unwrap();
    let mut rows = kyubi_mapping_csv::read_mapping_with(&schema, &mapping_bytes(&config)).unwrap();
    // As set-up leaves them: only the site's defaults, nothing guessed, one area per machine.
    let metrics = ["PV", "busVoltage", "frequency"];
    for (i, row) in rows.iter_mut().enumerate() {
        row.tag_name = if i == 0 {
            "AREA5/pHValue".into()
        } else {
            let machine = i / 3;
            let area = if machine % 2 == 0 { 3 } else { 5 };
            format!("AREA{area}/DEV{machine}/{}", metrics[i % 3])
        };
        for column in schema.edit_fields() {
            row.set_cell(column, String::new());
        }
        for (field, value) in context.defaults() {
            row.set_cell(field, value.clone());
        }
        row.guessed.clear();
    }
    let file = dir.path().join("metrics.csv");
    let metadata = kyubi_context::mapping_revision::ExportMetadata {
        base_digest: kyubi_collector::mapping_commit::head_digest(&kyubi_collector::state::store(
            &config,
        ))
        .unwrap(),
        captured_at: "2025-11-17T00:00:00Z".into(),
    };
    std::fs::write(
        &file,
        kyubi_mapping_csv::write_mapping_with_metadata(&schema, &rows, Some(&metadata)).unwrap(),
    )
    .unwrap();
    import(&config, &file, "setup");
    let ports = ports(&config);
    let first = tag_pattern(&ports, None, api::TagShow::Fit);
    let roles: Vec<&str> = first
        .pattern
        .positions
        .iter()
        .map(|p| p.role.as_str())
        .collect();
    assert_eq!(roles, ["area", "equipment", "signal"]);
    let pattern = first.pattern.clone();
    let view = tag_pattern(&ports, Some(pattern.clone()), api::TagShow::Fit);
    assert_eq!(view.fit, rows.len() as u64 - 1);
    let evidence = view
        .evidence
        .iter()
        .find(|e| !e.needs_shift)
        .map(|e| e.id.clone())
        .unwrap_or_default();
    let place = api::MappingEdit::Place {
        fix_past_from: None,
        pattern,
        tags: vec![],
        count: view.fit,
        digest: view.fit_digest,
        cells: Default::default(),
        evidence,
    };
    let tester = person("tester");
    run(async {
        let reviewed = review(&ports, &tester, change(view.view, place))
            .await
            .unwrap();
        assert_eq!(
            apply(&ports, &tester, reviewed).await.unwrap(),
            api::Progress::Complete { result: None }
        );
    });
    let after = tag_pattern(&ports, None, api::TagShow::Placed);
    assert_eq!(after.placed, rows.len() as u64 - 1);
}

/// Audit N10: the screens' prepared mapping is rebuilt when what it is built from changes, not
/// only when the mapping's bytes do. A schema chosen in a signed set-up (a settings revision,
/// the mapping unchanged) shows its levels at the next look, with no restart.
#[test]
fn a_schema_change_reaches_the_next_tags_look_without_a_restart() {
    let dir = TempDir::new().unwrap();
    let config = dir.path().join("channels.toml");
    std::fs::write(
        &config,
        crate::context_fixture::with_schema(
            &format!(
                "[edge]\nid='edge-test'\nstate_dir={:?}\nlog_dir={:?}\n",
                dir.path().join("state").display().to_string(),
                dir.path().join("log").display().to_string()
            ),
            &["isa95"],
            &[("enterprise", "gis"), ("site", "pbg")],
        ),
    )
    .unwrap();
    let file = dir.path().join("first.csv");
    kyubi_base::commands::mapping_export::run(
        &kyubi_base::role::RolePorts::default(),
        &config,
        &MappingExportArgs {
            device: None,
            demo_plant: true,
            edge: None,
            format: Some(MappingFormat::Csv),
            out: Some(file.clone()),
            keep: None,
        },
        |_, _| panic!("the demo export starts no package"),
    )
    .unwrap();
    import(&config, &file, "setup");
    let schema = kyubi_collector::workspace::load(&config)
        .unwrap()
        .context
        .mapping_schema()
        .unwrap();
    let mut rows = kyubi_mapping_csv::read_mapping_with(&schema, &mapping_bytes(&config)).unwrap();
    for (i, row) in rows.iter_mut().enumerate() {
        row.tag_name = format!("PK{}-P{}-SPD", 1 + i % 2, 100 + i);
    }
    let renamed = dir.path().join("renamed.csv");
    let metadata = kyubi_context::mapping_revision::ExportMetadata {
        base_digest: kyubi_collector::mapping_commit::head_digest(&kyubi_collector::state::store(
            &config,
        ))
        .unwrap(),
        captured_at: "2025-11-17T00:00:00Z".into(),
    };
    std::fs::write(
        &renamed,
        kyubi_mapping_csv::write_mapping_with_metadata(&schema, &rows, Some(&metadata)).unwrap(),
    )
    .unwrap();
    import(&config, &renamed, "setup");
    let ports = ports(&config);
    let levels = |view: &api::TagPatternView| -> Vec<String> {
        view.levels.iter().map(|l| l.column.clone()).collect()
    };
    let before = levels(&tag_pattern(&ports, None, api::TagShow::All));
    let before_revision = ports.prepared().unwrap().view;
    let mapping = mapping_bytes(&config);
    ports
        .apply_schema(
            &api::SetupDraft {
                schema: Some("isa88".into()),
                ..Default::default()
            },
            "alice",
        )
        .unwrap();
    assert_eq!(
        mapping_bytes(&config),
        mapping,
        "the mapping itself is unchanged"
    );
    let after = levels(&tag_pattern(&ports, None, api::TagShow::All));
    assert_ne!(after, before, "the new schema's levels, without a restart");
    assert_ne!(
        before_revision,
        ports.prepared().unwrap().view,
        "a review made under the previous schema must have a different revision"
    );
    // The new schema's place levels, in its order.
    let schema = kyubi_collector::workspace::load(&config)
        .unwrap()
        .context
        .mapping_schema()
        .unwrap();
    let expected: Vec<String> = schema
        .path_fields()
        .iter()
        .filter(|f| schema.edit_fields().contains(f))
        .cloned()
        .collect();
    assert_eq!(after, expected);
}

/// A fresh site set up with `pack` (and the site's own `site_levels`), its demo points named
/// `name(i)`: Site › Tags proposes a pattern, nothing required is missing, Place all succeeds
/// and Model shows the machines. `company` is a pack the site uploaded first.
fn place_all_with(
    pack: &str,
    company: Option<&str>,
    site_levels: &[(&str, &str)],
    still_needed: Option<&[&str]>,
    name: impl Fn(usize) -> String,
) {
    let dir = TempDir::new().unwrap();
    let config = dir.path().join("channels.toml");
    std::fs::write(
        &config,
        format!(
            "[edge]\nid='edge-test'\nstate_dir={:?}\nlog_dir={:?}\n",
            dir.path().join("state").display().to_string(),
            dir.path().join("log").display().to_string()
        ),
    )
    .unwrap();
    if let Some(text) = company {
        let folder = kyubi_collector::state::schema_packs_dir(&config);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(format!("{pack}.toml")), text).unwrap();
    }
    ports(&config)
        .apply_schema(
            &api::SetupDraft {
                schema: Some(pack.into()),
                site_name: Some("Example Plant".into()),
                site_levels: site_levels
                    .iter()
                    .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                    .collect(),
                ..Default::default()
            },
            "alice",
        )
        .unwrap();
    let file = dir.path().join("first.csv");
    kyubi_base::commands::mapping_export::run(
        &kyubi_base::role::RolePorts::default(),
        &config,
        &MappingExportArgs {
            device: None,
            demo_plant: true,
            edge: None,
            format: Some(MappingFormat::Csv),
            out: Some(file.clone()),
            keep: None,
        },
        |_, _| panic!("the demo export starts no package"),
    )
    .unwrap();
    import(&config, &file, "setup");
    let schema = kyubi_collector::workspace::load(&config)
        .unwrap()
        .context
        .mapping_schema()
        .unwrap();
    let defaults = kyubi_collector::workspace::load(&config)
        .unwrap()
        .context
        .defaults()
        .clone();
    let mut rows = kyubi_mapping_csv::read_mapping_with(&schema, &mapping_bytes(&config)).unwrap();
    // As set-up leaves them: the site's values, nothing guessed yet.
    for (i, row) in rows.iter_mut().enumerate() {
        row.tag_name = name(i);
        for column in schema.edit_fields() {
            row.set_cell(column, String::new());
        }
        for (field, value) in &defaults {
            if schema.column(field, None).is_some() {
                row.set_cell(field, value.clone());
            }
        }
        row.guessed.clear();
    }
    let renamed = dir.path().join("renamed.csv");
    let metadata = kyubi_context::mapping_revision::ExportMetadata {
        base_digest: kyubi_collector::mapping_commit::head_digest(&kyubi_collector::state::store(
            &config,
        ))
        .unwrap(),
        captured_at: "2025-11-17T00:00:00Z".into(),
    };
    std::fs::write(
        &renamed,
        kyubi_mapping_csv::write_mapping_with_metadata(&schema, &rows, Some(&metadata)).unwrap(),
    )
    .unwrap();
    import(&config, &renamed, "setup");
    let ports = ports(&config);
    let view = tag_pattern(&ports, None, api::TagShow::Fit);
    let roles: Vec<&str> = view
        .pattern
        .positions
        .iter()
        .map(|p| p.role.as_str())
        .collect();
    let missing: Vec<String> = view.missing.iter().map(|l| l.header.clone()).collect();
    if let Some(expected) = still_needed {
        // Not given in set-up: said before placing, by the pack's own word for it.
        assert_eq!(missing, expected, "{pack}");
        return;
    }
    assert!(
        missing.is_empty(),
        "{pack}: missing {missing:?} with {roles:?}"
    );
    assert!(view.fit > 0, "{pack}: nothing fits {roles:?}");
    let place = api::MappingEdit::Place {
        fix_past_from: None,
        pattern: view.pattern.clone(),
        tags: vec![],
        count: view.fit,
        digest: view.fit_digest,
        cells: Default::default(),
        evidence: String::new(),
    };
    let tester = person("tester");
    run(async {
        let reviewed = review(&ports, &tester, change(view.view, place))
            .await
            .unwrap_or_else(|e| panic!("{pack}: Place all refused ({e:?}) with {roles:?}"));
        assert_eq!(
            apply(&ports, &tester, reviewed).await.unwrap(),
            api::Progress::Complete { result: None }
        );
    });
    let api::LookReply::Machines(inventory) = ports
        .look_now(
            api::LookQuery::Machines {
                after: None,
                limit: NonZeroUsize::new(100).unwrap(),
            },
            budget(),
        )
        .unwrap()
    else {
        panic!("machine inventory expected")
    };
    assert!(inventory.total > 0, "{pack}: no machines after placing");
}

/// The placing gate (milestone 1): from set-up to machines on ISA-95, ISA-88 and a company's own
/// EXAMPLE pack, the required levels coming only from each pack's data (the site's own level
/// asked in set-up, the others proposed from the names).
#[test]
fn place_all_reaches_machines_on_every_pack() {
    let metrics = ["PV", "busVoltage", "frequency"];
    // ISA-95: the site from its name, area and machine from the names (process unit optional).
    place_all_with(
        "isa95",
        None,
        &[("enterprise", "Example Group")],
        None,
        |i| format!("AREA{}/DEV{}/{}", 3 + i / 9 % 2, i / 3, metrics[i % 3]),
    );
    // ISA-95 with every level in the names: Group/SiteA/PLC1/AREA3/DEV1/PV.
    place_all_with("isa95", None, &[], None, |i| {
        format!(
            "Group/SiteA/PLC{}/AREA{}/DEV{}/{}",
            1 + i / 9 % 2,
            3 + i / 9 % 2,
            i / 3,
            metrics[i % 3]
        )
    });
    // ISA-88: unit, equipment and signal, every one required.
    place_all_with("isa88", None, &[], None, |i| {
        format!("U{}/DEV{}/{}", 200 + i / 9 % 2, i / 3, metrics[i % 3])
    });
    // A company's own pack: its plant is named once for the site, lines and machines per tag.
    let company = r#"
id = "example-lines"
extends = ["isa95"]
topic_template = "{plant}/{line}/{machine}/{point}"
owner_level = "machine"
member_template = "{point}"

[[levels]]
id = "plant"
label = "Plant"

[[levels]]
id = "line"
field = "area"

[[levels]]
id = "machine"
field = "equipment"

[[levels]]
id = "point"
field = "signal"
"#;
    let lines = |i: usize| format!("LINE{}/M{}/{}", 1 + i / 9 % 2, i / 3, metrics[i % 3]);
    place_all_with(
        "example-lines",
        Some(company),
        &[("plant", "Example Works")],
        None,
        lines,
    );
    // Its plant not given: Tags says so before anything is placed.
    place_all_with("example-lines", Some(company), &[], Some(&["Plant"]), lines);
}

/// A name its schema's own check refuses is not offered (the cloud walk's AREA5/pHValue, which
/// names no machine): it is unknown because it is incomplete, and says what is missing with the
/// schema's own word for it.
#[test]
fn a_name_its_check_refuses_says_what_is_missing_and_is_not_proposed() {
    let missing = vec!["Missing: Equipment".to_owned()];
    assert_eq!(
        super::shown_state("proposed", &missing, String::new()),
        ("unknown".to_owned(), "incomplete".to_owned())
    );
    assert_eq!(
        super::shown_state("to_reconfirm", &missing, String::new()),
        ("unknown".to_owned(), "incomplete".to_owned())
    );
    assert_eq!(
        super::shown_state("proposed", &[], String::new()),
        ("proposed".to_owned(), String::new())
    );
    assert_eq!(
        super::shown_state("unknown", &missing, "no_clue".into()),
        ("unknown".to_owned(), "no_clue".to_owned())
    );
    let dir = TempDir::new().unwrap();
    let config = config_with(dir.path(), &["isa95"]);
    let schema = kyubi_collector::workspace::load(&config)
        .unwrap()
        .context
        .mapping_schema()
        .unwrap();
    let equipment = schema
        .edit_fields()
        .iter()
        .find(|f| schema.label(f) != f.as_str())
        .unwrap()
        .clone();
    let said = super::plain_problem(
        &kyubi_context::MappingProblemKind::Context {
            field: equipment.clone(),
            reason: "required value is empty".into(),
        },
        &schema,
    );
    assert_eq!(said, format!("Missing: {}", schema.label(&equipment)));
}

/// A refused Place says why (owner 2026-11-25): a level the schema does not have, and a level
/// every tag needs left empty, each as its stated reason, never a bare "not valid".
#[test]
fn a_refused_place_says_why() {
    let dir = TempDir::new().unwrap();
    let config = stored_prefill_with(dir.path(), config_with(dir.path(), &["isa95"]));
    let context = kyubi_collector::workspace::load(&config).unwrap().context;
    let schema = context.mapping_schema().unwrap();
    let mut rows = kyubi_mapping_csv::read_mapping_with(&schema, &mapping_bytes(&config)).unwrap();
    for (i, row) in rows.iter_mut().enumerate() {
        row.tag_name = format!("DEV{}/{}", i / 3, ["PV", "busVoltage", "frequency"][i % 3]);
        for column in schema.edit_fields() {
            row.set_cell(column, String::new());
        }
        row.guessed.clear();
    }
    let renamed = dir.path().join("renamed.csv");
    let metadata = kyubi_context::mapping_revision::ExportMetadata {
        base_digest: kyubi_collector::mapping_commit::head_digest(&kyubi_collector::state::store(
            &config,
        ))
        .unwrap(),
        captured_at: "2025-11-17T00:00:00Z".into(),
    };
    std::fs::write(
        &renamed,
        kyubi_mapping_csv::write_mapping_with_metadata(&schema, &rows, Some(&metadata)).unwrap(),
    )
    .unwrap();
    import(&config, &renamed, "setup");
    let ports = ports(&config);
    let place = |roles: [&str; 2]| {
        let mut pattern = tag_pattern(&ports, None, api::TagShow::Fit).pattern;
        for (position, role) in pattern.positions.iter_mut().zip(roles) {
            role.clone_into(&mut position.role);
        }
        let view = tag_pattern(&ports, Some(pattern.clone()), api::TagShow::Fit);
        let edit = api::MappingEdit::Place {
            fix_past_from: None,
            pattern,
            tags: vec![],
            count: view.fit,
            digest: view.fit_digest,
            cells: Default::default(),
            evidence: String::new(),
        };
        run(review(&ports, &person("tester"), change(view.view, edit)))
    };
    assert_eq!(
        place(["no-such-level", "signal"]).err(),
        Some(api::Error::Refused(api::Reason::LevelNotInSchema))
    );
    // The area and the site are required by ISA-95; the names give only machines and signals.
    assert_eq!(
        place(["equipment", "signal"]).err(),
        Some(api::Error::Refused(api::Reason::RequiredLevelEmpty))
    );
}

#[test]
fn the_part_of_a_name_the_pattern_does_not_place_is_the_one_asked_about() {
    // `GAA5/pHValue` with only the signal placed: GAA5 is what a person is asked to say.
    assert_eq!(super::unplaced_part("GAA5/pHValue", &["pHValue"]), "GAA5");
    // Placed values match whole parts, in any case, and inside a placed value's own parts.
    assert_eq!(super::unplaced_part("ga-aa5_PV", &["GA", "pv"]), "aa5");
    assert_eq!(super::unplaced_part("TT101_PV", &["TT101 PV"]), "TT101");
    // Nothing to split: the name itself.
    assert_eq!(super::unplaced_part("LIC100", &[]), "LIC100");
    assert_eq!(super::unplaced_part("", &[]), "");
}

/// A generated PLCopen XML export with `variables` symbols, each with a comment long enough
/// that the whole file is several MB. EXAMPLE names only.
fn generated_plcopen(variables: usize) -> Vec<u8> {
    let mut xml = String::from(
        "<?xml version='1.0' encoding='utf-8'?>\n\
         <project xmlns:xhtml=\"http://www.w3.org/1999/xhtml\" xmlns=\"http://www.plcopen.org/xml/tc6_0201\">\n\
         <fileHeader companyName=\"EXAMPLE\" productName=\"EXAMPLE\" productVersion=\"1\" creationDateTime=\"2026-01-01T00:00:00\"/>\n\
         <contentHeader name=\"EXAMPLE generated\"><coordinateInfo><fbd><scaling x=\"0\" y=\"0\"/></fbd>\
         <ld><scaling x=\"0\" y=\"0\"/></ld><sfc><scaling x=\"0\" y=\"0\"/></sfc></coordinateInfo></contentHeader>\n\
         <types><dataTypes/><pous><pou name=\"EXAMPLE_MAIN\" pouType=\"program\"><interface><localVars>\n",
    );
    let comment = "EXAMPLE comment words for a generated symbol. ".repeat(12);
    for n in 0..variables {
        xml.push_str(&format!(
            "<variable name=\"EXAMPLE_V{n}\"><type><INT/></type><documentation><xhtml:p>{comment}{n}</xhtml:p></documentation></variable>\n"
        ));
    }
    xml.push_str(
        "</localVars></interface><body><ST><xhtml:p>EXAMPLE_V0 := EXAMPLE_V1;</xhtml:p></ST></body></pou></pous></types>\n\
         <instances><configurations/></instances></project>\n",
    );
    xml.into_bytes()
}

/// Upload `bytes` as a PLC export and wait until it is shown, or panic with what is said.
fn upload_plc(door: &Ports, name: &str, bytes: &[u8]) -> String {
    use api::Uploads as _;
    use base64::Engine as _;
    run(async {
        door.upload(
            &person("engineer"),
            api::DocumentUpload {
                name: name.into(),
                kind: Some("plc".into()),
                from: None,
                content: base64::engine::general_purpose::STANDARD.encode(bytes),
            },
        )
        .await
        .unwrap()
        .version
    })
}

/// The kept document of `version`, waited for.
fn shown(door: &Ports, version: &str) -> api::DocumentView {
    for _ in 0..1200 {
        if let Some(d) = documents(door, None)
            .documents
            .into_iter()
            .find(|d| d.version == version)
        {
            return d;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("not kept: {:?}", documents(door, None).refused)
}

/// Stop the engine: its logs are closed when this returns.
fn stop(door: Arc<Ports>) {
    door.stop();
    drop(door);
}

/// Every evidence record of `version` in the site's documents log (the engine stopped).
fn evidence_in_log(config: &Path, version: &str) -> usize {
    let edge = kyubi_collector::workspace::load(config)
        .unwrap()
        .edge_id(None)
        .unwrap();
    let log = crate::front_door_documents::documents_log(config, edge).unwrap();
    if !log.dir().join(kyubi_wal::names::MANIFEST_FILE).exists() {
        return 0;
    }
    let reader = kyubi_wal::WalReader::open_detached(log).unwrap();
    let (mut after, mut count) = (None, 0);
    loop {
        let rows = reader
            .rows_since_blocking(after, kyubi_core::Limit::new(1000).unwrap())
            .unwrap();
        let Some(last) = rows.last() else { break };
        after = Some(last.id());
        count += rows
            .iter()
            .filter_map(|r| r.record().open::<kyubi_documents::DocumentRecord>())
            .filter(|r| {
                matches!(r, Ok(kyubi_documents::DocumentRecord::DocumentEvidence { version: v, .. }) if v == version)
            })
            .count();
    }
    count
}

#[test]
fn a_multi_megabyte_plc_export_is_sealed_whole_in_batches() {
    // A real plant's export holds thousands of symbols: more records than one append of the
    // documents log takes (batch_records). Sealed in batches, all of them, in order.
    let dir = tempfile::tempdir().unwrap();
    let config = config_in(dir.path());
    crate::ask_setup::data_keys(&config);
    let export = generated_plcopen(5_000);
    assert!(export.len() > 2_000_000, "{} bytes", export.len());
    let settings = kyubi_documents::Settings::shipped().unwrap();
    let findings = kyubi_documents::plc::read("", &export, &settings).unwrap();
    assert!(findings.len() >= 5_000, "{}", findings.len());
    let door = ports(&config);
    let version = upload_plc(&door, "example-generated.plcopen.xml", &export);
    let kept = shown(&door, &version);
    assert_eq!(
        kept.findings.len() as u64 + kept.not_shown,
        findings.len() as u64
    );
    // Its receipt goes once it is sealed.
    let receipt = kyubi_collector::state::dir(&config)
        .join("documents-uploads")
        .join(format!("{version}.json"));
    for _ in 0..600 {
        if !receipt.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!receipt.exists());
    // Durable: a restart rebuilds it whole from the log.
    stop(door);
    let again = ports(&config);
    let kept = shown(&again, &version);
    assert_eq!(
        kept.findings.len() as u64 + kept.not_shown,
        findings.len() as u64
    );
}

#[test]
fn a_seal_cut_short_goes_on_after_a_restart_and_is_never_shown_half_sealed() {
    use kyubi_core::LogStore as _;
    let dir = tempfile::tempdir().unwrap();
    let config = config_in(dir.path());
    crate::ask_setup::data_keys(&config);
    let export = generated_plcopen(3_000);
    let settings = kyubi_documents::Settings::shipped().unwrap();
    let records = kyubi_documents::Documents::new(&settings)
        .keep_with(
            "example-cut.plcopen.xml",
            kyubi_documents::Kind::Plc,
            &export,
            &settings,
            1,
            kyubi_documents::read,
        )
        .unwrap();
    let version = kyubi_documents::version(&export);
    // The engine stopped after its first batch: the version's start and 999 of its evidence
    // are sealed, its bytes stored and its receipt kept.
    let edge = kyubi_collector::workspace::load(&config)
        .unwrap()
        .edge_id(None)
        .unwrap();
    let log = crate::front_door_documents::documents_log(&config, edge).unwrap();
    std::fs::create_dir_all(log.dir()).unwrap();
    run(async {
        let mut wal = kyubi_wal::WalWriter::<kyubi_wal::Sealing>::open(log)
            .await
            .unwrap();
        wal.append(
            records[..1_000]
                .iter()
                .map(|r| kyubi_core::Record::of(r).unwrap())
                .collect(),
        )
        .await
        .unwrap();
        wal.close().await.unwrap();
    });
    let state = kyubi_collector::state::dir(&config);
    let ring = crate::front_door_documents::ring(&config).unwrap();
    kyubi_documents::store::Store::open(&state.join("documents"))
        .unwrap()
        .put(&ring, &export)
        .unwrap();
    std::fs::create_dir_all(state.join("documents-uploads")).unwrap();
    std::fs::write(
        state.join("documents-uploads").join(format!("{version}.json")),
        format!(
            "{{\"version\":\"{version}\",\"name\":\"example-cut.plcopen.xml\",\"kind\":\"plc\",\"at_ms\":1}}"
        ),
    )
    .unwrap();
    // Read back as the engine starts: started, not shown.
    let mut half = kyubi_documents::Documents::new(&settings);
    for r in &records[..1_000] {
        half.take(r.clone());
    }
    assert!(!half.has(&version));
    assert_eq!(
        half.sealing(&version),
        Some(((records.len() - 1) as u32, 999))
    );
    let door = ports(&config);
    let kept = shown(&door, &version);
    assert_eq!(
        kept.findings.len() as u64 + kept.not_shown,
        (records.len() - 1) as u64
    );
    // It went on from where it stopped: each finding sealed once.
    stop(door);
    assert_eq!(evidence_in_log(&config, &version), records.len() - 1);
}

#[test]
fn a_document_that_can_never_be_sealed_is_refused_once_and_its_receipt_goes() {
    let dir = tempfile::tempdir().unwrap();
    let config = config_in(dir.path());
    crate::ask_setup::data_keys(&config);
    // One symbol whose comment alone is larger than a batch of the documents log.
    let mut xml = String::from_utf8(generated_plcopen(1)).unwrap();
    xml = xml.replacen(
        "<xhtml:p>EXAMPLE comment",
        &format!(
            "<xhtml:p>{}EXAMPLE comment",
            "EXAMPLE long words ".repeat(70_000)
        ),
        1,
    );
    let settings = kyubi_documents::Settings::shipped().unwrap();
    let longest = kyubi_documents::plc::read("", xml.as_bytes(), &settings)
        .unwrap()
        .iter()
        .map(|f| f.value.len() + f.subject.len())
        .max()
        .unwrap();
    assert!(longest > 1_100_000, "the reader kept {longest} bytes");
    let door = ports(&config);
    let version = upload_plc(&door, "example-huge.plcopen.xml", xml.as_bytes());
    let receipt = kyubi_collector::state::dir(&config)
        .join("documents-uploads")
        .join(format!("{version}.json"));
    let mut said = None;
    for _ in 0..600 {
        let view = documents(&door, None);
        if let Some(r) = view
            .refused
            .iter()
            .find(|r| r.name == "example-huge.plcopen.xml")
            && !receipt.exists()
        {
            said = Some(r.reason.clone());
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let said = said.unwrap_or_else(|| panic!("{:?}", documents(&door, None).refused));
    assert!(
        said.starts_with("refused:") && said.contains("more than the documents log takes"),
        "{said}"
    );
    assert!(documents(&door, None).documents.is_empty());
    stop(door);
    assert_eq!(evidence_in_log(&config, &version), 0);
}

#[test]
fn a_document_that_cannot_be_sealed_now_waits_with_why_and_is_tried_again_after_a_wait() {
    let dir = tempfile::tempdir().unwrap();
    let config = config_in(dir.path());
    crate::ask_setup::data_keys(&config);
    // The documents log cannot be made: something else is where its folder goes.
    let log_dir = kyubi_collector::state::dir(&config).join("documents-log");
    std::fs::create_dir_all(log_dir.parent().unwrap()).unwrap();
    std::fs::write(&log_dir, b"EXAMPLE not a folder").unwrap();
    let door = ports(&config);
    let version = upload_plc(&door, "example-wait.plcopen.xml", &generated_plcopen(10));
    let waiting = || {
        documents(&door, None)
            .refused
            .into_iter()
            .find(|r| r.name == "example-wait.plcopen.xml")
            .map(|r| r.reason)
    };
    let mut first = None;
    for _ in 0..600 {
        if let Some(why) = waiting().filter(|w| w.starts_with("waiting: not sealed")) {
            first = Some(why);
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let first = first.unwrap_or_else(|| panic!("{:?}", documents(&door, None).refused));
    assert!(
        first.contains("the documents log cannot be opened"),
        "{first}"
    );
    let tries = |said: &str| -> u32 {
        said.split("tried ")
            .nth(1)
            .and_then(|t| t.split(' ').next())
            .and_then(|n| n.parse().ok())
            .unwrap()
    };
    let seen = tries(&first);
    // Shipped waits: 2 s, doubled at each failure. In the next 3 s it is tried once more at
    // most, never on every turn of the engine.
    std::thread::sleep(Duration::from_secs(3));
    // Shown on each turn while it waits (a turn that tries it again shows it on the next).
    let mut later = None;
    for _ in 0..100 {
        later = waiting()
            .filter(|w| w.starts_with("waiting:"))
            .map(|w| tries(&w));
        if later.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let later = later.unwrap();
    assert!(later <= seen + 1, "tried {seen} then {later} times in 3 s");
    // The fault cleared: sealed after its wait, its receipt gone.
    std::fs::remove_file(&log_dir).unwrap();
    let kept = shown(&door, &version);
    assert_eq!(kept.name, "example-wait.plcopen.xml");
}

#[test]
fn reporting_receipt_updates_the_normal_current_value_view_without_a_new_history_sample() {
    let dir = TempDir::new().unwrap();
    let config = stored_prefill(dir.path());
    run(async {
        seal(&config, vec![reading(1, 11, Some(QualityClass::Good))]).await;
        let ports = ports(&config);
        caught_up(&ports, 1).await;
        let Record::RawPayload(mut last) = reading(1, 12, Some(QualityClass::Good)) else {
            panic!("fixture")
        };
        last.t_wall = TimestampMs::new(AT + 1);
        let receipt = kyubi_observation_contract::testing::receipt(last, 27);
        seal(&config, vec![Record::of(&receipt).unwrap()]).await;
        readings_until(&ports, |view| {
            view.page
                .items
                .first()
                .is_some_and(|p| p.value.as_deref() == Some("12"))
        })
        .await;
        let view = readings(&ports, None, 10);
        let point = &view.page.items[0];
        assert_eq!(point.value.as_deref(), Some("12"));
        assert_eq!(point.at_ms, Some(AT + 1));
    });
}

#[path = "backend_lifecycle_tests.rs"]
mod backend_lifecycle;

#[test]
fn unchanged_mapping_reuses_the_prepared_rows_and_a_base_only_change_replaces_them() {
    let dir = TempDir::new().unwrap();
    let config = config_in(dir.path());
    let ports = ports(&config);
    let absent = ports.prepared().unwrap();
    assert!(Arc::ptr_eq(&absent, &ports.prepared().unwrap()));
    let store = kyubi_collector::state::store(&config);
    std::fs::create_dir_all(store.parent().unwrap()).unwrap();
    std::fs::write(&store, []).unwrap();
    let empty = ports.prepared().unwrap();
    assert!(absent.rows.is_empty() && empty.rows.is_empty());
    assert_ne!(absent.base, empty.base);
    assert_ne!(absent.view, empty.view);
    assert!(Arc::ptr_eq(&empty, &ports.prepared().unwrap()));
}

#[test]
fn changing_only_the_configured_source_invalidates_the_mapping_review() {
    let dir = TempDir::new().unwrap();
    let config = config_in(dir.path());
    let text = std::fs::read_to_string(&config).unwrap();
    let policy: toml::Value = toml::from_str(kyubi_config::installed_sources::DEFAULTS).unwrap();
    let pin = "0".repeat(64);
    let write = |id: &str| {
        std::fs::write(&config, format!(
            "{text}\n[[source]]\nid='{id}'\nadapter='fixture'\nversion='1'\ndigest='{pin}'\nenabled=false\nchannels=[]\npolicy={policy}\n[source.settings]\nadapter='fixture'\nvalues={{}}\n"
        )).unwrap();
    };
    write("source-a");
    let ports = ports(&config);
    let before = ports.prepared().unwrap();
    write("source-b");
    let after = ports.prepared().unwrap();
    assert_eq!(before.base, after.base);
    assert_ne!(before.view, after.view);
}

/// Wait until `job` says it has ended.
async fn ended(door: &Ports, who: &api::Caller, job: &api::JobHandle) -> api::Progress {
    use api::Jobs as _;
    for _ in 0..800 {
        let progress = door.progress(who, job).await.unwrap();
        if matches!(
            progress,
            api::Progress::Complete { .. } | api::Progress::Failed { .. }
        ) {
            return progress;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("the change never ended")
}

/// A screens.toml beside `config` with `jobs` places.
fn with_jobs(config: &Path, jobs: usize) {
    let screens = include_str!("../../../config/screens.toml")
        .replace("jobs = 64", &format!("jobs = {jobs}"));
    std::fs::write(config.with_file_name("screens.toml"), screens).unwrap();
}

/// Keep the normal submission path, but let this fixture decide when audit sealing answers.
/// The held access queue, read as access decisions.
struct Held(mpsc::Receiver<QueuedRecord>);

impl Held {
    fn try_recv(&self) -> Result<AccessEntry, mpsc::TryRecvError> {
        match self.0.try_recv()? {
            QueuedRecord::Access(entry) => Ok(entry),
            QueuedRecord::People(..) => panic!("a people record in an access test"),
        }
    }
}

fn ports_with_held_audit(config: &Path) -> (Arc<Ports>, Held) {
    let capacity = Screens::load(config).unwrap().jobs.get();
    let mut entries = None;
    let door = Ports::start_with_access(
        &context(config),
        pinned,
        true,
        |_, _, _, _| {
            let (queue, receiver) = mpsc::sync_channel(capacity);
            entries = Some(receiver);
            Ok(AccessLog {
                queue: Mutex::new(Some(queue)),
                thread: Mutex::new(None),
                reader: None,
                closed: Mutex::new(None),
            })
        },
        || {},
    )
    .unwrap();
    (door, Held(entries.unwrap()))
}

async fn poll_submission_to_pending<T>(
    submission: &mut std::pin::Pin<Box<impl std::future::Future<Output = T>>>,
) {
    std::future::poll_fn(|cx| {
        assert!(std::future::Future::poll(submission.as_mut(), cx).is_pending());
        std::task::Poll::Ready(())
    })
    .await;
}

#[test]
fn cancelling_while_the_audit_seal_is_pending_releases_the_job_place() {
    let dir = tempfile::tempdir().unwrap();
    let config = config_in(dir.path());
    with_jobs(&config, 1);
    let (door, audits) = ports_with_held_audit(&config);
    assert_eq!(
        door.screens.jobs.get(),
        1,
        "this fixture must hold exactly one job place"
    );
    let who = person("engineer");
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    run(async {
        let flag = calls.clone();
        let mut first = Box::pin(door.submit(&who, api::Group::Context, move |_| {
            flag.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }));
        poll_submission_to_pending(&mut first).await;
        let (_, late_ack) = audits.try_recv().unwrap();
        assert_eq!(door.jobs.lock().unwrap().running(), 1);
        assert_eq!(
            door.submit(&who, api::Group::Context, |_| Ok(()))
                .await
                .unwrap_err(),
            api::Error::TryLater
        );
        assert!(matches!(audits.try_recv(), Err(mpsc::TryRecvError::Empty)));
        drop(first);
        assert_eq!(
            door.jobs.lock().unwrap().running(),
            0,
            "a cancelled audit wait must return its untransferred place"
        );
        assert!(
            late_ack.unwrap().send(true).is_err(),
            "the queued audit intent may finish after its caller goes"
        );
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        let flag = calls.clone();
        let mut next = Box::pin(door.submit(&who, api::Group::Context, move |_| {
            flag.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }));
        poll_submission_to_pending(&mut next).await;
        audits.try_recv().unwrap().1.unwrap().send(true).unwrap();
        let handle = next.await.unwrap();
        assert!(matches!(
            ended(&door, &who, &handle).await,
            api::Progress::Complete { .. }
        ));
        assert_eq!(
            calls.load(Ordering::SeqCst),
            1,
            "only the later approved work runs"
        );
    });
}

#[test]
fn refused_or_closed_audit_seals_release_the_job_without_running_work() {
    let dir = tempfile::tempdir().unwrap();
    let config = config_in(dir.path());
    with_jobs(&config, 1);
    let (door, audits) = ports_with_held_audit(&config);
    assert_eq!(
        door.screens.jobs.get(),
        1,
        "this fixture must hold exactly one job place"
    );
    let who = person("engineer");
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    run(async {
        for answer in [Some(false), None] {
            let flag = calls.clone();
            let mut submission = Box::pin(door.submit(&who, api::Group::Context, move |_| {
                flag.fetch_add(1, Ordering::SeqCst);
                Ok(())
            }));
            poll_submission_to_pending(&mut submission).await;
            let ack = audits.try_recv().unwrap().1.unwrap();
            if let Some(answer) = answer {
                ack.send(answer).unwrap();
            } else {
                drop(ack);
            }
            assert_eq!(submission.await.unwrap_err(), api::Error::AuditUnavailable);
            assert_eq!(door.jobs.lock().unwrap().running(), 0);
            assert_eq!(calls.load(Ordering::SeqCst), 0);
        }
    });
}

#[test]
fn a_change_past_the_running_limit_is_refused_and_the_running_one_stays_known() {
    // Audit N06: one place (jobs = 1), and a change whose work is held (a blocked store).
    use api::Jobs as _;
    let dir = tempfile::tempdir().unwrap();
    let config = config_in(dir.path());
    with_jobs(&config, 1);
    let door = ports(&config);
    let who = person("engineer");
    let ran_second = Arc::new(std::sync::atomic::AtomicBool::new(false));
    // One runtime for the whole walk: its blocking work outlives each call.
    let third = run(async {
        let (release, held) = std::sync::mpsc::channel::<()>();
        let held = std::sync::Mutex::new(held);
        let first = door
            .submit(&who, api::Group::Context, move |_| {
                held.lock().unwrap().recv().unwrap();
                Ok(())
            })
            .await
            .unwrap();
        // The second is refused before anything of it happens; the first is still known.
        let flag = ran_second.clone();
        let second = door
            .submit(&who, api::Group::Context, move |_| {
                flag.store(true, std::sync::atomic::Ordering::SeqCst);
                Ok(())
            })
            .await;
        assert_eq!(second.unwrap_err(), api::Error::TryLater);
        assert!(matches!(
            door.progress(&who, &first).await.unwrap(),
            api::Progress::Queued | api::Progress::Running { .. }
        ));
        // Released: it completes (whether anyone asks or not: the work is the engine's).
        release.send(()).unwrap();
        assert!(matches!(
            ended(&door, &who, &first).await,
            api::Progress::Complete { .. }
        ));
        // At the limit, a finished one makes room: the next change is taken.
        let third = door
            .submit(&who, api::Group::Context, |_| Ok(()))
            .await
            .unwrap();
        ended(&door, &who, &third).await;
        // Another caller is never told about it.
        assert_eq!(
            door.progress(&person("other"), &third).await.unwrap_err(),
            api::Error::NotFound
        );
        third
    });
    assert!(!ran_second.load(std::sync::atomic::Ordering::SeqCst));
    // After a restart the engine does not know the handle: not found, never "no effect".
    stop(door);
    let again = ports(&config);
    assert_eq!(
        run(again.progress(&who, &third)).unwrap_err(),
        api::Error::NotFound
    );
}

#[test]
fn a_running_change_is_never_forgotten_to_make_room() {
    // Audit N06: finished results are forgotten oldest finished first, never a running one.
    use api::Jobs as _;
    let dir = tempfile::tempdir().unwrap();
    let config = config_in(dir.path());
    with_jobs(&config, 2);
    let door = ports(&config);
    let who = person("engineer");
    run(async {
        let (release, held) = std::sync::mpsc::channel::<()>();
        let held = std::sync::Mutex::new(held);
        let running = door
            .submit(&who, api::Group::Context, move |_| {
                held.lock().unwrap().recv().unwrap();
                Ok(())
            })
            .await
            .unwrap();
        // One place left: quick changes in turn, each ended before the next.
        for _ in 0..5 {
            let quick = door
                .submit(&who, api::Group::Context, |_| Ok(()))
                .await
                .unwrap();
            ended(&door, &who, &quick).await;
            assert!(matches!(
                door.progress(&who, &running).await.unwrap(),
                api::Progress::Queued | api::Progress::Running { .. }
            ));
        }
        release.send(()).unwrap();
        ended(&door, &who, &running).await;
    });
}

/// A PLCopen export (EXAMPLE) with one function-block instance named like `machine` and
/// `alarms` alarm words, each with a backup twin.
fn program_with_twins(machine: &str, alarms: usize) -> Vec<u8> {
    let mut xml = String::from(
        "<?xml version='1.0' encoding='utf-8'?>\n\
         <project xmlns:xhtml=\"http://www.w3.org/1999/xhtml\" xmlns=\"http://www.plcopen.org/xml/tc6_0201\">\n\
         <fileHeader companyName=\"EXAMPLE\" productName=\"EXAMPLE\" productVersion=\"1\" creationDateTime=\"2026-01-01T00:00:00\"/>\n\
         <contentHeader name=\"EXAMPLE twins\"><coordinateInfo><fbd><scaling x=\"0\" y=\"0\"/></fbd>\
         <ld><scaling x=\"0\" y=\"0\"/></ld><sfc><scaling x=\"0\" y=\"0\"/></sfc></coordinateInfo></contentHeader>\n\
         <types><dataTypes/><pous><pou name=\"EXAMPLE_ALARMS\" pouType=\"program\"><interface><localVars>\n",
    );
    xml.push_str(&format!(
        "<variable name=\"{machine}\"><type><derived name=\"FB_ExampleCtrl\"/></type></variable>\n"
    ));
    for n in 0..alarms {
        for name in [format!("EXAMPLE_ALARM{n}"), format!("EXAMPLE_ALARM{n}Bkp")] {
            xml.push_str(&format!(
                "<variable name=\"{name}\"><type><WORD/></type><documentation><xhtml:p>EXAMPLE alarm word {n}</xhtml:p></documentation></variable>\n"
            ));
        }
    }
    xml.push_str(
        "</localVars></interface><body><ST><xhtml:p>EXAMPLE_ALARM0 := EXAMPLE_ALARM1;</xhtml:p></ST></body></pou></pous></types>\n\
         <instances><configurations/></instances></project>\n",
    );
    xml.into_bytes()
}

fn document_file(
    door: &Ports,
    version: &str,
    search: Option<&str>,
    after: u64,
    limit: usize,
) -> api::DocumentFileView {
    match door
        .look_now(
            api::LookQuery::DocumentFile {
                version: version.into(),
                search: search.map(str::to_owned),
                after,
                limit: NonZeroUsize::new(limit).unwrap(),
            },
            budget(),
        )
        .unwrap()
    {
        api::LookReply::DocumentFile(view) => view,
        _ => panic!("not a document file reply"),
    }
}

#[test]
fn a_document_file_reports_drawing_matches_after_confirming_the_pair() {
    use api::Uploads as _;
    use base64::Engine as _;
    let dir = tempfile::tempdir().unwrap();
    let config = stored_prefill(dir.path());
    crate::ask_setup::data_keys(&config);
    let door = ports(&config);
    let upload = |name: &str, xml: &str, from| {
        run(door.upload(
            &person("engineer"),
            api::DocumentUpload {
                name: name.into(),
                kind: Some("dexpi".into()),
                from,
                content: base64::engine::general_purpose::STANDARD.encode(xml),
            },
        ))
        .unwrap()
        .version
    };
    let model = upload(
        "model.xml",
        "<PlantModel><Equipment ID='A' TagName='T'/></PlantModel>",
        None,
    );
    shown(&door, &model);
    let pair = format!("document:{model}");
    let drawing = upload(
        "positions.xml",
        "<PlantModel><Equipment ID='A' TagName='same'><Position><Location X='1' Y='2'/></Position></Equipment><Equipment ID='B' TagName='same'><Position><Location X='3' Y='4'/></Position></Equipment></PlantModel>",
        Some(pair.clone()),
    );
    let kept = shown(&door, &drawing);
    assert!(kept.proposed.contains(&pair));
    assert!(
        document_file(&door, &model, None, 0, 10)
            .drawing_matches
            .is_empty()
    );
    door.documents
        .decide(
            &drawing,
            true,
            "engineer",
            kept.digest,
            1234,
            &door.filing_targets(),
        )
        .unwrap();
    for _ in 0..1200 {
        let matches = document_file(&door, &model, None, 0, 10).drawing_matches;
        if let Some(pair) = matches.first() {
            assert_eq!(pair.version, drawing);
            assert_eq!((pair.resolved, pair.total), (1, 2));
            assert_eq!(pair.unresolved, vec![Some("B".to_owned())]);
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("confirmed pair did not reach the document view");
}

#[test]
fn a_plc_file_shows_its_machines_from_the_plant_and_its_findings_once_each_searched_and_paged() {
    let dir = tempfile::tempdir().unwrap();
    let config = stored_prefill(dir.path());
    crate::ask_setup::data_keys(&config);
    let door = ports(&config);
    // A machine the plant has (one name confirmed), named in the program as PLC programmers
    // write it.
    let now = unsure(&door);
    let tag = now
        .page
        .items
        .iter()
        .find(|item| item.problems.is_empty())
        .unwrap()
        .tag
        .clone();
    run(async {
        let reviewed = review(&door, &person("operator"), change(now.view, confirm(tag)))
            .await
            .unwrap();
        apply(&door, &person("operator"), reviewed).await.unwrap();
    });
    let machine = door.prepared().unwrap().machines[0].node.clone();
    let instance = machine.label.to_uppercase().replace('-', "_");
    let alarms = 5_000;
    let export = program_with_twins(&instance, alarms);
    let version = upload_plc(&door, "example-twins.plcopen.xml", &export);
    let kept = shown(&door, &version);
    let page = 50;
    let file = document_file(&door, &version, None, 0, page);
    assert_eq!(file.document.version, version);
    assert!(
        file.document.findings.is_empty(),
        "the findings are the page, not the header"
    );
    assert_eq!(file.total, kept.findings.len() as u64 + kept.not_shown);
    // Every alarm word once, its backup twin named beside it.
    assert!(file.total >= 2 * alarms as u64, "{}", file.total);
    assert!(
        file.folded <= file.total - alarms as u64,
        "{} of {}",
        file.folded,
        file.total
    );
    assert_eq!(file.matching, file.folded);
    assert_eq!(file.findings.len(), page);
    assert_eq!(file.next, Some(page as u64));
    let alarm = file
        .findings
        .iter()
        .find(|f| f.finding.subject == "EXAMPLE_ALARM0" && f.finding.kind == "tag")
        .unwrap();
    assert_eq!(alarm.copies, vec!["EXAMPLE_ALARM0Bkp".to_owned()]);
    assert!(
        alarm.finding.place.contains("line "),
        "{}",
        alarm.finding.place
    );
    // Its machine: the plant's, matched by name, with that machine's tags.
    assert_eq!(file.machines.len(), 1);
    let m = &file.machines[0];
    assert_eq!(
        (m.instance.as_str(), m.fb_type.as_str()),
        (instance.as_str(), "FB_ExampleCtrl")
    );
    assert_eq!(m.machine.as_ref().map(|n| &n.id), Some(&machine.id));
    assert_eq!(m.tags_total, machine.measures);
    assert!(m.explained <= m.tags_total);
    // Search: a copy's name finds its original; the pages count what matches.
    let found = document_file(&door, &version, Some("ALARM4999bkp"), 0, page);
    assert_eq!(found.matching, 1);
    assert_eq!(found.findings[0].finding.subject, "EXAMPLE_ALARM4999");
    let tens = document_file(&door, &version, Some("example_alarm49 word"), 0, page);
    // ALARM49 and ALARM490..499 and ALARM4900..4999: 111 tags.
    assert_eq!(tens.matching, 111);
    let last = document_file(&door, &version, Some("example_alarm49 word"), 100, page);
    assert_eq!((last.findings.len(), last.next), (11, None));
    // An unknown version is not found.
    assert!(matches!(
        door.look_now(
            api::LookQuery::DocumentFile {
                version: "ab".repeat(32),
                search: None,
                after: 0,
                limit: NonZeroUsize::MIN,
            },
            budget(),
        ),
        Err(api::Error::NotFound)
    ));
}

fn kind_proposals(door: &Ports) -> api::MachineKindProposalsView {
    match door
        .look_now(
            api::LookQuery::MachineKindProposals {
                limit: NonZeroUsize::new(100).unwrap(),
            },
            budget(),
        )
        .unwrap()
    {
        api::LookReply::MachineKindProposals(view) => view,
        _ => panic!("not a kind proposals reply"),
    }
}

/// Every clean name confirmed, so the model has machines.
fn confirm_clean(door: &Ports) {
    for _ in 0..50 {
        let now = unsure(door);
        let Some(tag) = now
            .page
            .items
            .iter()
            .find(|item| item.problems.is_empty())
            .map(|item| item.tag.clone())
        else {
            return;
        };
        run(async {
            let reviewed = review(door, &person("operator"), change(now.view, confirm(tag)))
                .await
                .unwrap();
            apply(door, &person("operator"), reviewed).await.unwrap();
        });
    }
}

fn set_kind(door: &Ports, machine: &api::Name, kind: &str) -> Result<(), api::Error> {
    let now = unsure(door);
    run(async {
        let reviewed = review(
            door,
            &person("engineer"),
            change(
                now.view,
                api::MappingEdit::SetKind {
                    machine: machine.clone(),
                    kind: kind.into(),
                    evidence: String::new(),
                },
            ),
        )
        .await?;
        apply(door, &person("engineer"), reviewed).await.map(|_| ())
    })
}

fn decline_kind(door: &Ports, digest: api::Digest, machine: &api::Name) -> Result<(), api::Error> {
    run(async {
        let reviewed = review(
            door,
            &person("engineer"),
            api::ContextChange {
                resource: api::ContextResource::Model,
                candidate: api::Artifact {
                    id: api::Name::new(format!("kinds.decline.{}", machine.as_str())).unwrap(),
                    digest,
                },
                edit: None,
                relationship: None,
                language: None,
                register: None,
            },
        )
        .await?;
        apply(door, &person("engineer"), reviewed).await.map(|_| ())
    })
}

#[test]
fn a_kind_is_proposed_from_evidence_set_by_a_person_declined_and_proposed_again_on_new_evidence() {
    let dir = tempfile::tempdir().unwrap();
    let config = stored_prefill(dir.path());
    crate::ask_setup::data_keys(&config);
    let door = ports(&config);
    confirm_clean(&door);
    // Every machine has the kind its evidence says: nothing waits.
    assert_eq!(kind_proposals(&door).total, 0);
    let pump = door
        .prepared()
        .unwrap()
        .machines
        .iter()
        .find(|m| m.node.label == "p-205")
        .unwrap()
        .node
        .clone();
    // Only a kind the packs define, on a machine of the model.
    assert_eq!(
        set_kind(&door, &pump.id, "spaceship"),
        Err(api::Reason::KindUnknown.into())
    );
    assert_eq!(
        set_kind(&door, &api::Name::new("no-such-machine").unwrap(), "tank"),
        Err(api::Error::NotFound)
    );
    // A person sets the wrong kind: every tag of the machine gets it, confirmed.
    set_kind(&door, &pump.id, "tank").unwrap();
    let p = door.prepared().unwrap();
    let machine = p.machines.iter().find(|m| m.node.id == pump.id).unwrap();
    assert_eq!(machine.kind.as_deref(), Some("tank"));
    assert!(
        p.bindings[&pump.id]
            .iter()
            .all(|&i| p.rows[i].equipment_class == "tank")
    );
    // Its evidence says pump: proposed again, with the runner-up and why.
    let waiting = kind_proposals(&door);
    let proposal = waiting
        .items
        .iter()
        .find(|v| v.machine.id == pump.id)
        .unwrap_or_else(|| panic!("{waiting:#?}"))
        .clone();
    let best = proposal.best.clone().unwrap();
    assert_eq!(
        (best.kind.as_str(), proposal.now.as_deref()),
        ("pump", Some("tank"))
    );
    assert!(!best.reasons.is_empty());
    assert_eq!(waiting.total, 1);
    // Declined on this evidence: no longer waiting; a stale view is refused.
    assert_eq!(
        decline_kind(
            &door,
            api::Digest(kyubi_core::Hash32::from_bytes([7; 32])),
            &pump.id
        ),
        Err(api::Error::Conflict)
    );
    decline_kind(&door, waiting.digest, &pump.id).unwrap();
    assert_eq!(kind_proposals(&door).total, 0);
    // New evidence (the PLC program types it a pump): proposed again, won by the document.
    let export = program_with_twins("P_205", 1);
    let export = String::from_utf8(export)
        .unwrap()
        .replace("FB_ExampleCtrl", "FB_PumpCtrl");
    let version = upload_plc(&door, "example-pumps.plcopen.xml", export.as_bytes());
    shown(&door, &version);
    let again = kind_proposals(&door);
    let back = again
        .items
        .iter()
        .find(|v| v.machine.id == pump.id)
        .unwrap_or_else(|| panic!("{again:#?}"));
    assert_eq!(back.won_by.as_deref(), Some("documents"));
    assert!(back.best.as_ref().unwrap().reasons[0].contains("example-pumps.plcopen.xml"));
    // The person sets the proposed kind: nothing waits.
    set_kind(&door, &pump.id, "pump").unwrap();
    assert_eq!(kind_proposals(&door).total, 0);
}

fn decide_kind_rule(
    door: &Ports,
    digest: api::Digest,
    code: &str,
    confirm: bool,
) -> Result<(), api::Error> {
    let verb = if confirm { "confirm" } else { "decline" };
    run(async {
        let reviewed = review(
            door,
            &person("engineer"),
            api::ContextChange {
                resource: api::ContextResource::Model,
                candidate: api::Artifact {
                    id: api::Name::new(format!("kinds.rule.{verb}.{code}")).unwrap(),
                    digest,
                },
                edit: None,
                relationship: None,
                language: None,
                register: None,
            },
        )
        .await?;
        apply(door, &person("engineer"), reviewed).await.map(|_| ())
    })
}

#[test]
fn a_site_exception_becomes_a_site_rule_with_its_origin_and_the_standard_never_silently_wins() {
    let dir = tempfile::tempdir().unwrap();
    let config = stored_prefill(dir.path());
    let door = ports(&config);
    confirm_clean(&door);
    let tanks: Vec<api::PlantNode> = door
        .prepared()
        .unwrap()
        .machines
        .iter()
        .filter(|m| m.node.label.starts_with("tk-"))
        .map(|m| m.node.clone())
        .collect();
    assert_eq!(tanks.len(), 2);
    // The standard reads TK as a tank: confirming them tanks proposes no rule.
    assert!(kind_proposals(&door).rules.is_empty());
    // Here they are vessels: both set, and "TK is a vessel here" is proposed, from both.
    for t in &tanks {
        set_kind(&door, &t.id, "vessel").unwrap();
    }
    let waiting = kind_proposals(&door);
    assert_eq!(waiting.rules.len(), 1, "{waiting:#?}");
    let rule = &waiting.rules[0];
    assert_eq!(
        (rule.contains.as_str(), rule.kind.as_str()),
        ("TK", "vessel")
    );
    assert_eq!(rule.from.len(), 2);
    // Only a rule that waits, on the view it was shown on.
    assert_eq!(
        decide_kind_rule(&door, waiting.digest, "ZZ", true),
        Err(api::Error::NotFound)
    );
    assert_eq!(
        decide_kind_rule(
            &door,
            api::Digest(kyubi_core::Hash32::from_bytes([3; 32])),
            "TK",
            true
        ),
        Err(api::Error::Conflict)
    );
    decide_kind_rule(&door, waiting.digest, "TK", true).unwrap();
    // Score fresh names with the rule produced by the actual confirmation above.
    let prepared = door.prepared().unwrap();
    let rules = door.kind_rules(&prepared);
    let policy = kyubi_context::kind_proposals::Policy::shipped().unwrap();
    for (label, matches) in [("tk3", true), ("STKATION1", false), ("TKA1", false)] {
        use kyubi_context::kind_proposals::{MachineEvidence, Source, propose};
        let machine = MachineEvidence {
            label: label.into(),
            ..Default::default()
        };
        let result = propose(
            &prepared.ontology,
            &prepared.weights,
            &rules,
            &policy,
            &machine,
        );
        assert_eq!(result.won_by == Some(Source::SiteRules), matches, "{label}");
    }
    assert!(
        kind_proposals(&door).rules.is_empty(),
        "decided: not proposed again"
    );
    // One set back to tank by the standard's reading: the site rule wins, with its origin, and
    // the proposal says it goes against the name's standard reading.
    set_kind(&door, &tanks[0].id, "tank").unwrap();
    let again = kind_proposals(&door);
    let back = again
        .items
        .iter()
        .find(|v| v.machine.id == tanks[0].id)
        .unwrap_or_else(|| panic!("{again:#?}"));
    let best = back.best.as_ref().unwrap();
    assert_eq!(
        (best.kind.as_str(), back.won_by.as_deref()),
        ("vessel", Some("site_rules"))
    );
    assert!(
        best.reasons[0].contains("confirmed by engineer"),
        "{:?}",
        best.reasons
    );
    assert!(
        back.overruled.iter().any(|o| o.contains("reads as a tank")),
        "{:?}",
        back.overruled
    );
}

#[path = "front_door_document_search_tests.rs"]
mod document_search_tests;

/// The owners the program passes every log reader (kyubi-bin names them in one place).
fn people_owners() -> kyubi_core::KindOwners {
    Arc::new(kyubi_security::owners())
}

fn a_change(account: &str, version: u64) -> kyubi_security::people::PeopleChange {
    kyubi_security::people::PeopleChange {
        at_ms: 1_800_000_000_000,
        account: account.to_owned(),
        action: kyubi_security::people::Action::Disabled,
        by: kyubi_security::people::By::BoxLocal {
            os_account: "root".into(),
            os_id: "0".into(),
            how: "channel".into(),
        },
        store_version: version,
        store_digest: "ab".repeat(32),
    }
}

#[test]
fn people_records_are_sealed_through_the_access_log_thread_and_the_last_one_reads_back() {
    use kyubi_people_service::seal::Seal as _;
    let dir = tempfile::tempdir().unwrap();
    let config = config_in(dir.path());
    let door = ports(&config);
    let closed = door.access.closed().unwrap();
    let seal = crate::people::PortsSeal { ports: door };
    assert_eq!(seal.last().unwrap(), None, "nothing sealed yet");
    let first = seal.seal(&a_change("Ana", 1)).unwrap();
    let second = seal.seal(&a_change("Rui", 2)).unwrap();
    assert!(second > first, "{first} then {second}");
    // Read through the writer's own reader: seen at once, before any ACKED is written.
    assert_eq!(seal.last().unwrap(), Some(a_change("Rui", 2)));
    // The log is closed when its owner goes, as at a stop; the next start reads it back.
    drop(seal);
    closed.recv_timeout(Duration::from_secs(20)).unwrap_err();
    let again = crate::people::PortsSeal {
        ports: ports(&config),
    };
    assert_eq!(again.last().unwrap(), Some(a_change("Rui", 2)));
}

#[test]
fn the_offline_seal_opens_the_access_log_itself_and_hands_every_file_it_makes_to_the_owner() {
    // Files are told apart by identity (a file made under a temporary name and renamed is the
    // same file): what was handed over, as the files it was.
    struct Counting(std::sync::Mutex<Vec<(u64, PathBuf)>>);
    impl kyubi_wal::FileOwner for Counting {
        fn own(&self, path: &Path) -> std::io::Result<()> {
            use std::os::unix::fs::MetadataExt as _;
            let id = std::fs::metadata(path)?.ino();
            self.0.lock().unwrap().push((id, path.to_owned()));
            Ok(())
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let config = config_in(dir.path());
    let owner = Arc::new(Counting(Default::default()));
    let seal = crate::people::open_offline_log(&config, &people_owners(), owner.clone()).unwrap();
    let position = seal.seal(&a_change("Ana", 1)).unwrap();
    assert!(position >= 1);
    assert_eq!(seal.last().unwrap(), Some(a_change("Ana", 1)));
    seal.close().unwrap();
    let handed = owner.0.lock().unwrap().clone();
    assert!(!handed.is_empty(), "no file was handed over");
    // Everything the log made under its folder went through the owner.
    let mut made = Vec::new();
    let mut folders = vec![seal.dir()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            if std::fs::symlink_metadata(&path).unwrap().is_dir() {
                folders.push(path);
            } else {
                made.push(path);
            }
        }
    }
    assert!(!made.is_empty(), "the log made no file");
    for file in made.iter().filter(|p| p.is_file()) {
        use std::os::unix::fs::MetadataExt as _;
        let id = std::fs::metadata(file).unwrap().ino();
        assert!(
            handed.iter().any(|(handed_id, _)| *handed_id == id),
            "{} was not handed over",
            file.display()
        );
    }
    // A reader that finds the log afterwards (the service starting) sees the record.
    let reopened = crate::people::open_offline_log(&config, &people_owners(), owner).unwrap();
    assert_eq!(reopened.last().unwrap(), Some(a_change("Ana", 1)));
    reopened.close().unwrap();
}
