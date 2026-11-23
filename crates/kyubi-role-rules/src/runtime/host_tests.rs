//! The host end to end on real logs: a context snapshot and readings in the raw log, a rule
//! asked, approved by another person, then paused; the host seals results only while the rule
//! runs, and a restart recovers without sealing anything twice.
use super::*;
use kyubi_base::role::RuleBook as _;
use kyubi_context_contract::context_rows::{Definition, Snapshot, Thing};
use kyubi_core::Limit;
use kyubi_core::{
    ChannelAddress, DeviceId, EdgeId, LogStore, MonoNs, PayloadEncoding, RawReading, Record, RunId,
    SourceChannel, TimestampMs,
};
use kyubi_engine_api as api;
use kyubi_rules_contract::rules::RulesRecord;

#[path = "../../../kyubi-base/tests/support/context_fixture.rs"]
mod context_fixture;

const RULE: &str = "schema: kyubi.rule/v1\nid: hot-tank\nversion: 1\nabout: Hot tank\nowner: role:operator\nscope:\n  for_each:\n    kind: tank\n    where: this.name == \"TK-201\"\ninputs:\n  temp:\n    of: this\n    measure: temperature\n    unit: Cel\n    quality: good\n    hold_up_to: 10s\nwhen:\n- on_change:\n  - temp\nresult:\n  name: high temperature\n  kind: flag\n  condition: temp > 80\ntests: rules/hot-tank.test.yaml\n";
const T0: i64 = 1_700_000_000_000;

fn config(dir: &Path) -> PathBuf {
    let path = dir.join("channels.toml");
    std::fs::write(
        &path,
        context_fixture::with_schema(
            &format!(
                "[edge]\nid='edge-test'\nstate_dir={:?}\nlog_dir={:?}\n",
                dir.join("state").display().to_string(),
                dir.join("log").display().to_string()
            ),
            &["isa95-isa88", "isa51"],
            &[("enterprise", "gis"), ("site", "pbg")],
        ),
    )
    .unwrap();
    path
}

fn owners() -> kyubi_core::KindOwners {
    Arc::new(
        kyubi_rules_contract::owners()
            .into_iter()
            .chain(kyubi_context_contract::owners())
            .chain(kyubi_health::record::owners())
            .collect(),
    )
}

fn channel() -> SourceChannel {
    SourceChannel {
        device: DeviceId::new("tank-plc").unwrap(),
        adapter: "simulator".into(),
        address: ChannelAddress::new("TT201").unwrap(),
        encoding: PayloadEncoding::I64Be,
    }
}

fn reading(at: i64, value: i64) -> Record {
    Record::RawPayload(RawReading {
        channel: channel(),
        payload: value.to_be_bytes().to_vec().into(),
        run: RunId::new(1),
        t_wall: TimestampMs::new(at),
        t_origin: Some(TimestampMs::new(at)),
        t_mono: MonoNs::new(0),
        source_id: None,
        source_quality: None,
        late: None,
    })
}

/// The site as the shipped pack's projection writes it: one tank and its temperature point.
fn snapshot() -> Record {
    let mut s = Snapshot::new("one".into(), T0);
    let text = |names: &[&str]| names.iter().map(|n| ((*n).into(), "text".into())).collect();
    s.schema.insert(
        "asset".into(),
        Definition {
            attributes: text(&["label", "level", "kind"]),
            ..Definition::default()
        },
    );
    s.schema.insert(
        "point".into(),
        Definition {
            attributes: text(&["asset", "label", "measure", "unit", "sort"]),
            references: [("asset".into(), "asset".into())].into(),
            ..Definition::default()
        },
    );
    let thing = |entity: &str, id: String, fields: &[(&str, &str)]| Thing {
        entity: entity.into(),
        id,
        fields: fields
            .iter()
            .map(|(k, v)| ((*k).into(), Some((*v).into())))
            .collect(),
    };
    s.things = vec![
        thing(
            "asset",
            "a-tk1".into(),
            &[("label", "TK-201"), ("level", "unit"), ("kind", "tank")],
        ),
        thing(
            "point",
            channel().id().to_string(),
            &[
                ("asset", "a-tk1"),
                ("label", "TT-201"),
                ("measure", "temperature"),
                ("unit", "Cel"),
                ("sort", "reading"),
            ],
        ),
    ];
    s.transition(None).unwrap();
    Record::of(&s).unwrap()
}

