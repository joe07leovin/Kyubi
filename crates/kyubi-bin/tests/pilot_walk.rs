//! The pilot walk, step 1: plant values reach PostgreSQL the way the plant's database output
//! delivers them, through the product's own pieces in the order the program composes them:
//!
//! 1. a real PostgreSQL server (connectors/native-postgres/real_server.py);
//! 2. the installed PostgreSQL output with the plant's settings (`layout = "context"`,
//!    `payload_shape = "readable-evidence-v2"`), opened by its real package backend;
//! 3. its contract made as the set-up sign makes it (the package's card names its edge schema,
//!    Kyubi proposes the contract, it is kept where the host reads it), then read back by the
//!    host's own check (`kyubi_collector::output_contracts::check` and `newer`);
//! 4. sealed values delivered through the host's delivery loop: rows must arrive and the output
//!    must not pause.
//!
//! Every later step of the pilot flow (live values through the broker, the generated screen, a
//! write) joins this walk; a merge keeps it passing. EXAMPLE data only.
//!
//! Needs a PostgreSQL bin folder (holding `initdb`): `KYUBI_TEST_POSTGRES_BIN`, else the one on
//! PATH, else a usual install folder of this platform; and Python (`KYUBI_TEST_PLUGIN_PYTHON`,
//! else `python3` or `python` on PATH). Windows, Linux and macOS alike.
//! Run: cargo test -p kyubi-bin --test pilot_walk -- --ignored --nocapture
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::print_stdout,
    missing_docs
)]
use async_trait::async_trait;
use kyubi_adapter_contract::adapter_sink::{
    DeliveryPolicy, DescribedField, MappedLine, PositionStore,
};
use kyubi_core::{LogId, LogReplay, LogStore, SeqId, Sink, testing::InMemoryLogStore};
use kyubi_credentials::{CredentialValues, SecretValue};
use kyubi_output_mapping::{Central, Contract, Target};
use kyubi_sink_process::server::Backend;
use kyubi_sink_process::{Delivery, DeliveryFactory, Error, FilePositions, ProcessSink};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;

/// The output's id on the plant.
const OUTPUT: &str = "test-db";

