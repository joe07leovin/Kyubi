//! Commissioning and the conditional write, end to end (docs/designs/write-ownership.md, 6 and
//! 11): the gateway process with its installed MQTT intake and two Modbus write packages, the
//! in-repo broker, and two PLCs in this test that keep the register-block fence form with the
//! conditional write (the block also carries the value the point must hold). One PLC's program
//! checks the pair; the other's is faulty and applies whatever arrives.
//!
//! 1. A fenced point takes no write before it is commissioned (`NotCommissioned`).
//! 2. A commissioning is an approver's signature; unsigned or by the admin (who approves no
//!    class) it is refused.
//! 3. Commissioned: the value the point holds is written once under this box's pair and once
//!    under a deliberately stale one. The good PLC refuses the stale one and says so (proven);
//!    the faulty one takes it (not proven), and its writes then go as unfenced, assumed.
//! 4. A write to the proven point goes with its condition and is read back; when another writer
//!    moved the point behind the gateway's back (no reading of it yet), the PLC refuses the next
//!    write because the point no longer holds the value it was approved against.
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
use kyubi_security::approval::digest::{Purpose, commission};
use kyubi_security::approval::policy::ApprovalPolicy;
use kyubi_wal::{LogMode, Sealing, WalConfig, WalWriter};
use kyubi_write_process::fence::{Admit, Rule};
use native_modbus_write::{FENCE_REGISTERS, REFUSED_MOVED, REFUSED_STALE, fence_of, fence_words};
use native_mqtt_in::broker::{Broker, Options};
use rumqttc::{AsyncClient, MqttOptions, QoS};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::Mutex;

#[path = "support/approval.rs"]
mod approval;

const EDGE: &str = "commission-walk";
/// Zero-based: the set point 4x00001, the block 4x00020, the status 4x00040.
const POINT: u16 = 0;
const BLOCK: u16 = 19;
const STATUS: u16 = 39;
const ADDRESS: &str = "4x00001";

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
    fn lines(&self) -> Vec<Value> {
        self.text()
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .collect()
    }
    fn states(&self, id: &str) -> Vec<Value> {
        self.lines().into_iter().filter(|l| l["id"] == id).collect()
    }
    fn alive(&mut self) {
        assert!(
            self.child.try_wait().unwrap().is_none(),
            "the gateway stopped:\n{}",
            self.text()
        );
    }
}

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

