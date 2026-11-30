//! A business write end to end, simulators only: the gateway process with its installed MQTT
//! intake and the generic HTTP JSON write package (openMAINT's write profile), the in-repo
//! broker, an openMAINT stand-in on this computer, and this test as the people and as the
//! business reader (it seals the created work order the way the reader would).
//!
//! The same queue, approval, expiry and exactly-once as a device write: a work order is asked
//! for, approved by a second person, created once, and reached only when the reader records the
//! id the system gave. A work order the reader never records is not reached; fields outside the
//! profile are never sent; a value on a business point and fields on a device point are refused.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use approval::{Class, Keys};
use kyubi_adapter_contract::submission::{
    IdentityPart, Operation, PayloadKind, Revision, content_digest, payload_digest,
};
use kyubi_business::business::{BusinessObservation, ObservationIdentity};
use kyubi_core::PayloadEncoding;
use kyubi_core::{EdgeId, Hash32, LogId, LogStore as _, Record, TimestampMs};
use kyubi_security::approval::digest::Purpose;
use kyubi_wal::{LogMode, Sealing, WalConfig, WalWriter};
use native_mqtt_in::broker::{Broker, Options};
use rumqttc::{AsyncClient, MqttOptions, QoS};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[path = "support/approval.rs"]
mod approval;

const EDGE: &str = "business-write";
const KIND: &str = "cmdbuild.process.CorrectiveMaint";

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
    static BUILT: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    BUILT
        .get_or_init(|| kyubi_lease::testing::test_program("kyubi-gateway", "fixture_package"))
        .clone()
}
type Manifest =
    fn(String, String, u64) -> Result<kyubi_adapter_contract::adapter::AdapterManifest, String>;
fn install(root: &Path, name: &str, argument: &str, manifest: Manifest) -> Value {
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
    json!({"adapter": manifest.id, "version": manifest.version, "digest": installed.package.digest})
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
    fn has(&self, id: &str, state: &str) -> bool {
        self.states(id).iter().any(|s| s["state"] == state)
    }
    fn refused(&self, id: &str, error: &str) -> bool {
        self.states(id).iter().any(|s| s["error"] == error)
    }
    async fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !done(self) {
            assert!(
                self.child.try_wait().unwrap().is_none(),
                "the gateway stopped:\n{}",
                self.text()
            );
            assert!(
                Instant::now() < deadline,
                "{what}; gateway log:\n{}",
                self.text()
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}

/// openMAINT on this computer: every request it receives, and the work order ids it gives.
type Received = Arc<Mutex<Vec<(String, Value)>>>;
async fn openmaint() -> (u16, Received) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let received: Received = Arc::default();
    let held = received.clone();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            let held = held.clone();
            tokio::spawn(async move {
                let mut bytes = Vec::new();
                let mut buffer = [0_u8; 4096];
                loop {
                    let n = stream.read(&mut buffer).await.unwrap();
                    if n == 0 {
                        return;
                    }
                    bytes.extend_from_slice(&buffer[..n]);
                    let Some(end) = bytes.windows(4).position(|w| w == b"\r\n\r\n") else {
                        continue;
                    };
                    let head = String::from_utf8_lossy(&bytes[..end]).to_ascii_lowercase();
                    let length: usize = head
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length: "))
                        .map_or(0, |v| v.trim().parse().unwrap());
                    if bytes.len() < end + 4 + length {
                        continue;
                    }
                    assert!(head.contains("cmdbuild-authorization: session-1"), "{head}");
                    let body: Value = serde_json::from_slice(&bytes[end + 4..]).unwrap();
                    let line = head.lines().next().unwrap().to_owned();
                    let id = {
                        let mut seen = held.lock().unwrap();
                        seen.push((line, body));
                        1041 + seen.len()
                    };
                    let answer =
                        json!({"success": true, "data": {"_id": id, "_type": "CorrectiveMaint"}})
                            .to_string();
                    let reply = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                        answer.len()
                    );
                    stream.write_all(reply.as_bytes()).await.unwrap();
                    return;
                }
            });
        }
    });
    (port, received)
}

