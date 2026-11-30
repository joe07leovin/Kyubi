//! The write path end to end, simulators only: the gateway process with its installed MQTT
//! intake and Sparkplug write packages, the in-repo broker, and this test as the people (a
//! requester and an approver) and as the device (it reads each command and, when it answers,
//! seals the read-back reading the way a source would).
//!
//! Each hostile case is one step: over the limit, a point that is not writable, a second
//! request (busy, then replace), a refusal, a silent device, an approval that expires while its
//! point is busy, an approval left unsent at a crash, and the same command after the restart.
//!
//! Hole 63: every approval, refusal, person's request and kill-switch clear is a signature by a
//! key in the signed approval policy, carried by the transport and checked by the gateway: a
//! forged approval, an approval for another value, a stranger's key, a replay, a revoked
//! approver, a rollback of the policy and a replayed clear after a new engage are each refused.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use approval::{Class, Keys};
use kyubi_adapter_contract::adapter_write::Assertion;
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
use kyubi_security::approval::digest::Purpose;
use kyubi_security::approval::policy::ApprovalPolicy;
use kyubi_security::approval::testing::site;
use kyubi_security::approval::trust::{TrustEvent, TrustRecord};
use kyubi_wal::{LogMode, Sealing, WalConfig, WalReader, WalWriter};
use native_mqtt_in::broker::{Broker, Options};
use rumqttc::{AsyncClient, Event, MqttOptions, Packet, QoS};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::Mutex;