async fn until(gateway: &mut Gateway, what: &str, mut done: impl FnMut(&Gateway) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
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

type Raw = Arc<Mutex<WalWriter<Sealing>>>;

async fn reading(raw: &Raw, channel: &SourceChannel, run: RunId, value: u16, mono: u64) {
    raw.lock()
        .await
        .append(vec![Record::RawPayload(RawReading {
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
    raw.lock().await.record_acked_head().await.unwrap();
}

/// A PLC whose program reads the conditional fence block (generation, sequence, request, the
/// expected value, the tolerance, the value) and keeps its status. `checks` is whether the
/// program checks the pair at all (the faulty one does not). Each value it applies is read by
/// the source and sealed as a fresh reading, as a reader would.
struct Plc {
    holding: BTreeMap<u16, u16>,
    rule: Rule,
    checks: bool,
    why: u16,
    applied: Vec<u16>,
    carried: Vec<(kyubi_command_contract::write::FencePair, u64)>,
    readings: Vec<u16>,
    /// The source run its readings belong to (the source's opened record).
    run: RunId,
}
impl Plc {
    fn block(&mut self, words: &[u16]) {
        let Some((fence, request)) = fence_of(words) else {
            return;
        };
        let [expect, t0, t1, t2, t3, value] = words[usize::from(FENCE_REGISTERS)..] else {
            return;
        };
        self.carried.push((fence, request));
        let tolerance = f64::from_bits(
            [t0, t1, t2, t3]
                .iter()
                .fold(0_u64, |n, w| (n << 16) | u64::from(*w)),
        );
        let now = self.holding.get(&POINT).copied().unwrap_or(0);
        let holds = (f64::from(now) - f64::from(expect)).abs() <= tolerance;
        let admit = if self.checks {
            self.rule.check(fence, request)
        } else {
            Admit::Apply
        };
        self.why = match admit {
            Admit::Apply if !holds => REFUSED_MOVED,
            Admit::Apply => {
                if self.checks {
                    self.rule.admit(fence, request);
                } else {
                    self.rule = Rule::kept(
                        kyubi_command_contract::write::Keeps::Retentive,
                        fence,
                        request,
                    );
                }
                self.holding.insert(POINT, value);
                self.applied.push(value);
                self.readings.push(value);
                0
            }
            Admit::Duplicate => 0,
            Admit::Stale | Admit::Unseeded => REFUSED_STALE,
        };
        let status = self
            .rule
            .last()
            .map_or(vec![0; usize::from(FENCE_REGISTERS)], |(pair, tag)| {
                fence_words(pair, tag)
            });
        for (i, word) in status.into_iter().enumerate() {
            self.holding
                .insert(STATUS + u16::try_from(i).unwrap(), word);
        }
        self.holding.insert(STATUS + FENCE_REGISTERS, self.why);
    }
}

#[derive(Clone)]
struct Device(Arc<std::sync::Mutex<Plc>>);
impl Device {
    fn applied(&self) -> Vec<u16> {
        self.0.lock().unwrap().applied.clone()
    }
    fn carried(&self) -> Vec<(kyubi_command_contract::write::FencePair, u64)> {
        self.0.lock().unwrap().carried.clone()
    }
    /// Another writer (an operator panel) sets the point; no reading of it is sealed yet.
    fn set_by_hand(&self, value: u16) {
        self.0.lock().unwrap().holding.insert(POINT, value);
    }
}

async fn plc(checks: bool, start: u16, raw: Raw, channel: SourceChannel) -> (u16, Device) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let device = Device(Arc::new(std::sync::Mutex::new(Plc {
        holding: BTreeMap::from([(POINT, start)]),
        rule: Rule::new(kyubi_command_contract::write::Keeps::Retentive),
        checks,
        why: 0,
        applied: Vec::new(),
        carried: Vec::new(),
        readings: Vec::new(),
        run: RunId::new(0),
    })));
    let held = device.clone();
    let mono = Arc::new(std::sync::atomic::AtomicU64::new(100));
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            let (held, raw, channel, mono) =
                (held.clone(), raw.clone(), channel.clone(), mono.clone());
            tokio::spawn(async move {
                loop {
                    let mut header = [0_u8; 7];
                    if stream.read_exact(&mut header).await.is_err() {
                        return;
                    }
                    let length = usize::from(u16::from_be_bytes([header[4], header[5]]));
                    let mut pdu = vec![0; length - 1];
                    if stream.read_exact(&mut pdu).await.is_err() {
                        return;
                    }
                    let at = u16::from_be_bytes([pdu[1], pdu[2]]);
                    let count = u16::from_be_bytes([pdu[3], pdu[4]]);
                    let (reply, fresh, run) = {
                        let mut plc = held.0.lock().unwrap();
                        let reply = match pdu[0] {
                            0x03 => {
                                let mut reply = vec![0x03, u8::try_from(count * 2).unwrap()];
                                for i in 0..count {
                                    let word = plc.holding.get(&(at + i)).copied().unwrap_or(0);
                                    reply.extend(word.to_be_bytes());
                                }
                                reply
                            }
                            0x10 if at == BLOCK => {
                                let words: Vec<u16> = (0..count)
                                    .map(|i| {
                                        let j = 6 + 2 * usize::from(i);
                                        u16::from_be_bytes([pdu[j], pdu[j + 1]])
                                    })
                                    .collect();
                                plc.block(&words);
                                pdu[..5].to_vec()
                            }
                            code => vec![code | 0x80, 0x02],
                        };
                        (reply, std::mem::take(&mut plc.readings), plc.run)
                    };
                    for value in fresh {
                        let n = mono.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        reading(&raw, &channel, run, value, n).await;
                    }
                    let mut answer = header[..4].to_vec();
                    answer.extend(u16::try_from(reply.len() + 1).unwrap().to_be_bytes());
                    answer.push(header[6]);
                    answer.extend(reply);
                    if stream.write_all(&answer).await.is_err() {
                        return;
                    }
                }
            });
        }
    });
    (port, device)
}

fn commission_line<'a>(lines: &'a [Value], target: &str) -> Option<&'a Value> {
    lines.iter().find(|l| l["commission"] == target)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_fenced_point_is_commissioned_before_it_takes_writes_and_writes_conditionally() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let broker = Broker::start("127.0.0.1:0".parse().unwrap(), Options::new(64 * 1024, 256))
        .await
        .unwrap();
    let port = broker.address().port();
    let (driver, adapter) = install(
        root,
        "driver-candidate",
        "--serve-modbus-driver",
        native_modbus_write::manifest,
    );
    let (mut intake, _) = install(
        root,
        "intake-candidate",
        "--serve-loopback-intake",
        kyubi_command_mqtt::package::manifest,
    );
    intake["settings"] = json!({"broker_port": port});
    let document = root.join("modbus.toml");
    std::fs::write(
        &document,
        "[modbus_write]\nfence_form = 'register-block'\nfence_block = '4x00020'\n\
         fence_status = '4x00040'\nfence_keeps = 'retentive'\nfence_conditional = 'yes'\n",
    )
    .unwrap();
    let mut driver = driver;
    driver["settings"] = json!(document);
    let keys = Keys::new();
    let approval = approval::first(
        &keys,
        &[Class {
            name: "pumps",
            targets: &["speed", "level"],
            approvers: 1,
        }],
        &[("approver", &["pumps"])],
    );
    let approval_file = root.join("approval.json");
    approval::write_first(&keys, &approval_file, &approval);

    // The source's log: each PLC's connection opened and its set point read.
    let edge = EdgeId::new(EDGE).unwrap();
    let raw: Raw = Arc::new(Mutex::new(
        WalWriter::<Sealing>::open(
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
        .unwrap(),
    ));
    let channel = |device: &str| SourceChannel {
        device: DeviceId::new(device).unwrap(),
        adapter: adapter.clone(),
        address: ChannelAddress::new(ADDRESS).unwrap(),
        encoding: PayloadEncoding::U16Be,
    };
    let (good_port, good) = plc(true, 10, raw.clone(), channel("plc-1")).await;
    let (bad_port, bad) = plc(false, 50, raw.clone(), channel("plc-2")).await;
    let mut points = Vec::new();
    for (alias, device, port, plc, value) in [
        ("speed", "plc-1", good_port, &good, 10),
        ("level", "plc-2", bad_port, &bad, 50),
    ] {
        let endpoint = format!("127.0.0.1:{port}");
        let opened = raw
            .lock()
            .await
            .append(vec![Record::SourceLifecycle(SourceLifecycle {
                by: ActorId::new("fixture-source").unwrap(),
                device: DeviceId::new(device).unwrap(),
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
        plc.0.lock().unwrap().run = run;
        reading(&raw, &channel(device), run, value, 1).await;
        points.push(json!({
            "alias": alias, "device": device, "endpoint": endpoint, "address": ADDRESS,
            "datatype": "u16be", "minimum": 0, "maximum": 100, "max_step": 10,
            "ttl_ms": 30_000, "observation_age_ms": 60_000,
            "write_timeout_ms": 2_000, "confirmation_timeout_ms": 3_000
        }));
    }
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
            "points": points,
        }))
        .unwrap(),
    )
    .unwrap();
    std::fs::write(root.join("kill"), "off\n").unwrap();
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
    let people = People::connect(port).await;
    let mut gateway = Gateway::start(&config, root.join("gateway.log"));
    let policy_digest = approval.digest().unwrap();

    // The kill switch a first start engages, cleared by the admin (sent until the intake is up).
    until(&mut gateway, "no kill line", |g| {
        approval::engaged(&g.text()).is_some()
    })
    .await;
    let engaged = approval::engaged(&gateway.text()).unwrap();
    let clear = approval::clear(&keys, &engaged, &approval);
    let deadline = Instant::now() + Duration::from_secs(30);
    while !approval::kill_clear(&gateway.text()) {
        gateway.alive();
        assert!(
            Instant::now() < deadline,
            "not cleared:\n{}",
            gateway.text()
        );
        people.send("admin", "clear-kill", clear.clone()).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
    }

    let request = |id: &str, target: &str, value: i64| {
        let issued = now();
        json!({"id": id, "target": target, "value": value, "issued_at_ms": issued,
            "expires_at_ms": issued + 30_000, "policy_digest": digest,
            "reason": "commission walk", "replace": false})
    };
    let approve = |body: &Value, policy: &ApprovalPolicy| {
        let subject = approval::subject(body, "requester", PayloadEncoding::U16Be, "", policy);
        approval::signed(
            json!({"id": body["id"], "policy_digest": digest}),
            &keys.approver,
            Purpose::Approve,
            &subject,
        )
    };
    let ask = async |gateway: &mut Gateway, body: Value| {
        let id = body["id"].as_str().unwrap().to_owned();
        people.send("requester", "request", body.clone()).await;
        until(gateway, "the request was not taken", |g| {
            g.states(&id).iter().any(|s| s["state"] == "Pending")
        })
        .await;
        people
            .send("approver", "approve", approve(&body, &approval))
            .await;
    };
    let ended = |g: &Gateway, id: &str| {
        g.states(id).iter().any(|s| {
            s["state"].as_str().is_some_and(|s| {
                !matches!(s, "Pending" | "Approved" | "Executing" | "AwaitingReadback")
            })
        })
    };

    // 1. Before commissioning a fenced point takes no write.
    let first = request("w-1", "speed", 12);
    ask(&mut gateway, first).await;
    until(&mut gateway, "w-1 was not refused", |g| ended(g, "w-1")).await;
    assert!(
        gateway.text().contains("NotCommissioned"),
        "refused for want of commissioning:\n{}",
        gateway.text()
    );
    assert!(good.applied().is_empty(), "nothing reached the PLC");

    // 2. A commissioning needs an approver's key: unsigned, or the admin's, is refused.
    people
        .send("approver", "commission", json!({"target": "speed"}))
        .await;
    let signed = |key: &kyubi_security::approval::testing::SoftKey, target: &str| {
        approval::signed(
            json!({"target": target}),
            key,
            Purpose::Commission,
            &commission(target, 0, &policy_digest),
        )
    };
    people
        .send("admin", "commission", signed(&keys.admin, "speed"))
        .await;
    until(
        &mut gateway,
        "the admin's commissioning was not refused",
        |g| g.text().contains("admin may not commission speed"),
    )
    .await;
    assert!(
        gateway
            .text()
            .contains("commissioning needs an approver's security key signature")
    );

    // 3. Commissioned: the good PLC refuses the stale write and says so; the faulty one takes it.
    people
        .send("approver", "commission", signed(&keys.approver, "speed"))
        .await;
    people
        .send("approver", "commission", signed(&keys.approver, "level"))
        .await;
    until(
        &mut gateway,
        "the commissioning results were not published",
        |g| {
            let lines = g.lines();
            commission_line(&lines, "speed").is_some() && commission_line(&lines, "level").is_some()
        },
    )
    .await;
    let lines = gateway.lines();
    assert_eq!(
        commission_line(&lines, "speed").unwrap()["result"],
        "proven",
        "{}",
        gateway.text()
    );
    assert_eq!(
        commission_line(&lines, "level").unwrap()["result"],
        "not_proven"
    );
    // Both writes carried the value the point held; the stale one a generation below.
    assert_eq!(
        good.applied(),
        vec![10],
        "only the first commissioning write"
    );
    assert_eq!(
        bad.applied(),
        vec![50, 50],
        "the faulty program took the stale one"
    );
    let carried = good.carried();
    assert_eq!(carried.len(), 2);
    assert!(carried[1].0 < carried[0].0, "the second pair is stale");
    // The ownership line shows each point's result.
    let ownership = lines
        .iter()
        .rev()
        .find(|l| l.get("ownership").is_some())
        .unwrap();
    assert_eq!(
        ownership["ownership"]["commissioned"]["speed"]["result"],
        "proven"
    );

    // 4. The proven point is written with its condition and read back; the not-proven one is
    // written as assumed.
    ask(&mut gateway, request("w-2", "speed", 15)).await;
    until(&mut gateway, "w-2 was not confirmed", |g| {
        g.states("w-2").iter().any(|s| s["state"] == "Confirmed")
    })
    .await;
    assert_eq!(good.applied(), vec![10, 15]);
    assert!(
        gateway
            .states("w-2")
            .iter()
            .any(|s| s["proof"]["kind"] == "proven"),
        "{}",
        gateway.text()
    );
    ask(&mut gateway, request("w-3", "level", 55)).await;
    until(&mut gateway, "w-3 was not sent", |g| {
        g.states("w-3").iter().any(|s| s.get("proof").is_some())
    })
    .await;
    let proof = gateway
        .states("w-3")
        .into_iter()
        .find(|s| s.get("proof").is_some())
        .unwrap();
    assert_eq!(proof["proof"]["kind"], "assumed");
    assert!(
        proof["proof"]["words"]
            .as_str()
            .unwrap()
            .contains("commissioning"),
        "{proof}"
    );

    // 5. Another writer moves the proven point and no reading of it has come yet: the gateway's
    // own compare passes, the PLC's condition does not.
    good.set_by_hand(40);
    ask(&mut gateway, request("w-4", "speed", 20)).await;
    until(&mut gateway, "w-4 did not end", |g| ended(g, "w-4")).await;
    assert_eq!(
        good.applied(),
        vec![10, 15],
        "the moved point was not written"
    );
    assert_eq!(
        good.0.lock().unwrap().why,
        REFUSED_MOVED,
        "refused for its value"
    );
    assert!(gateway.states("w-4").iter().any(|s| s["state"] == "Failed"));
    assert!(
        gateway
            .text()
            .contains("the point no longer holds the value it was approved against"),
        "{}",
        gateway.text()
    );
}
