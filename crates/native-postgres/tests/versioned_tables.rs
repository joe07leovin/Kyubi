//! A readings table that no longer takes what the layout writes, against a real PostgreSQL
//! (docs/designs/output-tables.md, hole 46): a type change gives a new version with the old rows
//! copied across and the old table untouched; a restart copies nothing twice; a safe widening is
//! done in place; a value the new type cannot take leaves the history where it is and says so.
//! EXAMPLE data only.
//! Run: KYUBI_TEST_POSTGRES_BIN=<bin dir> cargo test -p native-postgres --test versioned_tables -- --ignored
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]
use kyubi_credentials::{CredentialValues, SecretValue};
use kyubi_sink_process::server::Backend;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};

struct Server(Child);
impl Drop for Server {
    fn drop(&mut self) {
        drop(self.0.stdin.take());
        let _ = self.0.wait();
    }
}

/// The server's bin folder: the setting, else the usual Linux place.
fn bin() -> Option<std::path::PathBuf> {
    if let Ok(dir) = std::env::var("KYUBI_TEST_POSTGRES_BIN") {
        let dir = std::path::PathBuf::from(dir);
        return dir.join("initdb").exists().then_some(dir);
    }
    std::fs::read_dir("/usr/lib/postgresql")
        .ok()?
        .flatten()
        .map(|e| e.path().join("bin"))
        .find(|p| p.join("initdb").exists())
}

fn start() -> Option<(Server, u16)> {
    let bin = bin()?;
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

async fn open(
    port: u16,
    table: &str,
    log: &kyubi_core::LogId,
) -> kyubi_sql_sink::Sql<'static, native_postgres::Postgres> {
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
    let mut credentials = CredentialValues::new();
    for (field, value) in [("username", "owner"), ("password", "owner-pass")] {
        credentials.insert(
            field.into(),
            SecretValue::new(value.into(), std::num::NonZeroUsize::new(256).unwrap()).unwrap(),
        );
    }
    let mut sink =
        kyubi_sql_sink::Sql::<native_postgres::Postgres>::new(&native_postgres::DOCUMENTS);
    sink.open(log.clone(), settings, vec![], credentials)
        .await
        .unwrap();
    sink
}

async fn client(port: u16) -> tokio_postgres::Client {
    let (client, connection) = tokio_postgres::connect(
        &format!("host=127.0.0.1 port={port} dbname=example user=owner password=owner-pass"),
        tokio_postgres::NoTls,
    )
    .await
    .unwrap();
    tokio::spawn(connection);
    client
}

async fn count(client: &tokio_postgres::Client, table: &str) -> i64 {
    client
        .query_one(&format!("SELECT count(*) FROM {table}"), &[])
        .await
        .unwrap()
        .get(0)
}

async fn column_type(client: &tokio_postgres::Client, table: &str, column: &str) -> String {
    client
        .query_one(
            "SELECT data_type::text FROM information_schema.columns WHERE table_name=$1 AND column_name=$2",
            &[&table, &column],
        )
        .await
        .unwrap()
        .get(0)
}

/// Tables (not views) whose name starts with `prefix_`, other than `prefix` itself.
async fn versions(client: &tokio_postgres::Client, prefix: &str) -> Vec<String> {
    client
        .query(
            "SELECT table_name::text FROM information_schema.tables WHERE table_type='BASE TABLE' AND table_name LIKE $1 ORDER BY 1",
            &[&format!("{prefix}\\_%")],
        )
        .await
        .unwrap()
        .iter()
        .map(|r| r.get::<_, String>(0))
        .collect()
}

#[tokio::test]
#[ignore = "needs an installed PostgreSQL (initdb): KYUBI_TEST_POSTGRES_BIN"]
async fn a_changed_column_type_gives_a_new_version_with_the_history_copied_and_the_old_table_kept()
{
    let Some((_server, port)) = start() else {
        panic!("no PostgreSQL: set KYUBI_TEST_POSTGRES_BIN to its bin folder");
    };
    let log = kyubi_core::testing::sample_log();
    let db = client(port).await;
    // Three readings written by the layout as it is.
    let mut sink = open(port, "example_v", &log).await;
    sink.deliver(kyubi_core::testing::sealed_chain(&log, 3))
        .await
        .unwrap();
    sink.close().await.unwrap();
    assert_eq!(count(&db, "example_v_readings").await, 3);
    // An older layout had written the time as text: the table no longer takes the layout.
    db.batch_execute(
        "DROP VIEW example_v_readings_now; ALTER TABLE example_v_readings ALTER COLUMN source_time_ms TYPE TEXT USING source_time_ms::text",
    )
    .await
    .unwrap();
    let mut sink = open(port, "example_v", &log).await;
    let made = versions(&db, "example_v_readings").await;
    assert_eq!(made.len(), 1, "one new version: {made:?}");
    let new = &made[0];
    assert_eq!(count(&db, new).await, 3, "the history was copied");
    assert_eq!(column_type(&db, new, "source_time_ms").await, "bigint");
    // The old table is exactly as it was.
    assert_eq!(count(&db, "example_v_readings").await, 3);
    assert_eq!(
        column_type(&db, "example_v_readings", "source_time_ms").await,
        "text"
    );
    // Live readings go to the new version; the ones already there are not written twice.
    sink.deliver(kyubi_core::testing::sealed_chain(&log, 5))
        .await
        .unwrap();
    assert_eq!(count(&db, new).await, 5);
    assert_eq!(count(&db, "example_v_readings").await, 3);
    // The view follows the table in use; "What arrived" says where readings went and why.
    assert_eq!(count(&db, "example_v_readings_now").await, 5);
    let (items, _) = sink
        .arrived(std::num::NonZeroUsize::new(5).unwrap(), None)
        .await
        .unwrap();
    assert!(
        items[0].text.contains(&format!("Readings now go to {new}"))
            && items[0].text.contains("source_time_ms is text"),
        "{}",
        items[0].text
    );
    sink.close().await.unwrap();
    // A restart: the same version, nothing copied twice.
    let sink = open(port, "example_v", &log).await;
    assert_eq!(versions(&db, "example_v_readings").await, made);
    assert_eq!(count(&db, new).await, 5);
    drop(sink);
    println!(
        "real PostgreSQL: {new} made, 3 copied, 2 live, old table untouched, restart idempotent"
    );
}

