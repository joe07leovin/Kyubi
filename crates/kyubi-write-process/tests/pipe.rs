//! The write-v1 and intake-v1 pipes end to end: this file is the host and,
//! started again with `FAKE_PACKAGE` set, the package. Covers a good attempt,
//! a refused open, a far side that hangs, answers rubbish or dies, hostile
//! text, a full gateway queue (backpressure, nothing lost) and results out.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use kyubi_adapter_contract::adapter_write::{
    Declaration, Delivery, DriverOpen, IntakeOpen, IntakeReply,
};
use kyubi_command_contract::command::{CommandId, CommandRequest};
use kyubi_command_contract::write::{
    NativeStatus, NativeWrite, NotSentReason, WriteDriver, WriteOutcome, WriteTimeout,
};
use kyubi_core::BoxFuture;
use kyubi_process::ProcessSpec;
use kyubi_write_process::host::{IntakeEvent, OpenError, PackageDriver, PackageIntake};
use kyubi_write_process::package::{IntakeTransport, ResultPublisher, serve_driver, serve_intake};
use std::collections::BTreeMap;
use std::num::{NonZeroU64, NonZeroUsize};
use std::sync::Arc;
use std::time::{Duration, Instant};

const ADAPTER: &str = "fake";
const MODE: &str = "FAKE_PACKAGE";
const FRAMES: usize = 16 * 1024;

struct Fake(String, String);
impl WriteDriver for Fake {
    fn write<'a>(&'a mut self, command: &'a NativeWrite) -> BoxFuture<'a, WriteOutcome> {
        Box::pin(async move {
            if !self.1.is_empty() {
                let state = std::path::Path::new(&self.1);
                assert!(
                    state.join("fence").is_file(),
                    "driver ran before authority publication"
                );
                assert_eq!(
                    std::fs::read(state.join("fence.initialized")).unwrap(),
                    b"1"
                );
            }
            match (self.0.as_str(), command.value()) {
                (_, 7) => {
                    tokio::time::sleep(Duration::from_secs(3600)).await;
                    WriteOutcome::Uncertain
                }
                (_, 8) => {
                    println!("not a frame");
                    tokio::time::sleep(Duration::from_secs(3600)).await;
                    WriteOutcome::Uncertain
                }
                (_, 9) => std::process::exit(3),
                (_, 10) => WriteOutcome::Rejected(NativeStatus::new(0x8000_0000)),
                _ => WriteOutcome::Accepted(NativeStatus::new(
                    u32::try_from(command.value().unsigned_abs()).unwrap_or(u32::MAX),
                )),
            }
        })
    }
}

struct Transport {
    sent: u32,
    count: u32,
    results: Arc<std::sync::Mutex<Vec<String>>>,
}
struct Publisher(Arc<std::sync::Mutex<Vec<String>>>);
impl ResultPublisher for Publisher {
    fn publish(&self, actor: String, body: String) -> BoxFuture<'static, ()> {
        self.0.lock().unwrap().push(format!("{actor}:{body}"));
        Box::pin(async {})
    }
}
impl IntakeTransport for Transport {
    fn next(&mut self) -> BoxFuture<'_, IntakeReply> {
        Box::pin(async move {
            if self.sent == self.count {
                // Report results seen so far as one delivery, then idle.
                let seen = self.results.lock().unwrap().join("|");
                if !seen.is_empty() {
                    self.results.lock().unwrap().clear();
                    return IntakeReply::Delivery(Delivery {
                        actor: "echo".into(),
                        action: "results".into(),
                        retained: false,
                        payload: seen.into_bytes(),
                    });
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
                return IntakeReply::Down;
            }
            self.sent += 1;
            if self.sent == 2 {
                return IntakeReply::Foreign;
            }
            IntakeReply::Delivery(Delivery {
                actor: "consumer-a".into(),
                action: "request".into(),
                retained: false,
                payload: format!("{{\"n\":{}}}'; DROP TABLE x;--", self.sent).into_bytes(),
            })
        })
    }
    fn publisher(&self) -> Arc<dyn ResultPublisher> {
        Arc::new(Publisher(self.results.clone()))
    }
}

