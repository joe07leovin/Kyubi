//! Kokonoe end to end (ADR 0018, M6 step 9): a Mosquitto container, an MQTT
//! collector that sees what a subscriber sees, and an edge folder with a
//! `channels.toml`, a mapping and a `kyubi run` to point at them.
//!
//! Needs Docker. The tests that use it are `#[ignore]`.

use std::collections::BTreeSet;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kyubi_core::mapping_rules::RawMappingRow;
use kyubi_core::{EdgeId, LogId, SeqId};
use kyubi_mqtt::PositionFile;
use rumqttc::{AsyncClient, Event, Incoming, MqttOptions, QoS};
use serde_json::Value;
use tokio::task::JoinHandle;

use super::process::{Process, kyubi};

pub const EDGE: &str = "edge-kokonoe-it";
pub const GROUP: &str = "plant";
pub const NODE: &str = "edge-it";
pub const STEP_UP: &str = "nsu=http://microsoft.com/Opc/OpcPlc/;s=StepUp";
pub const RANDOM: &str = "nsu=http://microsoft.com/Opc/OpcPlc/;s=RandomSignedInt32";
pub const FAST: &str = "nsu=http://microsoft.com/Opc/OpcPlc/;s=FastUInt1";

/// Point A (`StepUp`) and point B (`RandomSignedInt32`) as the mapping names them.
pub const A_STATE: &str = "kokonoe/gis/pbg/salts/u200/tk-201/level/state";
pub const B_STATE: &str = "kokonoe/gis/pbg/salts/u200/p-101/speed/state";
pub const STATUS: &str = "kokonoe-meta/edge-kokonoe-it/_status";

const MOSQUITTO: &str = "eclipse-mosquitto:2";
/// Persistence on and no queue limit: a graceful restart keeps retained
/// messages and a persistent subscriber's queue.
const MOSQUITTO_CONF: &str = "listener 1883\nallow_anonymous true\npersistence true\n\
persistence_location /mosquitto/data/\nautosave_interval 1\nautosave_on_changes false\n\
max_queued_messages 0\n";
const LABEL: &str = "kyubi-test=kokonoe-mosquitto";

