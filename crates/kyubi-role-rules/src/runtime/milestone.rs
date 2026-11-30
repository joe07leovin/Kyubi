use super::*;
use kyubi_sql_sink::Database as _;
use serde_json::{Value, json};

struct Example {
    id: &'static str,
    sentence: &'static str,
    when: Value,
    condition: &'static str,
}

fn examples() -> Vec<Example> {
    vec![
        Example {
            id: "hot-change",
            sentence: "Flag TK-201 above 80 degrees Celsius when its temperature changes",
            when: json!({"on_change":["input_1"]}),
            condition: "input_1 > 80",
        },
        Example {
            id: "periodic",
            sentence: "Check TK-201 temperature every two seconds",
            when: json!({"every":"2s"}),
            condition: "input_1 > 0",
        },
        Example {
            id: "rising",
            sentence: "Flag TK-201 when its temperature rises above 80 degrees Celsius",
            when: json!({"on_rise":"input_1 > 80"}),
            condition: "true",
        },
        Example {
            id: "falling",
            sentence: "Flag TK-201 when its temperature falls back below 80 degrees Celsius",
            when: json!({"on_fall":"input_1 > 80"}),
            condition: "true",
        },
        Example {
            id: "band",
            sentence: "Watch TK-201 temperature with a high threshold of 80 and a reset below 40 degrees Celsius",
            when: json!({"hysteresis":{"on":"input_1 > 80","off":"input_1 < 40"}}),
            condition: "true",
        },
    ]
}

fn approved(config: &Path, runtime: &tokio::runtime::Runtime) {
    let book = crate::book::Kept;
    let writing = kyubi_collector::definitions_log::Writing::definitions(config);
    for case in examples() {
        let file = runtime
            .block_on(crate::rules_ask::tests::tank_draft(
                case.sentence,
                case.id,
                case.when,
                case.condition,
            ))
            .unwrap();
        let (id, version) = book
            .propose(&writing, "engineer", case.sentence, &file, T0)
            .unwrap();
        let view = book.rule(config, &id).unwrap();
        assert_eq!(view.rule.state, api::RuleState::Draft);
        let request = api::RuleChangeRequest {
            resource: api::RuleResource::Rule,
            candidate: api::Artifact {
                id: api::Name::new(id.as_str()).unwrap(),
                digest: view.view,
            },
            change: api::RuleChange::Send { version },
        };
        book.record(&writing, "supervisor", &request, T0).unwrap();
    }
}

#[test]
fn five_asked_rules_fire_on_the_simulator_after_review() {
    let dir = tempfile::tempdir().unwrap();
    let config = config(dir.path());
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    approved(&config, &runtime);
    raw_log(&config, vec![snapshot()]);
    let mut host = runtime
        .block_on(Running::open(&config, &owners(), Settings::shipped()))
        .unwrap();
    for (i, value) in [20, 90, 95, 30, 100, 10].into_iter().enumerate() {
        let at = T0 + (i as i64 + 1) * 1000;
        raw_log(&config, vec![reading(at, value)]);
        runtime.block_on(host.step(at)).unwrap();
    }
    runtime.block_on(host.close()).unwrap();
    let records = results(&config);
    for case in examples() {
        assert!(
            records.contains(&format!("{}:True", case.id)),
            "{}: {records:?}",
            case.id
        );
    }
}

/// A file-backed transaction port. Reopening it models losing the acknowledgement
/// after COMMIT, before the delivery host advances its bookmark.
struct Database(rusqlite::Connection);

#[async_trait::async_trait]
impl kyubi_sql_sink::Database for Database {
    async fn prepare(&mut self) -> Result<(), kyubi_sink_process::Error> {
        self.0
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS evidence(log TEXT,position TEXT,bytes TEXT,PRIMARY KEY(log,position))",
            )
            .map_err(kyubi_sql_sink::failure)
    }

    async fn begin(&mut self) -> Result<(), kyubi_sink_process::Error> {
        self.0
            .execute_batch("BEGIN")
            .map_err(kyubi_sql_sink::failure)
    }

    async fn put(&mut self, row: &kyubi_sql_sink::Row) -> Result<(), kyubi_sink_process::Error> {
        let values = rusqlite::params![row.log, row.position, row.evidence];
        self.0
            .execute("INSERT OR IGNORE INTO evidence VALUES (?1,?2,?3)", values)
            .map_err(kyubi_sql_sink::failure)?;
        self.0
            .query_row(
                "SELECT 1 FROM evidence WHERE log=?1 AND position=?2 AND bytes=?3",
                values,
                |_| Ok(()),
            )
            .map_err(kyubi_sql_sink::failure)
    }

    async fn commit(&mut self) -> Result<(), kyubi_sink_process::Error> {
        self.0
            .execute_batch("COMMIT")
            .map_err(kyubi_sql_sink::failure)
    }

    async fn rollback(&mut self) {
        self.0.execute_batch("ROLLBACK").unwrap();
    }
}