fn package(mode: &str) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let frames = NonZeroUsize::new(FRAMES).unwrap();
    runtime
        .block_on(async {
            if mode == "intake" {
                serve_intake(
                    tokio::io::stdin(),
                    tokio::io::stdout(),
                    frames,
                    |open: IntakeOpen| async move {
                        if open.settings.contains("refuse") {
                            return Err("bad\nsettings".to_owned());
                        }
                        let count = open.settings.trim().parse().unwrap_or(3);
                        Ok(Transport {
                            sent: 0,
                            count,
                            results: Arc::default(),
                        })
                    },
                )
                .await
            } else {
                serve_driver(
                    tokio::io::stdin(),
                    tokio::io::stdout(),
                    ADAPTER,
                    frames,
                    |_, open: DriverOpen| async move {
                        if open.endpoint == "refuse" {
                            return Err("endpoint not allowed".to_owned());
                        }
                        Ok((
                            Fake(open.endpoint.clone(), open.state.clone()),
                            format!("{{\"endpoint\":{:?}}}", open.endpoint),
                        ))
                    },
                )
                .await
            }
        })
        .unwrap();
}

fn spec(mode: &str) -> ProcessSpec {
    ProcessSpec {
        executable: std::env::current_exe().unwrap(),
        arguments: Vec::new(),
        environment: BTreeMap::from([(MODE.into(), mode.into())]),
    }
}

fn declaration(adapter: Option<&str>) -> Declaration {
    Declaration {
        adapter: adapter.map(str::to_owned),
        frame_bytes: NonZeroUsize::new(FRAMES).unwrap(),
        open_ms: NonZeroU64::new(5_000).unwrap(),
        fencing: true,
    }
}

fn open(endpoint: &str) -> DriverOpen {
    let target = kyubi_command_contract::testing::target();
    DriverOpen {
        device: target.device.to_string(),
        address: target.address.to_string(),
        endpoint: endpoint.into(),
        // These transport cases explicitly exercise an unnumbered/stateless driver. A
        // configured but inaccessible persistent folder is tested as a refusal below.
        state: String::new(),
        acknowledge_insecure: true,
        document: None,
        saved: None,
        encoding: None,
        secrets: Default::default(),
    }
}

fn command(id: &str, value: i16, adapter: &str) -> NativeWrite {
    let fixture = kyubi_command_contract::testing::request(id);
    let mut target = fixture.target().clone();
    target.adapter = adapter.into();
    let request = CommandRequest::new(
        CommandId::new(id).unwrap(),
        target,
        i64::from(value),
        fixture.context().clone(),
    )
    .unwrap();
    NativeWrite::from_request(&request, WriteTimeout::from_millis(500).unwrap())
}