/// The business reader: seals the work order it read, as the reader does.
async fn recorded(raw: &tokio::sync::Mutex<WalWriter<Sealing>>, id: &str) {
    let payload = json!({"_id": id.parse::<i64>().unwrap(), "_type": "CorrectiveMaint"})
        .to_string()
        .into_bytes();
    let value = BusinessObservation {
        identity: ObservationIdentity {
            scope: IdentityPart::new("demo-plant").unwrap(),
            instance: IdentityPart::new("maint").unwrap(),
            entity_kind: IdentityPart::new(KIND).unwrap(),
            external_id: IdentityPart::new(id).unwrap(),
            revision: Revision::Content(payload_digest(&payload).unwrap()),
        },
        config_digest: Hash32::from_bytes([0; 32]),
        source_updated_at_ms: None,
        received_at: TimestampMs::new(now()),
        operation: Operation::Upsert,
        payload_kind: PayloadKind::Json,
        content_digest: content_digest(Operation::Upsert, PayloadKind::Json, &payload).unwrap(),
        payload,
    };
    raw.lock()
        .await
        .append(vec![Record::of(&value).unwrap()])
        .await
        .unwrap();
    raw.lock().await.record_acked_head().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_work_order_is_approved_created_once_and_reached_when_its_id_is_read_back() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let broker = Broker::start("127.0.0.1:0".parse().unwrap(), Options::new(64 * 1024, 256))
        .await
        .unwrap();
    let port = broker.address().port();
    let (cmms, received) = openmaint().await;
    let driver = install(
        root,
        "driver-candidate",
        "--serve-sparkplug-driver",
        kyubi_sparkplug_write::package::manifest,
    );
    let mut business = install(
        root,
        "business-candidate",
        "--serve-http-json-write",
        native_http_json_write::manifest,
    );
    let mut intake = install(
        root,
        "intake-candidate",
        "--serve-loopback-intake",
        kyubi_command_mqtt::package::manifest,
    );
    intake["settings"] = json!({"broker_host": "127.0.0.1", "broker_port": port});
    let profile =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../connectors/native-openmaint/write.json");
    let settings = root.join("business.toml");
    std::fs::write(
        &settings,
        format!(
            "[http_json_write]\nprofile = '{}'\nconnect_timeout_ms = '1000'\ntimeout_ms = '2000'\n",
            profile.display()
        ),
    )
    .unwrap();
    business["settings"] = json!(settings);
    business["credentials"] = json!(["env:OPENMAINT_SESSION"]);
    // One point per system and action: the quick point is a second openMAINT system.
    let order = |alias: &str, settle: u32| {
        json!({
            "alias": alias, "device": format!("openmaint-{alias}"),
            "endpoint": format!("http://127.0.0.1:{cmms}/cmdbuild/services/rest/v3/"),
            "address": "open-work-order", "datatype": "json",
            "minimum": 0, "maximum": 0, "max_step": 0,
            "ttl_ms": 30_000, "observation_age_ms": 60_000,
            "write_timeout_ms": 2_000, "confirmation_timeout_ms": 1_500,
            "settle_ms": settle, "alarm_not_reached": true,
            "record": {"scope": "demo-plant", "instance": "maint", "entity_kind": KIND}
        })
    };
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
            "approval_policy": root.join("approval.json"),
            "driver": driver, "business_driver": business, "intake": intake,
            "business_limits": {"parameters_bytes": 4096, "external_id_bytes": 128, "created_ids": 4096},
            "points": [order("work-order", 2_000), order("quick-order", 500)]
        }))
        .unwrap(),
    )
    .unwrap();
    std::fs::write(root.join("kill"), "off\n").unwrap();
    // The signed approval policy: both business points in one class, one approver.
    let keys = Keys::new();
    let policy = approval::first(
        &keys,
        &[Class {
            name: "orders",
            targets: &["work-order", "quick-order"],
            approvers: 1,
        }],
        &[("approver", &["orders"])],
    );
    approval::write_first(&keys, &root.join("approval.json"), &policy);
    let raw = WalWriter::<Sealing>::open(
        WalConfig::builder(
            root.join("raw"),
            LogId::raw(EdgeId::new(EDGE).unwrap()),
            LogMode::Sealing,
            Arc::new(Quiet),
        )
        .plaintext("test fixture")
        .build()
        .unwrap(),
    )
    .await
    .unwrap();
    let raw = tokio::sync::Mutex::new(raw);

    let gateway = |args: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_kyubi-gateway"));
        command
            .arg("--config")
            .arg(&config)
            .args(args)
            .env("KYUBI_DISPOSABLE_USERNAME", "gateway")
            .env("KYUBI_DISPOSABLE_PASSWORD", "simulator")
            .env("OPENMAINT_SESSION", "session-1");
        command
    };
    let described = gateway(&["--describe"]).output().unwrap();
    assert!(
        described.status.success(),
        "{}",
        String::from_utf8_lossy(&described.stderr)
    );
    let digest =
        serde_json::from_slice::<Value>(&described.stdout).unwrap()["policyDigest"].clone();
    let log = root.join("gateway.log");
    let file = std::fs::File::create(&log).unwrap();
    let child = gateway(&[])
        .stdout(Stdio::from(file.try_clone().unwrap()))
        .stderr(Stdio::from(file))
        .spawn()
        .unwrap();
    let mut gateway = Gateway { child, log };

    let mut options = MqttOptions::new("people", "127.0.0.1", port);
    options.set_keep_alive(Duration::from_secs(5));
    let (people, mut events) = AsyncClient::new(options, 64);
    tokio::spawn(async move { while events.poll().await.is_ok() {} });
    let send = |actor: &'static str, action: &'static str, body: Value| {
        let people = people.clone();
        async move {
            people
                .publish(
                    format!("kyubi-command/{EDGE}/{actor}/{action}"),
                    QoS::AtLeastOnce,
                    false,
                    body.to_string(),
                )
                .await
                .unwrap();
        }
    };
    let request = |id: &str, target: &str, fields: Value| {
        let issued = now();
        json!({"id": id, "target": target, "parameters": fields, "issued_at_ms": issued,
            "expires_at_ms": issued + 30_000, "policy_digest": digest,
            "reason": "pump P-101 vibration high"})
    };
    let approval = |body: &Value| {
        let subject = approval::subject(body, "requester", PayloadEncoding::Json, "", &policy);
        approval::signed(
            json!({"id": body["id"], "policy_digest": digest}),
            &keys.approver,
            Purpose::Approve,
            &subject,
        )
    };
    let fields = json!({"asset": 101, "description": "vibration high, inspect bearing"});
    // The first start engages the kill switch; the admin's key clears it (sent until the
    // intake has subscribed).
    let deadline = Instant::now() + Duration::from_secs(20);
    while !approval::kill_clear(&gateway.text()) {
        assert!(
            Instant::now() < deadline,
            "the kill switch was not cleared:\n{}",
            gateway.text()
        );
        if let Some(engaged) = approval::engaged(&gateway.text()) {
            send(
                "admin",
                "clear-kill",
                approval::clear(&keys, &engaged, &policy),
            )
            .await;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }

    // 1. Asked for (sent again until the intake subscribed: the same id is the same request),
    // approved by a second person, created once, reached when the reader records its id.
    let first = request("wo-1", "work-order", fields.clone());
    let deadline = Instant::now() + Duration::from_secs(20);
    while !gateway.has("wo-1", "Pending") {
        assert!(
            Instant::now() < deadline,
            "no request was taken:\n{}",
            gateway.text()
        );
        send("requester", "request", first.clone()).await;
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    assert!(
        received.lock().unwrap().is_empty(),
        "nothing is sent before approval"
    );
    send("approver", "approve", approval(&first)).await;
    gateway
        .until("wo-1 not created", |g| g.has("wo-1", "Confirmed"))
        .await;
    {
        let seen = received.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert!(
            seen[0]
                .0
                .starts_with("post /cmdbuild/services/rest/v3/processes/correctivemaint/instances")
        );
        assert_eq!(
            seen[0].1,
            json!({"CI": 101, "ShortDescr": "vibration high, inspect bearing", "_advance": true})
        );
    }
    assert!(
        !gateway.has("wo-1", "Reached"),
        "not reached before it is read back"
    );
    recorded(&raw, "1042").await;
    gateway
        .until("wo-1 not reached", |g| g.has("wo-1", "Reached"))
        .await;
    // The same request and approval again: the same receipt, nothing created twice.
    send("requester", "request", first.clone()).await;
    send("approver", "approve", approval(&first)).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(received.lock().unwrap().len(), 1);

    // 2. Created but the reader never records its id: not reached after the settle time.
    let second = request("wo-2", "quick-order", fields.clone());
    send("requester", "request", second.clone()).await;
    gateway
        .until("wo-2 not pending", |g| g.has("wo-2", "Pending"))
        .await;
    // Hole 63: an approval for other fields is a signature over another request: refused.
    let mut other = second.clone();
    other["parameters"]["asset"] = json!(102);
    send("approver", "approve", approval(&other)).await;
    gateway
        .until("the approval for other fields was not refused", |g| {
            g.states("wo-2").iter().any(|s| {
                s["error"]
                    .as_str()
                    .is_some_and(|e| e.starts_with("approval refused"))
            })
        })
        .await;
    send("approver", "approve", approval(&second)).await;
    gateway
        .until("wo-2 not created", |g| g.has("wo-2", "Confirmed"))
        .await;
    recorded(&raw, "9999").await;
    gateway
        .until("wo-2 not judged", |g| g.has("wo-2", "NotReached"))
        .await;
    assert!(gateway.text().contains("write alarm: wo-2 on quick-order"));

    // 3. A field the profile does not take: approved, never sent.
    tokio::time::sleep(Duration::from_millis(300)).await;
    let hostile = json!({"asset": 101, "description": "x", "_advance": false});
    let third = request("wo-3", "work-order", hostile);
    send("requester", "request", third.clone()).await;
    gateway
        .until("wo-3 not pending", |g| g.has("wo-3", "Pending"))
        .await;
    send("approver", "approve", approval(&third)).await;
    gateway
        .until("wo-3 not failed", |g| g.has("wo-3", "Failed"))
        .await;
    assert_eq!(received.lock().unwrap().len(), 2);

    // 4. A value on a business point is refused before it is taken.
    let mut valued = request("wo-4", "work-order", fields);
    valued["value"] = json!(5);
    send("requester", "request", valued).await;
    gateway
        .until("wo-4 not refused", |g| {
            g.refused(
                "wo-4",
                "a device point takes a value, a business point its fields",
            )
        })
        .await;
    assert!(!gateway.has("wo-4", "Pending"));
}
