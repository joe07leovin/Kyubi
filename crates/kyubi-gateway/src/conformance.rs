//! One unchanged write suite for every installed write package. A package
//! supplies only its artifact, manifest builder and loopback simulator; the
//! suite installs it through the real review path and drives the real gateway
//! runtime. The suite's readback task stands in for the normal collector: it
//! seals what the simulator holds into a raw log, exactly as a source would.
#![allow(clippy::unwrap_used, clippy::expect_used, missing_docs)]
use crate::config::Config;
use crate::intake::{Delivery, Intake, IntakeError, Results, Unavailable};
use kyubi_core::adapter::AdapterManifest;
use kyubi_core::command_execution::{ExecutionEvent, ExecutionResult};
use kyubi_core::source_lifecycle::{
    SourceHistory, SourceLifecycle, SourceTransition, source_origin,
};
use kyubi_core::{
    ActorId, BoxFuture, EdgeId, Hash32, Limit, LogId, LogStore as _, MonoNs, Payload,
    PayloadEncoding, QualityClass, RawReading, Record, RunId, SourceQuality,
};
use kyubi_wal::{LogMode, Sealing, WalConfig, WalReader, WalWriter};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};
use std::time::Duration;
use tokio::sync::mpsc;

pub use kyubi_config::packages::qualification::{InstalledFixture, install_native};

/// Package-owned loopback device. Everything else belongs to the suite.
pub trait Simulator: Send + Sync {
    /// Endpoint the package connects to.
    fn endpoint(&self) -> String;
    /// Native address of the one writable register.
    fn address(&self) -> String;
    /// Value the device holds now, read independently of the package.
    fn read(&self) -> Option<i64>;
    /// Writes the device has received.
    fn writes(&self) -> u64;
    /// The next write is received, then the connection drops: not applied, not answered.
    fn cut_next_write(&self);
    /// The next write is received and held, not applied and not answered.
    fn hold_next_write(&self);
}
/// What a write package supplies to the suite.
pub trait Fixture: Send + Sync {
    /// Built package executable.
    fn executable(&self) -> PathBuf;
    /// The package's own manifest builder.
    fn manifest(&self, path: String, sha256: String, bytes: u64)
    -> Result<AdapterManifest, String>;
    /// Start a fresh simulator.
    fn simulate(&self) -> BoxFuture<'_, Arc<dyn Simulator>>;
}

/// Every case by name, for a package's `tests/conformance.rs`.
#[macro_export]
macro_rules! write_contract_tests {
    ($fixture:expr) => {
        $crate::write_contract_tests!(@case $fixture,
            intent_is_sealed_before_anything_is_sent,
            sent_once,
            confirmed_only_when_readback_matches,
            unclear_answer_stays_uncertain_and_is_never_retried,
            expired_or_used_approval_is_refused,
            value_outside_declared_range_is_refused_before_sending,
            kill_between_send_and_readback_leaves_uncertain,
            same_request_twice_writes_once,
            unapproved_package_cannot_be_reached,
            describe_is_read_only_and_digest_bound,
            reviewed_declaration_document_replaces_the_compiled_default);
    };
    (@case $fixture:expr, $($name:ident),+) => {
        $(
            #[test]
            fn $name() {
                $crate::conformance::run_case(&$fixture, stringify!($name));
            }
        )+
    };
}

/// Run one named case on its own runtime.
pub fn run_case(fixture: &dyn Fixture, name: &str) {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        match name {
            "intent_is_sealed_before_anything_is_sent" => sealed_before_sent(fixture).await,
            "sent_once" => sent_once(fixture).await,
            "confirmed_only_when_readback_matches" => confirmed_on_match(fixture).await,
            "unclear_answer_stays_uncertain_and_is_never_retried" => unclear(fixture).await,
            "expired_or_used_approval_is_refused" => expired_or_used(fixture).await,
            "value_outside_declared_range_is_refused_before_sending" => range(fixture).await,
            "kill_between_send_and_readback_leaves_uncertain" => kill(fixture).await,
            "same_request_twice_writes_once" => twice(fixture).await,
            "unapproved_package_cannot_be_reached" => unapproved(fixture).await,
            "describe_is_read_only_and_digest_bound" => describe(fixture).await,
            "reviewed_declaration_document_replaces_the_compiled_default" => {
                documents(fixture).await
            }
            other => panic!("unknown write contract case {other}"),
        }
    });
    runtime.shutdown_background();
    println!("PASS write contract: {name}");
}

