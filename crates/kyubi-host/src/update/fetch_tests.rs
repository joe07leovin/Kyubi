//! Real loopback network faults and a controlled blocked disk, never a plant installation.
use super::super::fetch_storage::{self, Action, Answer, Storage};
use super::*;
use std::collections::BTreeMap;
use std::io::{Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
    mpsc,
};
use std::time::{Duration, Instant};

struct Server {
    base: String,
    prefix: String,
    paths: Arc<Mutex<Vec<String>>>,
    stop: Arc<AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
}
impl Server {
    fn start(
        raw: bool,
        serve: impl Fn(&str, &mut TcpStream, &AtomicBool) + Send + 'static,
    ) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let prefix = format!(
            "/fixture-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let base = format!("http://{}{prefix}", listener.local_addr().unwrap());
        let route = prefix.clone();
        listener.set_nonblocking(true).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let paths = Arc::new(Mutex::new(Vec::new()));
        let flag = stop.clone();
        let seen = paths.clone();
        let worker = std::thread::spawn(move || {
            while !flag.load(Ordering::Acquire) {
                let (mut stream, _) = match listener.accept() {
                    Ok(value) => value,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(1));
                        continue;
                    }
                    Err(_) => break,
                };
                // The listener polls for shutdown; an accepted stream waits for its request.
                stream.set_nonblocking(false).unwrap();
                if raw {
                    serve("", &mut stream, &flag);
                    continue;
                }
                stream
                    .set_read_timeout(Some(Duration::from_secs(1)))
                    .unwrap();
                stream
                    .set_write_timeout(Some(Duration::from_millis(100)))
                    .unwrap();
                let mut request = Vec::new();
                let mut byte = [0];
                while request.len() < 4096 && !request.ends_with(b"\r\n\r\n") {
                    match stream.read(&mut byte) {
                        Ok(1) => request.push(byte[0]),
                        _ => break,
                    }
                }
                let request = String::from_utf8_lossy(&request);
                let Some(path) = request
                    .lines()
                    .next()
                    .and_then(|line| line.split_whitespace().nth(1))
                else {
                    continue;
                };
                seen.lock().unwrap().push(path.to_owned());
                let name = path
                    .strip_prefix(&route)
                    .and_then(|rest| rest.strip_prefix('/'));
                if !request.ends_with("\r\n\r\n")
                    || !name.is_some_and(|name| [MANIFEST, SIGNATURE, "next.bin"].contains(&name))
                {
                    let _ = stream.write_all(
                        b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    );
                    continue;
                }
                serve(&path[route.len()..], &mut stream, &flag);
            }
        });
        Self {
            base,
            prefix,
            paths,
            stop,
            worker: Some(worker),
        }
    }
    fn assert_paths(&self, names: &[&str]) {
        let expected: Vec<_> = names
            .iter()
            .map(|name| format!("{}/{name}", self.prefix))
            .collect();
        assert_eq!(*self.paths.lock().unwrap(), expected);
    }
    fn stop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            worker.join().unwrap();
        }
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        self.stop();
    }
}
#[test]
fn foreign_and_unknown_requests_get_404_and_the_next_valid_request_is_served() {
    let mut server = Server::start(false, |path, stream, _| {
        assert_eq!(path, format!("/{MANIFEST}"));
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .unwrap();
    });
    let addr = server
        .base
        .strip_prefix("http://")
        .unwrap()
        .split('/')
        .next()
        .unwrap();
    let paths = [
        format!("/other/{MANIFEST}"),
        format!("{}/absent", server.prefix),
        format!("{}/{MANIFEST}", server.prefix),
    ];
    for (path, expected) in paths.iter().zip(["404", "404", "200"]) {
        let mut client = TcpStream::connect(addr).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        write!(
            client,
            "GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        let mut reply = String::new();
        client.read_to_string(&mut reply).unwrap();
        assert_eq!(reply.split_whitespace().nth(1), Some(expected), "{path}");
    }
    server.stop();
    assert_eq!(*server.paths.lock().unwrap(), paths);
}

#[test]
fn a_cancelled_http_connection_is_never_dispatched_as_a_release_file() {
    let (seen, requests) = mpsc::channel();
    let mut server = Server::start(false, move |path, _, _| {
        seen.send(path.to_owned()).unwrap();
    });
    let addr = server
        .base
        .strip_prefix("http://")
        .unwrap()
        .split('/')
        .next()
        .unwrap();
    {
        let mut cancelled = TcpStream::connect(addr).unwrap();
        write!(
            cancelled,
            "GET {}/{MANIFEST} HTTP/1.1\r\nHost: localhost\r\n",
            server.prefix
        )
        .unwrap();
    }
    let mut client = TcpStream::connect(addr).unwrap();
    write!(
        client,
        "GET {}/{MANIFEST} HTTP/1.1\r\nHost: localhost\r\n\r\n",
        server.prefix
    )
    .unwrap();
    assert_eq!(
        requests.recv_timeout(Duration::from_secs(3)).unwrap(),
        format!("/{MANIFEST}")
    );
    server.stop();
    assert!(
        requests.try_recv().is_err(),
        "incomplete headers were dispatched"
    );
    let path = format!("{}/{MANIFEST}", server.prefix);
    assert_eq!(*server.paths.lock().unwrap(), [path.clone(), path]);
}

fn hold(stop: &AtomicBool) {
    while !stop.load(Ordering::Acquire) {
        std::thread::sleep(Duration::from_millis(1));
    }
}
fn response(stream: &mut TcpStream, files: &BTreeMap<String, Vec<u8>>, path: &str) {
    let Some(body) = files.get(path) else {
        let _ = stream
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return;
    };
    let header = format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(body);
}
fn settings() -> Settings {
    let mut table: toml::Table = toml::from_str(include_str!("../../update.toml")).unwrap();
    table["fetch"]["connect_ms"] = toml::Value::Integer(50);
    table["fetch"]["idle_ms"] = toml::Value::Integer(150);
    table["fetch"]["total_ms"] = toml::Value::Integer(500);
    Settings::parse(&toml::to_string(&table).unwrap()).unwrap()
}
fn installed() -> (tempfile::TempDir, Places, Vec<u8>) {
    let temp = tempfile::tempdir().unwrap();
    let places = Places {
        root: temp.path().to_owned(),
        program: "active.bin".into(),
    };
    std::fs::write(
        places.root.join(&places.program),
        b"unchanged active program",
    )
    .unwrap();
    places
        .save(&super::super::places::State::default())
        .unwrap();
    let state = std::fs::read(places.state_file()).unwrap();
    (temp, places, state)
}
fn intact(places: &Places, state: &[u8]) {
    assert_eq!(
        std::fs::read(places.root.join(&places.program)).unwrap(),
        b"unchanged active program"
    );
    assert_eq!(std::fs::read(places.state_file()).unwrap(), state);
}
fn cleanup(places: &Places) {
    let folder = places.root.join(STATE_DIR).join("download");
    let started = Instant::now();
    loop {
        if let Ok(lease) = kyubi_fs::FileLease::acquire(&folder) {
            assert!(
                !folder.exists(),
                "owned temporary files remain after lease release"
            );
            drop(lease);
            return;
        }
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "cleanup did not release its lease"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}
fn bounded_run(
    places: Places,
    settings: Settings,
    base: String,
    storage: Option<fetch_storage::Client>,
) -> (
    mpsc::Receiver<anyhow::Result<ReleaseFolder>>,
    std::thread::JoinHandle<()>,
) {
    let (send, receive) = mpsc::channel();
    let worker = std::thread::spawn(move || {
        let result = download(
            &base,
            &places,
            &settings,
            reqwest::Client::builder()
                .tls_backend_preconfigured(
                    kyubi_protocol::http_client_config(kyubi_protocol::HttpTrust::Platform, None)
                        .unwrap(),
                )
                .no_proxy()
                .build()
                .unwrap(),
            storage,
        );
        let _ = send.send(result);
    });
    (receive, worker)
}

#[test]
fn download_headers_body_stall_and_legal_drips_expire_without_switching_version() {
    for mode in ["headers", "body", "drip"] {
        let (_temp, places, state) = installed();
        let sent = Arc::new(AtomicUsize::new(0));
        let count = sent.clone();
        let mut server = Server::start(false, move |_, stream, stop| {
            if mode == "headers" {
                hold(stop);
                return;
            }
            let _ = stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1024\r\nConnection: close\r\n\r\n");
            if mode == "body" {
                let _ = stream.write_all(b"{");
                hold(stop);
                return;
            }
            for _ in 0..1024 {
                if stop.load(Ordering::Acquire) || stream.write_all(b"x").is_err() {
                    break;
                }
                count.fetch_add(1, Ordering::Relaxed);
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        let (answer, worker) = bounded_run(places.clone(), settings(), server.base.clone(), None);
        let result = answer.recv_timeout(Duration::from_secs(3));
        server.stop();
        worker.join().unwrap();
        server.assert_paths(&[MANIFEST]);
        let error = result
            .expect("download outlived its external watchdog")
            .err()
            .expect("stalled download succeeded");
        let text = format!("{error:#}");
        if mode == "drip" {
            assert!(text.contains("fetch total time budget exceeded"), "{text}");
            assert!(sent.load(Ordering::Relaxed) > 1);
        } else {
            assert!(
                text.contains("fetch idle time budget exceeded")
                    || text.contains("fetch total time budget exceeded"),
                "{text}"
            );
        }
        intact(&places, &state);
        cleanup(&places);
    }
}

fn release_files() -> (BTreeMap<String, Vec<u8>>, String) {
    use sha2::{Digest as _, Sha256};
    let program = b"disposable downloaded bytes".repeat(100);
    let manifest = serde_json::to_vec(&release::Manifest {
        version: release::Version::parse("9.0.0").unwrap(),
        platform: release::this_platform(),
        program: "next.bin".into(),
        sha256: kyubi_fs::hex::encode(Sha256::digest(&program).as_ref()),
        size: program.len() as u64,
    })
    .unwrap();
    let (private, public) = release::new_key().unwrap();
    let signature = release::sign(&manifest, &private).unwrap();
    (
        BTreeMap::from([
            (format!("/{MANIFEST}"), manifest),
            (format!("/{SIGNATURE}"), signature),
            ("/next.bin".into(), program),
        ]),
        public,
    )
}
#[test]
fn download_signed_release_streams_bounded_writes_and_holds_ownership_until_caller_finishes() {
    struct Observed {
        disk: fetch_storage::Disk,
        maximum: Arc<AtomicUsize>,
    }
    impl Storage for Observed {
        fn perform(&mut self, action: Action) -> anyhow::Result<Answer> {
            if let Action::Write(bytes) = &action {
                self.maximum.fetch_max(bytes.len(), Ordering::Relaxed);
            }
            self.disk.perform(action)
        }
    }
    let (_temp, places, state) = installed();
    let (files, public) = release_files();
    let expected = files["/next.bin"].clone();
    let mut server = Server::start(false, move |path, stream, _| response(stream, &files, path));
    let mut settings = settings();
    settings.keys = vec![public];
    settings.fetch.buffer_bytes = std::num::NonZeroUsize::new(64).unwrap();
    settings.fetch.total_ms = std::num::NonZeroU64::new(3000).unwrap();
    let folder = places.root.join(STATE_DIR).join("download");
    let maximum = Arc::new(AtomicUsize::new(0));
    let storage = fetch_storage::Client::start(
        Observed {
            disk: fetch_storage::Disk::new(folder.clone()),
            maximum: maximum.clone(),
        },
        settings.fetch.storage_queue,
    )
    .unwrap();
    let finished = storage.completion();
    let (answer, worker) = bounded_run(
        places.clone(),
        settings.clone(),
        server.base.clone(),
        Some(storage),
    );
    let result = answer.recv_timeout(Duration::from_secs(5));
    server.stop();
    worker.join().unwrap();
    server.assert_paths(&[MANIFEST, SIGNATURE, "next.bin"]);
    let fetched = result.unwrap().unwrap();
    assert_eq!(
        std::fs::read(fetched.path().join("next.bin")).unwrap(),
        expected
    );
    assert!(
        kyubi_fs::FileLease::acquire(&folder).is_err(),
        "lease released while caller still reads"
    );
    assert!(maximum.load(Ordering::Relaxed) <= settings.fetch.buffer_bytes.get());
    assert!(!finished.load(Ordering::Acquire));
    intact(&places, &state);
    drop(fetched);
    cleanup(&places);
}
#[test]
fn download_bad_signature_and_oversized_bodies_never_fetch_a_program_or_change_active_state() {
    for mode in ["signature", "declared", "streamed"] {
        let (_temp, places, state) = installed();
        let (mut files, public) = release_files();
        files.get_mut(&format!("/{SIGNATURE}")).unwrap()[0] ^= 1;
        let mut server = Server::start(false, move |path, stream, _| {
            if mode == "declared" {
                let _ = stream.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 99999999\r\nConnection: close\r\n\r\n",
                );
            } else if mode == "streamed" {
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n");
                let _ = stream.write_all(&vec![b'x'; 10000]);
            } else {
                response(stream, &files, path);
            }
        });
        let mut settings = settings();
        settings.keys = vec![public];
        settings.manifest_bytes = 4096;
        let (answer, worker) = bounded_run(places.clone(), settings, server.base.clone(), None);
        let result = answer.recv_timeout(Duration::from_secs(3));
        server.stop();
        worker.join().unwrap();
        if mode == "signature" {
            server.assert_paths(&[MANIFEST, SIGNATURE]);
        } else {
            server.assert_paths(&[MANIFEST]);
        }
        let error = result.unwrap().err().expect("hostile download succeeded");
        let text = format!("{error:#}");
        assert!(
            text.contains("signature") || text.contains("byte cap"),
            "{text}"
        );
        intact(&places, &state);
        cleanup(&places);
    }
}

#[test]
fn download_blocked_storage_expires_but_keeps_its_lease_until_cleanup_finishes() {
    struct Blocked {
        disk: fetch_storage::Disk,
        entered: Option<mpsc::Sender<()>>,
        release: mpsc::Receiver<()>,
    }
    impl Storage for Blocked {
        fn perform(&mut self, action: Action) -> anyhow::Result<Answer> {
            if matches!(action, Action::Write(_))
                && let Some(entered) = self.entered.take()
            {
                let _ = entered.send(());
                let _ = self.release.recv();
            }
            self.disk.perform(action)
        }
    }
    let (_temp, places, state) = installed();
    let (entered, observed) = mpsc::channel();
    let (release, unblock) = mpsc::channel();
    let (files, _) = release_files();
    let mut server = Server::start(false, move |path, stream, _| response(stream, &files, path));
    let settings = settings();
    let folder = places.root.join(STATE_DIR).join("download");
    let storage = fetch_storage::Client::start(
        Blocked {
            disk: fetch_storage::Disk::new(folder.clone()),
            entered: Some(entered),
            release: unblock,
        },
        settings.fetch.storage_queue,
    )
    .unwrap();
    let finished = storage.completion();
    let (answer, worker) =
        bounded_run(places.clone(), settings, server.base.clone(), Some(storage));
    let began = observed.recv_timeout(Duration::from_secs(3));
    let result = answer.recv_timeout(Duration::from_secs(3));
    let owned_while_blocked = kyubi_fs::FileLease::acquire(&folder).is_err();
    let still_running = !finished.load(Ordering::Acquire);
    let _ = release.send(());
    server.stop();
    worker.join().unwrap();
    server.assert_paths(&[MANIFEST]);
    began.unwrap();
    let error = result.unwrap().err().expect("blocked storage succeeded");
    assert!(format!("{error:#}").contains("fetch total time budget exceeded"));
    assert!(
        owned_while_blocked && still_running,
        "cancelled I/O lost ownership before completion"
    );
    cleanup(&places);
    intact(&places, &state);
}

#[test]
fn download_production_client_refuses_http_and_times_out_a_stalled_tls_handshake() {
    let (_temp, places, state) = installed();
    let handshakes = Arc::new(AtomicUsize::new(0));
    let accepted = handshakes.clone();
    let mut server = Server::start(true, move |_, _, stop| {
        accepted.fetch_add(1, Ordering::Relaxed);
        hold(stop);
    });
    let config = settings();
    let http = fetch(&Source::Https(server.base.clone()), &places, &config)
        .err()
        .unwrap();
    assert!(format!("{http:#}").contains("https") || format!("{http:#}").contains("scheme"));
    assert_eq!(handshakes.load(Ordering::Relaxed), 0);
    cleanup(&places);
    let https = server.base.replacen("http:", "https:", 1);
    let (send, receive) = mpsc::channel();
    let site = places.clone();
    let worker = std::thread::spawn(move || {
        let _ = send.send(fetch(&Source::Https(https), &site, &config));
    });
    let result = receive.recv_timeout(Duration::from_secs(3));
    server.stop();
    worker.join().unwrap();
    assert_eq!(handshakes.load(Ordering::Relaxed), 1);
    let error = result
        .expect("production client outlived its external watchdog")
        .err()
        .expect("stalled TLS handshake succeeded");
    assert!(
        error
            .chain()
            .filter_map(|e| e.downcast_ref::<reqwest::Error>())
            .any(|e| e.is_timeout()),
        "{error:#}"
    );
    intact(&places, &state);
    cleanup(&places);
}

#[test]
fn download_storage_failure_is_reported_and_cleans_without_switching_the_program() {
    struct Full {
        disk: fetch_storage::Disk,
    }
    impl Storage for Full {
        fn perform(&mut self, action: Action) -> anyhow::Result<Answer> {
            if matches!(action, Action::Write(_)) {
                return Err(std::io::Error::from(std::io::ErrorKind::StorageFull).into());
            }
            self.disk.perform(action)
        }
    }
    let (_temp, places, state) = installed();
    let (files, _) = release_files();
    let mut server = Server::start(false, move |path, stream, _| response(stream, &files, path));
    let settings = settings();
    let storage = fetch_storage::Client::start(
        Full {
            disk: fetch_storage::Disk::new(places.root.join(STATE_DIR).join("download")),
        },
        settings.fetch.storage_queue,
    )
    .unwrap();
    let (answer, worker) =
        bounded_run(places.clone(), settings, server.base.clone(), Some(storage));
    let result = answer.recv_timeout(Duration::from_secs(3));
    server.stop();
    worker.join().unwrap();
    server.assert_paths(&[MANIFEST]);
    let error = result
        .unwrap()
        .err()
        .expect("full storage accepted the download");
    assert!(
        error
            .chain()
            .filter_map(|e| e.downcast_ref::<std::io::Error>())
            .any(|e| e.kind() == std::io::ErrorKind::StorageFull),
        "{error:#}"
    );
    cleanup(&places);
    intact(&places, &state);
}
