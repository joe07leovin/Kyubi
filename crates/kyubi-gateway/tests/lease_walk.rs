//! The site-exclusion walk with real processes (audit N02): two `kyubi-gateway` processes, each
//! on its own state folder, Kyubi's broker as its own process (the witness, reached through the
//! pinned `kyubi-broker-witness` package), and each box's link to it a TCP proxy this test cuts.
//! The write target is the disposable device: it timestamps every command it receives and says
//! which box sent it (each box writes as its own Sparkplug node).
//!
//! 1. Box A holds the site and writes. Its link is cut and a person hands over to box B: A's
//!    last write reaches the target before B's first.
//! 2. The witness goes down (its process killed): once B's grant runs out, nothing writes.
//! 3. The witness comes back; box A restarts and a request it took before is sent again with
//!    its approval: refused (fenced), and A writes nothing.
//! 4. Hole 63: every approval is a signature by the approver's key over the box's own sealed
//!    request; the same signature handed to the standby (box B) is refused there.
//!
//! 5. Hole 31: a take-over onto a witness that was reset (its counter back at 0) while the other
//!    box's write log copy holds generations 1 to 3 (and a forged `u64::MAX`): each generation
//!    the witness gives at or below one the other box wrote under is given up, never written
//!    with, until one above them; the forged one stops nothing.
//!
//! Every phase prints a `TIMING` line. The broker and its witness package are built by this test
//! (`cargo build -p kyubi-broker`), so the walk always runs the code of this checkout.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use approval::{Class, Keys};
use kyubi_core::source_lifecycle::{
    SourceHistory, SourceLifecycle, SourceTransition, source_origin,
};
use kyubi_core::{
    ActorId, ChannelAddress, DeviceId, EdgeId, Hash32, LogId, LogStore as _, MonoNs, Payload,
    PayloadEncoding, QualityClass, RawReading, Record, RunId, SourceChannel, SourceQuality,
    TimestampMs,
};
use kyubi_lease::testing::Link;
use kyubi_security::approval::digest::Purpose;
use kyubi_security::approval::policy::{ApprovalPolicy, SignedPolicy};
use kyubi_security::approval::testing::sign_policy;
use kyubi_security::approval::trust::{TrustEvent, TrustRecord};
use kyubi_wal::{LogMode, Sealing, WalConfig, WalWriter};
use native_mqtt_in::broker::{Broker, Options};
use rumqttc::{AsyncClient, Event, MqttOptions, Packet, QoS};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::BufRead as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::Mutex;

#[path = "support/approval.rs"]
mod approval;

const DEVICE: &str = "pump-1";
const ADDRESS: &str = "pump-1/speed_sp";
const TTL_MS: u64 = 3_000;
const MARGIN_MS: u64 = 800;
/// The longest write: margin (800) >= drift (300) + this, and ttl > 3 x margin.
const WRITE_TIMEOUT_MS: u64 = 400;
const BOXES: [&str; 2] = ["box-a", "box-b"];

struct Quiet;
impl kyubi_core::AlarmSink for Quiet {
    fn raise(&self, _: kyubi_core::Alarm) {}
}
fn now() -> i64 {
    i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis(),
    )
    .unwrap()
}

/// This machine's address on its network: the witness is reached by it, as a third machine
/// would be (`refuse_place` refuses loopback as "this box").
fn network_address() -> std::net::IpAddr {
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").unwrap();
    // No packet is sent: connecting a UDP socket only picks the route and its source address.
    socket
        .connect("192.0.2.1:9")
        .expect("the walk needs a network route (any non-loopback address)");
    let address = socket.local_addr().unwrap().ip();
    assert!(
        !address.is_loopback() && !address.is_unspecified(),
        "the walk needs a non-loopback address, found {address}"
    );
    address
}

/// `kyubi-broker` and `kyubi-broker-witness`, built from this checkout into this target folder.
fn broker_binaries() -> (PathBuf, PathBuf) {
    let mut build = Command::new(env!("CARGO"));
    build.args(["build", "--locked", "-p", "kyubi-broker", "--bins"]);
    if !cfg!(debug_assertions) {
        build.arg("--release");
    }
    let status = build.status().unwrap();
    assert!(status.success(), "building kyubi-broker failed");
    // target/<profile>/deps/lease_walk-… -> target/<profile>/
    let profile = std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_owned();
    let binary = |name: &str| profile.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    (binary("kyubi-broker"), binary("kyubi-broker-witness"))
}

