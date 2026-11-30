//! The write-v2 and intake-v2 pipes end to end: this file is the host and,
//! started again with `FAKE_PACKAGE` set, the package. Covers a good attempt,
//! a refused open, a far side that hangs, answers rubbish or dies, hostile
//! text, a full gateway queue (backpressure, nothing lost) and results out.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use kyubi_adapter_contract::adapter_write::{
    Declaration, Delivery, DriverOpen, IntakeOpen, IntakeReply,
};
use kyubi_command_contract::command::{CommandId, CommandRequest};
use kyubi_command_contract::write::{
    FencePair, Fencing, Keeps, NativeStatus, NativeWrite, NotSentReason, WriteDriver, WriteOutcome,
    WriteTimeout,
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

/// The fake package: its endpoint, and whether it declares the point unfenced (a file
/// `unfenced` in its state folder says so when it opens).
struct Fake(String, bool);
impl WriteDriver for Fake {
    fn write<'a>(&'a mut self, command: &'a NativeWrite) -> BoxFuture<'a, WriteOutcome> {
        Box::pin(async move {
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
    fn fencing(&self) -> Fencing {
        if self.1 {
            return Fencing::Unfenced {
                reason: "declared so".into(),
            };
        }
        Fencing::Fenced {
            form: "fake-block".into(),
            keeps: Keeps::Reseed,
        }
    }
    fn reseed(&mut self, _: FencePair, _: WriteTimeout) -> BoxFuture<'_, WriteOutcome> {
        Box::pin(async { WriteOutcome::Accepted(NativeStatus::new(0)) })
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
                        assertion: None,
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
                assertion: None,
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
                            Fake(
                                open.endpoint.clone(),
                                std::path::Path::new(&open.state).join("unfenced").exists(),
                            ),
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
        checked: Vec::new(),
    }
}

fn declaration(adapter: Option<&str>) -> Declaration {
    Declaration {
        adapter: adapter.map(str::to_owned),
        frame_bytes: NonZeroUsize::new(FRAMES).unwrap(),
        open_ms: NonZeroU64::new(5_000).unwrap(),
    }
}

/// A fresh state folder: the package keeps its fence there.
fn folder() -> std::path::PathBuf {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let folder = std::env::temp_dir().join(format!("kyubi-pipe-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

/// The next sequence of this box: every request takes the next one.
fn next() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

fn open(endpoint: &str) -> DriverOpen {
    let target = kyubi_command_contract::testing::target();
    DriverOpen {
        device: target.device.to_string(),
        address: target.address.to_string(),
        endpoint: endpoint.into(),
        state: folder().display().to_string(),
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
    NativeWrite::from_request(&request, WriteTimeout::from_millis(500).unwrap()).with_fence(
        FencePair {
            generation: 0,
            sequence: next(),
        },
    )
}

fn at(command: NativeWrite, generation: u64, sequence: u64) -> NativeWrite {
    command.with_fence(FencePair {
        generation,
        sequence,
    })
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

    // Commissioning's stale write goes past the package's own fence only below the last pair it
    // sent (so it can never be a pair a real request still gets), and is never kept.
    assert_eq!(
        driver
            .stale(&at(command("s-above", 3, ADAPTER), 0, 1_000_000))
            .await,
        WriteOutcome::NotSent(NotSentReason::UnsupportedTarget),
        "a pair above the last one sent is no stale write"
    );
    assert_eq!(
        driver
            .stale(&at(command("s-below", 3, ADAPTER), 0, 1))
            .await,
        WriteOutcome::Accepted(NativeStatus::new(3)),
        "a stale pair reaches the far side"
    );
    assert_eq!(
        driver.write(&command("after-stale", 2, ADAPTER)).await,
        WriteOutcome::Accepted(NativeStatus::new(2)),
        "the package's own fence is as it was"
    );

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

/// The package's own pair gate (docs/designs/write-ownership.md): kept in its state folder, it
/// never sends a pair below one it sent or one pair for two requests, answers a repeat of the
/// last request as before without sending it again, and keeps all of it across restarts. The
/// declared fence form reaches the host, and a re-seed is admitted only above the last pair.
async fn fencing_cases() {
    let state = folder();
    let mut kept = open("sim");
    kept.state = state.display().to_string();
    let (mut new_primary, _) =
        PackageDriver::open(spec("driver"), declaration(Some(ADAPTER)), kept.clone())
            .await
            .unwrap();
    assert_eq!(
        new_primary.fencing(),
        Fencing::Fenced {
            form: "fake-block".into(),
            keeps: Keeps::Reseed
        },
        "the declaration crosses the pipe"
    );
    assert_eq!(
        new_primary
            .write(&at(command("f1", 5, ADAPTER), 2, 1))
            .await,
        WriteOutcome::Accepted(NativeStatus::new(5))
    );
    // A repeat of the same request: the kept answer, nothing sent (value 9 would kill it).
    assert_eq!(
        new_primary
            .write(&at(command("f1", 9, ADAPTER), 2, 1))
            .await,
        WriteOutcome::Accepted(NativeStatus::new(5))
    );
    // One pair, another request: refused.
    assert_eq!(
        new_primary
            .write(&at(command("f1b", 5, ADAPTER), 2, 1))
            .await,
        WriteOutcome::NotSent(NotSentReason::Fenced)
    );
    // The old primary, still alive, with its lower generation: refused, also after a restart.
    for _ in 0..2 {
        let (mut old_primary, _) =
            PackageDriver::open(spec("driver"), declaration(Some(ADAPTER)), kept.clone())
                .await
                .unwrap();
        assert_eq!(
            old_primary
                .write(&at(command("f2", 5, ADAPTER), 1, 900))
                .await,
            WriteOutcome::NotSent(NotSentReason::Fenced)
        );
    }
    // A re-seed: only above the last pair.
    let budget = WriteTimeout::from_millis(500).unwrap();
    let pair = |generation, sequence| FencePair {
        generation,
        sequence,
    };
    assert_eq!(
        new_primary.reseed(pair(2, 1), budget).await,
        WriteOutcome::NotSent(NotSentReason::Fenced)
    );
    assert_eq!(
        new_primary.reseed(pair(2, 2), budget).await,
        WriteOutcome::Accepted(NativeStatus::new(0))
    );
    // A pair the package cannot keep (its state folder is gone) refuses rather than writes.
    let gone = folder();
    let mut homeless = open("sim");
    homeless.state = gone.display().to_string();
    let (mut homeless, _) =
        PackageDriver::open(spec("driver"), declaration(Some(ADAPTER)), homeless)
            .await
            .unwrap();
    std::fs::remove_dir_all(&gone).unwrap();
    assert_eq!(
        homeless.write(&at(command("f5", 5, ADAPTER), 4, 1)).await,
        WriteOutcome::NotSent(NotSentReason::Fenced)
    );
    // Audit N01: kept authority that cannot be read is never taken as none. A damaged fence
    // refuses the driver and is left as found; so does one that cannot be read at all.
    let fence = state.join("fence");
    std::fs::write(&fence, "damaged").unwrap();
    let refused = PackageDriver::open(spec("driver"), declaration(Some(ADAPTER)), kept.clone())
        .await
        .unwrap_err();
    assert!(
        matches!(&refused, OpenError::Refused(reason) if reason.contains("damaged")),
        "{refused:?}"
    );
    assert_eq!(std::fs::read_to_string(&fence).unwrap(), "damaged");
    std::fs::remove_file(&fence).unwrap();
    std::fs::create_dir(&fence).unwrap();
    let refused = PackageDriver::open(spec("driver"), declaration(Some(ADAPTER)), kept.clone())
        .await
        .unwrap_err();
    assert!(
        matches!(&refused, OpenError::Refused(reason) if reason.contains("cannot be read")),
        "{refused:?}"
    );
    std::fs::remove_dir(&fence).unwrap();
    // A new installation (a state folder with nothing kept yet) starts from none.
    let fresh = folder();
    let mut new_box = open("sim");
    new_box.state = fresh.display().to_string();
    let (mut first, _) = PackageDriver::open(spec("driver"), declaration(Some(ADAPTER)), new_box)
        .await
        .unwrap();
    assert_eq!(
        first.write(&at(command("f7", 5, ADAPTER), 1, 1)).await,
        WriteOutcome::Accepted(NativeStatus::new(5))
    );
    assert!(fresh.join("fence").exists());
    // A package that, started again, declares the point otherwise than when it was opened is
    // refused: the policy was approved against the first declaration.
    std::fs::write(fresh.join("unfenced"), "").unwrap();
    assert_eq!(
        first.write(&at(command("f8", 9, ADAPTER), 1, 2)).await,
        WriteOutcome::Uncertain,
        "the package dies mid-write"
    );
    assert_eq!(
        first.write(&at(command("f9", 5, ADAPTER), 1, 3)).await,
        WriteOutcome::NotSent(NotSentReason::UnsupportedTarget)
    );
    std::fs::remove_dir_all(&state).unwrap();
    std::fs::remove_dir_all(&fresh).unwrap();
}

/// A package file swapped while the driver runs: the restart after the package dies checks the
/// reviewed bytes again and refuses to start; nothing is sent until the reviewed bytes are back.
async fn restart_cases() {
    let folder = std::env::temp_dir().join(format!("kyubi-restart-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let data = folder.join("package-data");
    std::fs::write(&data, b"reviewed package data").unwrap();
    let mut checked = spec("driver");
    // The program (this test binary) and a package file, as a package's pins are.
    let program = std::env::current_exe().unwrap();
    let size = usize::try_from(std::fs::metadata(&program).unwrap().len()).unwrap();
    checked.checked = vec![
        kyubi_fs::PinnedFile::reviewed(
            program,
            NonZeroUsize::new(size).unwrap(),
            NonZeroUsize::new(FRAMES).unwrap(),
        )
        .unwrap(),
        kyubi_fs::PinnedFile::reviewed(
            data.clone(),
            NonZeroUsize::new(64).unwrap(),
            NonZeroUsize::new(FRAMES).unwrap(),
        )
        .unwrap(),
    ];
    let (mut driver, _) =
        PackageDriver::open(checked.clone(), declaration(Some(ADAPTER)), open("sim"))
            .await
            .unwrap();
    assert_eq!(
        driver.write(&command("s1", 5, ADAPTER)).await,
        WriteOutcome::Accepted(NativeStatus::new(5))
    );
    swap(&data, b"swapped package data!");
    // The running package is not stopped by the swap; once it dies, it is not started again.
    assert_eq!(
        driver.write(&command("s2", 9, ADAPTER)).await,
        WriteOutcome::Uncertain
    );
    assert_eq!(
        driver.write(&command("s3", 4, ADAPTER)).await,
        WriteOutcome::NotSent(NotSentReason::NotConnected)
    );
    assert!(matches!(
        PackageDriver::open(checked, declaration(Some(ADAPTER)), open("sim")).await,
        Err(OpenError::Start(reason)) if reason.contains("changed since review")
    ));
    // Each restart checks again: with the reviewed bytes back it starts.
    swap(&data, b"reviewed package data");
    assert_eq!(
        driver.write(&command("s4", 4, ADAPTER)).await,
        WriteOutcome::Accepted(NativeStatus::new(4))
    );
    std::fs::remove_dir_all(&folder).unwrap();
}

/// Put bytes at path by rename, as a package file is replaced (on Windows a checked file
/// refuses a writer into it).
fn swap(path: &std::path::Path, bytes: &[u8]) {
    let beside = path.with_extension("swap");
    std::fs::write(&beside, bytes).unwrap();
    std::fs::rename(&beside, path).unwrap();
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
        restart_cases().await;
        intake_cases().await;
    });
    println!("write-v2 and intake-v2 pipes (and fencing): all cases pass");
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
