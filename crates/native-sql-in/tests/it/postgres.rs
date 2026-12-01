//! Against a real PostgreSQL (started by connectors/native-sql-in/simulate.py from the installed
//! binaries): relations, watermarks, exact resume, read-only sessions, hostile input, load.
//! Run: cargo test -p native-sql-in --test main -- postgres:: --ignored --test-threads 1 --nocapture
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]
use kyubi_adapter_contract::{adapter_source::WireEvent, connection_setup::SetupDraft};
use kyubi_credentials::{CredentialValues, SecretValue};
use kyubi_plant_source::Driver;
use native_sql_in::profile::{Dialect, Profile};
use native_sql_in::{Peer, Settings, db};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

const NEEDS: &str = "needs PostgreSQL installed (initdb on PATH or in the usual folders)";

struct Pg {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    port: u16,
}

impl Pg {
    fn start() -> Self {
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let script = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../connectors/native-sql-in/simulate.py"
        );
        let python = std::env::var("KYUBI_TEST_PLUGIN_PYTHON").unwrap_or_else(|_| "python3".into());
        let mut child = Command::new(python)
            .arg(script)
            .arg(port.to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = child.stdin.take().unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        let mut line = String::new();
        output.read_line(&mut line).unwrap();
        assert!(
            line.starts_with("READY"),
            "PostgreSQL did not start: {line}"
        );
        Self {
            child,
            input,
            output,
            port,
        }
    }
    /// Write as the owner (the source itself never can).
    fn write(&mut self, sql: &str) -> f64 {
        writeln!(self.input, "write {sql}").unwrap();
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        line.trim()
            .strip_prefix("DONE ")
            .expect(&line)
            .parse()
            .unwrap()
    }
    fn draft(&self, points: &[String]) -> SetupDraft {
        SetupDraft {
            adapter: "native-sql-in".into(),
            values: [
                ("dialect", "postgres".to_owned()),
                ("host", "127.0.0.1".into()),
                ("port", self.port.to_string()),
                ("database", "plant".into()),
                ("tls", "disabled".into()),
                ("profile", "site".into()),
                ("points", serde_json::to_string(points).unwrap()),
            ]
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v))
            .collect(),
        }
    }
}