async fn driver_cases() {
    // Settings come back for the digest; a good attempt is the package's answer.
    let (mut driver, settings) =
        PackageDriver::open(spec("driver"), declaration(Some(ADAPTER)), open("sim"))
            .await
            .unwrap();
    assert_eq!(settings, r#"{"endpoint":"sim"}"#);
    assert_eq!(
        driver.write(&command("a", 5, ADAPTER)).await,
        WriteOutcome::Accepted(NativeStatus::new(5))
    );
    assert_eq!(
        driver.write(&command("r", 10, ADAPTER)).await,
        WriteOutcome::Rejected(NativeStatus::new(0x8000_0000))
    );
    // A foreign target never reaches the package.
    assert_eq!(
        driver.write(&command("b", 5, "other")).await,
        WriteOutcome::NotSent(NotSentReason::UnsupportedTarget)
    );

    // A hanging far side: the gateway's own deadline abandons the attempt; the
    // next command gets a fresh process and the old one can never act.
    let started = Instant::now();
    assert!(
        tokio::time::timeout(
            Duration::from_millis(300),
            driver.write(&command("h", 7, ADAPTER))
        )
        .await
        .is_err()
    );
    assert!(started.elapsed() < Duration::from_secs(2));
    assert_eq!(
        driver.write(&command("c", 6, ADAPTER)).await,
        WriteOutcome::Accepted(NativeStatus::new(6))
    );

    // Rubbish and a dying package after sending are uncertain, then recover.
    assert_eq!(
        driver.write(&command("g", 8, ADAPTER)).await,
        WriteOutcome::Uncertain
    );
    assert_eq!(
        driver.write(&command("d", 9, ADAPTER)).await,
        WriteOutcome::Uncertain
    );
    assert_eq!(
        driver.write(&command("e", 4, ADAPTER)).await,
        WriteOutcome::Accepted(NativeStatus::new(4))
    );

    // Under load: many attempts in a row, each answered exactly once.
    for n in 0..200_i16 {
        assert_eq!(
            driver
                .write(&command(&format!("l{n}"), n % 7, ADAPTER))
                .await,
            WriteOutcome::Accepted(NativeStatus::new(u32::from((n % 7).unsigned_abs())))
        );
    }

    // A refused open is shown, plain, and the driver does not start.
    let refused = PackageDriver::open(spec("driver"), declaration(Some(ADAPTER)), open("refuse"))
        .await
        .unwrap_err();
    assert_eq!(refused, OpenError::Refused("endpoint not allowed".into()));
    // Hostile text in the address stays data inside its frame: the package
    // opens it as one opaque address, nothing extra is written, and a command
    // for any other address is refused before it reaches the package.
    let mut hostile = open("sim");
    hostile.address = "x\n{\"write\":{\"id\":\"z\",\"value\":1,\"timeout_ms\":1}}".into();
    let (mut injected, _) =
        PackageDriver::open(spec("driver"), declaration(Some(ADAPTER)), hostile)
            .await
            .unwrap();
    assert_eq!(
        injected.write(&command("i", 5, ADAPTER)).await,
        WriteOutcome::NotSent(NotSentReason::UnsupportedTarget)
    );
    // An intake declaration is not a driver.
    assert!(
        PackageDriver::open(spec("driver"), declaration(None), open("sim"))
            .await
            .is_err()
    );
    // A package that is not there.
    let mut missing = spec("driver");
    missing.executable = "/nonexistent/package".into();
    assert!(matches!(
        PackageDriver::open(missing, declaration(Some(ADAPTER)), open("sim")).await,
        Err(OpenError::Start(_))
    ));
}

/// Local monotonic admission survives restart; this does not establish distributed ownership.
async fn fencing_cases() {
    let state = std::env::temp_dir().join(format!("kyubi-fence-{}", std::process::id()));
    std::fs::create_dir_all(&state).unwrap();
    let mut kept = open("sim");
    kept.state = state.display().to_string();
    let (mut new_primary, _) =
        PackageDriver::open(spec("driver"), declaration(Some(ADAPTER)), kept.clone())
            .await
            .unwrap();
    new_primary.set_fence(2);
    assert_eq!(
        new_primary.write(&command("f1", 5, ADAPTER)).await,
        WriteOutcome::Accepted(NativeStatus::new(5))
    );
    // The old primary, still alive, with its lower number: refused, also after a restart.
    for _ in 0..2 {
        let (mut old_primary, _) =
            PackageDriver::open(spec("driver"), declaration(Some(ADAPTER)), kept.clone())
                .await
                .unwrap();
        old_primary.set_fence(1);
        assert_eq!(
            old_primary.write(&command("f2", 5, ADAPTER)).await,
            WriteOutcome::NotSent(NotSentReason::Fenced)
        );
    }
    assert_eq!(std::fs::read_to_string(state.join("fence")).unwrap(), "2");
    // An unpublished temporary from an interrupted save cannot replace durable authority.
    let interrupted = state.join(".fence.interrupted.tmp");
    std::fs::write(&interrupted, b"unfinished").unwrap();
    let (mut restarted, _) =
        PackageDriver::open(spec("driver"), declaration(Some(ADAPTER)), kept.clone())
            .await
            .unwrap();
    restarted.set_fence(1);
    assert_eq!(
        restarted.write(&command("interrupted", 5, ADAPTER)).await,
        WriteOutcome::NotSent(NotSentReason::Fenced)
    );
    assert_eq!(std::fs::read(&interrupted).unwrap(), b"unfinished");
    // Every invalid prior authority refuses opening, before any driver attempt, and remains
    // byte-identical for diagnosis. Empty/truncated publication is not a new installation.
    for damaged in [
        b"damaged".as_slice(),
        b"",
        b"18446744073709551616",
        b"00000000000000000000000",
        b"\xff",
    ] {
        std::fs::write(state.join("fence"), damaged).unwrap();
        assert!(matches!(
            PackageDriver::open(spec("driver"), declaration(Some(ADAPTER)), kept.clone()).await,
            Err(OpenError::Refused(_))
        ));
        assert_eq!(std::fs::read(state.join("fence")).unwrap(), damaged);
    }
    std::fs::write(state.join("fence"), b"2").unwrap();
    let blocked = state.join("blocked");
    std::fs::write(&blocked, b"not a directory").unwrap();
    let mut missing = kept.clone();
    missing.state = blocked.join("state").display().to_string();
    assert!(matches!(
        PackageDriver::open(spec("driver"), declaration(Some(ADAPTER)), missing).await,
        Err(OpenError::Refused(_))
    ));
    assert_eq!(std::fs::read(&blocked).unwrap(), b"not a directory");
    // The native Windows sharing denial exercises a real unreadable authority file.
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        let denied = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(state.join("fence"))
            .unwrap();
        assert!(matches!(
            PackageDriver::open(spec("driver"), declaration(Some(ADAPTER)), kept.clone()).await,
            Err(OpenError::Refused(_))
        ));
        drop(denied);
        assert_eq!(std::fs::read(state.join("fence")).unwrap(), b"2");
    }
    // The configured state may be empty on first installation; zero must be durably published
    // before even an unnumbered write is accepted.
    let fresh = state.join("fresh");
    assert!(!fresh.exists());
    let mut initial = kept.clone();
    initial.state = fresh.display().to_string();
    let (mut initial, _) = PackageDriver::open(spec("driver"), declaration(Some(ADAPTER)), initial)
        .await
        .unwrap();
    assert!(!fresh.exists(), "read-only open created state");
    assert_eq!(
        initial.write(&command("new", 5, ADAPTER)).await,
        WriteOutcome::Accepted(NativeStatus::new(5))
    );
    assert_eq!(std::fs::read(fresh.join("fence")).unwrap(), b"0");
    // Losing a previously initialized canonical record is not another first installation.
    std::fs::remove_file(fresh.join("fence")).unwrap();
    let mut missing_authority = kept.clone();
    missing_authority.state = fresh.display().to_string();
    assert!(matches!(
        PackageDriver::open(
            spec("driver"),
            declaration(Some(ADAPTER)),
            missing_authority
        )
        .await,
        Err(OpenError::Refused(_))
    ));
    assert!(!fresh.join("fence").exists());
    assert_eq!(
        std::fs::read(fresh.join("fence.initialized")).unwrap(),
        b"1"
    );
    // A package that does not keep the rule: nothing is sent once the box holds a number.
    let mut old_package = declaration(Some(ADAPTER));
    old_package.fencing = false;
    let (mut unfenced, _) = PackageDriver::open(spec("driver"), old_package, open("sim"))
        .await
        .unwrap();
    assert_eq!(
        unfenced.write(&command("f3", 5, ADAPTER)).await,
        WriteOutcome::Accepted(NativeStatus::new(5))
    );
    unfenced.set_fence(3);
    assert_eq!(
        unfenced.write(&command("f4", 5, ADAPTER)).await,
        WriteOutcome::NotSent(NotSentReason::Fenced)
    );
    // A number the package cannot keep (no state folder) refuses rather than writes.
    let (mut homeless, _) =
        PackageDriver::open(spec("driver"), declaration(Some(ADAPTER)), open("sim"))
            .await
            .unwrap();
    homeless.set_fence(4);
    assert_eq!(
        homeless.write(&command("f5", 5, ADAPTER)).await,
        WriteOutcome::NotSent(NotSentReason::Fenced)
    );
    std::fs::remove_dir_all(&state).unwrap();
}