#[path = "support/approval.rs"]
mod approval;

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
/// The fixture package (its driver and intake), built now: the test run alone builds what it
/// installs.
fn fixture_executable() -> PathBuf {
    static BUILT: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    BUILT
        .get_or_init(|| kyubi_lease::testing::test_program("kyubi-gateway", "fixture_package"))
        .clone()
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
    // The signed approval policy: the speed point needs one approver, the temperature point two
    // (the two-person rule). `requester` is a program that asks unsigned; `ann` asks with a key.
    let keys = Keys::new();
    let mut approval = approval::first(
        &keys,
        &[
            Class {
                name: "pumps",
                targets: &["speed"],
                approvers: 1,
            },
            Class {
                name: "temps",
                targets: &["temp"],
                approvers: 2,
            },
        ],
        &[("approver", &["pumps", "temps"]), ("cy", &["temps"])],
    );
    let approval_file = root.join("approval.json");
    approval::write_first(&keys, &approval_file, &approval);
    let endpoint = format!("127.0.0.1:{port}");
    let config = root.join("gateway.toml");
    std::fs::write(
        &config,
        toml::to_string(&json!({
            "edge": EDGE,
            "write_dir": root.join("write"), "raw_dir": root.join("raw"),
            "packages": root.join("packages"), "driver_dir": root.join("driver"),
            "kill_switch": root.join("kill"),
            "approval_policy": approval_file,
            "acknowledge_insecure_simulator": true,
            "gateway_user": "gateway", "username": "env:KYUBI_DISPOSABLE_USERNAME",
            "password": "env:KYUBI_DISPOSABLE_PASSWORD",
            "driver": driver, "intake": intake,
            "points": [{
                "alias": "speed", "device": DEVICE, "endpoint": endpoint, "address": ADDRESS,
                "unit": "rpm",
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
    let described: Value = serde_json::from_slice(&described.stdout).unwrap();
    let digest = described["policyDigest"].clone();
    assert_eq!(
        described["approvalPolicy"],
        kyubi_fs::hex::encode(&approval.digest().unwrap())
    );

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
    // The approval body names the request; the signature is over the sealed request's digest.
    let decide = |body: &Value, who: &str, purpose: Purpose, policy: &ApprovalPolicy| {
        let (encoding, unit) = if body["target"] == "temp" {
            (PayloadEncoding::F32Be, "")
        } else {
            (PayloadEncoding::I16Be, "rpm")
        };
        let by = body
            .get("by")
            .and_then(Value::as_str)
            .unwrap_or("requester");
        let subject = approval::subject(body, by, encoding, unit, policy);
        approval::signed(
            json!({"id": body["id"], "policy_digest": digest}),
            keys.of(who),
            purpose,
            &subject,
        )
    };
    let approve = |body: &Value, who: &str, policy: &ApprovalPolicy| {
        decide(body, who, Purpose::Approve, policy)
    };

    // 0. A first start engages the kill switch; only an admin's key clears it.
    until(&mut gateway, "no kill line", |g| {
        approval::engaged(&g.text()).is_some()
    })
    .await;
    let engaged = approval::engaged(&gateway.text()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    // Sent until the intake has subscribed: an unsigned clear is refused, sealed.
    while !gateway
        .text()
        .contains("clearing the kill switch needs an admin's security key signature")
    {
        gateway.alive();
        assert!(Instant::now() < deadline, "no refusal:\n{}", gateway.text());
        people
            .send("admin", "clear-kill", json!({"engaged": engaged}))
            .await;
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    // An approver is no admin.
    let mut not_admin = approval::clear(&keys, &engaged, &approval);
    not_admin["assertion"] = json!(Assertion::Key(keys.approver.sign(
        &site(),
        Purpose::ClearKill,
        &[0; 32]
    )));
    people.send("approver", "clear-kill", not_admin).await;
    let first_clear = approval::clear(&keys, &engaged, &approval);
    people
        .send("admin", "clear-kill", first_clear.clone())
        .await;
    until(&mut gateway, "the kill switch was not cleared", |g| {
        approval::kill_clear(&g.text())
    })
    .await;
    assert!(gateway.text().contains("clear refused"));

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
    // Hole 63: a forged approval naming a valid approver (no signature: what any process that
    // can write the inbox, or a broker client, could leave) is refused, and sealed.
    people
        .send(
            "approver",
            "approve",
            json!({"id": "w-1", "policy_digest": digest}),
        )
        .await;
    until(&mut gateway, "the forged approval was not refused", |g| {
        g.states("w-1").iter().any(|s| {
            s["error"]
                .as_str()
                .is_some_and(|e| e.contains("needs the approver's security key signature"))
        })
    })
    .await;
    // An approval signed for another value is a signature over another request: refused.
    let mut other_value = first.clone();
    other_value["value"] = json!(6);
    people
        .send(
            "approver",
            "approve",
            approve(&other_value, "approver", &approval),
        )
        .await;
    // A stranger's key under the approver's credential id: refused.
    let stranger = kyubi_security::approval::testing::SoftKey::es256("approver-key");
    let mut forged = approve(&first, "approver", &approval);
    forged["assertion"] = json!(Assertion::Key(stranger.sign(
        &site(),
        Purpose::Approve,
        &[1; 32]
    )));
    people.send("approver", "approve", forged).await;
    until(
        &mut gateway,
        "the mis-signed approvals were not refused",
        |g| {
            g.states("w-1")
                .iter()
                .filter(|s| {
                    s["error"]
                        .as_str()
                        .is_some_and(|e| e.starts_with("approval refused"))
                })
                .count()
                >= 2
        },
    )
    .await;
    assert!(device.received.lock().await.is_empty(), "nothing was sent");
    let w1_approval = approve(&first, "approver", &approval);
    people
        .send("approver", "approve", w1_approval.clone())
        .await;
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

    // A float point, through the whole pipe: sent as a Sparkplug Float, read back exactly. Its
    // class takes two distinct approvers: one is counted and waits; the same one again is not a
    // second; a second person makes it.
    let mut float = request("t-1", "temp", 0, 30_000, false);
    float["value"] = json!(21.5);
    people.send("requester", "request", float.clone()).await;
    until(&mut gateway, "t-1 not pending", |g| {
        has(g, "t-1", "Pending")
    })
    .await;
    people
        .send(
            "approver",
            "approve",
            approve(&float, "approver", &approval),
        )
        .await;
    until(&mut gateway, "t-1 first approval not counted", |g| {
        g.states("t-1").iter().any(|s| {
            s["error"]
                .as_str()
                .is_some_and(|e| e.starts_with("approval 1 of 2 counted"))
        })
    })
    .await;
    people
        .send(
            "approver",
            "approve",
            approve(&float, "approver", &approval),
        )
        .await;
    until(
        &mut gateway,
        "the same approver twice was not refused",
        |g| {
            g.states("t-1").iter().any(|s| {
                s["error"]
                    .as_str()
                    .is_some_and(|e| e.contains("already signed"))
            })
        },
    )
    .await;
    assert!(!has(&gateway, "t-1", "Approved"));
    people
        .send("cy", "approve", approve(&float, "cy", &approval))
        .await;
    until(&mut gateway, "t-1 not confirmed", |g| {
        has(g, "t-1", "Confirmed")
    })
    .await;
    assert_eq!(*device.temps.lock().await, [21.5]);

    // 2. Over the limit: outside the range, and a step larger than allowed.
    let over = request("over", "speed", 1_000, 30_000, false);
    people.send("requester", "request", over.clone()).await;
    until(&mut gateway, "over not pending", |g| {
        has(g, "over", "Pending")
    })
    .await;
    people
        .send("approver", "approve", approve(&over, "approver", &approval))
        .await;
    until(&mut gateway, "over not refused", |g| {
        has(g, "over", "Refused(OutOfRange)")
    })
    .await;
    let step = request("step", "speed", 50, 30_000, false);
    people.send("requester", "request", step.clone()).await;
    until(&mut gateway, "step not pending", |g| {
        has(g, "step", "Pending")
    })
    .await;
    people
        .send("approver", "approve", approve(&step, "approver", &approval))
        .await;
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
    let b1 = request("b-1", "speed", 6, 30_000, false);
    people.send("requester", "request", b1.clone()).await;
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
    let b3 = request("b-3", "speed", 7, 30_000, true);
    people.send("requester", "request", b3.clone()).await;
    until(&mut gateway, "b-3 not pending", |g| {
        has(g, "b-3", "Pending")
    })
    .await;
    // The replaced request can no longer be approved.
    people
        .send("approver", "approve", approve(&b1, "approver", &approval))
        .await;
    // 5. The approver refuses the waiting one, with their key.
    people
        .send(
            "approver",
            "refuse",
            decide(&b3, "approver", Purpose::Refuse, &approval),
        )
        .await;
    until(&mut gateway, "b-3 not refused", |g| {
        has(g, "b-3", "Refused(RefusedByApprover)")
    })
    .await;
    assert!(!has(&gateway, "b-1", "Approved"));

    // A person asks with their own key: unsigned, or signed by someone else's key, refused.
    let mut asked = request("a-1", "speed", 6, 30_000, false);
    asked["by"] = json!("ann");
    let ann_body = {
        let mut b = asked.clone();
        b.as_object_mut().unwrap().remove("by");
        b
    };
    people.send("ann", "request", ann_body.clone()).await;
    let ann_subject = approval::subject(&asked, "ann", PayloadEncoding::I16Be, "rpm", &approval);
    people
        .send(
            "ann",
            "request",
            approval::signed(
                ann_body.clone(),
                &keys.approver,
                Purpose::Request,
                &ann_subject,
            ),
        )
        .await;
    until(&mut gateway, "the forged requests were not refused", |g| {
        g.states("a-1")
            .iter()
            .filter(|s| {
                s["error"]
                    .as_str()
                    .is_some_and(|e| e.starts_with("request refused"))
            })
            .count()
            >= 2
    })
    .await;
    assert!(!has(&gateway, "a-1", "Pending"));
    people
        .send(
            "ann",
            "request",
            approval::signed(ann_body, &keys.ann, Purpose::Request, &ann_subject),
        )
        .await;
    until(&mut gateway, "a-1 not pending", |g| {
        has(g, "a-1", "Pending")
    })
    .await;
    // Ann may ask but not approve; the approver refuses it.
    people
        .send("ann", "approve", approve(&asked, "ann", &approval))
        .await;
    people
        .send(
            "approver",
            "refuse",
            decide(&asked, "approver", Purpose::Refuse, &approval),
        )
        .await;
    until(&mut gateway, "a-1 not refused", |g| {
        has(g, "a-1", "Refused(RefusedByApprover)")
    })
    .await;

    // Written and read back, but the process does not follow: not reached, and the alarm.
    device
        .follows
        .store(false, std::sync::atomic::Ordering::SeqCst);
    let n1 = request("n-1", "speed", 6, 30_000, false);
    people.send("requester", "request", n1.clone()).await;
    until(&mut gateway, "n-1 not pending", |g| {
        has(g, "n-1", "Pending")
    })
    .await;
    tokio::time::sleep(Duration::from_millis(1_100)).await;
    people
        .send("approver", "approve", approve(&n1, "approver", &approval))
        .await;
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
    let s1 = request("s-1", "speed", 6, 30_000, false);
    people.send("requester", "request", s1.clone()).await;
    until(&mut gateway, "s-1 not pending", |g| {
        has(g, "s-1", "Pending")
    })
    .await;
    people
        .send("approver", "approve", approve(&s1, "approver", &approval))
        .await;
    until(&mut gateway, "s-1 not sent", |g| {
        has(g, "s-1", "AwaitingReadback")
    })
    .await;

    // 7. Approved while the point is busy, then its time runs out: cancelled, never sent late.
    let late = request("late", "speed", 7, 2_500, false);
    people.send("requester", "request", late.clone()).await;
    until(&mut gateway, "late not pending", |g| {
        has(g, "late", "Pending")
    })
    .await;
    // Approvals per point per second are a setting (`writes_per_s`); this one waits a second.
    tokio::time::sleep(Duration::from_millis(1_100)).await;
    people
        .send("approver", "approve", approve(&late, "approver", &approval))
        .await;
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

    // Hole 63: revoked between approval and sending. Approved while the point is busy, then the
    // next policy version takes the speed point from this approver: withdrawn, never sent.
    let revoked = request("rv", "speed", 7, 30_000, false);
    people.send("requester", "request", revoked.clone()).await;
    until(&mut gateway, "rv not pending", |g| has(g, "rv", "Pending")).await;
    tokio::time::sleep(Duration::from_millis(1_100)).await;
    people
        .send(
            "approver",
            "approve",
            approve(&revoked, "approver", &approval),
        )
        .await;
    until(&mut gateway, "rv not approved", |g| {
        has(g, "rv", "Approved")
    })
    .await;
    let first_policy = std::fs::read(&approval_file).unwrap();
    let second = approval::next(&keys, &approval, |p| {
        p.people[1].approves = vec!["temps".into()];
        p.people[2].approves = vec!["pumps".into(), "temps".into()];
    });
    approval::write(&approval_file, &second);
    approval = second.policy.clone();
    until(&mut gateway, "rv not withdrawn", |g| {
        has(g, "rv", "Cancelled(Rechecked(ApprovalWithdrawn))")
    })
    .await;
    // A rollback to the first version is never taken: said once, the second stays in force.
    std::fs::write(&approval_file, &first_policy).unwrap();
    until(&mut gateway, "the rollback was not refused", |g| {
        g.text().contains("approval policy file not taken")
            && g.text()
                .contains("an older or skipped policy is never taken")
    })
    .await;
    approval::write(&approval_file, &second);

    // 8. An approval waiting for the busy point when the gateway crashes is not sent after it.
    // The speed point is now cy's to approve; the earlier approver's key no longer counts.
    let crash = request("crash", "speed", 7, 30_000, false);
    people.send("requester", "request", crash.clone()).await;
    until(&mut gateway, "crash not pending", |g| {
        has(g, "crash", "Pending")
    })
    .await;
    people
        .send(
            "approver",
            "approve",
            approve(&crash, "approver", &approval),
        )
        .await;
    until(&mut gateway, "the revoked approver was not refused", |g| {
        g.states("crash").iter().any(|s| {
            s["error"]
                .as_str()
                .is_some_and(|e| e.contains("may not approve"))
        })
    })
    .await;
    let crash_approval = approve(&crash, "cy", &approval);
    people.send("cy", "approve", crash_approval.clone()).await;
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
    // 9. The same command after the restart: the same receipt, nothing sent again; the signed
    // approvals replayed change nothing.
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
    people.send("approver", "approve", w1_approval).await;
    people.send("cy", "approve", crash_approval).await;
    // The kill switch stays clear across the restart (its records say so); engaged from the
    // screen, the first clear replayed clears nothing, and a clear for the new engage does.
    let before = approval::engaged(&gateway.text());
    people.send("cy", "engage-kill", json!({})).await;
    until(&mut gateway, "the kill switch did not engage", |g| {
        approval::engaged(&g.text()).is_some_and(|e| Some(&e) != before.as_ref())
            && !approval::kill_clear(&g.text())
    })
    .await;
    let again = approval::engaged(&gateway.text()).unwrap();
    people.send("admin", "clear-kill", first_clear).await;
    until(&mut gateway, "the replayed clear was not refused", |g| {
        g.text().contains("not the one in force")
    })
    .await;
    assert!(!approval::kill_clear(&gateway.text()));
    people
        .send(
            "admin",
            "clear-kill",
            approval::clear(&keys, &again, &approval),
        )
        .await;
    until(&mut gateway, "the new clear did not clear", |g| {
        approval::kill_clear(&g.text())
    })
    .await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    gateway.alive();
    drop(gateway);
    // Exactly three commands ever reached the device: w-1, n-1 and s-1 (and t-1 on temp).
    assert_eq!(*device.received.lock().await, [5, 6, 6]);

    // The gateway does not start on a policy older than the sealed one, nor on a tampered one.
    std::fs::write(&approval_file, &first_policy).unwrap();
    let refused_start = Command::new(env!("CARGO_BIN_EXE_kyubi-gateway"))
        .arg("--config")
        .arg(&config)
        .env("KYUBI_DISPOSABLE_USERNAME", "gateway")
        .env("KYUBI_DISPOSABLE_PASSWORD", "simulator")
        .output()
        .unwrap();
    assert!(!refused_start.status.success());
    assert!(String::from_utf8_lossy(&refused_start.stderr).contains("refusing to start"));
    let mut tampered = approval::next(&keys, &approval, |_| {});
    tampered.policy.unsigned_requesters.push("anyone".into());
    approval::write(&approval_file, &tampered);
    let refused_start = Command::new(env!("CARGO_BIN_EXE_kyubi-gateway"))
        .arg("--config")
        .arg(&config)
        .env("KYUBI_DISPOSABLE_USERNAME", "gateway")
        .env("KYUBI_DISPOSABLE_PASSWORD", "simulator")
        .output()
        .unwrap();
    assert!(!refused_start.status.success());
    assert!(String::from_utf8_lossy(&refused_start.stderr).contains("refusing to start"));

    // The sealed record says the same.
    // Opened the way a restart opens it: recovery finds every durable record.
    let write = WalConfig::builder(
        root.join("write"),
        LogId::write(edge),
        LogMode::Sealing,
        Arc::new(Quiet),
    )
    .plaintext("test fixture")
    .owners(Arc::new(kyubi_security::owners()))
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
    assert_eq!(
        cancelled("rv"),
        Some(CancelReason::Rechecked(
            kyubi_command_contract::command::CommandRefusal::ApprovalWithdrawn
        ))
    );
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
    // Every verified signature is sealed with who made it: the t-1 two-person approval names
    // both, and no record names a signature that was refused.
    let trust: Vec<TrustEvent> = rows
        .iter()
        .filter_map(|r| r.record().open::<TrustRecord>())
        .map(|e| e.unwrap().0)
        .collect();
    let signers = |command: &str| -> Vec<String> {
        trust
            .iter()
            .filter_map(|e| match e {
                TrustEvent::Signed {
                    command: c,
                    person,
                    purpose,
                    ..
                } if c == command && purpose == "approve" => Some(person.clone()),
                _ => None,
            })
            .collect()
    };
    assert_eq!(signers("t-1"), ["approver", "cy"]);
    assert_eq!(signers("w-1"), ["approver"]);
    assert_eq!(
        trust
            .iter()
            .filter(|e| matches!(e, TrustEvent::Policy { .. }))
            .count(),
        2
    );
    broker.stop().await;
}