fn sha256(path: &Path) -> String {
    use sha2::Digest as _;
    sha2::Sha256::digest(std::fs::read(path).unwrap())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The gateway's fixture package (its installed driver and intake), built now: the walk run
/// alone builds what it installs.
fn fixture_executable() -> PathBuf {
    static BUILT: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    BUILT
        .get_or_init(|| kyubi_lease::testing::test_program("kyubi-gateway", "fixture_package"))
        .clone()
}
type Manifest =
    fn(String, String, u64) -> Result<kyubi_adapter_contract::adapter::AdapterManifest, String>;
fn install(root: &Path, name: &str, argument: &str, manifest: Manifest) -> (Value, String) {
    use kyubi_config::packages::qualification::{install_candidate, native_candidate};
    let candidate = root.join(name);
    native_candidate(&candidate, &fixture_executable(), |path, sha, bytes| {
        let mut manifest = manifest(path.clone(), sha, bytes)?;
        manifest.entry = kyubi_adapter_contract::adapter::EntryPoint::Native {
            artifact: path,
            arguments: vec![argument.into()],
        };
        Ok(manifest)
    })
    .unwrap();
    let installed = install_candidate(&root.join("packages"), &candidate).unwrap();
    let manifest = &installed.package.manifest;
    let adapter = manifest
        .command
        .as_ref()
        .and_then(|c| c.adapter.clone())
        .unwrap_or_default();
    (
        json!({"adapter": manifest.id, "version": manifest.version, "digest": installed.package.digest}),
        adapter,
    )
}

/// A child process, killed when dropped, its output in a log file.
struct Process {
    child: Child,
    log: PathBuf,
}
impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Process {
    fn text(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }
    fn states(&self, id: &str) -> Vec<Value> {
        self.text()
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .filter(|line| line["id"] == id)
            .collect()
    }
    fn alive(&mut self) {
        assert!(
            self.child.try_wait().unwrap().is_none(),
            "{} stopped:\n{}",
            self.log.display(),
            self.text()
        );
    }
}

/// The witness: `kyubi-broker --config broker.toml`, on its own state folder; it says its
/// address on its first line.
fn start_broker(binary: &Path, folder: &Path, listen: &str) -> (Process, String) {
    let config = folder.join("broker.toml");
    let user = |name: &str| {
        format!(
            "[[users]]\nname = '{name}'\npassword = 'env:KYUBI_WALK_{}'\npublish = []\nsubscribe = []\nleases = ['example-writer']\n",
            name.replace('-', "_").to_uppercase()
        )
    };
    std::fs::write(
        &config,
        format!(
            "listen = '{listen}'\nstate_dir = '{}'\nplaintext_fixture = true\n\
             [limits]\nmax_packet_bytes = 8192\nconnections = 32\nmax_topic_bytes = 128\n\
             max_filters = 4\nmax_properties = 16\nsubscriptions = 8\noutbox = 32\ninflight = 8\n\
             packets_per_second = 100\nconnect_ms = 2000\nkeep_alive_s = 30\nlongest_lease_ms = {TTL_MS}\n\
             client_id_bytes = 64\nretained_topics = 64\nretained_bytes = 65536\n\
             {}{}[[leases]]\nname = 'example-writer'\n",
            folder.join("state").display(),
            user("box-a"),
            user("box-b"),
        ),
    )
    .unwrap();
    let log = folder.join("broker.log");
    let mut child = Command::new(binary)
        .arg("--config")
        .arg(&config)
        .env("KYUBI_WALK_BOX_A", "example-a-password")
        .env("KYUBI_WALK_BOX_B", "example-b-password")
        .stdout(Stdio::piped())
        .stderr(Stdio::from(std::fs::File::create(&log).unwrap()))
        .spawn()
        .unwrap();
    let mut line = String::new();
    std::io::BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let address = line
        .trim()
        .strip_prefix("READY kyubi-broker on ")
        .unwrap_or_else(|| panic!("the broker did not start: {line:?}"))
        .to_owned();
    (Process { child, log }, address)
}

/// One box: its own state folder, its own installed packages, its own source log.
struct Site {
    name: &'static str,
    root: PathBuf,
    config: PathBuf,
    digest: Value,
    raw: Arc<Mutex<WalWriter<Sealing>>>,
    channel: SourceChannel,
    run: RunId,
}

#[allow(clippy::too_many_arguments)]
async fn site(
    name: &'static str,
    root: PathBuf,
    intake_port: u16,
    witness: &Link,
    witness_package: &Path,
    first: bool,
    keys: &Keys,
    policy: &ApprovalPolicy,
) -> Site {
    std::fs::create_dir_all(&root).unwrap();
    let edge = format!("walk-{name}");
    let (mut driver, adapter) = install(
        &root,
        "driver-candidate",
        "--serve-sparkplug-driver",
        kyubi_sparkplug_write::package::manifest,
    );
    let (mut intake, _) = install(
        &root,
        "intake-candidate",
        "--serve-loopback-intake",
        kyubi_command_mqtt::package::manifest,
    );
    intake["settings"] = json!({"broker_host": "127.0.0.1", "broker_port": intake_port});
    // Each box writes as its own node, so the target can tell who wrote.
    let document = root.join("sparkplug.toml");
    std::fs::write(
        &document,
        format!(
            "[sparkplug_write]\nclient_id = 'writer-{name}'\nreconnect_first_ms = 200\n\
             [sparkplug_write.metrics.\"{ADDRESS}\"]\ngroup = 'plant'\nnode = '{name}'\n\
             device = '{DEVICE}'\nmetric = 'Setpoints/speed'\ndatatype = 'Int16'\n"
        ),
    )
    .unwrap();
    driver["settings"] = json!(document);
    let endpoint = format!("127.0.0.1:{intake_port}");
    let (host, port) = witness
        .url
        .trim_start_matches("http://")
        .rsplit_once(':')
        .unwrap();
    let config = root.join("gateway.toml");
    std::fs::write(
        &config,
        toml::to_string(&json!({
            "edge": edge,
            "write_dir": root.join("write"), "raw_dir": root.join("raw"),
            "packages": root.join("packages"), "driver_dir": root.join("driver"),
            "kill_switch": root.join("kill"),
            "acknowledge_insecure_simulator": true,
            "gateway_user": "gateway", "username": "env:KYUBI_DISPOSABLE_USERNAME",
            "password": "env:KYUBI_DISPOSABLE_PASSWORD",
            "approval_policy": root.join("approval.json"),
            "driver": driver, "intake": intake,
            "points": [{
                "alias": "speed", "device": DEVICE, "endpoint": endpoint, "address": ADDRESS,
                "minimum": -100, "maximum": 100, "max_step": 10,
                "ttl_ms": 30_000, "observation_age_ms": 60_000,
                "write_timeout_ms": WRITE_TIMEOUT_MS, "confirmation_timeout_ms": 1_500
            }],
            "lease": {
                "me": name,
                "boxes": ["box-a.example", "box-b.example"],
                "here": [format!("{name}.example")],
                "ttl_ms": TTL_MS, "margin_ms": MARGIN_MS, "drift_ms": 300,
                "take_file": root.join("take"),
                "take_at_start": first,
                "broker": {
                    "package": witness_package,
                    "sha256": sha256(witness_package),
                    "frame_bytes": 65_536,
                    "host": host, "port": port.parse::<u16>().unwrap(),
                    "lease": "example-writer",
                    "password": "env:KYUBI_LEASE_PASSWORD",
                    "call_ms": 500, "max_packet_bytes": 8_192,
                    "plaintext_fixture": true
                }
            }
        }))
        .unwrap(),
    )
    .unwrap();
    std::fs::write(root.join("kill"), "off\n").unwrap();
    // Both boxes take the same signed approval policy; each seals it in its own log.
    approval::write_first(keys, &root.join("approval.json"), policy);

    let edge = EdgeId::new(&edge).unwrap();
    let mut raw = WalWriter::<Sealing>::open(
        WalConfig::builder(
            root.join("raw"),
            LogId::raw(edge),
            LogMode::Sealing,
            Arc::new(Quiet),
        )
        .plaintext("test fixture")
        .build()
        .unwrap(),
    )
    .await
    .unwrap();
    let opened = raw
        .append(vec![Record::SourceLifecycle(SourceLifecycle {
            by: ActorId::new("fixture-source").unwrap(),
            device: DeviceId::new(DEVICE).unwrap(),
            origin: source_origin(&adapter, &endpoint),
            selected: Hash32::from_bytes([1; 32]),
            history: SourceHistory::ThisEpoch,
            at: TimestampMs::new(now()),
            transition: SourceTransition::Opened,
        })])
        .await
        .unwrap()[0]
        .id();
    let run = RunId::new(opened.get());
    let channel = SourceChannel {
        device: DeviceId::new(DEVICE).unwrap(),
        adapter,
        address: ChannelAddress::new(ADDRESS).unwrap(),
        encoding: PayloadEncoding::I16Be,
    };
    let raw = Arc::new(Mutex::new(raw));
    reading(&raw, &channel, run, 0, 1).await;
    let described = Command::new(env!("CARGO_BIN_EXE_kyubi-gateway"))
        .arg("--config")
        .arg(&config)
        .arg("--describe")
        .output()
        .unwrap();
    assert!(
        described.status.success(),
        "{}",
        String::from_utf8_lossy(&described.stderr)
    );
    let digest =
        serde_json::from_slice::<Value>(&described.stdout).unwrap()["policyDigest"].clone();
    Site {
        name,
        root,
        config,
        digest,
        raw,
        channel,
        run,
    }
}

impl Site {
    fn start(&self, log: &str) -> Process {
        let log = self.root.join(log);
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log)
            .unwrap();
        let child = Command::new(env!("CARGO_BIN_EXE_kyubi-gateway"))
            .arg("--config")
            .arg(&self.config)
            .env("KYUBI_DISPOSABLE_USERNAME", "gateway")
            .env("KYUBI_DISPOSABLE_PASSWORD", "simulator")
            .env(
                "KYUBI_LEASE_PASSWORD",
                format!("example-{}-password", &self.name[4..]),
            )
            .stdout(Stdio::from(file.try_clone().unwrap()))
            .stderr(Stdio::from(file))
            .spawn()
            .unwrap();
        Process { child, log }
    }
}

