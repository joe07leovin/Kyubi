//! The write path end to end, simulators only: the gateway process with its installed MQTT
//! intake and Sparkplug write packages, the in-repo broker, and this test as the people (a
//! requester and an approver) and as the device (it reads each command and, when it answers,
//! seals the read-back reading the way a source would).
//!
//! Each hostile case is one step: over the limit, a point that is not writable, a second
//! request (busy, then replace), a refusal, a silent device, an approval that expires while its
//! point is busy, an approval left unsent at a crash, and the same command after the restart.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use kyubi_command_contract::command_execution::{
    CancelReason, CommandExecutionRecord, ExecutionEvent,
};
use kyubi_core::source_lifecycle::{
    SourceHistory, SourceLifecycle, SourceTransition, source_origin,
};
use kyubi_core::{
    ActorId, ChannelAddress, DeviceId, EdgeId, Hash32, Limit, LogId, LogStore as _, MonoNs,
    Payload, PayloadEncoding, QualityClass, RawReading, Record, RunId, SourceChannel,
    SourceQuality, TimestampMs,
};
use kyubi_wal::{LogMode, Sealing, WalConfig, WalReader, WalWriter};
use native_mqtt_in::broker::{Broker, Options};
use rumqttc::{AsyncClient, Event, MqttOptions, Packet, QoS};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::Mutex;

const EDGE: &str = "write-path";
const DEVICE: &str = "pump-1";
const ADDRESS: &str = "pump-1/speed_sp";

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
fn fixture_executable() -> PathBuf {
    let directory = std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .to_owned();
    std::fs::read_dir(&directory)
        .unwrap()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| {
                    name.starts_with("fixture_package-")
                        && (path.extension().is_none() || name.ends_with(".exe"))
                })
        })
        .max_by_key(|path| std::fs::metadata(path).unwrap().modified().unwrap())
        .expect("build the fixture package target too: cargo test -p kyubi-gateway")
}
type Manifest =
    fn(String, String, u64) -> Result<kyubi_adapter_contract::adapter::AdapterManifest, String>;
/// Installs one fixture entry point through the real install transaction; returns its pin and
/// the adapter id it declares.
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

struct Gateway {
    child: Child,
    log: PathBuf,
}
impl Drop for Gateway {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Gateway {
    fn start(config: &Path, log: PathBuf) -> Self {
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log)
            .unwrap();
        let child = Command::new(env!("CARGO_BIN_EXE_kyubi-gateway"))
            .arg("--config")
            .arg(config)
            .env("KYUBI_DISPOSABLE_USERNAME", "gateway")
            .env("KYUBI_DISPOSABLE_PASSWORD", "simulator")
            .stdout(Stdio::from(file.try_clone().unwrap()))
            .stderr(Stdio::from(file))
            .spawn()
            .unwrap();
        Self { child, log }
    }
    fn text(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }
    /// Every published result for this id, oldest first.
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
            "the gateway stopped:\n{}",
            self.text()
        );
    }
}

/// The two people, publishing on the intake's topics.
struct People {
    client: AsyncClient,
}
impl People {
    async fn connect(port: u16) -> Self {
        let mut options = MqttOptions::new("people", "127.0.0.1", port);
        options.set_keep_alive(Duration::from_secs(5));
        let (client, mut events) = AsyncClient::new(options, 64);
        tokio::spawn(async move { while events.poll().await.is_ok() {} });
        Self { client }
    }
    async fn send(&self, actor: &str, action: &str, body: Value) {
        self.client
            .publish(
                format!("kyubi-command/{EDGE}/{actor}/{action}"),
                QoS::AtLeastOnce,
                false,
                body.to_string(),
            )
            .await
            .unwrap();
    }
}

