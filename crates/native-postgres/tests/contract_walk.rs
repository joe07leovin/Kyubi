//! The mapping contract against a real PostgreSQL server (the installed major, through
//! connectors/native-postgres/real_server.py): two outputs deliver; a mapped column is dropped on
//! one output's table, and only that output pauses with "contract broken: ..." while the other
//! keeps delivering; the column is restored and the paused output resumes from its bookmark, in
//! order, with nothing lost. EXAMPLE data only.
//! Run: cargo test -p native-postgres --test contract_walk -- --ignored --nocapture
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]
use async_trait::async_trait;
use kyubi_adapter_contract::adapter_sink::{DeliveryPolicy, DescribedField, PositionStore};
use kyubi_core::{LogId, LogReplay, LogStore, SeqId, Sink, testing::InMemoryLogStore};
use kyubi_credentials::{CredentialValues, SecretValue};
use kyubi_sink_process::server::Backend;
use kyubi_sink_process::{
    ContractCheck, Delivery, DeliveryFactory, Error, FilePositions, ProcessSink,
};
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

struct Server(Child);
impl Drop for Server {
    fn drop(&mut self) {
        drop(self.0.stdin.take());
        let _ = self.0.wait();
    }
}

/// A PostgreSQL bin folder (holding initdb, pg_ctl, psql): the one `KYUBI_TEST_POSTGRES_BIN`
/// names, else an installed major under /usr/lib/postgresql.
fn postgres_bin() -> Option<std::path::PathBuf> {
    if let Some(bin) = std::env::var_os("KYUBI_TEST_POSTGRES_BIN") {
        return Some(bin.into());
    }
    std::fs::read_dir("/usr/lib/postgresql")
        .ok()?
        .flatten()
        .map(|e| e.path().join("bin"))
        .find(|p| p.join("initdb").exists())
}

const NO_POSTGRES: &str =
    "no PostgreSQL: set KYUBI_TEST_POSTGRES_BIN to its bin folder (holding initdb, pg_ctl, psql)";

fn start() -> Option<(Server, u16)> {
    let bin = postgres_bin()?;
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let script = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../connectors/native-postgres/real_server.py"
    );
    let python = std::env::var("KYUBI_TEST_PLUGIN_PYTHON").unwrap_or_else(|_| "python3".into());
    let mut child = Command::new(python)
        .arg(script)
        .arg(&bin)
        .arg(port.to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    assert!(line.starts_with("READY"), "{line}");
    Some((Server(child), port))
}

fn conninfo(port: u16) -> String {
    format!("host=127.0.0.1 port={port} dbname=example user=owner password=owner-pass")
}