fn raw_log(config: &Path, records: Vec<Record>) {
    let dir = kyubi_collector::log_view::log_dir(config, None);
    std::fs::create_dir_all(&dir).unwrap();
    let log = LogId {
        edge: EdgeId::new("edge-test").unwrap(),
        kind: LogKind::Raw,
    };
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(async {
            let mut writer = WalWriter::<Sealing>::open(wal(&dir, log, &owners()).unwrap())
                .await
                .unwrap();
            writer.append(records).await.unwrap();
            writer.close().await.unwrap();
        });
}

fn change(view: api::Digest, change: api::RuleChange) -> api::RuleChangeRequest {
    api::RuleChangeRequest {
        resource: api::RuleResource::Rule,
        candidate: api::Artifact {
            id: api::Name::new("hot-tank").unwrap(),
            digest: view,
        },
        change,
    }
}

/// Rule results sealed in the rules log, with their truth.
fn results(config: &Path) -> Vec<String> {
    let log = LogId {
        edge: EdgeId::new("edge-test").unwrap(),
        kind: LogKind::Rules,
    };
    let reader = WalReader::open_detached(wal(&dir(config), log, &owners()).unwrap()).unwrap();
    reader
        .rows_since_blocking(None, Limit::new(10_000).unwrap())
        .unwrap()
        .iter()
        .filter_map(|e| match e.record().open::<RulesRecord>()?.ok()? {
            RulesRecord::RuleResult(r) => Some(format!("{}:{:?}", r.rule_id.as_str(), r.truth)),
            RulesRecord::RuleHealth(h) if h.detail.starts_with("refused") => Some(h.detail),
            _ => None,
        })
        .collect()
}

#[test]
fn an_approved_rule_runs_on_the_sealed_readings_until_it_is_paused() {
    let dir = tempfile::tempdir().unwrap();
    let config = config(dir.path());
    let book = crate::book::Kept;
    book.propose(
        &kyubi_collector::definitions_log::Writing::definitions(&config),
        "engineer",
        "Flag tank TK-201 above 80 degrees Celsius",
        RULE.as_bytes(),
        T0,
    )
    .unwrap();
    let view = book.rule(&config, "hot-tank").unwrap().view;
    book.record(
        &kyubi_collector::definitions_log::Writing::definitions(&config),
        "supervisor",
        &change(view, api::RuleChange::Send { version: 1 }),
        T0,
    )
    .unwrap();
    raw_log(&config, vec![snapshot(), reading(T0 + 1_000, 85)]);

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let sealed = runtime.block_on(async {
        let mut host = Running::open(&config, &owners(), Settings::shipped())
            .await
            .unwrap();
        // The health guard is on the bus as its governor, a keep engine.
        let levels = host.bus.look("health", "levels").unwrap().unwrap();
        assert!(levels.get("memory").is_some(), "{levels}");
        assert!(
            host.bus
                .states()
                .iter()
                .any(|s| s.name == "health" && s.class == kyubi_engine::Class::Keep)
        );
        let mut sealed = 0;
        for second in 2..6 {
            sealed += host.step(T0 + second * 1_000).await.unwrap();
        }
        host.close().await.unwrap();
        sealed
    });
    assert!(sealed > 0);
    let first = results(&config);
    assert!(first.iter().any(|r| r == "hot-tank:True"), "{first:?}");
    assert!(!first.iter().any(|r| r.starts_with("refused")), "{first:?}");
    // The Rules screen: firing now, the When card met, from the sealed results.
    let firing = book.rule(&config, "hot-tank").unwrap();
    assert_eq!(firing.rule.state, api::RuleState::Firing);
    // Since the result that first said so: the tick after the reading.
    assert_eq!(firing.rule.since_ms, Some(T0 + 2_000));
    assert_eq!(firing.when[0].now.as_deref(), Some("met"));
    assert_eq!(firing.when[0].state, api::CardState::Met);
    assert_eq!(
        book.rules(&config, 10).unwrap().items[0].state,
        api::RuleState::Firing
    );

    // A draft: what it would have done over the readings so far, never in the live log.
    let warm = RULE
        .replace("hot-tank", "warm-tank")
        .replace("temp > 80", "temp > 50");
    book.propose(
        &kyubi_collector::definitions_log::Writing::definitions(&config),
        "engineer",
        "Flag tank TK-201 above 50",
        warm.as_bytes(),
        T0,
    )
    .unwrap();
    let draft = book.rule(&config, "warm-tank").unwrap();
    assert_eq!(draft.rule.state, api::RuleState::Draft);
    let back = draft.would_have_fired.expect("a replay over the raw log");
    assert_eq!((back.days, back.at_ms), (1, vec![T0 + 1_000]));
    assert_eq!(results(&config), first, "the replay wrote nothing live");
    // Two versions compared: both replayed on the same sealed readings.
    book.propose(
        &kyubi_collector::definitions_log::Writing::definitions(&config),
        "engineer",
        "Flag tank TK-201 above 90",
        warm.replace("temp > 50", "temp > 90").as_bytes(),
        T0,
    )
    .unwrap();
    let compared = book.compare(&config, "warm-tank", 1, 2).unwrap();
    let fired = compared.fired.expect("both replayed");
    assert_eq!(
        (fired.days, fired.from, fired.to),
        (1, vec![T0 + 1_000], vec![])
    );
    assert_eq!(results(&config), first, "the comparison wrote nothing live");

    // Paused: a new hot reading gives no new result. A restart recovers, sealing nothing twice.
    let view = book.rule(&config, "hot-tank").unwrap().view;
    book.record(
        &kyubi_collector::definitions_log::Writing::definitions(&config),
        "supervisor",
        &change(view, api::RuleChange::Pause {}),
        T0 + 6_000,
    )
    .unwrap();
    raw_log(&config, vec![reading(T0 + 7_000, 95)]);
    runtime.block_on(async {
        let mut host = Running::open(&config, &owners(), Settings::shipped())
            .await
            .unwrap();
        for second in 8..12 {
            host.step(T0 + second * 1_000).await.unwrap();
        }
        host.close().await.unwrap();
    });
    assert_eq!(results(&config), first, "paused: nothing new");
}