async fn reading(
    raw: &Mutex<WalWriter<Sealing>>,
    channel: &SourceChannel,
    run: RunId,
    value: i16,
    mono: u64,
) {
    let mut raw = raw.lock().await;
    raw.append(vec![Record::RawPayload(RawReading {
        channel: channel.clone(),
        payload: Payload::from(value.to_be_bytes().to_vec()),
        run,
        t_wall: TimestampMs::new(now()),
        t_mono: MonoNs::new(mono),
        t_origin: None,
        source_id: None,
        source_quality: Some(SourceQuality {
            class: QualityClass::Good,
            native: Some(0),
        }),
        late: None,
    })])
    .await
    .unwrap();
    raw.record_acked_head().await.unwrap();
}

/// A box's source log, the channel its read-backs are sealed on, and its run.
type SourceLog = (Arc<Mutex<WalWriter<Sealing>>>, SourceChannel, RunId);

/// A command as the target received it.
#[derive(Debug, Clone)]
struct Write {
    at: Instant,
    by: String,
}

/// The disposable target: one device both boxes write to. It timestamps each command, notes
/// the node (box) that sent it, and seals the new value in that box's source log (a read-back).
async fn target(port: u16, logs: BTreeMap<String, SourceLog>) -> Arc<std::sync::Mutex<Vec<Write>>> {
    let mut options = MqttOptions::new("walk-device", "127.0.0.1", port);
    options.set_keep_alive(Duration::from_secs(5));
    let (client, mut events) = AsyncClient::new(options, 16);
    client
        .subscribe("spBv1.0/plant/+/+/#", QoS::AtLeastOnce)
        .await
        .unwrap();
    let writes: Arc<std::sync::Mutex<Vec<Write>>> = Arc::default();
    let seen = writes.clone();
    let (ready_tx, ready) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        let _client = client;
        let mut ready_tx = Some(ready_tx);
        let mut mono = 10;
        while let Ok(event) = events.poll().await {
            match event {
                Event::Incoming(Packet::SubAck(_)) => {
                    if let Some(tx) = ready_tx.take() {
                        let _ = tx.send(());
                    }
                }
                Event::Incoming(Packet::Publish(p)) => {
                    let at = Instant::now();
                    let topic = p.topic.clone();
                    let by = topic.split('/').nth(3).unwrap_or_default().to_owned();
                    let metric = &kyubi_sparkplug::proto::decode(&p.payload).unwrap().metrics[0];
                    let value = match metric.value {
                        Some(kyubi_sparkplug::proto::metric::Value::IntValue(v)) => {
                            i64::from(v as i32)
                        }
                        Some(kyubi_sparkplug::proto::metric::Value::LongValue(v)) => v as i64,
                        ref other => panic!("unexpected command value {other:?}"),
                    };
                    seen.lock().unwrap().push(Write { at, by: by.clone() });
                    if let Some((raw, channel, run)) = logs.get(&by) {
                        mono += 1;
                        reading(raw, channel, *run, i16::try_from(value).unwrap(), mono).await;
                    }
                }
                _ => {}
            }
        }
    });
    ready.await.unwrap();
    writes
}