/// One output: the real package backend, opened on its own table.
struct Session(kyubi_sql_sink::Sql<'static, native_postgres::Postgres>);
#[async_trait]
impl Delivery for Session {
    async fn deliver(&mut self, envelopes: Vec<Vec<u8>>) -> Result<SeqId, Error> {
        let batch = kyubi_adapter_contract::adapter_sink::decode_chain(&envelopes)
            .map_err(|_| Error::Protocol)?;
        self.0.deliver(batch).await
    }
    async fn describe(&mut self, only: Vec<String>) -> Result<Option<Vec<DescribedField>>, Error> {
        self.0.describe(only).await.map(Some)
    }
    async fn close(&mut self) -> Result<(), Error> {
        self.0.close().await
    }
}
struct Factory {
    port: u16,
    table: &'static str,
}
#[async_trait]
impl DeliveryFactory for Factory {
    async fn open(&self, log: &LogId) -> Result<Box<dyn Delivery>, Error> {
        let mut sink =
            kyubi_sql_sink::Sql::<native_postgres::Postgres>::new(&native_postgres::DOCUMENTS);
        sink.open(
            log.clone(),
            settings(self.port, self.table),
            vec![],
            owner(),
        )
        .await?;
        Ok(Box::new(Session(sink)))
    }
}
/// The signed contract maps `<table>_readings_v4.value_f64`: the target must still have it.
struct Maps(String);
impl ContractCheck for Maps {
    fn cite(&self) -> String {
        "example-db@1".into()
    }
    fn describe_every(&self) -> Duration {
        Duration::ZERO
    }
    fn describe_patience(&self) -> Duration {
        // The real server always answers in this walk; a silence would be a fault to see.
        Duration::from_secs(3600)
    }
    fn containers(&self) -> Vec<String> {
        vec![self.0.clone()]
    }
    fn check(&self, fields: &[DescribedField]) -> Result<(), String> {
        let mapped = format!("{}.value_f64", self.0);
        if fields.iter().any(|f| f.name == mapped) {
            Ok(())
        } else {
            Err(format!("contract broken: `{mapped}` is gone"))
        }
    }
}

fn sink(name: &str, port: u16, table: &'static str, dir: &std::path::Path) -> ProcessSink {
    let policy: DeliveryPolicy = toml::from_str(kyubi_config::installed_sinks::DEFAULTS).unwrap();
    let host = kyubi_config::installed_sinks::destination_host(None, name).unwrap();
    let positions: Arc<dyn PositionStore> = Arc::new(FilePositions::new(dir.join(name)));
    ProcessSink::new(
        name.into(),
        policy,
        host,
        Arc::new(Factory { port, table }),
        positions,
    )
    .unwrap()
    .contracted(Arc::new(Maps(format!("{table}_readings_v4"))))
}

fn settings(port: u16, table: &str) -> kyubi_adapter_contract::connection_setup::SetupDraft {
    let mut settings = native_postgres::DOCUMENTS
        .declaration()
        .unwrap()
        .initial_draft()
        .unwrap();
    for (k, v) in [
        ("host", "127.0.0.1".to_owned()),
        ("port", port.to_string()),
        ("database", "example".to_owned()),
        ("tls", "disabled".to_owned()),
        ("table", table.to_owned()),
    ] {
        settings.values.insert(k.into(), v);
    }
    settings
}

fn owner() -> CredentialValues {
    let mut credentials = CredentialValues::new();
    for (field, value) in [("username", "owner"), ("password", "owner-pass")] {
        credentials.insert(
            field.into(),
            SecretValue::new(value.into(), std::num::NonZeroUsize::new(256).unwrap()).unwrap(),
        );
    }
    credentials
}

/// The output opened on a site-owned database: the shipped rows-only layout, its tables the
/// site's own (`existing`), as a reviewed site layout says.
async fn site_owned(
    port: u16,
    table: &str,
) -> kyubi_sql_sink::profile::Planned<native_postgres::Postgres> {
    use kyubi_sql_sink::Connect;
    let settings = settings(port, table);
    let plan = native_postgres::DOCUMENTS.sql_plan().unwrap().unwrap();
    let (driver, _) = native_postgres::Postgres::connect_profile(&settings, &owner(), &plan)
        .await
        .unwrap();
    let mut layout = kyubi_sql_sink::layout::Layout::parse(include_str!(
        "../../kyubi-sql-sink/layouts/default.toml"
    ))
    .unwrap();
    layout.existing = true;
    let mut writer = kyubi_sql_sink::writer(&native_postgres::DOCUMENTS, &settings).unwrap();
    writer.open(kyubi_core::testing::sample_log());
    kyubi_sql_sink::profile::Planned::with_layout(driver, plan, layout, table, writer).unwrap()
}

/// `count` sealed readings of one example channel (f64), from position 1.
fn readings(log: &LogId, count: u32) -> Vec<kyubi_core::Envelope> {
    use kyubi_core::{
        ChannelAddress, DeviceId, MonoNs, Payload, PayloadEncoding, RawReading, Record, RunId,
        SourceChannel, TimestampMs,
    };
    let mut chain = kyubi_core::Chain::new(log.clone());
    (1..=count)
        .map(|n| {
            chain
                .append(Record::RawPayload(RawReading {
                    channel: SourceChannel {
                        device: DeviceId::new("example-plc").unwrap(),
                        adapter: "example".into(),
                        address: ChannelAddress::new("level").unwrap(),
                        encoding: PayloadEncoding::F64Be,
                    },
                    payload: Payload::from(f64::from(n).to_be_bytes().to_vec()),
                    run: RunId::new(1),
                    t_wall: TimestampMs::new(1_700_000_000_000 + i64::from(n)),
                    t_mono: MonoNs::new(u64::from(n)),
                    t_origin: None,
                    source_id: None,
                    source_quality: None,
                    late: None,
                }))
                .unwrap()
        })
        .collect()
}

async fn rows(client: &tokio_postgres::Client, table: &str) -> i64 {
    client
        .query_one(&format!("SELECT count(*) FROM {table}"), &[])
        .await
        .unwrap()
        .get(0)
}

#[tokio::test]
#[ignore = "needs an installed PostgreSQL (KYUBI_TEST_POSTGRES_BIN)"]
async fn a_dropped_mapped_column_pauses_only_that_output_and_it_resumes_from_its_bookmark() {
    let Some((_server, port)) = start() else {
        panic!("{NO_POSTGRES}");
    };
    let dir = tempfile::tempdir().unwrap();
    let mut log = InMemoryLogStore::new(kyubi_core::testing::sample_log());
    log.append(kyubi_core::testing::sample_records(1..4))
        .await
        .unwrap();
    let (mut a, mut b) = (
        sink("example-a", port, "example_a", dir.path()),
        sink("example-b", port, "example_b", dir.path()),
    );
    let fa = Factory {
        port,
        table: "example_a",
    };
    let fb = Factory {
        port,
        table: "example_b",
    };
    let mut sa = fa.open(log.log()).await.unwrap();
    let mut sb = fb.open(log.log()).await.unwrap();
    while a.turn(&mut log, &mut *sa).await.unwrap() {}
    while b.turn(&mut log, &mut *sb).await.unwrap() {}
    let (client, connection) = tokio_postgres::connect(&conninfo(port), tokio_postgres::NoTls)
        .await
        .unwrap();
    let task = tokio::spawn(connection);
    assert_eq!(rows(&client, "example_a").await, 3);
    // The mapped column is dropped on example-a's table; more records arrive.
    client
        .batch_execute("ALTER TABLE example_a_readings_v4 DROP COLUMN value_f64")
        .await
        .unwrap();
    log.append(kyubi_core::testing::sample_records(4..7))
        .await
        .unwrap();
    let paused = a.turn(&mut log, &mut *sa).await.unwrap_err();
    assert!(
        matches!(&paused, Error::Paused(why) if why.starts_with("contract broken:")),
        "{paused}"
    );
    assert_eq!(a.position().map(SeqId::get), Some(3), "the bookmark holds");
    assert_eq!(
        rows(&client, "example_a").await,
        3,
        "nothing sent in a wrong shape"
    );
    // The other output keeps delivering.
    while b.turn(&mut log, &mut *sb).await.unwrap() {}
    assert_eq!(rows(&client, "example_b").await, 6);
    // Restored: example-a resumes from its bookmark, nothing lost or repeated.
    client
        .batch_execute("ALTER TABLE example_a_readings_v4 ADD COLUMN value_f64 double precision")
        .await
        .unwrap();
    while a.turn(&mut log, &mut *sa).await.unwrap() {}
    assert_eq!(a.position().map(SeqId::get), Some(6));
    assert_eq!(rows(&client, "example_a").await, 6);
    let positions: Vec<String> = client
        .query(
            "SELECT position::text FROM example_a ORDER BY position",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|r| r.get::<_, String>(0))
        .collect();
    assert_eq!(positions, ["1", "2", "3", "4", "5", "6"]);
    task.abort();
    println!(
        "real PostgreSQL: example-a paused on a dropped mapped column, example-b kept delivering, example-a resumed from 3 to 6"
    );
}

#[tokio::test]
#[ignore = "needs an installed PostgreSQL (KYUBI_TEST_POSTGRES_BIN)"]
async fn a_changed_line_changes_the_column_written_and_what_arrived_reads_it_back() {
    let Some((_server, port)) = start() else {
        panic!("{NO_POSTGRES}");
    };
    let log = kyubi_core::testing::sample_log();
    let factory = Factory {
        port,
        table: "example_m",
    };
    let mut sink =
        kyubi_sql_sink::Sql::<native_postgres::Postgres>::new(&native_postgres::DOCUMENTS);
    sink.open(log.clone(), settings(port, factory.table), vec![], owner())
        .await
        .unwrap();
    let line = |part: &str, field: &str| kyubi_adapter_contract::adapter_sink::MappedLine {
        part: part.into(),
        field: field.into(),
        layout_column: false,
    };
    // A line names a column the format does not write: the rows are the format's, never
    // reshaped, so no such column is made.
    sink.lines(vec![
        line("value", "example_m_readings_v4.measured"),
        line("signal", "example_m_readings_v4.point"),
        line("time", "example_m_readings_v4.source_time_ms"),
    ]);
    sink.deliver(kyubi_core::testing::sealed_chain(&log, 3))
        .await
        .unwrap();
    let (client, connection) = tokio_postgres::connect(&conninfo(port), tokio_postgres::NoTls)
        .await
        .unwrap();
    let task = tokio::spawn(connection);
    let columns: Vec<String> = client
        .query(
            "SELECT column_name::text FROM information_schema.columns WHERE table_name = 'example_m_readings_v4'",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|r| r.get::<_, String>(0))
        .collect();
    assert!(!columns.contains(&"measured".to_owned()), "{columns:?}");
    assert!(columns.contains(&"value_f64".to_owned()), "{columns:?}");
    let (items, _) = sink
        .arrived(std::num::NonZeroUsize::new(2).unwrap(), None)
        .await
        .unwrap();
    assert_eq!(items.len(), 2);
    assert!(items[0].text.contains("\"position\""), "{}", items[0].text);
    task.abort();
    sink.close().await.unwrap();
    println!(
        "real PostgreSQL: a line naming `measured` reshaped nothing; What arrived read back {} rows",
        items.len()
    );
}

#[tokio::test]
#[ignore = "needs an installed PostgreSQL (KYUBI_TEST_POSTGRES_BIN)"]
async fn readable_names_rename_keeping_rows_and_history_tables_get_real_foreign_keys() {
    let Some((_server, port)) = start() else {
        panic!("{NO_POSTGRES}");
    };
    let mut settings = native_postgres::DOCUMENTS
        .declaration()
        .unwrap()
        .initial_draft()
        .unwrap();
    for (k, v) in [
        ("host", "127.0.0.1".to_owned()),
        ("port", port.to_string()),
        ("database", "example".to_owned()),
        ("tls", "disabled".to_owned()),
    ] {
        settings.values.insert(k.into(), v);
    }
    let mut credentials = CredentialValues::new();
    for (field, value) in [("username", "owner"), ("password", "owner-pass")] {
        credentials.insert(
            field.into(),
            SecretValue::new(value.into(), std::num::NonZeroUsize::new(256).unwrap()).unwrap(),
        );
    }
    kyubi_sql_sink::names_walk::walk::<native_postgres::Postgres>(
        &native_postgres::DOCUMENTS,
        &settings,
        &credentials,
        "example_n",
        "",
    )
    .await;
    // The constraints as Postgres holds them, after the walk.
    let (client, connection) = tokio_postgres::connect(&conninfo(port), tokio_postgres::NoTls)
        .await
        .unwrap();
    let task = tokio::spawn(connection);
    let held: Vec<(String, bool)> = client
        .query(
            "SELECT conrelid::regclass::text || '>' || confrelid::regclass::text, convalidated FROM pg_constraint WHERE contype='f' AND conrelid::regclass::text LIKE '%_history' ORDER BY 1",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect();
    for wanted in [
        "assets_history>assets_ids",
        "parts_history>parts_ids",
        "parts_history>assets_ids",
        "points_history>points_ids",
        "points_history>assets_ids",
    ] {
        assert!(held.iter().any(|(n, _)| n == wanted), "{wanted}: {held:?}");
    }
    // The constraint a kept row breaks stays unchecked for old rows; the others are checked.
    assert!(
        held.iter()
            .any(|(n, v)| n == "assets_history>assets_ids" && *v)
    );
    assert!(
        held.iter()
            .any(|(n, v)| n == "parts_history>assets_ids" && !*v)
    );
    task.abort();
    println!("real PostgreSQL: history foreign keys {held:?}");
}

/// A site-owned database: Kyubi never makes a table there. Opened before the site made them, the
/// output refuses, naming every table it writes that is missing (the evidence table and each of
/// its format's tables) and the statements that make them; the site runs those statements (the
/// documented set-up, docs/tutorials/adapter-native-postgres.md) and the output opens and writes.
#[tokio::test]
#[ignore = "needs an installed PostgreSQL (KYUBI_TEST_POSTGRES_BIN)"]
async fn a_site_owned_database_refuses_naming_the_missing_tables_and_the_set_up_makes_them() {
    use kyubi_sql_sink::Database;
    let Some((_server, port)) = start() else {
        panic!("{NO_POSTGRES}");
    };
    let mut database = site_owned(port, "site_o").await;
    let refused = database.prepare().await.unwrap_err().to_string();
    let missing = [
        "site_o",
        "site_o_readings_v4",
        "site_o_context_sets_v4",
        "site_o_gaps_v4",
    ];
    let (named, make) = refused
        .split_once("Make them with: ")
        .unwrap_or_else(|| panic!("no set-up statements: {refused}"));
    for table in missing {
        assert!(
            named.split([' ', ',', ':']).any(|word| word == table),
            "{table} is not named: {refused}"
        );
    }
    let (client, connection) = tokio_postgres::connect(&conninfo(port), tokio_postgres::NoTls)
        .await
        .unwrap();
    let task = tokio::spawn(connection);
    // Refused before anything: no table was made on the site's database.
    for table in missing {
        let there: Option<String> = client
            .query_one("SELECT to_regclass($1)::text", &[&table])
            .await
            .unwrap()
            .get(0);
        assert_eq!(there, None, "{table} was made by Kyubi");
    }
    // The site's set-up: exactly the statements the refusal names.
    client.batch_execute(make).await.unwrap();
    let mut database = site_owned(port, "site_o").await;
    database.prepare().await.unwrap();
    let log = kyubi_core::testing::sample_log();
    kyubi_sql_sink::deliver(&mut database, &log, readings(&log, 3))
        .await
        .unwrap();
    assert_eq!(rows(&client, "site_o").await, 3);
    assert_eq!(rows(&client, "site_o_readings_v4").await, 3);
    task.abort();
    println!(
        "real PostgreSQL: a site-owned database named {missing:?} missing; its set-up made them and 3 records arrived"
    );
}