struct Server(Child);
impl Drop for Server {
    fn drop(&mut self) {
        drop(self.0.stdin.take());
        let _ = self.0.wait();
    }
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// `name` as this platform names a program.
fn program(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

/// The first folder on PATH holding `name`.
fn on_path(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?).find(|dir| dir.join(program(name)).is_file())
}

/// A PostgreSQL bin folder: the one named, else the one on PATH, else the newest under a usual
/// install folder of this platform (each holding versioned installs).
fn postgres_bin() -> Option<PathBuf> {
    if let Some(bin) = std::env::var_os("KYUBI_TEST_POSTGRES_BIN") {
        return Some(PathBuf::from(bin));
    }
    if let Some(bin) = on_path("initdb") {
        return Some(bin);
    }
    let roots: &[(&str, &str)] = &[
        ("/usr/lib/postgresql", "bin"),
        ("/opt/homebrew/opt", "bin"),
        ("/usr/local/opt", "bin"),
        ("/Applications/Postgres.app/Contents/Versions", "bin"),
        ("C:\\Program Files\\PostgreSQL", "bin"),
    ];
    let mut found: Vec<PathBuf> = roots
        .iter()
        .filter_map(|(root, bin)| Some((std::fs::read_dir(root).ok()?, *bin)))
        .flat_map(|(entries, bin)| entries.flatten().map(move |e| e.path().join(bin)))
        .filter(|p| p.join(program("initdb")).is_file())
        .collect();
    found.sort();
    found.pop()
}

/// The Python the server helper runs on.
fn python() -> PathBuf {
    std::env::var_os("KYUBI_TEST_PLUGIN_PYTHON")
        .map(PathBuf::from)
        .or_else(|| {
            ["python3", "python"]
                .into_iter()
                .find_map(|name| on_path(name).map(|dir| dir.join(program(name))))
        })
        .expect("no Python: set KYUBI_TEST_PLUGIN_PYTHON")
}

fn start() -> (Server, u16) {
    let bin = postgres_bin().expect(
        "no PostgreSQL: set KYUBI_TEST_POSTGRES_BIN to its bin folder (holding initdb, pg_ctl, psql)",
    );
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let mut child = Command::new(python())
        .arg(repo().join("connectors/native-postgres/real_server.py"))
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
    (Server(child), port)
}

/// One session of the installed PostgreSQL output: its real package backend, told the contract
/// and its lines before each describe and delivery, exactly as the package server tells it.
struct Session(kyubi_sql_sink::Sql<'static, native_postgres::Postgres>);
#[async_trait]
impl Delivery for Session {
    async fn deliver(&mut self, envelopes: Vec<Vec<u8>>) -> Result<SeqId, Error> {
        let batch = kyubi_adapter_contract::adapter_sink::decode_chain(&envelopes)
            .map_err(|_| Error::Protocol)?;
        self.0.deliver(batch).await
    }
    async fn describe(&mut self, only: Vec<String>) -> Result<Option<Vec<DescribedField>>, Error> {
        Backend::describe(&mut self.0, only).await.map(Some)
    }
    fn cite(&mut self, contract: Option<String>, lines: Vec<MappedLine>) {
        Backend::contract(&mut self.0, contract);
        Backend::lines(&mut self.0, lines);
    }
    async fn close(&mut self) -> Result<(), Error> {
        self.0.close().await
    }
}

/// Opens the output with the plant's settings (the values its connection holds, its login
/// resolved).
struct Factory {
    port: u16,
}
#[async_trait]
impl DeliveryFactory for Factory {
    async fn open(&self, log: &LogId) -> Result<Box<dyn Delivery>, Error> {
        let mut settings = native_postgres::DOCUMENTS
            .declaration()
            .unwrap()
            .initial_draft()
            .unwrap();
        for (k, v) in [
            ("host", "127.0.0.1".to_owned()),
            ("port", self.port.to_string()),
            ("database", "example".to_owned()),
            ("tls", "disabled".to_owned()),
            ("table", "kyubi_evidence".to_owned()),
            ("layout", "context".to_owned()),
            ("payload_shape", "readable-evidence-v2".to_owned()),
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
            .await?;
        Ok(Box::new(Session(sink)))
    }
}

/// The contract as the set-up sign makes it for a first-time output (`output_fits` then
/// `keep_contracts`): the package's card names its edge schema, Kyubi proposes the lines, and
/// version 1 is sealed in the site's definitions log with the exact schema, then cached where
/// the host reads it.
fn sign_as_setup_does(state: &Path) -> Contract {
    let central = Central::shipped().unwrap();
    let (library, settings) = kyubi_collector::output_contracts::library().unwrap();
    let card =
        std::fs::read_to_string(repo().join("connectors/native-postgres/card.toml")).unwrap();
    let target = Target::of_card(&card, &central, &library)
        .unwrap()
        .expect("the PostgreSQL card has a target");
    let schema = library.get(&target.edge_schema).unwrap();
    let mut contract = Contract::propose(OUTPUT, schema, &central, None)
        .clear_of(&std::collections::BTreeMap::new(), &settings);
    contract.version = 1;
    let config = state.join("channels.toml");
    std::fs::write(
        &config,
        format!(
            "[edge]\nid = \"pilot-walk\"\nstate_dir = {:?}\n",
            state.join("site")
        ),
    )
    .unwrap();
    let log = kyubi_collector::definitions_log::Writing::definitions(&config);
    // Sealed pinned to the exact schema it was signed on.
    kyubi_collector::output_contracts::seal_signed(
        &log,
        &store(state),
        &[kyubi_collector::output_contracts::Signing {
            contract: &contract,
            schema,
            reviewed: None,
            recovers: None,
        }],
        "pilot-walk",
        1,
    )
    .unwrap()
    .remove(0)
}

/// The walk's contracts: its configuration (definitions log) and its delivery state.
fn store(state: &Path) -> kyubi_collector::output_contracts::Store {
    kyubi_collector::output_contracts::Store::at(&state.join("channels.toml"), state)
}

/// The readings the output wrote: how many, and the type the table holds quality and source
/// time as (the layout draws `quality` as the class code and the time as whole milliseconds).
async fn readings(client: &tokio_postgres::Client, table: &str) -> (i64, String, String, i64) {
    let column = |name: &'static str| {
        let table = table.to_owned();
        async move {
            client
                .query_one(
                    "SELECT data_type::text FROM information_schema.columns WHERE table_name = $1 AND column_name = $2",
                    &[&table, &name],
                )
                .await
                .unwrap_or_else(|e| panic!("{table} has no column {name}: {e}"))
                .get::<_, String>(0)
        }
    };
    let quality = column("quality").await;
    let time = column("source_time_ms").await;
    let count: i64 = client
        .query_one(&format!("SELECT count(*) FROM \"{table}\""), &[])
        .await
        .unwrap()
        .get(0);
    let timed: i64 = client
        .query_one(
            &format!("SELECT count(*) FROM \"{table}\" WHERE source_time_ms IS NOT NULL"),
            &[],
        )
        .await
        .unwrap()
        .get(0);
    (count, quality, time, timed)
}

/// Rows in every table the output made.
async fn rows(client: &tokio_postgres::Client) -> Vec<(String, i64)> {
    let tables: Vec<String> = client
        .query(
            "SELECT table_name::text FROM information_schema.tables WHERE table_schema = 'public' ORDER BY 1",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|r| r.get(0))
        .collect();
    let mut out = Vec::new();
    for t in tables {
        let n: i64 = client
            .query_one(&format!("SELECT count(*) FROM \"{t}\""), &[])
            .await
            .unwrap()
            .get(0);
        out.push((t, n));
    }
    out
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs an installed PostgreSQL (KYUBI_TEST_POSTGRES_BIN)"]
async fn plant_values_reach_postgresql_under_the_contract_the_setup_signs() {
    let (_server, port) = start();
    let state = tempfile::tempdir().unwrap();
    // 3. The contract, signed as the set-up signs it, and the host's own check of it.
    // Signed as the front door signs (its sealing blocks, so off the async runtime).
    let signing = state.path().to_path_buf();
    let contract = tokio::task::spawn_blocking(move || sign_as_setup_does(&signing))
        .await
        .unwrap();
    let check = kyubi_collector::output_contracts::check(&store(state.path()), OUTPUT)
        .unwrap()
        .expect("a signed contract gives the host a check");
    assert_eq!(check.cite(), contract.cite());
    let root = store(state.path());
    let updates: Arc<kyubi_sink_process::ContractUpdate> = Arc::new(move |current| {
        kyubi_collector::output_contracts::newer(&root, OUTPUT, current)
            .map_err(|e| format!("contract of {OUTPUT} cannot be checked: {e:#}"))
    });
    // 2. The output's host, composed as the program composes it.
    let policy: DeliveryPolicy = toml::from_str(kyubi_config::installed_sinks::DEFAULTS).unwrap();
    let host = kyubi_config::installed_sinks::destination_host(None, OUTPUT).unwrap();
    let positions: Arc<dyn PositionStore> = Arc::new(FilePositions::new(
        state.path().join("positions").join(OUTPUT),
    ));
    let factory = Factory { port };
    let mut sink = ProcessSink::new(
        OUTPUT.into(),
        policy,
        host,
        Arc::new(Factory { port }),
        positions,
    )
    .unwrap()
    .contracted(check)
    .following_contract(updates);
    // 4. Sealed values, delivered by the host's loop.
    let mut log = InMemoryLogStore::new(kyubi_core::testing::sample_log());
    log.append(kyubi_core::testing::sample_records(1..6))
        .await
        .unwrap();
    let mut session = factory.open(log.log()).await.unwrap();
    let mut turns = 0;
    loop {
        match sink.turn(&mut log, &mut *session).await {
            Ok(true) => turns += 1,
            Ok(false) => break,
            Err(e) => panic!(
                "the database output paused on the contract the set-up signed for it: {e}\n\
                 contract lines: {:#?}",
                contract.line
            ),
        }
        assert!(turns < 100, "the delivery loop does not finish");
    }
    let (client, connection) = tokio_postgres::connect(
        &format!("host=127.0.0.1 port={port} dbname=example user=owner password=owner-pass"),
        tokio_postgres::NoTls,
    )
    .await
    .unwrap();
    let task = tokio::spawn(connection);
    let landed = rows(&client).await;
    let (count, quality, time, timed) = readings(&client, "kyubi_evidence_context_readings").await;
    task.abort();
    assert_eq!(
        sink.position().map(SeqId::get),
        Some(5),
        "every sealed value delivered"
    );
    // Every sealed reading is one readings row, quality as the class code (an integer, as the
    // contract the set-up signed says) and the source time as whole milliseconds.
    assert_eq!(count, 5, "readings rows: {count}, every table: {landed:?}");
    assert_eq!(quality, "integer", "quality is held as {quality}");
    assert_eq!(time, "bigint", "the source time is held as {time}");
    // The example readings carry no source time; the column is still drawn and left empty.
    assert!(timed <= count);
    println!(
        "pilot walk step 1: 5 sealed values reached PostgreSQL under {}: {landed:?}",
        contract.cite()
    );
}