#[tokio::test]
#[ignore = "needs an installed PostgreSQL (initdb): KYUBI_TEST_POSTGRES_BIN"]
async fn a_safe_widening_is_done_in_place_and_a_nullable_column_left_behind_gets_null() {
    let Some((_server, port)) = start() else {
        panic!("no PostgreSQL: set KYUBI_TEST_POSTGRES_BIN to its bin folder");
    };
    let log = kyubi_core::testing::sample_log();
    let db = client(port).await;
    let mut sink = open(port, "example_w", &log).await;
    sink.deliver(kyubi_core::testing::sealed_chain(&log, 2))
        .await
        .unwrap();
    sink.close().await.unwrap();
    db.batch_execute(
        "DROP VIEW example_w_readings_now; ALTER TABLE example_w_readings ALTER COLUMN source_time_ms TYPE INTEGER; ALTER TABLE example_w_readings ADD COLUMN legacy TEXT; CREATE VIEW example_w_readings_now AS SELECT * FROM example_w_readings",
    )
    .await
    .unwrap();
    let mut sink = open(port, "example_w", &log).await;
    assert!(
        versions(&db, "example_w_readings").await.is_empty(),
        "no new version"
    );
    assert_eq!(
        column_type(&db, "example_w_readings", "source_time_ms").await,
        "bigint"
    );
    sink.deliver(kyubi_core::testing::sealed_chain(&log, 4))
        .await
        .unwrap();
    assert_eq!(count(&db, "example_w_readings").await, 4);
    let nulls: i64 = db
        .query_one(
            "SELECT count(*) FROM example_w_readings WHERE legacy IS NULL",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(nulls, 4);
    sink.close().await.unwrap();
}

#[tokio::test]
#[ignore = "needs an installed PostgreSQL (initdb): KYUBI_TEST_POSTGRES_BIN"]
async fn a_required_column_no_longer_written_or_an_unconvertible_value_is_said_and_live_readings_go_on()
 {
    let Some((_server, port)) = start() else {
        panic!("no PostgreSQL: set KYUBI_TEST_POSTGRES_BIN to its bin folder");
    };
    let log = kyubi_core::testing::sample_log();
    let db = client(port).await;
    let mut sink = open(port, "example_x", &log).await;
    sink.deliver(kyubi_core::testing::sealed_chain(&log, 2))
        .await
        .unwrap();
    sink.close().await.unwrap();
    // A text time the new type cannot take, and a required column no longer written.
    db.batch_execute(
        "DROP VIEW example_x_readings_now; ALTER TABLE example_x_readings ALTER COLUMN source_time_ms TYPE TEXT USING source_time_ms::text; \
         UPDATE example_x_readings SET source_time_ms='not a time'; \
         ALTER TABLE example_x_readings ADD COLUMN legacy TEXT NOT NULL DEFAULT 'x'",
    )
    .await
    .unwrap();
    let mut sink = open(port, "example_x", &log).await;
    let made = versions(&db, "example_x_readings").await;
    assert_eq!(made.len(), 1, "{made:?}");
    assert_eq!(
        count(&db, &made[0]).await,
        0,
        "nothing converted, nothing half-copied"
    );
    assert_eq!(
        count(&db, "example_x_readings").await,
        2,
        "the history stays"
    );
    sink.deliver(kyubi_core::testing::sealed_chain(&log, 4))
        .await
        .unwrap();
    assert_eq!(count(&db, &made[0]).await, 2, "readings from the change on");
    let (items, _) = sink
        .arrived(std::num::NonZeroUsize::new(5).unwrap(), None)
        .await
        .unwrap();
    assert!(
        items
            .iter()
            .any(|i| i.text.contains("stay in example_x_readings")),
        "{:?}",
        items.iter().map(|i| &i.text).collect::<Vec<_>>()
    );
    sink.close().await.unwrap();
}