fn docker(args: &[&str]) -> String {
    let out = Command::new("docker").args(args).output().unwrap();
    assert!(
        out.status.success(),
        "`docker {}` failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn logs(name: &str) -> String {
    let out = Command::new("docker")
        .args(["logs", name])
        .output()
        .unwrap();
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

/// A Mosquitto in Docker with persistence on, on a free port of 127.0.0.1.
/// Removed when dropped.
pub struct Broker {
    name: String,
    port: u16,
    _dir: tempfile::TempDir,
}

impl Broker {
    pub fn start() -> Self {
        static N: AtomicU64 = AtomicU64::new(0);
        remove_orphans();
        let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
        let conf = dir.path().join("mosquitto.conf");
        std::fs::write(&conf, MOSQUITTO_CONF).unwrap();
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let pid = std::process::id();
        let name = format!(
            "kyubi-kokonoe-mosq-{pid}-{}",
            N.fetch_add(1, Ordering::Relaxed)
        );
        docker(&[
            "run",
            "--detach",
            "--name",
            &name,
            "--label",
            LABEL,
            "--label",
            &format!("kyubi-test-run={pid}"),
            "--publish",
            &format!("127.0.0.1:{port}:1883"),
            "--volume",
            &format!("{}:/mosquitto/config/mosquitto.conf:ro", conf.display()),
            MOSQUITTO,
        ]);
        let broker = Self {
            name,
            port,
            _dir: dir,
        };
        broker.wait_running(1);
        broker
    }

    /// Restores the broker container without requiring another restart.
    pub fn ensure_up(&self) -> Result<(), String> {
        ensure_container_up(&self.name)
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Graceful stop (SIGTERM, up to 5 s): Mosquitto saves its store.
    pub fn stop(&self) {
        docker(&["stop", "--time", "5", &self.name]);
    }

    /// Starts a stopped broker again and waits until it runs.
    pub fn start_again(&self) {
        let before = logs(&self.name).matches(" running").count();
        docker(&["start", &self.name]);
        self.wait_running(before + 1);
    }

    /// SIGKILL: no store is written.
    pub fn kill(&self) {
        docker(&["kill", &self.name]);
    }

    /// Freezes the broker: connections stay open, nothing is answered.
    pub fn pause(&self) {
        docker(&["pause", &self.name]);
    }

    pub fn unpause(&self) {
        docker(&["unpause", &self.name]);
    }

    fn wait_running(&self, times: usize) {
        let began = Instant::now();
        while logs(&self.name).matches(" running").count() < times {
            assert!(
                began.elapsed() < Duration::from_secs(60),
                "mosquitto did not start: {}",
                logs(&self.name)
            );
            std::thread::sleep(Duration::from_millis(200));
        }
    }
}

impl Drop for Broker {
    fn drop(&mut self) {
        let _ = Command::new("docker")
            .args(["rm", "--force", &self.name])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

/// Removes broker containers whose test process is gone (a killed run).
fn remove_orphans() {
    let listed = docker(&[
        "ps",
        "--all",
        "--filter",
        &format!("label={LABEL}"),
        "--format",
        "{{.ID}} {{.Label \"kyubi-test-run\"}}",
    ]);
    for line in listed.lines() {
        let Some((id, pid)) = line.split_once(' ') else {
            continue;
        };
        let alive = Command::new("ps")
            .args(["-p", pid])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if !alive {
            let _ = Command::new("docker").args(["rm", "--force", id]).status();
        }
    }
}

/// One message as a subscriber got it.
#[derive(Debug, Clone)]
pub struct Msg {
    pub topic: String,
    pub payload: Vec<u8>,
    /// Set by the broker on a retained message sent at subscribe time.
    pub retain: bool,
}

impl Msg {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.payload).into_owned()
    }

    /// The payload as JSON; `Null` if it is not.
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.payload).unwrap_or(Value::Null)
    }

    fn is_status(&self, state: &str) -> bool {
        self.topic == STATUS && self.json()["status"] == state
    }
}

/// How many messages `msgs` has on `topic`.
pub fn count(msgs: &[Msg], topic: &str) -> usize {
    msgs.iter().filter(|m| m.topic == topic).count()
}

/// How many `_status` messages say `state` (`online` or `offline`).
pub fn status_count(msgs: &[Msg], state: &str) -> usize {
    msgs.iter().filter(|m| m.is_status(state)).count()
}

/// How many Sparkplug messages of `kind` (`NBIRTH`, `NDEATH`, ...) there are.
pub fn spb_count(msgs: &[Msg], kind: &str) -> usize {
    msgs.iter()
        .filter(|m| m.topic.starts_with(&format!("spBv1.0/{GROUP}/{kind}/")))
        .count()
}

/// The `seq` of every JSON `state` and `_recovery` message, with how often
/// each arrived.
pub fn seqs(msgs: &[Msg]) -> std::collections::BTreeMap<u64, u64> {
    let mut seen = std::collections::BTreeMap::new();
    for m in msgs {
        if let Some(seq) = payload_seq(&m.topic, &m.payload) {
            *seen.entry(seq).or_insert(0) += 1;
        }
    }
    seen
}

/// The `seq` of a value or recovery message; `None` for anything else.
pub fn payload_seq(topic: &str, payload: &[u8]) -> Option<u64> {
    if !(topic.starts_with("kokonoe/") && topic.ends_with("/state")
        || topic.starts_with("kokonoe-meta/") && topic.ends_with("/_recovery"))
    {
        return None;
    }
    serde_json::from_slice::<Value>(payload).ok()?["seq"].as_u64()
}

/// A subscriber on its own client: QoS 1, resubscribes after every connect.
pub struct Collector {
    msgs: Arc<Mutex<Vec<Msg>>>,
    task: JoinHandle<()>,
}

impl Collector {
    /// Keeps every message. `persistent` keeps the session (and the
    /// broker's queue for it) across reconnects.
    pub fn start(port: u16, id: &str, filters: &[&str], persistent: bool) -> Self {
        Self::start_with(port, id, filters, persistent, true, |_| {})
    }

    /// Calls `sink` for each message and keeps it only if `keep`.
    pub fn start_with(
        port: u16,
        id: &str,
        filters: &[&str],
        persistent: bool,
        keep: bool,
        mut sink: impl FnMut(&Msg) + Send + 'static,
    ) -> Self {
        let msgs = Arc::new(Mutex::new(Vec::new()));
        let into = msgs.clone();
        let mut options = MqttOptions::new(id, "127.0.0.1", port);
        options.set_keep_alive(Duration::from_secs(5));
        options.set_clean_session(!persistent);
        let (client, mut events) = AsyncClient::new(options, 256);
        let filters: Vec<String> = filters.iter().map(|f| (*f).to_owned()).collect();
        let task = tokio::spawn(async move {
            loop {
                match events.poll().await {
                    Ok(Event::Incoming(Incoming::Publish(p))) => {
                        let msg = Msg {
                            topic: p.topic.clone(),
                            payload: p.payload.to_vec(),
                            retain: p.retain,
                        };
                        sink(&msg);
                        if keep {
                            into.lock().unwrap().push(msg);
                        }
                    }
                    Ok(Event::Incoming(Incoming::ConnAck(_))) => {
                        for f in &filters {
                            let _ = client.try_subscribe(f, QoS::AtLeastOnce);
                        }
                    }
                    Ok(_) => {}
                    Err(_) => tokio::time::sleep(Duration::from_millis(300)).await,
                }
            }
        });
        Self { msgs, task }
    }

    pub fn all(&self) -> Vec<Msg> {
        self.msgs.lock().unwrap().clone()
    }

    /// Waits until `done` holds for the messages so far; panics with `what`
    /// and the per-topic counts after `limit`.
    pub async fn until(&self, limit: Duration, what: &str, done: impl Fn(&[Msg]) -> bool) {
        let deadline = Instant::now() + limit;
        loop {
            let all = self.all();
            if done(&all) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "timed out after {limit:?} waiting for {what}; topics seen: {:?}",
                topic_counts(&all)
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    pub fn stop(self) {
        self.task.abort();
    }
}

fn topic_counts(msgs: &[Msg]) -> std::collections::BTreeMap<String, usize> {
    let mut by = std::collections::BTreeMap::new();
    for m in msgs {
        *by.entry(m.topic.clone()).or_insert(0) += 1;
    }
    by
}

static CLIENTS: AtomicU64 = AtomicU64::new(0);

/// A client id nobody used before in this process.
pub fn fresh_id(prefix: &str) -> String {
    format!(
        "{prefix}-{}-{}",
        std::process::id(),
        CLIENTS.fetch_add(1, Ordering::Relaxed)
    )
}

/// What a NEW subscriber to `filters` is handed from the broker's store:
/// the retained messages, after `settle`.
pub async fn retained(port: u16, filters: &[&str], settle: Duration) -> Vec<Msg> {
    let c = Collector::start(port, &fresh_id("snapshot"), filters, false);
    tokio::time::sleep(settle).await;
    let got = c.all().into_iter().filter(|m| m.retain).collect();
    c.stop();
    got
}

/// Puts a retained message on the broker as some other publisher would.
pub async fn plant(port: u16, topic: &str, payload: &str) {
    let mut options = MqttOptions::new(fresh_id("plant"), "127.0.0.1", port);
    options.set_keep_alive(Duration::from_secs(5));
    let (client, mut events) = AsyncClient::new(options, 8);
    client
        .publish(topic, QoS::AtLeastOnce, true, payload.as_bytes().to_vec())
        .await
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match tokio::time::timeout(Duration::from_secs(2), events.poll()).await {
            Ok(Ok(Event::Incoming(Incoming::PubAck(_)))) => return,
            Ok(_) => {}
            Err(_) => {}
        }
        assert!(
            Instant::now() < deadline,
            "no PUBACK for the planted message"
        );
    }
}

/// What `[kokonoe]` gets besides the broker.
#[derive(Clone)]
pub struct KokonoeCfg {
    pub shutdown_ms: u64,
    pub ack_ms: u64,
    pub allow: Vec<&'static str>,
    pub deny: Vec<&'static str>,
}

impl Default for KokonoeCfg {
    fn default() -> Self {
        Self {
            shutdown_ms: 3_000,
            ack_ms: 2_000,
            allow: Vec::new(),
            deny: Vec::new(),
        }
    }
}

/// A mapped point: which tag, and where it sits under `gis/pbg/salts/u200`.
#[derive(Clone, Copy)]
pub struct Point {
    pub address: &'static str,
    pub equipment: &'static str,
    pub class: &'static str,
    pub signal: &'static str,
    pub property: &'static str,
}

pub const A: Point = Point {
    address: STEP_UP,
    equipment: "tk-201",
    class: "tank",
    signal: "level",
    property: "level",
};
pub const B: Point = Point {
    address: RANDOM,
    equipment: "p-101",
    class: "pump",
    signal: "speed",
    property: "speed",
};

/// An edge: its folder, its `channels.toml`, its mapping and its runs.
pub struct Edge {
    dir: tempfile::TempDir,
    plc: SocketAddr,
    port: u16,
}

impl Edge {
    pub fn new(plc: SocketAddr, port: u16) -> Self {
        let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
        Self { dir, plc, port }
    }

    pub fn config(&self) -> String {
        self.dir.path().join("channels.toml").display().to_string()
    }

    fn state(&self) -> PathBuf {
        self.dir.path().join("state")
    }

    /// Writes `channels.toml`: the tags (`address`, encoding), Kokonoe on.
    pub fn write_config(&self, tags: &[(&str, &str)], kokonoe: &KokonoeCfg) {
        let list = |items: &[&str]| {
            items
                .iter()
                .map(|i| format!("\"{i}\""))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let mut text = format!(
            "[edge]\nid = \"{EDGE}\"\nenterprise = \"gis\"\nsite = \"pbg\"\n\
             log_dir = {}\nstate_dir = {}\n\n\
             [[opcua.device]]\nid = \"plc\"\nendpoint = \"opc.tcp://{}\"\n\
             security = {{ mode = \"none\", acknowledge_insecure = true }}\n\
             publishing_interval_ms = 250\n",
            toml::Value::String(self.dir.path().join("raw").display().to_string()),
            toml::Value::String(self.state().display().to_string()),
            self.plc
        );
        for (node, encoding) in tags {
            text.push_str(&format!(
                "\n[[opcua.device.channel]]\nnode = \"{node}\"\nencoding = \"{encoding}\"\n"
            ));
        }
        text.push_str(&format!(
            "\n[kokonoe]\nenabled = true\nsparkplug_group = \"{GROUP}\"\n\
             sparkplug_edge_node = \"{NODE}\"\nshutdown_timeout_ms = {}\n\
             ack_timeout_ms = {}\nallow = [{}]\ndeny = [{}]\n\n\
             [[kokonoe.broker]]\nhost = \"127.0.0.1\"\nport = {}\n",
            kokonoe.shutdown_ms,
            kokonoe.ack_ms,
            list(&kokonoe.allow),
            list(&kokonoe.deny),
            self.port
        ));
        std::fs::write(self.dir.path().join("channels.toml"), text).unwrap();
    }

    /// Stores a mapping naming `points` (`mapping import`, a new bundle).
    pub fn import(&self, points: &[Point]) {
        let rows: Vec<RawMappingRow> = points
            .iter()
            .enumerate()
            .map(|(i, p)| RawMappingRow {
                row: i + 2,
                device: "plc".into(),
                address: p.address.into(),
                site: "pbg".into(),
                area: "salts".into(),
                unit: "u200".into(),
                equipment: p.equipment.into(),
                equipment_class: p.class.into(),
                signal: p.signal.into(),
                signal_property: p.property.into(),
                status: "confirmed".into(),
                ..RawMappingRow::default()
            })
            .collect();
        let file = self.dir.path().join("mapping-import.csv");
        std::fs::write(&file, kyubi_mapping_csv::write_mapping(&rows).unwrap()).unwrap();
        kyubi(&[
            "mapping",
            "import",
            file.to_str().unwrap(),
            "--yes",
            "--allow-unprotected",
            "--by",
            "kokonoe-it",
            "--config",
            &self.config(),
        ]);
    }

    /// Starts `kyubi run`.
    pub fn run(&self) -> Process {
        Process::start(&["run", "--config", &self.config()])
    }

    /// Every record of the log, as `read --json` shows it.
    pub fn records(&self) -> Vec<Value> {
        let shown = kyubi(&[
            "read",
            "--last",
            "1000000000",
            "--json",
            "--config",
            &self.config(),
        ]);
        shown
            .lines()
            .filter(|l| l.starts_with('{'))
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    /// The record numbers Kokonoe publishes with every point selected: values,
    /// gaps and recoveries (a recovery shows as text under `other`).
    pub fn published_seqs(&self) -> BTreeSet<u64> {
        self.records()
            .iter()
            .filter(|r| match r["kind"].as_str() {
                Some("reading" | "gap") => true,
                Some("other") => r["text"].as_str().is_some_and(|t| {
                    t.starts_with("RECOVERED: gap record")
                        || t.starts_with("NOT RECOVERABLE: gap record")
                }),
                _ => false,
            })
            .filter_map(|r| r["record"].as_u64())
            .collect()
    }

    /// The last record number.
    pub fn head(&self) -> u64 {
        self.records()
            .last()
            .and_then(|r| r["record"].as_u64())
            .unwrap_or(0)
    }

    /// The last record number, reading only the last record (cheap enough
    /// to sample while `run` writes).
    pub fn head_fast(&self) -> u64 {
        kyubi(&["read", "--last", "1", "--json", "--config", &self.config()])
            .lines()
            .filter(|l| l.starts_with('{'))
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .filter_map(|r| r["record"].as_u64())
            .max()
            .unwrap_or(0)
    }

    /// A face's persisted position (`json` or `sparkplug`).
    pub fn position(&self, face: &str) -> Option<SeqId> {
        let log = LogId::raw(EdgeId::new(EDGE).unwrap());
        PositionFile::new(
            self.state()
                .join("kokonoe")
                .join(format!("{face}.position")),
        )
        .load(&log)
        .position()
    }
}

/// Restore a stopped or paused chaos fixture, reporting failure instead of
/// panicking so the soak can evaluate the remaining checks.
pub fn ensure_container_up(name: &str) -> Result<(), String> {
    let state = Command::new("docker")
        .args([
            "inspect",
            "--format",
            "{{.State.Running}} {{.State.Paused}}",
            name,
        ])
        .output()
        .map_err(|e| e.to_string())?;
    if !state.status.success() {
        return Err(format!(
            "inspect {name}: {}",
            String::from_utf8_lossy(&state.stderr)
        ));
    }
    let text = String::from_utf8_lossy(&state.stdout);
    let action = match text.trim() {
        "true false" => return Ok(()),
        "true true" => "unpause",
        _ => "start",
    };
    let out = Command::new("docker")
        .args([action, name])
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "{action} {name}: {}",
            String::from_utf8_lossy(&out.stderr)
        ))
    }
}