fn intake_open(settings: &str) -> IntakeOpen {
    IntakeOpen {
        edge: "edge".into(),
        client: "edge-gateway".into(),
        username: "gateway".into(),
        password: "secret".into(),
        settings: settings.into(),
    }
}

async fn intake_cases() {
    // A queue of one and a slow gateway: every delivery arrives, in order.
    let mut intake = PackageIntake::open(
        spec("intake"),
        declaration(None),
        intake_open("50"),
        NonZeroUsize::MIN,
    )
    .await
    .unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    let mut numbers = Vec::new();
    let mut foreign = 0;
    while numbers.len() < 49 {
        match tokio::time::timeout(Duration::from_secs(5), intake.next())
            .await
            .unwrap()
            .unwrap()
        {
            IntakeEvent::Delivery(delivery) => {
                assert_eq!(delivery.actor, "consumer-a");
                let text = String::from_utf8(delivery.payload).unwrap();
                assert!(
                    text.ends_with("'; DROP TABLE x;--"),
                    "hostile text stays payload data"
                );
                numbers.push(text);
            }
            IntakeEvent::Foreign => foreign += 1,
            IntakeEvent::Down => {}
        }
    }
    assert_eq!(foreign, 1);
    assert_eq!(numbers.first().unwrap(), "{\"n\":1}'; DROP TABLE x;--");
    // Results go out through the package.
    intake
        .sender()
        .send("consumer-a", "{\"id\":\"x\"}".into())
        .await
        .unwrap();
    let echoed = loop {
        match tokio::time::timeout(Duration::from_secs(5), intake.next())
            .await
            .unwrap()
            .unwrap()
        {
            IntakeEvent::Delivery(delivery) if delivery.actor == "echo" => {
                break String::from_utf8(delivery.payload).unwrap();
            }
            _ => {}
        }
    };
    assert_eq!(echoed, "consumer-a:{\"id\":\"x\"}");
    // A refusal is shown on one line.
    let refused = PackageIntake::open(
        spec("intake"),
        declaration(None),
        intake_open("refuse"),
        NonZeroUsize::MIN,
    )
    .await
    .unwrap_err();
    assert_eq!(refused, OpenError::Refused("bad settings".into()));
    // A driver is not an intake.
    assert!(
        PackageIntake::open(
            spec("intake"),
            declaration(Some(ADAPTER)),
            intake_open("1"),
            NonZeroUsize::MIN
        )
        .await
        .is_err()
    );
}

fn main() {
    if let Ok(mode) = std::env::var(MODE) {
        package(&mode);
        return;
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        driver_cases().await;
        fencing_cases().await;
        intake_cases().await;
    });
    println!("write-v1 and intake-v1 pipes (and fencing): all cases pass");
}

#[test]
fn the_package_side_target_holds_the_points_encoding() {
    use kyubi_core::PayloadEncoding;
    let mut frame = open("127.0.0.1:1");
    assert_eq!(
        kyubi_write_process::package::target("fixture", &frame)
            .unwrap()
            .encoding,
        PayloadEncoding::I16Be
    );
    frame.encoding = Some("f32be".into());
    assert_eq!(
        kyubi_write_process::package::target("fixture", &frame)
            .unwrap()
            .encoding,
        PayloadEncoding::F32Be
    );
    frame.encoding = Some("utf9".into());
    assert!(kyubi_write_process::package::target("fixture", &frame).is_err());
}