/// The people: a request and, a moment later, its approval, to each box named.
struct People {
    client: AsyncClient,
}
impl People {
    async fn connect(port: u16) -> Self {
        let mut options = MqttOptions::new("walk-people", "127.0.0.1", port);
        options.set_keep_alive(Duration::from_secs(5));
        let (client, mut events) = AsyncClient::new(options, 64);
        tokio::spawn(async move { while events.poll().await.is_ok() {} });
        Self { client }
    }
    async fn send(&self, site: &str, actor: &str, action: &str, body: &Value) {
        self.client
            .publish(
                format!("kyubi-command/walk-{site}/{actor}/{action}"),
                QoS::AtLeastOnce,
                false,
                body.to_string(),
            )
            .await
            .unwrap();
    }
}

fn request(id: &str, value: i64, digest: &Value) -> Value {
    let issued = now();
    json!({"id": id, "target": "speed", "value": value, "issued_at_ms": issued,
        "expires_at_ms": issued + 20_000, "policy_digest": digest,
        "reason": "lease walk", "replace": false})
}
/// The approver's signed approval of `request` (its box's own digest inside).
fn approval(request: &Value, keys: &Keys, policy: &ApprovalPolicy) -> Value {
    let subject = approval::subject(request, "requester", PayloadEncoding::I16Be, "", policy);
    approval::signed(
        json!({"id": request["id"], "policy_digest": request["policy_digest"]}),
        &keys.approver,
        Purpose::Approve,
        &subject,
    )
}
/// Not sent, because the box does not hold the lease.
fn fenced(gateway: &Process, id: &str) -> bool {
    gateway.states(id).iter().any(|s| s["state"] == "Failed")
        && gateway.text().contains(&format!(
            "{id}: not sent: this box does not hold the site's lease"
        ))
}