#[test]
fn a_week_of_captured_ticks_reproduces_the_database_evidence_after_redelivery() {
    let dir = tempfile::tempdir().unwrap();
    let config = config(dir.path());
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    approved(&config, &runtime);
    raw_log(&config, vec![snapshot()]);
    let settings = Settings::shipped();
    let page = settings.reads.page();
    let mut host = runtime
        .block_on(Running::open(&config, &owners(), settings.clone()))
        .unwrap();
    let day_ms = 86_400_000;
    for day in 0..=7 {
        for (index, value) in [20, 90, 30].into_iter().enumerate() {
            let at = T0 + day * day_ms + (index as i64 + 1) * 1000;
            raw_log(&config, vec![reading(at, value)]);
            runtime.block_on(host.step(at)).unwrap();
        }
    }
    let mut live = Vec::new();
    loop {
        let next = host
            .rules
            .rows_since_blocking(live.last().map(kyubi_core::Envelope::id), page)
            .unwrap();
        if next.is_empty() {
            break;
        }
        live.extend(next);
    }
    let ticks: Vec<_> = live
        .iter()
        .filter_map(|e| match e.record().open::<RulesRecord>()?.unwrap() {
            RulesRecord::Tick(t) => Some(t),
            _ => None,
        })
        .collect();
    assert!(ticks.last().unwrap().event_time - ticks.first().unwrap().event_time >= 7 * day_ms);
    let log = LogId {
        edge: host.raw.edge.clone(),
        kind: LogKind::Rules,
    };
    let channels = kyubi_collector::workspace::load(&config).unwrap();
    let model = Arc::new(SiteModel::new(&channels.context.pack.projection));
    let engine = fresh_engine(
        crate::runtime::plans::site(log.edge.as_str()).unwrap(),
        log.clone(),
        settings,
    )
    .unwrap();
    let replay = runtime
        .block_on(host::replay(engine, &ticks, &host.readers, model, page))
        .unwrap();
    assert!(!replay.derived_time);
    runtime.block_on(host.close()).unwrap();

    let checked = runtime
        .block_on(crate::runtime::replay::verify(
            &config,
            &owners(),
            ticks.last().unwrap().event_time,
        ))
        .unwrap();
    assert!(checked.ticks > 0 && checked.results > 0);
    let path = dir.path().join("evidence.sqlite");
    let mut database = Database(rusqlite::Connection::open(&path).unwrap());
    runtime.block_on(database.prepare()).unwrap();
    runtime
        .block_on(kyubi_sql_sink::deliver(&mut database, &log, live))
        .unwrap();
    drop(database);
    let mut database = Database(rusqlite::Connection::open(path).unwrap());
    runtime.block_on(database.prepare()).unwrap();
    // The evidence the database holds for a record: its log, position and sealed bytes.
    let key = |envelope: &kyubi_core::Envelope| {
        (
            log.genesis().to_string(),
            envelope.id().get().to_string(),
            kyubi_fs::hex::encode(&envelope.to_bytes()),
        )
    };
    // A different value at the same position fails inside the transaction: the stored evidence
    // of the first record is changed, and delivering that record again is refused.
    let first = &replay.records[0];
    let (first_log, first_position, first_bytes) = key(first);
    database
        .0
        .execute(
            "UPDATE evidence SET bytes=?3 WHERE log=?1 AND position=?2",
            rusqlite::params![first_log, first_position, format!("{first_bytes}0")],
        )
        .unwrap();
    assert!(
        runtime
            .block_on(kyubi_sql_sink::deliver(
                &mut database,
                &log,
                vec![first.clone()]
            ))
            .is_err()
    );
    database
        .0
        .execute(
            "UPDATE evidence SET bytes=?3 WHERE log=?1 AND position=?2",
            rusqlite::params![first_log, first_position, first_bytes],
        )
        .unwrap();
    let stored: i64 = database
        .0
        .query_row("SELECT count(*) FROM evidence", [], |row| row.get(0))
        .unwrap();
    assert_eq!(stored, i64::try_from(replay.records.len()).unwrap());
    for envelope in &replay.records {
        let (log_id, position, evidence) = key(envelope);
        let bytes: String = database
            .0
            .query_row(
                "SELECT bytes FROM evidence WHERE log=? AND position=?",
                rusqlite::params![log_id, position],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(bytes, evidence);
    }
    runtime
        .block_on(kyubi_sql_sink::deliver(&mut database, &log, replay.records))
        .unwrap();
    let after: i64 = database
        .0
        .query_row("SELECT count(*) FROM evidence", [], |row| row.get(0))
        .unwrap();
    assert_eq!(after, stored);
}

#[test]
fn previewed_rule_fires_on_a_new_reading_and_its_screen_time_identifies_the_sql_row() {
    use kyubi_rules_contract::rules::ResultTruth;

    let dir = tempfile::tempdir().unwrap();
    let config = config(dir.path());
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let case = examples().remove(0);
    let file = runtime
        .block_on(crate::rules_ask::tests::tank_draft(
            case.sentence,
            case.id,
            case.when,
            case.condition,
        ))
        .unwrap();
    let writing = kyubi_collector::definitions_log::Writing::definitions(&config);
    let book = crate::book::Kept;
    raw_log(
        &config,
        vec![snapshot(), reading(T0 + 1000, 90), reading(T0 + 2000, 20)],
    );
    let (id, version) = book
        .propose(&writing, "engineer", case.sentence, &file, T0 + 2000)
        .unwrap();
    let draft = book.rule(&config, &id).unwrap();
    assert_eq!(draft.rule.state, api::RuleState::Draft);
    assert_eq!(draft.would_have_fired.unwrap().at_ms, vec![T0 + 1000]);
    assert!(draft.approved_by.is_none());

    let request = api::RuleChangeRequest {
        resource: api::RuleResource::Rule,
        candidate: api::Artifact {
            id: api::Name::new(id.as_str()).unwrap(),
            digest: draft.view,
        },
        change: api::RuleChange::Send { version },
    };
    book.record(&writing, "supervisor", &request, T0 + 3000)
        .unwrap();
    let settings = Settings::shipped();
    let page = settings.reads.page();
    let mut host = runtime
        .block_on(Running::open(&config, &owners(), settings))
        .unwrap();
    runtime.block_on(host.step(T0 + 4000)).unwrap();
    let reviewed = book.rule(&config, &id).unwrap();
    assert_eq!(reviewed.approved_by.as_deref(), Some("supervisor"));
    assert_ne!(reviewed.rule.state, api::RuleState::Firing);
    let fresh = T0 + 5000;
    raw_log(&config, vec![reading(fresh, 95)]);
    runtime.block_on(host.step(fresh)).unwrap();
    // The screen is a detached WAL reader. Its visible head advances on the
    // writer's real acknowledgement interval, independently of simulated time.
    let mut screen = book.rule(&config, &id).unwrap();
    for second in 1..=5 {
        if screen.rule.state == api::RuleState::Firing {
            break;
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
        runtime.block_on(host.step(fresh + second * 1000)).unwrap();
        screen = book.rule(&config, &id).unwrap();
    }
    assert_eq!(screen.rule.state, api::RuleState::Firing);
    let since = screen.rule.since_ms.unwrap();
    assert!(since >= fresh);
    let log = LogId {
        edge: host.raw.edge.clone(),
        kind: LogKind::Rules,
    };
    let rows = host.rules.rows_since_blocking(None, page).unwrap();
    let fired = rows
        .iter()
        .find(|row| {
            matches!(
                row.record().open::<RulesRecord>().transpose().unwrap(),
                Some(RulesRecord::RuleResult(result)) if result.rule_id.as_str() == id.as_str()
                    && result.truth == ResultTruth::True && result.event_time == since
            )
        })
        .expect("sealed firing shown on the Rules screen");
    let key = (
        log.genesis().to_string(),
        fired.id().get().to_string(),
        kyubi_fs::hex::encode(&fired.to_bytes()),
    );
    let path = dir.path().join("evidence.sqlite");
    let mut database = Database(rusqlite::Connection::open(&path).unwrap());
    runtime.block_on(database.prepare()).unwrap();
    runtime
        .block_on(kyubi_sql_sink::deliver(&mut database, &log, rows))
        .unwrap();
    drop(database);
    let stored: String = rusqlite::Connection::open(path)
        .unwrap()
        .query_row(
            "SELECT bytes FROM evidence WHERE log=? AND position=?",
            rusqlite::params![key.0, key.1],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(stored, key.2);
    runtime.block_on(host.close()).unwrap();
}