const EDGE: &str = "write-suite";
const WAIT: Duration = Duration::from_secs(20);

struct ChannelIntake(mpsc::Receiver<Delivery>);
impl Intake for ChannelIntake {
    fn next(&mut self) -> BoxFuture<'_, Result<Option<Delivery>, IntakeError>> {
        Box::pin(async move {
            match self.0.recv().await {
                Some(delivery) => Ok(Some(delivery)),
                None => std::future::pending().await,
            }
        })
    }
}
#[derive(Default)]
struct Recorded(Mutex<Vec<Value>>);
impl Results for Recorded {
    fn send<'a>(&'a self, _: &'a str, body: Vec<u8>) -> BoxFuture<'a, Result<(), Unavailable>> {
        Box::pin(async move {
            self.0
                .lock()
                .unwrap()
                .push(serde_json::from_slice(&body).map_err(|_| Unavailable)?);
            Ok(())
        })
    }
}

/// Readback modes of the stand-in normal source.
#[derive(Clone, Copy)]
enum Readback {
    Live,
    Frozen(i64),
}

struct Gateway {
    runtime: tokio::runtime::Runtime,
    intake: mpsc::Sender<Delivery>,
    results: Arc<Recorded>,
    task: tokio::task::JoinHandle<anyhow::Result<()>>,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
}