async fn until(what: &str, within: Duration, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(
            start.elapsed() < within,
            "{what} did not happen in {within:?}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}
fn ms(d: Duration) -> u128 {
    d.as_millis()
}

#[tokio::test(flavor = "multi_thread")]
async fn one_writer_with_two_gateway_processes_and_the_broker_as_its_own_process() {
    let walk = Instant::now();
    let (broker_binary, witness_package) = broker_binaries();
    let folder = tempfile::tempdir().unwrap();
    let folder = folder.path();
    let witness_folder = folder.join("witness");
    std::fs::create_dir_all(&witness_folder).unwrap();
    let (mut witness, listen) = start_broker(&broker_binary, &witness_folder, "127.0.0.1:0");
    // Each box's link to the witness, on this machine's network address.
    let network = network_address();
    let at = format!("http://{listen}");
    let links = [Link::on(network, &at).await, Link::on(network, &at).await];

    let bus = Broker::start("127.0.0.1:0".parse().unwrap(), Options::new(64 * 1024, 256))
        .await
        .unwrap();
    let port = bus.address().port();
    // One signed approval policy for the site, taken by both boxes.
    let keys = Arc::new(Keys::new());
    let policy = approval::first(
        &keys,
        &[Class {
            name: "pumps",
            targets: &["speed"],
            approvers: 1,
        }],
        &[("approver", &["pumps"])],
    );
    let a = site(
        "box-a",
        folder.join("box-a"),
        port,
        &links[0],
        &witness_package,
        true,
        &keys,
        &policy,
    )
    .await;
    let b = site(
        "box-b",
        folder.join("box-b"),
        port,
        &links[1],
        &witness_package,
        false,
        &keys,
        &policy,
    )
    .await;
    let writes = target(
        port,
        [&a, &b]
            .iter()
            .map(|s| (s.name.to_owned(), (s.raw.clone(), s.channel.clone(), s.run)))
            .collect(),
    )
    .await;
    let people = Arc::new(People::connect(port).await);
    let mut gateway_a = a.start("gateway.log");
    let mut gateway_b = b.start("gateway.log");
    until("box A holding the site", Duration::from_secs(20), || {
        gateway_a.text().contains("this box holds the site")
    })
    .await;
    // Each box starts with its kill switch engaged; the admin's key clears each (sent until the
    // box's intake has subscribed).
    for (site, gateway) in BOXES.iter().zip([&gateway_a, &gateway_b]) {
        let started = Instant::now();
        while !approval::kill_clear(&gateway.text()) {
            assert!(
                started.elapsed() < Duration::from_secs(20),
                "{site}: the kill switch was not cleared:\n{}",
                gateway.text()
            );
            if let Some(engaged) = approval::engaged(&gateway.text()) {
                people
                    .send(
                        site,
                        "admin",
                        "clear-kill",
                        &approval::clear(&keys, &engaged, &policy),
                    )
                    .await;
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
    }

    // The requests: one every 1.2 s (approvals per point per second are a setting), sent to
    // both boxes with each box's policy digest, approved 300 ms later.
    let digests = [a.digest.clone(), b.digest.clone()];
    let (stop, mut stopped) = tokio::sync::watch::channel(false);
    let sender = {
        let people = people.clone();
        let (keys, policy) = (keys.clone(), policy.clone());
        tokio::spawn(async move {
            let mut n = 0_i64;
            loop {
                n += 1;
                let id = format!("w-{n}");
                let bodies: Vec<Value> = digests
                    .iter()
                    .map(|digest| request(&id, n % 2 + 1, digest))
                    .collect();
                for (site, body) in BOXES.iter().zip(&bodies) {
                    people.send(site, "requester", "request", body).await;
                }
                tokio::time::sleep(Duration::from_millis(300)).await;
                for (site, body) in BOXES.iter().zip(&bodies) {
                    people
                        .send(site, "approver", "approve", &approval(body, &keys, &policy))
                        .await;
                }
                tokio::select! {
                    _ = stopped.changed() => break,
                    () = tokio::time::sleep(Duration::from_millis(900)) => {}
                }
            }
            // The last request sent (with its approval).
            format!("w-{n}")
        })
    };
    let by = |who: &str| -> Vec<Write> {
        writes
            .lock()
            .unwrap()
            .iter()
            .filter(|w| w.by == who)
            .cloned()
            .collect()
    };
    until("two writes from box A", Duration::from_secs(30), || {
        by("box-a").len() >= 2
    })
    .await;
    gateway_a.alive();
    gateway_b.alive();
    assert!(
        by("box-b").is_empty(),
        "the standby wrote: {:?}",
        by("box-b")
    );

    // 1. A's link to the witness is cut; a person hands over to B.
    links[0].cut();
    let cut = Instant::now();
    std::fs::write(b.root.join("take"), "take over\n").unwrap();
    until("two writes from box B", Duration::from_secs(30), || {
        by("box-b").len() >= 2
    })
    .await;
    let (last_a, first_b) = (
        by("box-a").last().unwrap().at,
        by("box-b").first().unwrap().at,
    );
    assert!(
        last_a < first_b,
        "box A's last write came after box B's first"
    );
    // A stopped within ttl - margin of its last grant (a grant is at most one renewal old).
    assert!(
        last_a.saturating_duration_since(cut)
            <= Duration::from_millis(TTL_MS - MARGIN_MS + WRITE_TIMEOUT_MS),
        "box A wrote {} ms after its link was cut",
        ms(last_a.saturating_duration_since(cut))
    );
    println!(
        "TIMING handover: A's last write {} ms after the cut, B's first {} ms after it, gap {} ms",
        ms(last_a.saturating_duration_since(cut)),
        ms(first_b.duration_since(cut)),
        ms(first_b.duration_since(last_a))
    );
    gateway_a.alive();

    // 2. The witness goes down: its process is killed.
    drop(witness);
    let down = Instant::now();
    tokio::time::sleep(Duration::from_millis(TTL_MS + 2_000)).await;
    let after = |since: Instant| -> Vec<Write> {
        writes
            .lock()
            .unwrap()
            .iter()
            .filter(|w| w.at > since)
            .cloned()
            .collect()
    };
    let quiet_from = down + Duration::from_millis(TTL_MS - MARGIN_MS + WRITE_TIMEOUT_MS);
    assert!(
        after(quiet_from).is_empty(),
        "a write with the witness down: {:?}",
        after(quiet_from)
            .iter()
            .map(|w| (w.by.clone(), ms(w.at.duration_since(down))))
            .collect::<Vec<_>>()
    );
    let last_before = writes.lock().unwrap().last().unwrap().at;
    println!(
        "TIMING witness down: the last write {} ms after the witness went down; none in the {} ms after that",
        ms(last_before.saturating_duration_since(down)),
        ms(Instant::now().duration_since(last_before))
    );

    // 3. The witness comes back on its address with its state; B goes on writing.
    let (back, _) = start_broker(&broker_binary, &witness_folder, &listen);
    witness = back;
    let returned = Instant::now();
    let count = by("box-b").len();
    until("box B writing again", Duration::from_secs(30), || {
        by("box-b").len() > count
    })
    .await;
    println!(
        "TIMING witness back: B's next write {} ms after the witness came back",
        ms(by("box-b").last().unwrap().at.duration_since(returned))
    );
    // A request box A takes, then A is killed before its approval; A's link is joined and A
    // restarts; the same request and its approval are sent to A again.
    let replay = request("replayed", 3, &a.digest);
    people.send("box-a", "requester", "request", &replay).await;
    until("A taking the request", Duration::from_secs(20), || {
        gateway_a
            .states("replayed")
            .iter()
            .any(|s| s["state"] == "Pending")
    })
    .await;
    drop(gateway_a);
    links[0].join();
    let restarted = Instant::now();
    let mut gateway_a = a.start("restarted.log");
    until(
        "box A asking the witness after its restart",
        Duration::from_secs(20),
        || gateway_a.text().contains("lease: "),
    )
    .await;
    assert!(!gateway_a.text().contains("this box holds the site"));
    let replayed = Instant::now();
    let before = by("box-a").len();
    // Sent again until the restarted intake has subscribed: a resend of the same id is the
    // same request.
    while !fenced(&gateway_a, "replayed") {
        gateway_a.alive();
        assert!(
            replayed.elapsed() < Duration::from_secs(20),
            "the replayed request was not refused:\n{}",
            gateway_a.text()
        );
        people.send("box-a", "requester", "request", &replay).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        people
            .send(
                "box-a",
                "approver",
                "approve",
                &approval(&replay, &keys, &policy),
            )
            .await;
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    assert_eq!(by("box-a").len(), before, "box A wrote after its restart");
    assert!(
        by("box-a").iter().all(|w| w.at < restarted),
        "box A wrote after its restart"
    );
    println!(
        "TIMING replay: refused {} ms after it was sent again; A wrote nothing since its restart",
        ms(Instant::now().duration_since(replayed) - Duration::from_millis(1_500))
    );
    // The requests stop, and box B's last one ends, before the standby request is asked: one
    // request per point waits at a time, so a request still waiting there would leave the
    // standby request refused as busy, never taken.
    let _ = stop.send(true);
    let last = sender.await.unwrap();
    until("B ending its last request", Duration::from_secs(20), || {
        gateway_b.states(&last).last().is_some_and(|s| {
            s["state"].as_str().is_some_and(|state| {
                [
                    "Confirmed",
                    "Failed",
                    "Refused",
                    "Cancelled",
                    "Reached",
                    "NotReached",
                ]
                .iter()
                .any(|end| state.starts_with(end))
            })
        })
    })
    .await;
    // 4. Hole 63: the same request asked of both boxes, approved on box A only. That approval's
    // signature, handed to the standby under its own policy digest, is refused there: it signs
    // box A's sealed request, not box B's.
    let standby = [
        request("standby", 2, &a.digest),
        request("standby", 2, &b.digest),
    ];
    for (site, body) in BOXES.iter().zip(&standby) {
        people.send(site, "requester", "request", body).await;
    }
    until(
        "B taking the standby request",
        Duration::from_secs(20),
        || {
            gateway_b
                .states("standby")
                .iter()
                .any(|s| s["state"] == "Pending")
        },
    )
    .await;
    let mut handed = approval(&standby[0], &keys, &policy);
    handed["body"]["policy_digest"] = b.digest.clone();
    people.send("box-b", "approver", "approve", &handed).await;
    until("B refusing A's approval", Duration::from_secs(20), || {
        gateway_b.states("standby").iter().any(|s| {
            s["error"]
                .as_str()
                .is_some_and(|e| e.starts_with("approval refused"))
        })
    })
    .await;
    assert!(
        !gateway_b
            .states("standby")
            .iter()
            .any(|s| s["state"] == "Approved")
    );
    gateway_a.alive();
    gateway_b.alive();
    witness.alive();
    // Every write reached the target from one box at a time: A's, then B's.
    let order: Vec<String> = writes
        .lock()
        .unwrap()
        .iter()
        .map(|w| w.by.clone())
        .collect();
    let switch = order.iter().position(|b| b == "box-b").unwrap();
    assert!(
        order[..switch].iter().all(|b| b == "box-a")
            && order[switch..].iter().all(|b| b == "box-b"),
        "the writers interleaved: {order:?}"
    );
    println!(
        "TIMING walk: {} writes ({} by A, {} by B) in {} ms",
        order.len(),
        switch,
        order.len() - switch,
        ms(walk.elapsed())
    );
    bus.stop().await;
}

/// The other box's write log, as the link copies it: the site's first policy, then `tenures`.
async fn peer_log(dir: &Path, edge: &str, signed: SignedPolicy, tenures: &[u64]) {
    let mut writer = WalWriter::<Sealing>::open(
        WalConfig::builder(
            dir,
            LogId::write(EdgeId::new(edge).unwrap()),
            LogMode::Sealing,
            Arc::new(Quiet),
        )
        .plaintext("test fixture")
        .build()
        .unwrap(),
    )
    .await
    .unwrap();
    let admission = kyubi_security::approval::testing::trust_state()
        .admit_next(&signed, 1)
        .unwrap()
        .admission;
    let mut events = vec![TrustEvent::Policy {
        signed,
        admission,
        at_ms: 1,
    }];
    events.extend(tenures.iter().map(|&generation| TrustEvent::Tenure {
        generation,
        holder: "box-b".into(),
        at_ms: 2,
    }));
    for event in events {
        writer
            .append(vec![Record::of(&TrustRecord(event)).unwrap()])
            .await
            .unwrap();
    }
    writer.close().await.unwrap();
}

/// The highest generation the gateway's last ownership line names.
fn highest_generation(gateway: &Process) -> Option<u64> {
    gateway
        .text()
        .lines()
        .rev()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find_map(|line| line["ownership"]["highestGeneration"].as_u64())
}

/// Hole 31, item 3: the witness was reset (a fresh broker: its counter is 0) while box B's write
/// log, copied to box A, holds generations 1 to 3 and a forged `u64::MAX`. Box A takes the site:
/// the witness gives 1, which box B wrote under, so A gives the tenure up and asks again (a
/// person's take); 2 and 3 the same; 4 is above them and A writes under it. The forged generation
/// is above anything the witness confirmed, so it is never believed and the site writes.
#[tokio::test(flavor = "multi_thread")]
async fn a_take_over_onto_a_reset_witness_gives_up_each_generation_the_other_box_wrote_under() {
    let (broker_binary, witness_package) = broker_binaries();
    let folder = tempfile::tempdir().unwrap();
    let folder = folder.path();
    let witness_folder = folder.join("witness");
    std::fs::create_dir_all(&witness_folder).unwrap();
    let (mut witness, listen) = start_broker(&broker_binary, &witness_folder, "127.0.0.1:0");
    let link = Link::on(network_address(), &format!("http://{listen}")).await;
    let bus = Broker::start("127.0.0.1:0".parse().unwrap(), Options::new(64 * 1024, 256))
        .await
        .unwrap();
    let port = bus.address().port();
    let keys = Keys::new();
    let policy = approval::first(
        &keys,
        &[Class {
            name: "pumps",
            targets: &["speed"],
            approvers: 1,
        }],
        &[("approver", &["pumps"])],
    );
    let a = site(
        "box-a",
        folder.join("box-a"),
        port,
        &link,
        &witness_package,
        true,
        &keys,
        &policy,
    )
    .await;
    // Box B's write log copy, as box A's link keeps it.
    let copy = folder.join("box-b-copy");
    peer_log(
        &copy,
        "walk-box-b",
        sign_policy(policy.clone(), &[&keys.admin]),
        &[1, 2, 3, u64::MAX],
    )
    .await;
    let mut config: toml::Table =
        toml::from_str(&std::fs::read_to_string(&a.config).unwrap()).unwrap();
    config.insert(
        "peer_write_log".into(),
        toml::Value::try_from(json!({"path": copy, "edge": "walk-box-b"})).unwrap(),
    );
    std::fs::write(&a.config, toml::to_string(&config).unwrap()).unwrap();
    // The configuration is part of the gateway's policy digest: what requests now name.
    let described = Command::new(env!("CARGO_BIN_EXE_kyubi-gateway"))
        .arg("--config")
        .arg(&a.config)
        .arg("--describe")
        .output()
        .unwrap();
    assert!(
        described.status.success(),
        "{}",
        String::from_utf8_lossy(&described.stderr)
    );
    let digest =
        serde_json::from_slice::<Value>(&described.stdout).unwrap()["policyDigest"].clone();
    // A person hands the site to box A for as long as it takes (each take asks the witness again).
    std::fs::write(a.root.join("take"), "take over\n").unwrap();
    let writes = target(
        port,
        [(a.name.to_owned(), (a.raw.clone(), a.channel.clone(), a.run))]
            .into_iter()
            .collect(),
    )
    .await;
    let people = People::connect(port).await;
    let mut gateway = a.start("gateway.log");
    let started = Instant::now();
    while !approval::kill_clear(&gateway.text()) {
        gateway.alive();
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "the kill switch was not cleared:\n{}",
            gateway.text()
        );
        if let Some(engaged) = approval::engaged(&gateway.text()) {
            people
                .send(
                    "box-a",
                    "admin",
                    "clear-kill",
                    &approval::clear(&keys, &engaged, &policy),
                )
                .await;
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    // Requests, one every 1.2 s, until one reaches the target.
    let mut n = 0;
    while writes.lock().unwrap().is_empty() {
        gateway.alive();
        assert!(
            started.elapsed() < Duration::from_secs(60),
            "box A never wrote:\n{}",
            gateway.text()
        );
        n += 1;
        let body = request(&format!("r-{n}"), n % 2 + 1, &digest);
        people.send("box-a", "requester", "request", &body).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        people
            .send(
                "box-a",
                "approver",
                "approve",
                &approval(&body, &keys, &policy),
            )
            .await;
        tokio::time::sleep(Duration::from_millis(900)).await;
    }
    let text = gateway.text();
    for generation in 1..=3 {
        assert!(
            text.contains(&format!(
                "lease generation {generation} is not above {generation}, already written under: nothing is written with it; the tenure is given up"
            )),
            "generation {generation} was not given up:\n{text}"
        );
    }
    assert!(
        text.contains("this box holds the site (fencing number 4)"),
        "{text}"
    );
    assert_eq!(highest_generation(&gateway), Some(4), "{text}");
    gateway.alive();
    witness.alive();
    bus.stop().await;
}