/// Soak: an approved rule over a log that keeps growing. The bytes the rules engine holds stop
/// growing once its checkpoint window is full; an engine that keeps what it reads fails here.
#[test]
fn a_soak_shows_the_rules_engine_holds_bounded_memory() {
    let dir = tempfile::tempdir().unwrap();
    let config = config(dir.path());
    let book = crate::book::Kept;
    book.propose(
        &kyubi_collector::definitions_log::Writing::definitions(&config),
        "engineer",
        "Flag tank TK-201 above 80",
        RULE.as_bytes(),
        T0,
    )
    .unwrap();
    let view = book.rule(&config, "hot-tank").unwrap().view;
    book.record(
        &kyubi_collector::definitions_log::Writing::definitions(&config),
        "supervisor",
        &change(view, api::RuleChange::Send { version: 1 }),
        T0,
    )
    .unwrap();
    raw_log(&config, vec![snapshot()]);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let mut host = runtime
        .block_on(Running::open(&config, &owners(), Settings::shipped()))
        .unwrap();
    let mut most = Vec::new();
    let mut second = 1;
    for _window in 0..8 {
        let mut held = 0;
        for _ in 0..10 {
            raw_log(
                &config,
                vec![reading(T0 + second * 1_000, 70 + second % 20)],
            );
            second += 1;
            runtime.block_on(host.step(T0 + second * 1_000)).unwrap();
            let now = host.held();
            // The rules engine, and the health guard beside it (bounded: its unsealed events).
            assert_eq!(now.len(), 2, "{now:?}");
            let rules = now.iter().find(|(name, _)| name == "rules").unwrap().1;
            held = held.max(rules);
        }
        most.push(held);
    }
    runtime.block_on(host.close()).unwrap();
    assert!(most[0] > 0, "the soak measured nothing: {most:?}");
    let grows = most.windows(2).skip(2).all(|pair| pair[1] > pair[0]);
    assert!(!grows, "the rules engine's memory keeps growing: {most:?}");
    assert!(
        most[most.len() - 1] <= most[2].max(1) * 2,
        "the rules engine holds more and more: {most:?}"
    );
}