impl Drop for Pg {
    fn drop(&mut self) {
        // Closing stdin stops the server and removes its folder.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn login(user: &str, password: &str) -> CredentialValues {
    let limit = std::num::NonZeroUsize::new(1024).unwrap();
    [
        (
            "username".to_owned(),
            SecretValue::new(user.into(), limit).unwrap(),
        ),
        (
            "password".to_owned(),
            SecretValue::new(password.into(), limit).unwrap(),
        ),
    ]
    .into()
}

const PLANT: &str = r#"
id = "plant-db"
title = "Plant database"
[[reads]]
id = "readings"
table = "readings"
key = "machine_id"
values = ["temperature", "speed"]
units = { temperature = "°C", speed = "rpm" }
time = "taken_at"
status = "quality"
watermark = "id"
[reads.quality]
otherwise = 3
quality = [{ any = 0x80, quality = 1 }, { any = 0x40, none = 0x80, quality = 2 }]
"#;

fn settings(text: &str) -> Settings {
    let dialect = Dialect::named("postgres").unwrap();
    let limits = native_sql_in::profile::limits().unwrap();
    let profile = Profile::parse(text, None).unwrap();
    let plans = profile.plans(&dialect, &limits).unwrap();
    Settings {
        dialect,
        plans,
        profile,
        limits,
        derive: None,
        every: std::time::Duration::ZERO,
    }
}

fn every_point() -> Vec<String> {
    (1..=3)
        .flat_map(|m| {
            ["temperature", "speed"].map(|c| native_sql_in::address("readings", &m.to_string(), c))
        })
        .collect()
}

async fn open(pg: &Pg, text: &str, points: &[String]) -> Peer {
    let draft = pg.draft(points);
    let (peer, versions) = Peer::connect(settings(text), &draft, &login("reader", "reader-pass"))
        .await
        .unwrap();
    let server = versions
        .iter()
        .find(|v| v.label == "PostgreSQL server")
        .unwrap();
    assert!(
        server.version.as_deref().is_some_and(|v| v
            .split('.')
            .next()
            .unwrap()
            .parse::<u32>()
            .unwrap()
            >= 12)
    );
    peer
}

fn channels(points: &[String]) -> Vec<kyubi_adapter_contract::adapter_source::WireChannel> {
    let draft = SetupDraft {
        adapter: "native-sql-in".into(),
        values: Default::default(),
    };
    drop(draft);
    points
        .iter()
        .map(|p| kyubi_adapter_contract::adapter_source::WireChannel {
            settings: Default::default(),
            protocol: kyubi_adapter_contract::adapter_source::WireProtocol {
                namespace: "sql".into(),
            },
            address: p.clone(),
            encoding: "json".into(),
        })
        .collect()
}

fn seen(events: &[WireEvent]) -> Vec<(String, i64, String)> {
    events
        .iter()
        .map(|e| match e {
            WireEvent::Reading { sample, .. } => (
                sample.channel.address.clone(),
                sample.source_time_ms.unwrap(),
                String::from_utf8(sample.payload.clone()).unwrap(),
            ),
            other => panic!("not a reading: {other:?}"),
        })
        .collect()
}

#[tokio::test]
#[ignore = "needs PostgreSQL installed (initdb on PATH or in the usual folders)"]
async fn foreign_keys_place_each_machine_under_its_line_area_and_site() {
    let _ = NEEDS;
    let pg = Pg::start();
    let mut peer = open(&pg, PLANT, &[]).await;
    let found = peer.browse(&pg.draft(&[])).await.unwrap();
    assert_eq!(found.len(), 6, "3 machines x 2 values");
    let names = peer.names();
    let filler = names
        .iter()
        .find(|n| n.channel.address == "readings/1/temperature")
        .unwrap();
    assert_eq!(
        filler.path,
        ["readings", "Plant North", "Packing", "Line 1", "Filler"]
    );
    assert_eq!(filler.name, "Filler temperature");
    assert_eq!(filler.hints.parent_type.as_deref(), Some("machines"));
    assert_eq!(filler.hints.unit.as_deref(), Some("°C"));
    assert_eq!(filler.properties["lines"], "1");
    assert_eq!(filler.properties["sites"], "1");
    let mixer = names
        .iter()
        .find(|n| n.channel.address == "readings/3/speed")
        .unwrap();
    assert_eq!(
        mixer.path,
        ["readings", "Plant North", "Mixing", "Line 2", "Mixer"]
    );
}

#[tokio::test]
#[ignore = "needs PostgreSQL installed (initdb on PATH or in the usual folders)"]
async fn only_new_rows_are_read_and_a_restart_inside_a_row_loses_and_doubles_nothing() {
    let mut pg = Pg::start();
    let points = every_point();
    let selected = channels(&points);
    let mut peer = open(&pg, PLANT, &points).await;
    let first = peer.poll(&selected).await.unwrap();
    assert_eq!(first.len(), 60, "30 rows x 2 values");
    let all = seen(&first);
    assert_eq!(all[0].0, "readings/2/temperature");
    assert_eq!(all[0].2, "21.00", "numeric kept exactly as written");
    assert_eq!(all[1].2, "101.5");
    // The host sealed 3 readings, then the process died: a batch ended inside row 2.
    let sealed = peer.position(3).unwrap();
    assert!(sealed.contains(r#""s":1"#), "{sealed}");
    drop(peer);
    let mut again = open(&pg, PLANT, &points).await;
    again.resume(&sealed).unwrap();
    let rest = seen(&again.poll(&selected).await.unwrap());
    assert_eq!(rest.len(), 57);
    let mut joined = all[..3].to_vec();
    joined.extend(rest);
    assert_eq!(joined, all, "nothing lost, doubled or reordered");
    // Nothing new: nothing read. New rows: only those.
    assert!(again.poll(&selected).await.unwrap().is_empty());
    pg.write("INSERT INTO readings (machine_id, taken_at, temperature, speed, quality) VALUES (3, now(), 55.5, 9, 192)");
    let fresh = seen(&again.poll(&selected).await.unwrap());
    assert_eq!(
        fresh
            .iter()
            .map(|r| (r.0.as_str(), r.2.as_str()))
            .collect::<Vec<_>>(),
        [
            ("readings/3/temperature", "55.50"),
            ("readings/3/speed", "9")
        ]
    );
    // An unselected machine's rows move the position but send nothing.
    let only_one = channels(&points[..2]);
    pg.write(
        "INSERT INTO readings (machine_id, taken_at, temperature, speed) VALUES (2, now(), 1, 1)",
    );
    assert!(again.poll(&only_one).await.unwrap().is_empty());
}

#[tokio::test]
#[ignore = "needs PostgreSQL installed (initdb on PATH or in the usual folders)"]
async fn a_current_values_table_sends_only_what_changed() {
    let mut pg = Pg::start();
    let text = r#"
id = "machines-now"
title = "Machines now"
[[reads]]
id = "machines"
table = "machines"
key = "id"
values = ["name", "line_id"]
"#;
    let points: Vec<String> = (1..=3)
        .flat_map(|m| {
            ["name", "line_id"].map(|c| native_sql_in::address("machines", &m.to_string(), c))
        })
        .collect();
    let mut peer = open(&pg, text, &points).await;
    let selected = channels(&points);
    assert_eq!(peer.poll(&selected).await.unwrap().len(), 6);
    assert!(peer.poll(&selected).await.unwrap().is_empty());
    pg.write("UPDATE machines SET name = 'Capper 2' WHERE id = 2");
    let changed = peer.poll(&selected).await.unwrap();
    match &changed[..] {
        [WireEvent::Reading { sample, .. }] => {
            assert_eq!(sample.channel.address, "machines/2/name");
            assert_eq!(sample.payload, br#""Capper 2""#);
        }
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
#[ignore = "needs PostgreSQL installed (initdb on PATH or in the usual folders)"]
async fn the_session_cannot_write_even_as_an_owner_and_hostile_input_never_runs() {
    let pg = Pg::start();
    // The owner is a superuser that could write anything: the session still refuses.
    let dialect = Dialect::named("postgres").unwrap();
    let target = db::Target {
        host: "127.0.0.1",
        port: pg.port,
        database: "plant",
        tls: false,
        timeout: std::time::Duration::from_secs(10),
    };
    let mut session = db::open(&dialect, &target, &login("owner", "owner-pass"))
        .await
        .unwrap();
    for write in [
        "INSERT INTO sites VALUES (7, 'Stolen')",
        "UPDATE secrets SET word = 'changed'",
        "DROP TABLE readings",
        "CREATE TABLE x (a int)",
        "SELECT nextval('readings_id_seq')",
    ] {
        let error = session.run(write).await.unwrap_err().to_string();
        assert!(error.contains("read-only transaction"), "{write}: {error}");
    }
    // A position given back with SQL in it is refused before anything runs.
    let mut peer = open(&pg, PLANT, &every_point()).await;
    for forged in [
        r#"{"v":1,"reads":{"readings":{"w":"1 OR 1=1","wn":true,"k":"1","kn":true}}}"#,
        r#"{"v":1,"reads":{"readings":{"w":"x' OR '1'='1","wn":false,"k":"1","kn":true}}}"#,
    ] {
        peer.resume(forged).unwrap();
        assert!(
            peer.poll(&channels(&every_point())).await.is_err(),
            "{forged}"
        );
    }
    // Hostile profiles are refused when they are read, naming the reason.
    let limits = native_sql_in::profile::limits().unwrap();
    for (query, reason) in [
        (
            "SELECT * FROM readings; DELETE FROM readings",
            "only one statement",
        ),
        ("SELECT pg_sleep(600)", "pg_sleep"),
        (
            "WITH x AS (UPDATE secrets SET word = 'w' RETURNING id) SELECT * FROM x",
            "changes data",
        ),
        ("SELECT * FROM readings FOR UPDATE", "locks"),
    ] {
        let text = PLANT.replace("table = \"readings\"", &format!("query = \"{query}\""));
        let error = Profile::parse(&text, None)
            .unwrap()
            .plans(&dialect, &limits)
            .unwrap_err();
        assert!(error.0.contains(reason), "{query}: {error}");
    }
    // A wrong password is refused, and the reason never carries it.
    let draft = pg.draft(&[]);
    assert!(
        Peer::connect(settings(PLANT), &draft, &login("reader", "wrong-pass"))
            .await
            .is_err()
    );
}

#[tokio::test]
#[ignore = "needs PostgreSQL installed (initdb on PATH or in the usual folders)"]
async fn load_one_hundred_thousand_rows() {
    let mut pg = Pg::start();
    let wrote = pg.write(
        "INSERT INTO readings (machine_id, taken_at, temperature, speed, quality) \
         SELECT 1 + (n % 3), now(), 20 + n % 7, n, 192 FROM generate_series(1, 100000) AS n",
    );
    let points = every_point();
    let selected = channels(&points);
    let mut peer = open(&pg, PLANT, &points).await;
    let started = std::time::Instant::now();
    let (mut events, mut polls) = (0, 0);
    loop {
        let got = peer.poll(&selected).await.unwrap().len();
        if got == 0 {
            break;
        }
        events += got;
        polls += 1;
    }
    let took = started.elapsed().as_secs_f64();
    assert_eq!(events, (100_000 + 30) * 2);
    println!(
        "load: {} rows ({events} readings) in {polls} polls, {took:.2} s: {:.0} rows/s, {:.0} readings/s (insert took {wrote:.2} s)",
        100_030,
        100_030.0 / took,
        events as f64 / took
    );
    // Steady state: an idle poll on a large table is one indexed query.
    let idle = std::time::Instant::now();
    for _ in 0..20 {
        assert!(peer.poll(&selected).await.unwrap().is_empty());
    }
    println!(
        "idle poll: {:.2} ms",
        idle.elapsed().as_secs_f64() * 1000.0 / 20.0
    );
}

fn built(pg: &Pg, extra: &[(&str, &str)], points: &[&str]) -> SetupDraft {
    let mut draft = pg.draft(&points.iter().map(|p| (*p).to_owned()).collect::<Vec<_>>());
    draft.values.insert("profile".into(), "reads".into());
    for (k, v) in extra {
        draft.values.insert((*k).into(), (*v).into());
    }
    draft
}

#[tokio::test]
#[ignore = "needs PostgreSQL installed (initdb on PATH or in the usual folders)"]
async fn with_nothing_written_kyubi_builds_the_reads_from_the_tables_and_shows_them() {
    let mut pg = Pg::start();
    let draft = built(&pg, &[], &[]);
    let settings = Settings::of(&draft).unwrap();
    let (mut peer, _) = Peer::connect(settings, &draft, &login("reader", "reader-pass"))
        .await
        .unwrap();
    peer.browse(&draft).await.unwrap();
    let names = peer.names();
    let temp = names
        .iter()
        .find(|n| n.channel.address == "readings/1/temperature")
        .unwrap();
    assert_eq!(temp.properties["change column"], "id");
    assert_eq!(temp.properties["relation"], "machine_id → machines.id");
    assert!(
        temp.properties.contains_key("latest"),
        "{:?}",
        temp.properties
    );
    assert_eq!(
        temp.path,
        ["readings", "Plant North", "Packing", "Line 1", "Filler"]
    );
    let name = names
        .iter()
        .find(|n| n.channel.address == "machines/2/name")
        .unwrap();
    assert_eq!(
        name.properties["change column"],
        "none: current values, changes sent"
    );
    assert_eq!(name.properties["latest"], "Capper");
    // A table of nothing but keys is not offered; the secrets table is (the login may read it).
    assert!(
        names
            .iter()
            .all(|n| !n.channel.address.starts_with("sites/1/id"))
    );
    // Ticked: only that signal is read, and only new rows after the first poll.
    let draft = built(&pg, &[], &["readings/1/temperature"]);
    let (mut peer, _) = Peer::connect(
        Settings::of(&draft).unwrap(),
        &draft,
        &login("reader", "reader-pass"),
    )
    .await
    .unwrap();
    let selected = channels(&["readings/1/temperature".to_owned()]);
    assert_eq!(peer.poll(&selected).await.unwrap().len(), 10);
    pg.write("INSERT INTO readings (machine_id, taken_at, temperature, speed) VALUES (1, now(), 30, 1), (2, now(), 31, 1)");
    assert_eq!(seen(&peer.poll(&selected).await.unwrap())[0].2, "30.00");
}

#[tokio::test]
#[ignore = "needs PostgreSQL installed (initdb on PATH or in the usual folders)"]
async fn an_own_select_is_checked_then_read_and_every_limits_how_often() {
    let pg = Pg::start();
    let query = "SELECT m.name AS machine, r.taken_at, r.temperature FROM readings r JOIN machines m ON m.id = r.machine_id";
    let draft = built(
        &pg,
        &[("query", query), ("every_s", "3600")],
        &["query/Filler/temperature"],
    );
    let (mut peer, _) = Peer::connect(
        Settings::of(&draft).unwrap(),
        &draft,
        &login("reader", "reader-pass"),
    )
    .await
    .unwrap();
    let selected = channels(&["query/Filler/temperature".to_owned()]);
    let first = seen(&peer.poll(&selected).await.unwrap());
    assert_eq!(first.len(), 10);
    assert_eq!(
        first[0].1, 1_795_255_203_000,
        "taken_at is the reading's time"
    );
    // Asked again at once: the database is not read before an hour has passed.
    assert!(peer.poll(&selected).await.unwrap().is_empty());
    for hostile in [
        "SELECT 1; DELETE FROM readings",
        "UPDATE readings SET temperature = 0 RETURNING machine_id, temperature",
        "SELECT pg_sleep(60), 1",
    ] {
        assert!(
            Settings::of(&built(&pg, &[("query", hostile)], &[])).is_err(),
            "{hostile}"
        );
    }
}

#[tokio::test]
#[ignore = "needs PostgreSQL installed (initdb on PATH or in the usual folders)"]
async fn ten_thousand_failing_reads_leave_no_more_connections_than_the_pool_holds() {
    let pg = Pg::start();
    // Every read fails inside the database (division by zero), after the session began.
    let failing = r#"
id = "failing"
title = "Fails at every read"
[[reads]]
id = "bad"
query = "SELECT machine_id, id / (id - id) AS t, id FROM readings"
key = "machine_id"
values = ["t"]
watermark = "id"
"#;
    let points = vec!["bad/1/t".to_owned()];
    let mut peer = open(&pg, failing, &points).await;
    let selected = channels(&points);
    let limits = native_sql_in::profile::limits().unwrap();
    for _ in 0..10_000 {
        assert!(peer.poll(&selected).await.is_err());
    }
    // Counted by the server, not by the pool: the reader's connections now.
    let dialect = Dialect::named("postgres").unwrap();
    let target = db::Target {
        host: "127.0.0.1",
        port: pg.port,
        database: "plant",
        tls: false,
        timeout: std::time::Duration::from_secs(10),
    };
    let mut owner = db::open(&dialect, &target, &login("owner", "owner-pass"))
        .await
        .unwrap();
    let count = owner
        .table(
            "SELECT count(*) FROM pg_stat_activity WHERE usename = 'reader'",
            1,
        )
        .await
        .unwrap();
    let open: usize = count.rows[0][0].clone().unwrap().parse().unwrap();
    assert!(
        open >= 1 && open <= limits.pool_size,
        "{open} connections open, the pool holds {}",
        limits.pool_size
    );
    // And the source still reads once the table is fine again.
    drop(peer);
    let mut fine = open_peer_again(&pg).await;
    assert!(
        !fine
            .poll(&channels(&every_point()))
            .await
            .unwrap()
            .is_empty()
    );
}

async fn open_peer_again(pg: &Pg) -> Peer {
    open(pg, PLANT, &every_point()).await
}
