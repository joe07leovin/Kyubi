//! Against a real PostgreSQL server of each installed major (14 through 18): connect, the
//! server's own version accepted by versions.toml, tables prepared, sealed records delivered and
//! read back from the server. Majors come from `KYUBI_POSTGRES_BIN_DIRS` (bin folders, separated
//! by the platform's path separator) or the usual install folders, and from
//! `KYUBI_POSTGRES_IMAGES` (container images, comma separated, e.g. `postgres:14,postgres:18`)
//! run with `KYUBI_CONTAINER` (default `podman`).
//! Run: cargo test -p native-postgres --test main -- majors:: --ignored --nocapture
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]
use kyubi_credentials::{CredentialValues, SecretValue};
use kyubi_sink_process::server::Backend;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

pub(crate) fn bin_dirs() -> Vec<PathBuf> {
    if let Some(list) = std::env::var_os("KYUBI_POSTGRES_BIN_DIRS") {
        return std::env::split_paths(&list).collect();
    }
    let mut found: Vec<PathBuf> = std::fs::read_dir("/usr/lib/postgresql")
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path().join("bin"))
        .filter(|p| p.join("initdb").exists())
        .collect();
    found.sort();
    found
}

pub(crate) struct Server(Child);
impl Drop for Server {
    fn drop(&mut self) {
        drop(self.0.stdin.take());
        let _ = self.0.wait();
    }
}

pub(crate) fn start(bin: &std::path::Path, ssl_dir: Option<&std::path::Path>) -> (Server, u16) {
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
        .arg(bin)
        .arg(port.to_string())
        .args(ssl_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    assert!(line.starts_with("READY"), "{}: {line}", bin.display());
    (Server(child), port)
}

/// One major in a container: the official image's owner and database; removed on drop.
struct Container(String);
impl Drop for Container {
    fn drop(&mut self) {
        let _ = Command::new(runtime())
            .args(["rm", "-f", &self.0])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

fn runtime() -> String {
    std::env::var("KYUBI_CONTAINER").unwrap_or_else(|_| "podman".into())
}

fn images() -> Vec<String> {
    std::env::var("KYUBI_POSTGRES_IMAGES")
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|i| !i.is_empty())
        .map(str::to_owned)
        .collect()
}

fn run_image(image: &str) -> (Container, u16) {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let name = format!("kyubi-pg-major-{port}");
    let started = Command::new(runtime())
        .args(["run", "-d", "--rm", "--name", &name])
        .args([
            "-e",
            "POSTGRES_USER=owner",
            "-e",
            "POSTGRES_PASSWORD=owner-pass",
        ])
        .args([
            "-e",
            "POSTGRES_DB=example",
            "-p",
            &format!("127.0.0.1:{port}:5432"),
            image,
        ])
        .stdout(Stdio::null())
        .status()
        .unwrap();
    assert!(started.success(), "{image} did not start");
    (Container(name), port)
}

/// The server answers over TCP only after its first-start initialisation has finished.
async fn answering(port: u16) {
    for _ in 0..120 {
        if tokio_postgres::connect(
            &format!("host=127.0.0.1 port={port} dbname=example user=owner password=owner-pass"),
            tokio_postgres::NoTls,
        )
        .await
        .is_ok()
        {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
    panic!("the server on port {port} never answered");
}

enum Held {
    Local(#[allow(dead_code)] Server),
    Image(#[allow(dead_code)] Container),
}

#[tokio::test]
#[ignore = "needs installed PostgreSQL majors (initdb) or container images"]
async fn every_installed_major_opens_and_stores_sealed_records() {
    let mut servers: Vec<(String, Held, u16)> = Vec::new();
    for bin in bin_dirs() {
        let (server, port) = start(&bin, None);
        servers.push((bin.display().to_string(), Held::Local(server), port));
    }
    for image in images() {
        let (container, port) = run_image(&image);
        answering(port).await;
        servers.push((image, Held::Image(container), port));
    }
    assert!(
        !servers.is_empty(),
        "no PostgreSQL installed and no images named"
    );
    for (bin, _held, port) in servers {
        let mut settings = native_postgres::DOCUMENTS
            .declaration()
            .unwrap()
            .initial_draft()
            .unwrap();
        settings.values.insert("host".into(), "127.0.0.1".into());
        settings.values.insert("port".into(), port.to_string());
        settings.values.insert("database".into(), "example".into());
        settings.values.insert("tls".into(), "disabled".into());
        let mut credentials = CredentialValues::new();
        for (field, value) in [("username", "owner"), ("password", "owner-pass")] {
            credentials.insert(
                field.into(),
                SecretValue::new(value.into(), std::num::NonZeroUsize::new(256).unwrap()).unwrap(),
            );
        }
        let log = kyubi_core::testing::sample_log();
        let mut sink =
            kyubi_sql_sink::Sql::<native_postgres::Postgres>::new(&native_postgres::DOCUMENTS);
        sink.open(log.clone(), settings.clone(), vec![], credentials.clone())
            .await
            .unwrap_or_else(|e| panic!("{bin}: {e}"));
        let version = sink.peer_versions()[0].version.clone().unwrap();
        let through = sink
            .deliver(kyubi_core::testing::sealed_chain(&log, 3))
            .await
            .unwrap();
        assert_eq!(through.get(), 3, "{version}");
        sink.close().await.unwrap();
        let (client, connection) = tokio_postgres::connect(
            &format!("host=127.0.0.1 port={port} dbname=example user=owner password=owner-pass"),
            tokio_postgres::NoTls,
        )
        .await
        .unwrap();
        let task = tokio::spawn(connection);
        let table = &settings.values["table"];
        let rows = client
            .query_one(&format!("SELECT count(*) FROM {table}"), &[])
            .await
            .unwrap();
        let count: i64 = rows.get(0);
        assert_eq!(count, 3, "{version}");
        task.abort();
        println!("PostgreSQL {version} ({bin}): opened, 3 sealed records stored and read back");
    }
}