/// Disposable installation, simulator, readback source and gateway.
struct Harness {
    root: tempfile::TempDir,
    simulator: Arc<dyn Simulator>,
    installed: InstalledFixture,
    config: PathBuf,
    digest: String,
    mode: Arc<Mutex<Readback>>,
    readback: tokio::task::JoinHandle<()>,
    gateway: Option<Gateway>,
    sequence: AtomicU64,
}
fn encode(encoding: PayloadEncoding, value: i64) -> Vec<u8> {
    match encoding {
        PayloadEncoding::I16Be => i16::try_from(value).unwrap().to_be_bytes().to_vec(),
        PayloadEncoding::U16Be => u16::try_from(value).unwrap().to_be_bytes().to_vec(),
        PayloadEncoding::I32Be => i32::try_from(value).unwrap().to_be_bytes().to_vec(),
        other => panic!("suite readback cannot encode {}", other.name()),
    }
}
fn now() -> kyubi_core::TimestampMs {
    crate::now()
}
struct Quiet;
impl kyubi_core::AlarmSink for Quiet {
    fn raise(&self, _: kyubi_core::Alarm) {}
}
fn installation(root: &Path) -> PathBuf {
    let path = root.join("install");
    std::fs::create_dir_all(&path).unwrap();
    path
}
/// The package's own declaration, through the same approval resolution.
async fn declared(installed: &InstalledFixture) -> kyubi_core::adapter_write::Declaration {
    resolve(installed).await.unwrap().declaration
}
async fn resolve(installed: &InstalledFixture) -> Result<crate::package::Writer, String> {
    let policy = kyubi_config::bootstrap_policy().unwrap();
    let artifacts =
        kyubi_config::packages::DirectoryPackages::in_state(&installed.state, policy.packages)
            .and_then(|p| p.artifacts())
            .unwrap();
    let approval = crate::package::Approval {
        package: installed.package.manifest.id.clone(),
        digest: installed.package.digest.clone(),
    };
    let admission = kyubi_process::Admission::new(std::num::NonZeroUsize::MIN).unwrap();
    let bounds = crate::layout::Layout::shipped().unwrap().package_bounds();
    crate::package::Writer::resolve(&artifacts, &approval, bounds, &admission).await
}
/// A configuration a person would write for this package and simulator.
async fn document(root: &Path, simulator: &dyn Simulator, installed: &InstalledFixture) -> Value {
    let declaration = declared(installed).await;
    let deadline = 1000_u32.clamp(declaration.deadline_min_ms, declaration.deadline_max_ms);
    json!({
        "edge": EDGE,
        "write_dir": root.join("write"), "raw_dir": root.join("raw"),
        "data_dir": root.join("data"), "packages_dir": installed.state,
        "kill_switch": root.join("kill"), "acknowledge_insecure_simulator": true,
        "broker_host": "127.0.0.1", "broker_port": 1, "gateway_user": "gateway",
        "username": "env:KYUBI_SUITE_UNUSED_USER", "password": "env:KYUBI_SUITE_UNUSED_PASSWORD",
        "requesters": ["requester"], "approvers": ["approver"],
        "writers": [{"package": installed.package.manifest.id, "digest": installed.package.digest}],
        "points": [{
            "alias": "point", "package": installed.package.manifest.id, "device": "suite-device",
            "endpoint": simulator.endpoint(), "address": simulator.address(),
            "minimum": (-1000_i64).max(declaration.minimum), "maximum": 1000_i64.min(declaration.maximum),
            "max_step": 1000, "ttl_ms": 30000, "observation_age_ms": 3000,
            "write_timeout_ms": deadline, "confirmation_timeout_ms": 1500
        }]
    })
}
fn write_config(path: &Path, document: &Value) {
    std::fs::write(path, toml::to_string(document).unwrap()).unwrap();
}
async fn load(path: &Path) -> anyhow::Result<Config> {
    Config::load(path, &kyubi_config::bootstrap_policy().unwrap()).await
}
impl Harness {
    async fn start(fixture: &dyn Fixture) -> Self {
        Self::prepare(fixture, |_| {}).await
    }
    async fn prepare(fixture: &dyn Fixture, edit: impl FnOnce(&mut Value)) -> Self {
        let root = tempfile::tempdir().unwrap();
        let simulator = fixture.simulate().await;
        let installed = install_native(
            &installation(root.path()),
            &fixture.executable(),
            |p, s, b| fixture.manifest(p, s, b),
        )
        .unwrap();
        let config = root.path().join("gateway.toml");
        let mut doc = document(root.path(), simulator.as_ref(), &installed).await;
        edit(&mut doc);
        write_config(&config, &doc);
        std::fs::write(root.path().join("kill"), "off\n").unwrap();
        let loaded = load(&config).await.unwrap();
        let point = &loaded.points[0];
        let target = loaded.target(point).unwrap();
        let digest = load(&config).await.unwrap().digest().unwrap().to_string();
        let raw = WalConfig::builder(
            root.path().join("raw"),
            LogId::raw(EdgeId::new(EDGE).unwrap()),
            LogMode::Sealing,
            Arc::new(Quiet),
        )
        .build()
        .unwrap();
        let mut writer = WalWriter::<Sealing>::open(raw).await.unwrap();
        let opened = writer
            .append(vec![Record::SourceLifecycle(SourceLifecycle {
                by: ActorId::new("suite-source").unwrap(),
                device: target.device.clone(),
                origin: source_origin(&target.adapter, &point.endpoint),
                selected: Hash32::from_bytes([1; 32]),
                history: SourceHistory::ThisEpoch,
                at: now(),
                transition: SourceTransition::Opened,
            })])
            .await
            .unwrap()[0]
            .id();
        writer.record_acked_head().await.unwrap();
        let mode = Arc::new(Mutex::new(Readback::Live));
        let source = simulator.clone();
        let readback_mode = mode.clone();
        let readback = tokio::spawn(async move {
            let mut tick = 1_u64;
            loop {
                tokio::time::sleep(Duration::from_millis(50)).await;
                let value = match *readback_mode.lock().unwrap() {
                    Readback::Live => source.read(),
                    Readback::Frozen(value) => Some(value),
                };
                let Some(value) = value else { continue };
                tick += 1;
                writer
                    .append(vec![Record::RawPayload(RawReading {
                        channel: target.clone(),
                        payload: Payload::from(encode(target.encoding, value)),
                        run: RunId::new(opened.get()),
                        t_wall: now(),
                        t_mono: MonoNs::new(tick),
                        t_origin: None,
                        source_id: None,
                        source_quality: Some(SourceQuality {
                            class: QualityClass::Good,
                            native: None,
                        }),
                        late: None,
                    })])
                    .await
                    .unwrap();
                writer.record_acked_head().await.unwrap();
            }
        });
        let mut harness = Self {
            root,
            simulator,
            installed,
            config,
            digest,
            mode,
            readback,
            gateway: None,
            sequence: AtomicU64::new(0),
        };
        harness.launch().await;
        harness
    }
    /// Start the real gateway runtime on its own runtime, so a kill drops everything.
    async fn launch(&mut self) {
        let config = load(&self.config).await.unwrap();
        assert_eq!(config.digest().unwrap().to_string(), self.digest);
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let (intake, receiver) = mpsc::channel(64);
        let results = Arc::new(Recorded::default());
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        let sink: Arc<dyn Results> = results.clone();
        let task = runtime.spawn(async move {
            let drivers = Arc::new(crate::runtime::PackageDrivers::new(&config)?);
            crate::runtime::run(
                config,
                kyubi_config::bootstrap_policy()?,
                Box::new(ChannelIntake(receiver)),
                sink,
                drivers,
                Box::pin(async move {
                    let _ = stopped.await;
                }),
            )
            .await
        });
        self.gateway = Some(Gateway {
            runtime,
            intake,
            results,
            task,
            stop: Some(stop),
        });
        // Readback must be caught up before an approval can find its baseline.
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    fn gateway(&self) -> &Gateway {
        self.gateway.as_ref().unwrap()
    }
    async fn send(&self, actor: &str, action: &str, body: Value) {
        self.gateway()
            .intake
            .send(Delivery {
                actor: actor.into(),
                action: action.into(),
                retained: false,
                payload: body.to_string().into_bytes(),
            })
            .await
            .unwrap();
    }
    fn request_body(&self, id: &str, value: i64, ttl_ms: i64) -> Value {
        let issued = now().get();
        json!({"id": id, "target": "point", "value": value, "issued_at_ms": issued,
            "expires_at_ms": issued + ttl_ms, "policy_digest": self.digest, "reason": "write suite"})
    }
    async fn request(&self, id: &str, value: i64) {
        let body = self.request_body(id, value, 20_000);
        self.send("requester", "request", body).await;
        self.wait(id, &["Pending"]).await;
    }
    async fn approve(&self, id: &str) {
        self.send(
            "approver",
            "approve",
            json!({"id": id, "policy_digest": self.digest}),
        )
        .await;
    }
    fn published(&self, id: &str) -> Vec<Value> {
        self.gateway()
            .results
            .0
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r["id"] == id)
            .cloned()
            .collect()
    }
    /// Wait for a result for `id` in one of these states; returns it.
    async fn wait(&self, id: &str, states: &[&str]) -> Value {
        let deadline = tokio::time::Instant::now() + WAIT;
        loop {
            let seen = self.published(id);
            if let Some(found) = seen
                .iter()
                .rev()
                .find(|r| r["state"].as_str().is_some_and(|s| states.contains(&s)))
            {
                return found.clone();
            }
            assert!(
                !self.gateway().task.is_finished(),
                "gateway stopped while waiting for {id}"
            );
            assert!(
                tokio::time::Instant::now() < deadline,
                "{id} never reached {states:?}; saw {seen:?}"
            );
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }
    async fn wait_writes(&self, count: u64) {
        let deadline = tokio::time::Instant::now() + WAIT;
        while self.simulator.writes() < count {
            assert!(
                tokio::time::Instant::now() < deadline,
                "device never received write {count}"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
    fn value(&self) -> i64 {
        let current = self.simulator.read().unwrap_or(0);
        let next = self.sequence.fetch_add(1, Ordering::SeqCst) as i64 + 1;
        if current + next > 900 {
            current - next
        } else {
            current + next
        }
    }
    fn readback(&self, mode: Readback) {
        *self.mode.lock().unwrap() = mode;
    }
    /// Durable write-log events for one id, in order. The gateway must be
    /// stopped or killed; opening the log recovers it exactly as a restart would.
    async fn sealed(&self, id: &str) -> Vec<ExecutionEvent> {
        assert!(
            self.gateway.is_none(),
            "read the write log only while the gateway is down"
        );
        let config = WalConfig::builder(
            self.root.path().join("write"),
            LogId::write(EdgeId::new(EDGE).unwrap()),
            LogMode::Sealing,
            Arc::new(Quiet),
        )
        .build()
        .unwrap();
        // A stopped gateway's runtime threads release the log lock shortly after
        // its task returns; wait for that, bounded, rather than read early.
        let deadline = tokio::time::Instant::now() + WAIT;
        let writer = loop {
            match WalWriter::<Sealing>::open(config.clone()).await {
                Err(kyubi_wal::WalError::Open(e))
                    if matches!(*e, kyubi_wal::OpenError::Locked { .. })
                        && tokio::time::Instant::now() < deadline =>
                {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
                opened => break opened.unwrap(),
            }
        };
        let replay = kyubi_command::CommandCoordinator::open(
            writer,
            kyubi_command::LedgerLimits::within(10_000, 10_000).unwrap(),
        )
        .await
        .unwrap();
        replay.into_store().close().await.unwrap();
        let reader = WalReader::open_detached(config).unwrap();
        reader
            .rows_since_blocking(None, Limit::new(10_000).unwrap())
            .unwrap()
            .into_iter()
            .filter_map(|row| match row.record() {
                Record::CommandExecution(record) => Some(record.event().clone()),
                _ => None,
            })
            .filter(|event| match event {
                ExecutionEvent::Attempt { id: e, .. }
                | ExecutionEvent::Result { id: e, .. }
                | ExecutionEvent::Confirmed { id: e, .. } => e.as_str() == id,
                _ => false,
            })
            .collect()
    }
    /// The newest result for `id` after one more approval.
    async fn approve_again(&self, id: &str) -> Value {
        let before = self.published(id).len();
        self.approve(id).await;
        let deadline = tokio::time::Instant::now() + WAIT;
        loop {
            let seen = self.published(id);
            if seen.len() > before {
                return seen[before].clone();
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "no answer to the repeated approval"
            );
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }
    /// Stop cleanly: workers finish, the write log closes.
    async fn stop(&mut self) {
        if let Some(mut gateway) = self.gateway.take() {
            let _ = gateway.stop.take().unwrap().send(());
            let result = tokio::time::timeout(WAIT, &mut gateway.task).await;
            assert!(
                matches!(result, Ok(Ok(Ok(())))),
                "gateway did not stop cleanly"
            );
            gateway.runtime.shutdown_background();
        }
        self.readback.abort();
    }
    /// Kill the gateway: every task and package process is dropped mid-flight.
    fn kill(&mut self) {
        if let Some(gateway) = self.gateway.take() {
            gateway.runtime.shutdown_background();
        }
    }
}

async fn confirmed(h: &Harness, id: &str, value: i64) -> Value {
    h.request(id, value).await;
    h.approve(id).await;
    h.wait(id, &["Confirmed"]).await
}

async fn sealed_before_sent(fixture: &dyn Fixture) {
    let mut h = Harness::start(fixture).await;
    assert_eq!(h.simulator.writes(), 0);
    h.simulator.hold_next_write();
    h.request("sealed", h.value()).await;
    assert_eq!(
        h.simulator.writes(),
        0,
        "a request alone never reaches the device"
    );
    h.approve("sealed").await;
    h.wait_writes(1).await;
    // The device holds the write unanswered. Kill the gateway now: whatever the
    // log holds was sealed before the device received anything.
    h.kill();
    let events = h.sealed("sealed").await;
    assert!(
        matches!(events.as_slice(), [ExecutionEvent::Attempt { .. }]),
        "intent must be sealed before the device receives anything: {events:?}"
    );
    println!("device holds the write; sealed so far: Attempt only");
    h.readback.abort();
}
async fn sent_once(fixture: &dyn Fixture) {
    let mut h = Harness::start(fixture).await;
    let value = h.value();
    confirmed(&h, "once", value).await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(h.simulator.writes(), 1);
    assert_eq!(h.simulator.read(), Some(value));
    println!("confirmed by readback; writes received: 1");
    h.stop().await;
}
async fn confirmed_on_match(fixture: &dyn Fixture) {
    let mut h = Harness::start(fixture).await;
    let before = h.simulator.read().unwrap_or(0);
    // The normal source keeps showing the old value: accepted is never confirmed.
    h.readback(Readback::Frozen(before));
    let value = h.value();
    h.request("mismatch", value).await;
    h.approve("mismatch").await;
    h.wait("mismatch", &["AwaitingReadback"]).await;
    let last = h.wait("mismatch", &["Uncertain"]).await;
    assert!(
        h.published("mismatch")
            .iter()
            .all(|r| r["state"] != "Confirmed"),
        "{last}"
    );
    // Restarting the readback with the real value lets the same claim reconcile.
    println!("readback still shows {before}: Uncertain, never Confirmed");
    h.readback(Readback::Live);
    h.wait("mismatch", &["Confirmed"]).await;
    println!("readback shows {value}: Confirmed");
    let other = h.value();
    let result = confirmed(&h, "match", other).await;
    assert_eq!(result["duplicate"], false);
    assert_eq!(h.simulator.writes(), 2);
    h.stop().await;
    assert!(matches!(
        h.sealed("match").await.last(),
        Some(ExecutionEvent::Confirmed { observation, .. }) if i64::from(observation.value) == other
    ));
}
async fn unclear(fixture: &dyn Fixture) {
    let mut h = Harness::start(fixture).await;
    h.simulator.cut_next_write();
    h.request("unclear", h.value()).await;
    h.approve("unclear").await;
    h.wait("unclear", &["Uncertain"]).await;
    tokio::time::sleep(Duration::from_millis(3000)).await;
    let again = h.approve_again("unclear").await;
    assert_eq!(again["state"], "Uncertain");
    assert_eq!(again["duplicate"], true);
    assert_eq!(
        h.simulator.writes(),
        1,
        "an uncertain write is never retried"
    );
    println!("simulator cut after send: Uncertain; writes received: 1, never retried");
    h.stop().await;
    assert!(matches!(
        h.sealed("unclear").await.as_slice(),
        [
            ExecutionEvent::Attempt { .. },
            ExecutionEvent::Result {
                outcome: ExecutionResult::Uncertain,
                ..
            }
        ]
    ));
}
async fn expired_or_used(fixture: &dyn Fixture) {
    let mut h = Harness::start(fixture).await;
    let body = h.request_body("expired", h.value(), 200);
    h.send("requester", "request", body).await;
    h.wait("expired", &["Pending"]).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    h.approve("expired").await;
    h.wait("expired", &["Refused(Expired)"]).await;
    assert_eq!(h.simulator.writes(), 0);
    let value = h.value();
    confirmed(&h, "used", value).await;
    let last = h.approve_again("used").await;
    assert_eq!(last["duplicate"], true);
    assert_eq!(last["state"], "Confirmed");
    h.send(
        "approver",
        "approve",
        json!({"id": "used", "policy_digest": "0".repeat(64)}),
    )
    .await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(
        h.published("used").pop().unwrap()["error"],
        "policy digest mismatch"
    );
    assert_eq!(
        h.simulator.writes(),
        1,
        "a used approval never writes again"
    );
    println!("expired approval: Refused(Expired); used approval: no second write");
    h.stop().await;
}
async fn range(fixture: &dyn Fixture) {
    let mut h = Harness::start(fixture).await;
    let loaded = load(&h.config).await.unwrap();
    let declaration = loaded
        .writer(&loaded.points[0])
        .unwrap()
        .declaration
        .clone();
    let maximum = loaded.points[0].maximum;
    h.request("high", i64::from(maximum) + 1).await;
    h.approve("high").await;
    h.wait("high", &["Refused(OutOfRange)"]).await;
    assert_eq!(h.simulator.writes(), 0);
    // A target that allows more than the package declares is refused at startup,
    // and the package host itself refuses such a value before sending it.
    if declaration.maximum < i64::from(i16::MAX) {
        let point = &loaded.points[0];
        let mut driver = crate::package::ProcessWriteDriver::new(
            loaded.writer(point).unwrap(),
            loaded.target(point).unwrap(),
            loaded.package_target(point).unwrap(),
            None,
            crate::package::Writer::environment(h.root.path().join("data-direct")),
            loaded.layout().unwrap().package_bounds(),
            Arc::new(loaded.admission().unwrap()),
        );
        let issued = now();
        let request = kyubi_core::command::CommandRequest::new(
            kyubi_core::command::CommandId::new("beyond").unwrap(),
            loaded.target(point).unwrap(),
            i16::try_from(declaration.maximum + 1).unwrap(),
            kyubi_core::command::CommandContext {
                by: ActorId::new("requester").unwrap(),
                issued_at: issued,
                received_at: issued,
                expires_at: kyubi_core::TimestampMs::new(issued.get() + 10_000),
                reason: "write suite".into(),
                policy: Hash32::from_bytes([0; 32]),
            },
        )
        .unwrap();
        let timeout = kyubi_command::WriteTimeout::within(
            point.write_timeout_ms,
            declaration.deadline_max_ms,
        )
        .unwrap();
        use kyubi_command::WriteDriver as _;
        let outcome = driver
            .write(&kyubi_command::NativeWrite::from_request(&request, timeout))
            .await;
        assert_eq!(
            outcome,
            kyubi_command::WriteOutcome::NotSent(kyubi_command::NotSentReason::InvalidValue)
        );
        assert_eq!(h.simulator.writes(), 0);
        let mut doc: Value =
            toml::from_str::<toml::Value>(&std::fs::read_to_string(&h.config).unwrap())
                .map(|v| serde_json::to_value(v).unwrap())
                .unwrap();
        doc["points"][0]["maximum"] = (declaration.maximum + 1).into();
        let path = h.root.path().join("wide.toml");
        write_config(&path, &doc);
        let refused = load(&path).await.err().unwrap().to_string();
        assert!(refused.contains("declared range"), "{refused}");
    }
    h.stop().await;
    assert!(
        h.sealed("high").await.is_empty(),
        "nothing is attempted outside the range"
    );
}
async fn kill(fixture: &dyn Fixture) {
    let mut h = Harness::start(fixture).await;
    h.simulator.hold_next_write();
    let value = h.value();
    h.request("killed", value).await;
    h.approve("killed").await;
    h.wait_writes(1).await;
    h.kill();
    // After a kill the claim is uncertain; it is never confirmed or resent by replay.
    h.launch().await;
    let after = h.approve_again("killed").await;
    assert_eq!(after["state"], "Uncertain");
    assert_eq!(after["duplicate"], true);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert!(
        h.published("killed")
            .iter()
            .all(|r| r["state"] != "Confirmed")
    );
    assert_eq!(h.simulator.writes(), 1);
    assert_ne!(h.simulator.read(), Some(value));
    println!(
        "gateway killed between send and readback: Uncertain after restart; writes received: 1"
    );
    h.stop().await;
}
async fn twice(fixture: &dyn Fixture) {
    let mut h = Harness::start(fixture).await;
    let value = h.value();
    let body = h.request_body("twice", value, 20_000);
    h.send("requester", "request", body.clone()).await;
    h.send("requester", "request", body).await;
    h.approve("twice").await;
    h.approve("twice").await;
    h.wait("twice", &["Confirmed"]).await;
    let pending: Vec<_> = h
        .published("twice")
        .into_iter()
        .filter(|r| r["state"] == "Pending")
        .collect();
    assert_eq!(pending.len(), 2);
    assert_eq!(pending[1]["duplicate"], true);
    assert_eq!(pending[0]["requestRef"], pending[1]["requestRef"]);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(h.simulator.writes(), 1);
    println!("same request twice: Confirmed; writes received: 1");
    h.stop().await;
}
async fn unapproved(fixture: &dyn Fixture) {
    let mut h = Harness::start(fixture).await;
    let text = std::fs::read_to_string(&h.config).unwrap();
    let doc: Value = serde_json::to_value(toml::from_str::<toml::Value>(&text).unwrap()).unwrap();
    let mut wrong = doc.clone();
    wrong["writers"][0]["digest"] = "0".repeat(64).into();
    let mut missing = doc.clone();
    missing["writers"] = json!([]);
    let mut other = doc.clone();
    other["points"][0]["package"] = "never-approved".into();
    for (name, edit) in [("digest", wrong), ("unlisted", missing), ("other", other)] {
        let path = h.root.path().join(format!("{name}.toml"));
        write_config(&path, &edit);
        assert!(load(&path).await.is_err(), "{name} must be refused");
    }
    assert_eq!(h.simulator.writes(), 0);
    assert!(h.installed.package.manifest.resources == kyubi_core::adapter::ResourceKind::Write);
    h.stop().await;
}
async fn describe(fixture: &dyn Fixture) {
    let root = tempfile::tempdir().unwrap();
    let simulator = fixture.simulate().await;
    let installed = install_native(
        &installation(root.path()),
        &fixture.executable(),
        |p, s, b| fixture.manifest(p, s, b),
    )
    .unwrap();
    let path = root.path().join("gateway.toml");
    let mut doc = document(root.path(), simulator.as_ref(), &installed).await;
    assert!(
        load(&path).await.is_err(),
        "a missing configuration is refused"
    );
    write_config(&path, &doc);
    let config = load(&path).await.unwrap();
    let described = config.describe().unwrap();
    assert_eq!(
        described["writers"][0]["package"],
        installed.package.manifest.id
    );
    assert_eq!(
        described["writers"][0]["declaration"]["namespace"],
        Value::String(installed.package.manifest.protocols[0].clone())
    );
    assert_eq!(load(&path).await.unwrap().describe().unwrap(), described);
    for effect in ["write", "raw", "data", "kill"] {
        assert!(
            !root.path().join(effect).exists(),
            "describe created {effect}"
        );
    }
    assert_eq!(simulator.writes(), 0);
    // A replacement layout is bound into the digest; a broken one is refused with its cause.
    let layout = root.path().join("layout.toml");
    std::fs::write(
        &layout,
        include_str!("gateway-layout.toml").replace("kill_on = \"on\"", "kill_on = \"stop\""),
    )
    .unwrap();
    doc["layout"] = layout.to_string_lossy().into_owned().into();
    write_config(&path, &doc);
    let renamed = load(&path).await.unwrap().describe().unwrap();
    assert_ne!(renamed["policyDigest"], described["policyDigest"]);
    std::fs::write(&layout, "limits = 1\n").unwrap();
    let refused = load(&path).await.err().unwrap().to_string();
    assert!(refused.contains("gateway layout"), "{refused}");
    // Invalid input is refused without echoing it.
    for bytes in [
        b"edge = 'redaction-canary'\nedge = 'redaction-canary'\n".as_slice(),
        b"\xff\xfecanary",
    ] {
        std::fs::write(&path, bytes).unwrap();
        let message = load(&path).await.err().unwrap().to_string();
        assert!(!message.contains("canary"), "{message}");
    }
}
async fn documents(fixture: &dyn Fixture) {
    use kyubi_config::packages::qualification::{install_candidate, native_candidate_with_data};
    let root = tempfile::tempdir().unwrap();
    let plain = install_native(
        &installation(root.path()),
        &fixture.executable(),
        |p, s, b| fixture.manifest(p, s, b),
    )
    .unwrap();
    let compiled = declared(&plain).await;
    let reviewed = |name: &str, text: String| {
        let base = root.path().join(name);
        std::fs::create_dir_all(&base).unwrap();
        let candidate = base.join("candidate");
        native_candidate_with_data(
            &candidate,
            &fixture.executable(),
            |p, s, b| fixture.manifest(p, s, b),
            &[(kyubi_write_process::DECLARATION, &text)],
        )
        .unwrap();
        install_candidate(&base.join("state"), &candidate).unwrap()
    };
    // A site's reviewed declaration is read at run time, through the inventory pin.
    let mut narrowed = compiled.clone();
    narrowed.maximum = compiled.minimum + (compiled.maximum - compiled.minimum) / 2;
    let site = reviewed("site", toml::to_string(&narrowed).unwrap());
    assert_ne!(site.package.digest, plain.package.digest);
    assert_eq!(declared(&site).await, narrowed);
    // A broken replacement is refused; it never falls back to the compiled default.
    let mut inverted = compiled.clone();
    inverted.minimum = compiled.maximum;
    inverted.maximum = compiled.minimum;
    let broken = reviewed("broken", toml::to_string(&inverted).unwrap());
    assert!(resolve(&broken).await.is_err());
}
