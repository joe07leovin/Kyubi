//! Site-owned tables through the shared transaction suite and independent SQL/catalog peer.
#![allow(clippy::unwrap_used)]
use async_trait::async_trait;
use kyubi_sink_process::Error;
use kyubi_sql_sink::{
    Database, Driver as SqlDriver, Param, Parameters, deliver,
    layout::Layout,
    profile::{Planned, SqlPlan},
};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::{Arc, Mutex},
};
struct Peer {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}
impl Drop for Peer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
#[derive(Clone)]
struct Driver(Arc<Mutex<Peer>>);
impl Driver {
    fn request(&self, value: Value) -> Result<Option<String>, Error> {
        let mut peer = self.0.lock().unwrap();
        writeln!(peer.input, "{value}").unwrap();
        peer.input.flush().unwrap();
        let mut line = String::new();
        peer.output.read_line(&mut line).unwrap();
        let response: Value = serde_json::from_str(&line).unwrap();
        if let Some(error) = response["error"].as_str() {
            return Err(kyubi_sql_sink::answered(
                response["code"].as_str().unwrap(),
                error,
            ));
        }
        Ok(response["value"].as_str().map(str::to_owned))
    }
    fn admin(&self, sql: &str) -> Option<String> {
        self.request(json!({"admin":sql})).unwrap()
    }
}
/// The shipped PostgreSQL format's writer, open on the sample log.
fn writer() -> kyubi_clr::writer::Writer {
    let mut writer = kyubi_clr::writer::Writer::shipped("readable-row@5").unwrap();
    writer.open(kyubi_core::testing::sample_log());
    writer
}
#[async_trait]
impl SqlDriver for Driver {
    fn parameters(&mut self) -> Option<&mut dyn Parameters> {
        Some(self)
    }
    async fn scalar(&mut self, sql: &str) -> Result<Option<String>, Error> {
        self.query_bound(sql, &[]).await
    }
    async fn statement(&mut self, sql: &str) -> Result<(), Error> {
        self.query(sql, &[]).await.map(|_| ())
    }
}
#[async_trait]
impl Parameters for Driver {
    async fn execute_bound(&mut self, sql: &str, params: &[Param]) -> Result<(), Error> {
        self.query_bound(sql, params).await.map(|_| ())
    }
    async fn query_bound(&mut self, sql: &str, params: &[Param]) -> Result<Option<String>, Error> {
        let values: Vec<Value> = params
            .iter()
            .map(|p| match p {
                Param::Null => Value::Null,
                Param::Text(v) => json!(v),
                Param::Integer(v) => json!(v),
                Param::Unsigned(v) => json!(v),
                Param::Float(v) => json!(v),
                Param::Bool(v) => json!(i64::from(*v)),
                Param::Bytes(v) => json!(v),
            })
            .collect();
        self.request(json!({"sql":sql,"params":values}))
    }
}
fn fixture() -> (Planned<Driver>, Driver, SqlPlan, Layout) {
    let plan_text = include_str!("../../../connectors/native-postgres/sql.toml");
    let plan: SqlPlan = toml::from_str(plan_text).unwrap();
    let mut text: toml::Value = toml::from_str(include_str!("../layouts/context.toml")).unwrap();
    text.as_table_mut()
        .unwrap()
        .insert("existing".into(), true.into());
    text.as_table_mut().unwrap().remove("derive");
    // All context tables are site-owned; map identities and references through site keys.
    let lookup = |table: &str, source: &str| {
        toml::Value::try_from(json!({"table":table,"key":"site_key","natural":"tag","source":source,"approved_by":"fixture reviewer"})).unwrap()
    };
    for table in text["context"].as_array_mut().unwrap() {
        table
            .as_table_mut()
            .unwrap()
            .insert("existing".into(), true.into());
        let entity = table["entity"].as_str().unwrap().to_owned();
        let lookups = match entity.as_str() {
            "asset" => vec![("id", lookup("equipment_keys", "label"))],
            "point" => vec![
                ("id", lookup("signal_keys", "label")),
                ("asset", lookup("equipment_keys", "asset.label")),
            ],
            "part" => vec![
                ("parent", lookup("equipment_keys", "parent.label")),
                ("child", lookup("equipment_keys", "child.label")),
            ],
            _ => unreachable!(),
        };
        table.as_table_mut().unwrap().insert(
            "lookups".into(),
            toml::Value::Table(lookups.into_iter().map(|(k, v)| (k.into(), v)).collect()),
        );
    }
    for column in text["column"].as_array_mut().unwrap() {
        if column["field"].as_str() == Some("point_identity") {
            column
                .as_table_mut()
                .unwrap()
                .insert("lookup".into(), lookup("signal_keys", "point"));
            column
                .as_table_mut()
                .unwrap()
                .insert("lookup_source".into(), "point".into());
        }
    }
    let layout = Layout::parse(&toml::to_string(&text).unwrap()).unwrap();
    let mut child = Command::new(std::env::var_os("KYUBI_TEST_PLUGIN_PYTHON").unwrap())
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/database_fixture.py"
        ))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let output = BufReader::new(child.stdout.take().unwrap());
    // Populate the lookup tables from the fixture's confirmed values, with unrelated site keys.
    let evidence = kyubi_context_contract::testing::evidence();
    let mut labels = std::collections::BTreeSet::new();
    let mut signals = std::collections::BTreeSet::new();
    for envelope in &evidence {
        if let Some(s) = envelope
            .record()
            .open::<kyubi_context_contract::context_rows::Snapshot>()
            .map(Result::unwrap)
        {
            for thing in &s.things {
                if let Some(Some(label)) = thing.fields.get("label") {
                    if thing.entity == "asset" {
                        labels.insert(label.clone());
                    } else if thing.entity == "point" {
                        signals.insert(label.clone());
                    }
                }
            }
        }
    }
    for envelope in &evidence {
        let row = kyubi_sql_sink::Row::from_envelope(&kyubi_core::testing::sample_log(), envelope)
            .unwrap();
        if let Some(point) = row.readable.point {
            signals.insert(point);
        }
    }
    let mut seed = vec![
        "CREATE TABLE equipment_keys(site_key TEXT PRIMARY KEY, tag TEXT UNIQUE)".to_owned(),
        "CREATE TABLE signal_keys(site_key TEXT PRIMARY KEY, tag TEXT UNIQUE)".into(),
    ];
    for (index, label) in labels.iter().enumerate() {
        seed.push(format!(
            "INSERT INTO equipment_keys VALUES ('site-{index}','{}')",
            label.replace('\'', "''")
        ));
    }
    // The fixture's point label and native address identify the same existing site point.
    for (index, label) in signals.iter().enumerate() {
        seed.push(format!(
            "INSERT INTO signal_keys VALUES ('signal-{index}','{}')",
            label.replace('\'', "''")
        ));
    }
    // The site made the format's tables itself, from the statements the output shows.
    let rows =
        kyubi_sql_sink::rows::RowTables::new(writer().profile(), "postgresql", &plan, "fixture")
            .unwrap();
    for table in rows.tables() {
        let bindings = rows.bindings(table).unwrap();
        seed.push(format!(
            "CREATE TABLE {} ({}, PRIMARY KEY({}))",
            table.name, bindings["definitions"], bindings["keys"]
        ));
    }
    writeln!(input,"{}",json!({"plan":toml::from_str::<toml::Value>(plan_text).unwrap(),"layout":text,"base":"fixture","seed":seed})).unwrap();
    input.flush().unwrap();
    let driver = Driver(Arc::new(Mutex::new(Peer {
        child,
        input,
        output,
    })));
    (
        Planned::with_layout(
            driver.clone(),
            plan.clone(),
            layout.clone(),
            "fixture",
            writer(),
        )
        .unwrap(),
        driver,
        plan,
        layout,
    )
}
#[tokio::test]
async fn catalog_proposals_and_missing_or_changed_site_columns_recover_without_half_rows() {
    let (mut database, mut peer, plan, layout) = fixture();
    database.prepare().await.unwrap();
    let catalog = kyubi_sql_sink::existing::discover(
        &mut peer,
        &plan,
        std::num::NonZeroUsize::new(20).unwrap(),
    )
    .await
    .unwrap();
    let snapshot = kyubi_context_contract::testing::evidence()
        .into_iter()
        .find_map(|e| {
            e.record()
                .open::<kyubi_context_contract::context_rows::Snapshot>()
                .map(Result::unwrap)
        })
        .unwrap();
    let proposals = kyubi_sql_sink::existing::propose(&snapshot.schema, &catalog, &plan);
    assert!(!proposals.is_empty());
    assert!(proposals.iter().all(|p| !p.approved));
    peer.admin("ALTER TABLE fixture_assets RENAME COLUMN label TO renamed");
    let log = kyubi_core::testing::sample_log();
    let error = deliver(
        &mut database,
        &log,
        kyubi_context_contract::testing::evidence(),
    )
    .await
    .unwrap_err();
    assert!(error.to_string().contains("label"));
    assert_eq!(peer.admin("SELECT COUNT(*) FROM fixture"), Some("0".into()));
    peer.admin("ALTER TABLE fixture_assets RENAME COLUMN renamed TO label");
    peer.admin("ALTER TABLE fixture_assets RENAME TO parked_assets");
    assert!(
        deliver(
            &mut database,
            &log,
            kyubi_context_contract::testing::evidence()
        )
        .await
        .unwrap_err()
        .to_string()
        .contains("fixture_assets")
    );
    let table = &layout.context[0];
    let definitions = table
        .columns
        .iter()
        .map(|(role, column)| {
            format!(
                "{column} {}",
                if role == "label" {
                    "VARCHAR(1)"
                } else {
                    &plan.types[&table.types[role]]
                }
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    peer.admin(&format!(
        "CREATE TABLE fixture_assets ({definitions},PRIMARY KEY(log,id,version))"
    ));
    let error = deliver(
        &mut database,
        &log,
        kyubi_context_contract::testing::evidence(),
    )
    .await
    .unwrap_err()
    .to_string();
    assert!(error.contains("column label: expected TEXT"), "{error}");
    assert_eq!(peer.admin("SELECT COUNT(*) FROM fixture"), Some("0".into()));
    peer.admin("DROP TABLE fixture_assets");
    peer.admin("ALTER TABLE parked_assets RENAME TO fixture_assets");
    deliver(
        &mut database,
        &log,
        kyubi_context_contract::testing::evidence(),
    )
    .await
    .unwrap();
    let table = &layout.context[0];
    assert!(table.existing);
    assert_eq!(peer.admin("SELECT COUNT(*) FROM fixture"), Some("5".into()));
    let mut added = layout.clone();
    added.context.retain(|table| table.entity != "part");
    let point = added
        .context
        .iter_mut()
        .find(|table| table.entity == "point")
        .unwrap();
    point.table = "later_points".into();
    let definitions = point
        .columns
        .iter()
        .map(|(role, column)| format!("{column} {}", plan.types[&point.types[role]]))
        .collect::<Vec<_>>()
        .join(",");
    peer.admin(&format!(
        "CREATE TABLE later_points ({definitions},PRIMARY KEY(log,id,version))"
    ));
    let mut destination =
        Planned::with_layout(peer.clone(), plan, added, "fixture", writer()).unwrap();
    destination.prepare().await.unwrap();
    deliver(
        &mut destination,
        &log,
        kyubi_context_contract::testing::evidence(),
    )
    .await
    .unwrap();
    assert_eq!(
        peer.admin("SELECT COUNT(*) FROM later_points"),
        Some("2".into())
    );
    assert_eq!(
        peer.admin("SELECT COUNT(*) FROM fixture_parts"),
        Some("1".into())
    );
    assert_eq!(peer.admin("SELECT COUNT(*) FROM fixture"), Some("5".into()));
}
#[tokio::test]
async fn site_keys_load_replay_and_trigger_refusal_use_shared_delivery() {
    let (mut database, peer, _, _) = fixture();
    database.prepare().await.unwrap();
    let log = kyubi_core::testing::sample_log();
    let context = kyubi_context_contract::testing::evidence();
    deliver(&mut database, &log, context.clone()).await.unwrap();
    deliver(&mut database, &log, context).await.unwrap();
    assert_eq!(
        peer.admin("SELECT COUNT(*) FROM fixture_points WHERE id NOT LIKE 'signal-%'"),
        Some("0".into())
    );
    let mut previous = *kyubi_context_contract::testing::evidence()
        .last()
        .unwrap()
        .hash();
    let mut batch = Vec::new();
    for index in 6..10006 {
        let envelope = kyubi_core::Envelope::seal(
            kyubi_core::SeqId::new(index).unwrap(),
            previous,
            kyubi_context_contract::testing::reading(1500, index as i64, true),
        );
        previous = *envelope.hash();
        batch.push(envelope);
        if batch.len() == 100 {
            deliver(&mut database, &log, std::mem::take(&mut batch))
                .await
                .unwrap();
        }
    }
    assert_eq!(
        peer.admin("SELECT COUNT(*) FROM fixture WHERE CAST(position AS INTEGER)>=6"),
        Some("10000".into())
    );
    // Every reading is the format's row; the plant model's tables keep the site's own keys.
    assert_eq!(
        peer.admin("SELECT COUNT(*) FROM fixture_readings_v5 WHERE CAST(position AS INTEGER)>=6"),
        Some("10000".into())
    );
    peer.admin("CREATE TRIGGER refuse_site_row BEFORE INSERT ON fixture_readings_v5 WHEN NEW.value_i64=123456 BEGIN SELECT RAISE(ABORT,'site rejects value'); END");
    let refused = kyubi_core::Envelope::seal(
        kyubi_core::SeqId::new(10006).unwrap(),
        previous,
        kyubi_context_contract::testing::reading(1500, 123456, true),
    );
    let error = deliver(&mut database, &log, vec![refused])
        .await
        .unwrap_err();
    assert!(matches!(error, Error::Refused { .. }));
    assert_eq!(
        peer.admin("SELECT COUNT(*) FROM fixture WHERE position='10006'"),
        Some("0".into())
    );
}

#[tokio::test]
async fn append_only_removal_is_a_tombstone_and_equal_times_require_ordering() {
    let (mut database, peer, _, _) = fixture();
    database.prepare().await.unwrap();
    let log = kyubi_core::testing::sample_log();
    let evidence = kyubi_context_contract::testing::evidence();
    deliver(&mut database, &log, evidence.clone())
        .await
        .unwrap();
    let Some(previous) = evidence[3]
        .record()
        .open::<kyubi_context_contract::context_rows::Snapshot>()
        .map(Result::unwrap)
    else {
        panic!("context fixture");
    };
    let mut removed = previous.clone();
    removed.version = "removed".into();
    removed.valid_from = 3000;
    removed.current.clear();
    removed.closed.clear();
    removed.things.clear();
    removed.transition(Some(&previous)).unwrap();
    let envelope = kyubi_core::Envelope::seal(
        kyubi_core::SeqId::new(6).unwrap(),
        *evidence.last().unwrap().hash(),
        kyubi_core::Record::of(&removed).unwrap(),
    );
    peer.admin("CREATE TRIGGER ignore_removal BEFORE INSERT ON fixture_points WHEN NEW.valid_from=NEW.valid_to BEGIN SELECT RAISE(IGNORE); END");
    assert!(
        deliver(&mut database, &log, vec![envelope.clone()])
            .await
            .unwrap_err()
            .to_string()
            .contains("readback differs")
    );
    assert_eq!(
        peer.admin("SELECT COUNT(*) FROM fixture WHERE position='6'"),
        Some("0".into())
    );
    peer.admin("DROP TRIGGER ignore_removal");
    deliver(&mut database, &log, vec![envelope.clone()])
        .await
        .unwrap();
    deliver(&mut database, &log, vec![envelope]).await.unwrap();
    assert_eq!(
        peer.admin("SELECT COUNT(*) FROM fixture_points WHERE valid_from=3000 AND valid_to=3000"),
        Some("1".into())
    );
    assert_eq!(peer.admin("SELECT COUNT(*) FROM fixture_points p WHERE p.valid_to IS NULL AND NOT EXISTS(SELECT 1 FROM fixture_points n WHERE n.id=p.id AND n.valid_from>p.valid_from)"),Some("0".into()));
    let mut simultaneous =
        kyubi_context_contract::testing::snapshot("simultaneous", 2000, "changed");
    simultaneous.transition(Some(&previous)).unwrap();
    let row = kyubi_sql_sink::Row {
        folded: false,
        site: log.edge.to_string(),
        site_name: None,
        log_name: log.to_string(),
        log: "fixture".into(),
        position: "7".into(),
        evidence: "fixture".into(),
        readable: kyubi_sql_sink::Readable::from_envelope(&evidence[0]),
        context: Some(simultaneous),
        typed: Vec::new(),
    };
    let (_, _, plan, mut layout) = fixture();
    let error =
        kyubi_sql_sink::context_layout::statements(&layout, "fixture", &plan, &row).unwrap_err();
    assert!(error.to_string().contains("sequence column"));
    for table in &mut layout.context {
        table
            .columns
            .insert("sequence".into(), "event_sequence".into());
        table.types.insert("sequence".into(), "unsigned".into());
    }
    kyubi_sql_sink::context_layout::statements(&layout, "fixture", &plan, &row).unwrap();
}