/// The device: counts every command it receives and, while it answers, seals the new value as
/// a fresh reading of the set point; while the process follows, its process value too.
struct Device {
    received: Arc<Mutex<Vec<i64>>>,
    answers: Arc<std::sync::atomic::AtomicBool>,
    follows: Arc<std::sync::atomic::AtomicBool>,
    temps: Arc<Mutex<Vec<f32>>>,
}
async fn device(
    port: u16,
    raw: Arc<Mutex<WalWriter<Sealing>>>,
    channel: SourceChannel,
    pv: SourceChannel,
    temp: SourceChannel,
    run: RunId,
) -> Device {
    let mut options = MqttOptions::new("device-sim", "127.0.0.1", port);
    options.set_keep_alive(Duration::from_secs(5));
    let (client, mut events) = AsyncClient::new(options, 16);
    client
        .subscribe("spBv1.0/plant/+/edge01/#", QoS::AtLeastOnce)
        .await
        .unwrap();
    let received = Arc::new(Mutex::new(Vec::new()));
    let answers = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let (ready_tx, ready) = tokio::sync::oneshot::channel();
    let follows = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let temps = Arc::new(Mutex::new(Vec::new()));
    let temps_seen = temps.clone();
    let (seen, answering, following) = (received.clone(), answers.clone(), follows.clone());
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
                    let metric = &kyubi_sparkplug::proto::decode(&p.payload).unwrap().metrics[0];
                    if let Some(kyubi_sparkplug::proto::metric::Value::FloatValue(v)) = metric.value
                    {
                        // The temperature set point: a float, read back as one.
                        temps_seen.lock().await.push(v);
                        mono += 1;
                        reading(&raw, &temp, run, v, mono).await;
                        continue;
                    }
                    let value = match metric.value {
                        Some(kyubi_sparkplug::proto::metric::Value::IntValue(v)) => {
                            i64::from(v as i32)
                        }
                        Some(kyubi_sparkplug::proto::metric::Value::LongValue(v)) => v as i64,
                        ref other => panic!("unexpected command value {other:?}"),
                    };
                    seen.lock().await.push(value);
                    if answering.load(std::sync::atomic::Ordering::SeqCst) {
                        mono += 1;
                        reading(&raw, &channel, run, i16::try_from(value).unwrap(), mono).await;
                        if following.load(std::sync::atomic::Ordering::SeqCst) {
                            mono += 1;
                            reading(&raw, &pv, run, i16::try_from(value).unwrap(), mono).await;
                        }
                    }
                }
                _ => {}
            }
        }
    });
    ready.await.unwrap();
    Device {
        received,
        answers,
        follows,
        temps,
    }
}
/// A reading's value: the speed points hold Int16, the temperature point a float.
enum Value16OrFloat {
    I16(i16),
    F32(f32),
}
impl From<i16> for Value16OrFloat {
    fn from(v: i16) -> Self {
        Self::I16(v)
    }
}
impl From<f32> for Value16OrFloat {
    fn from(v: f32) -> Self {
        Self::F32(v)
    }
}
async fn reading(
    raw: &Mutex<WalWriter<Sealing>>,
    channel: &SourceChannel,
    run: RunId,
    value: impl Into<Value16OrFloat>,
    mono: u64,
) {
    let bytes = match value.into() {
        Value16OrFloat::I16(v) => v.to_be_bytes().to_vec(),
        Value16OrFloat::F32(v) => v.to_be_bytes().to_vec(),
    };
    raw.lock()
        .await
        .append(vec![Record::RawPayload(RawReading {
            channel: channel.clone(),
            payload: Payload::from(bytes),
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
    // A source records the acknowledged head as it goes; readers see rows up to it.
    raw.lock().await.record_acked_head().await.unwrap();
}

async fn until(gateway: &mut Gateway, what: &str, mut done: impl FnMut(&Gateway) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done(gateway) {
        gateway.alive();
        assert!(
            Instant::now() < deadline,
            "{what}; gateway log:\n{}",
            gateway.text()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}
fn has(gateway: &Gateway, id: &str, state: &str) -> bool {
    gateway.states(id).iter().any(|s| s["state"] == state)
}
fn refused(gateway: &Gateway, id: &str, error: &str) -> bool {
    gateway.states(id).iter().any(|s| s["error"] == error)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_write_path_end_to_end_with_each_hostile_case() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let broker = Broker::start("127.0.0.1:0".parse().unwrap(), Options::new(64 * 1024, 256))
        .await
        .unwrap();
    let port = broker.address().port();
    let (mut driver, adapter) = install(
        root,
        "driver-candidate",
        "--serve-sparkplug-driver",
        kyubi_sparkplug_write::package::manifest,
    );
    let (mut intake, _) = install(
        root,
        "intake-candidate",
        "--serve-loopback-intake",
        kyubi_command_mqtt::package::manifest,
    );
    intake["settings"] = json!({"broker_host": "127.0.0.1", "broker_port": port});
    let document = root.join("sparkplug.toml");
    std::fs::write(
        &document,
        "[sparkplug_write]\nclient_id = 'gateway-writer'\nreconnect_first_ms = 200\n\
         [sparkplug_write.metrics.\"pump-1/speed_sp\"]\ngroup = 'plant'\nnode = 'edge01'\n\
         device = 'pump-1'\nmetric = 'Setpoints/speed'\ndatatype = 'Int16'\n\
         [sparkplug_write.metrics.\"pump-1/temp_sp\"]\ngroup = 'plant'\nnode = 'edge01'\n\
         device = 'pump-1'\nmetric = 'Setpoints/temp'\ndatatype = 'Float'\n",
    )
    .unwrap();
    driver["settings"] = json!(document);
    let endpoint = format!("127.0.0.1:{port}");
    let config = root.join("gateway.toml");
    std::fs::write(
        &config,
        toml::to_string(&json!({
            "edge": EDGE,
            "write_dir": root.join("write"), "raw_dir": root.join("raw"),
            "packages": root.join("packages"), "driver_dir": root.join("driver"),
            "kill_switch": root.join("kill"),
            "acknowledge_insecure_simulator": true,
            "gateway_user": "gateway", "username": "env:KYUBI_DISPOSABLE_USERNAME",
            "password": "env:KYUBI_DISPOSABLE_PASSWORD",
            "requesters": ["requester"], "approvers": ["approver"],
            "driver": driver, "intake": intake,
            "points": [{
                "alias": "speed", "device": DEVICE, "endpoint": endpoint, "address": ADDRESS,
                "minimum": -100, "maximum": 100, "max_step": 10,
                "ttl_ms": 30_000, "observation_age_ms": 60_000,
                "write_timeout_ms": 2_000, "confirmation_timeout_ms": 1_500,
                "pv": "pump-1/speed_pv", "tolerance": 1, "settle_ms": 1_000,
                "alarm_not_reached": true
            }, {
                "alias": "temp", "device": DEVICE, "endpoint": endpoint, "address": "pump-1/temp_sp",
                "datatype": "f32be", "minimum": 0.0, "maximum": 90.0, "max_step": 5.0,
                "ttl_ms": 30_000, "observation_age_ms": 60_000,
                "write_timeout_ms": 2_000, "confirmation_timeout_ms": 1_500
            }]
        }))
        .unwrap(),
    )
    .unwrap();
    std::fs::write(root.join("kill"), "off\n").unwrap();

    // The normal source's log: the device's connection opened and its set point reads 0.
    let edge = EdgeId::new(EDGE).unwrap();
    let mut raw = WalWriter::<Sealing>::open(
        WalConfig::builder(
            root.join("raw"),
            LogId::raw(edge.clone()),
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
        adapter: adapter.clone(),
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

    let pv = SourceChannel {
        address: ChannelAddress::new("pump-1/speed_pv").unwrap(),
        ..channel.clone()
    };
    let temp = SourceChannel {
        address: ChannelAddress::new("pump-1/temp_sp").unwrap(),
        encoding: PayloadEncoding::F32Be,
        ..channel.clone()
    };
    reading(&raw, &temp, run, 20.0_f32, 2).await;
    let device = device(port, raw.clone(), channel.clone(), pv, temp, run).await;
    let people = People::connect(port).await;
    let mut gateway = Gateway::start(&config, root.join("gateway.log"));
    let request = |id: &str, target: &str, value: i64, life: i64, replace: bool| {
        let issued = now();
        json!({"id": id, "target": target, "value": value, "issued_at_ms": issued,
            "expires_at_ms": issued + life, "policy_digest": digest,
            "reason": "write path test", "replace": replace})
    };
    let approval = |id: &str| json!({"id": id, "policy_digest": digest});

    // 1. Written and read back. The request is sent again until the gateway's intake has
    // subscribed: a retry of the same id is the same request.
    let first = request("w-1", "speed", 5, 30_000, false);
    let deadline = Instant::now() + Duration::from_secs(20);
    while !has(&gateway, "w-1", "Pending") {
        gateway.alive();
        assert!(
            Instant::now() < deadline,
            "no request was taken:\n{}",
            gateway.text()
        );
        people.send("requester", "request", first.clone()).await;
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    people.send("approver", "approve", approval("w-1")).await;
    until(&mut gateway, "w-1 not confirmed", |g| {
        has(g, "w-1", "Confirmed")
    })
    .await;
    assert_eq!(*device.received.lock().await, [5]);
    // The process value followed within its tolerance and settle time: reached.
    until(&mut gateway, "w-1 not reached", |g| {
        has(g, "w-1", "Reached")
    })
    .await;

    // A float point, through the whole pipe: sent as a Sparkplug Float, read back exactly.
    let mut float = request("t-1", "temp", 0, 30_000, false);
    float["value"] = json!(21.5);
    people.send("requester", "request", float).await;
    until(&mut gateway, "t-1 not pending", |g| {
        has(g, "t-1", "Pending")
    })
    .await;
    people.send("approver", "approve", approval("t-1")).await;
    until(&mut gateway, "t-1 not confirmed", |g| {
        has(g, "t-1", "Confirmed")
    })
    .await;
    assert_eq!(*device.temps.lock().await, [21.5]);

    // 2. Over the limit: outside the range, and a step larger than allowed.
    people
        .send(
            "requester",
            "request",
            request("over", "speed", 1_000, 30_000, false),
        )
        .await;
    until(&mut gateway, "over not pending", |g| {
        has(g, "over", "Pending")
    })
    .await;
    people.send("approver", "approve", approval("over")).await;
    until(&mut gateway, "over not refused", |g| {
        has(g, "over", "Refused(OutOfRange)")
    })
    .await;
    people
        .send(
            "requester",
            "request",
            request("step", "speed", 50, 30_000, false),
        )
        .await;
    until(&mut gateway, "step not pending", |g| {
        has(g, "step", "Pending")
    })
    .await;
    people.send("approver", "approve", approval("step")).await;
    until(&mut gateway, "step not refused", |g| {
        has(g, "step", "Refused(StepExceeded)")
    })
    .await;

    // 3. A point that is not writable.
    people
        .send(
            "requester",
            "request",
            request("valve", "valve", 1, 30_000, false),
        )
        .await;
    until(&mut gateway, "valve not refused", |g| {
        refused(g, "valve", "target not allowlisted")
    })
    .await;

    // 4. A second request for the point is busy; with replace it takes the first one's place.
    people
        .send(
            "requester",
            "request",
            request("b-1", "speed", 6, 30_000, false),
        )
        .await;
    until(&mut gateway, "b-1 not pending", |g| {
        has(g, "b-1", "Pending")
    })
    .await;
    people
        .send(
            "requester",
            "request",
            request("b-2", "speed", 7, 30_000, false),
        )
        .await;
    until(&mut gateway, "b-2 not busy", |g| {
        has(g, "b-2", "Refused(TargetBusy)")
    })
    .await;
    people
        .send(
            "requester",
            "request",
            request("b-3", "speed", 7, 30_000, true),
        )
        .await;
    until(&mut gateway, "b-3 not pending", |g| {
        has(g, "b-3", "Pending")
    })
    .await;
    // The replaced request can no longer be approved.
    people.send("approver", "approve", approval("b-1")).await;
    // 5. The approver refuses the waiting one.
    people.send("approver", "refuse", approval("b-3")).await;
    until(&mut gateway, "b-3 not refused", |g| {
        has(g, "b-3", "Refused(RefusedByApprover)")
    })
    .await;
    assert!(!has(&gateway, "b-1", "Approved"));

    // Written and read back, but the process does not follow: not reached, and the alarm.
    device
        .follows
        .store(false, std::sync::atomic::Ordering::SeqCst);
    people
        .send(
            "requester",
            "request",
            request("n-1", "speed", 6, 30_000, false),
        )
        .await;
    until(&mut gateway, "n-1 not pending", |g| {
        has(g, "n-1", "Pending")
    })
    .await;
    tokio::time::sleep(Duration::from_millis(1_100)).await;
    people.send("approver", "approve", approval("n-1")).await;
    until(&mut gateway, "n-1 not confirmed", |g| {
        has(g, "n-1", "Confirmed")
    })
    .await;
    until(&mut gateway, "n-1 not 'not reached'", |g| {
        has(g, "n-1", "NotReached")
    })
    .await;
    assert!(gateway.text().contains("write alarm: n-1 on speed"));

    // 6. A silent device: sent once, then uncertain; the point stays claimed.
    device
        .answers
        .store(false, std::sync::atomic::Ordering::SeqCst);
    people
        .send(
            "requester",
            "request",
            request("s-1", "speed", 6, 30_000, false),
        )
        .await;
    until(&mut gateway, "s-1 not pending", |g| {
        has(g, "s-1", "Pending")
    })
    .await;
    people.send("approver", "approve", approval("s-1")).await;
    until(&mut gateway, "s-1 not sent", |g| {
        has(g, "s-1", "AwaitingReadback")
    })
    .await;

    // 7. Approved while the point is busy, then its time runs out: cancelled, never sent late.
    people
        .send(
            "requester",
            "request",
            request("late", "speed", 7, 2_500, false),
        )
        .await;
    until(&mut gateway, "late not pending", |g| {
        has(g, "late", "Pending")
    })
    .await;
    // Approvals per point per second are a setting (`writes_per_s`); this one waits a second.
    tokio::time::sleep(Duration::from_millis(1_100)).await;
    people.send("approver", "approve", approval("late")).await;
    until(&mut gateway, "late not approved", |g| {
        has(g, "late", "Approved")
    })
    .await;
    until(&mut gateway, "late not cancelled", |g| {
        has(g, "late", "Cancelled(Expired)")
    })
    .await;
    until(&mut gateway, "s-1 not uncertain", |g| {
        has(g, "s-1", "Uncertain")
    })
    .await;

    // 8. An approval waiting for the busy point when the gateway crashes is not sent after it.
    people
        .send(
            "requester",
            "request",
            request("crash", "speed", 7, 30_000, false),
        )
        .await;
    until(&mut gateway, "crash not pending", |g| {
        has(g, "crash", "Pending")
    })
    .await;
    people.send("approver", "approve", approval("crash")).await;
    until(&mut gateway, "crash not approved", |g| {
        has(g, "crash", "Approved")
    })
    .await;
    let log = gateway.log.clone();
    drop(gateway);
    let mut gateway = Gateway::start(&config, log);
    until(
        &mut gateway,
        "the unsent approval was not cancelled at start",
        |g| {
            g.text()
                .contains("approved before the gateway restarted and never sent; cancelled")
        },
    )
    .await;
    // 9. The same command after the restart: the same receipt, nothing sent again.
    let deadline = Instant::now() + Duration::from_secs(20);
    while !gateway
        .states("w-1")
        .iter()
        .any(|s| s["duplicate"] == true && s["state"] == "Reached")
    {
        gateway.alive();
        assert!(
            Instant::now() < deadline,
            "no duplicate receipt:\n{}",
            gateway.text()
        );
        people.send("requester", "request", first.clone()).await;
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    people.send("approver", "approve", approval("w-1")).await;
    people.send("approver", "approve", approval("crash")).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    gateway.alive();
    drop(gateway);
    // Exactly three commands ever reached the device: w-1, n-1 and s-1.
    assert_eq!(*device.received.lock().await, [5, 6, 6]);

    // The sealed record says the same.
    // Opened the way a restart opens it: recovery finds every durable record.
    let write = WalConfig::builder(
        root.join("write"),
        LogId::write(edge),
        LogMode::Sealing,
        Arc::new(Quiet),
    )
    .plaintext("test fixture")
    .build()
    .unwrap();
    WalWriter::<Sealing>::open(write.clone())
        .await
        .unwrap()
        .close()
        .await
        .unwrap();
    let reader = WalReader::open_detached(write).unwrap();
    let rows = reader
        .rows_since_blocking(None, Limit::new(1000).unwrap())
        .unwrap();
    let events: Vec<ExecutionEvent> = rows
        .iter()
        .filter_map(|r| r.record().open::<CommandExecutionRecord>())
        .map(|e| e.unwrap().event().clone())
        .collect();
    let cancelled = |id: &str| {
        events.iter().find_map(|e| match e {
            ExecutionEvent::Cancelled { id: i, reason, .. } if i.as_str() == id => Some(*reason),
            _ => None,
        })
    };
    assert_eq!(cancelled("b-1"), Some(CancelReason::Replaced));
    assert_eq!(cancelled("late"), Some(CancelReason::Expired));
    assert_eq!(cancelled("crash"), Some(CancelReason::Restarted));
    let attempts: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            ExecutionEvent::Attempt { id, .. } => Some(id.as_str().to_owned()),
            _ => None,
        })
        .collect();
    assert_eq!(attempts, ["w-1", "t-1", "n-1", "s-1"]);
    assert!(
        events
            .iter()
            .any(|e| matches!(e, ExecutionEvent::Reached { id, .. } if id.as_str() == "w-1"))
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(e, ExecutionEvent::NotReached { id, .. } if id.as_str() == "n-1"))
    );
    broker.stop().await;
}
