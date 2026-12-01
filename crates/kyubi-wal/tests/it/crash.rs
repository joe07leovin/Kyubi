//! Real-process crash tests (ADR 0003): a child process writes, the parent
//! kills it with SIGKILL, then reopens the directory and verifies it.
//!
//! The child is this test binary run again with `KYUBI_CRASH_DIR` set (see
//! [`crash_child`]). It prints `ACK <id> <hash>` after every append that
//! returned, so the parent knows exactly what was acknowledged. Hang faults
//! stop it at a chosen point (mid-batch, mid-rollover) and make it print
//! `HANG`; the parent then kills it there.

// Test-only file: fixtures are valid by construction.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use kyubi_core::testing::{RecordingAlarms, sample_log, sample_records};
use kyubi_core::{Envelope, Hash32, Limit, LogReplay, LogStore, verify};
use kyubi_wal::testing::{Fault, FaultyStorage};
use kyubi_wal::{
    LogMode, OpenReport, Sealing, WalConfig, WalConfigBuilder, WalWriter, framed_len, open,
};

const DIR: &str = "KYUBI_CRASH_DIR";
const FAULT: &str = "KYUBI_CRASH_FAULT";
const ARM_AFTER: &str = "KYUBI_CRASH_ARM_AFTER";

/// Held while spawning a child and while the parent holds a WAL lock.
///
/// The lock is an `flock` on an open file description. A child forked while
/// the parent holds it shares that description until it execs, so a
/// concurrent spawn could keep the lock alive and make the parent's next
/// open fail with `Locked`.
static FORK_GUARD: Mutex<()> = Mutex::new(());

fn fork_guard() -> MutexGuard<'static, ()> {
    FORK_GUARD
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Room for a header and two 3-record batches per segment.
fn builder(dir: &Path, storage: FaultyStorage) -> WalConfigBuilder {
    let batch: usize = sample_records(1..4).iter().map(framed_len).sum();
    WalConfig::builder(
        dir,
        sample_log(),
        LogMode::Sealing,
        Arc::new(RecordingAlarms::new()),
    )
    .plaintext("test fixture")
    .storage(Arc::new(storage))
    .max_batch_bytes(batch + 64)
    .max_segment_bytes((81 + 2 * batch + 64) as u64)
    .acked_every_batches(2)
}

fn storage() -> FaultyStorage {
    let s = FaultyStorage::new();
    s.set_filesystem("ext4");
    s
}

/// The child: appends 3-record batches forever, each continuing from the
/// head, printing `ACK` after each. Does nothing in a normal test run.
#[test]
#[ignore = "child entrypoint; exercised by the parent crash tests"]
fn crash_child() {
    let dir = std::env::var_os(DIR)
        .unwrap_or_else(|| panic!("child entrypoint requires its parent fixture environment"));
    let fault = std::env::var(FAULT).unwrap_or_default();
    let arm_after: u64 = std::env::var(ARM_AFTER)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(u64::MAX);
    let faults = storage();
    let mut b = builder(Path::new(&dir), faults.clone());
    if fault == "dirsync" {
        // Keep ACKED's own directory syncs out of the way.
        b = b.acked_every_batches(u32::MAX);
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let mut w = WalWriter::<Sealing>::open(b.build().unwrap())
            .await
            .unwrap();
        for batch in 1.. {
            let next = w.head().map_or(1, |h| h.id().get() + 1);
            let envelopes = w.append(sample_records(next..next + 3)).await.unwrap();
            let last = envelopes.last().unwrap();
            println!("ACK {} {}", last.id(), last.hash());
            if batch == arm_after {
                faults.inject(match fault.as_str() {
                    "partial-small" => Fault::HangAfterPartialWrite { written: 20 },
                    "partial-one-frame" => Fault::HangAfterPartialWrite {
                        written: framed_len(&sample_records(1..2)[0]) + 10,
                    },
                    "rename" => Fault::HangBeforeRename {
                        from_suffix: ".seg.tmp",
                    },
                    "dirsync" => Fault::HangBeforeDirSync,
                    other => panic!("unknown fault {other:?}"),
                });
            }
        }
    });
}

enum Line {
    Ack(u64, Hash32),
    Hang,
}

fn spawn(dir: &Path, fault: &str, arm_after: u64) -> (Child, Receiver<Line>) {
    let guard = fork_guard();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            &*own_test!("crash_child"),
            "--nocapture",
            "--test-threads=1",
        ])
        .env(DIR, dir)
        .env(FAULT, fault)
        .env(ARM_AFTER, arm_after.to_string())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    drop(guard);
    let stdout = child.stdout.take().unwrap();
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { return };
            let mut parts = line.split(' ');
            let parsed = match parts.next() {
                Some("ACK") => {
                    let id = parts.next().unwrap().parse().unwrap();
                    let hash = parts.next().unwrap().parse().unwrap();
                    Line::Ack(id, hash)
                }
                Some("HANG") => Line::Hang,
                _ => continue,
            };
            if tx.send(parsed).is_err() {
                return;
            }
        }
    });
    (child, rx)
}

/// Waits until `done` says so (or 60 s), then kills the child with SIGKILL.
/// Returns the last acknowledged id and hash, including lines flushed
/// before the kill.
fn kill_when(
    mut child: Child,
    rx: Receiver<Line>,
    mut done: impl FnMut(&Line, usize) -> bool,
) -> Option<(u64, Hash32)> {
    let mut last = None;
    let mut acks = 0;
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let line = match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(line) => line,
            Err(RecvTimeoutError::Timeout) => {
                let _ = child.kill();
                panic!("the child did not reach the kill point in 60 s");
            }
            Err(RecvTimeoutError::Disconnected) => panic!("the child exited on its own"),
        };
        if let Line::Ack(id, hash) = line {
            last = Some((id, hash));
            acks += 1;
        }
        if done(&line, acks) {
            break;
        }
    }
    child.kill().unwrap(); // SIGKILL on Unix
    child.wait().unwrap();
    // Acknowledgements printed before the kill still count.
    for line in rx.iter() {
        if let Line::Ack(id, hash) = line {
            last = Some((id, hash));
        }
    }
    last
}

/// Reopens the directory and checks it: everything acknowledged is there
/// with the acknowledged hash, the chain verifies, every record is the one
/// the child wrote for its id, and the log accepts new appends.
fn verify_after_crash(dir: &Path, acked: Option<(u64, Hash32)>) -> (OpenReport, u64) {
    let _guard = fork_guard();
    let config = builder(dir, storage()).build().unwrap();
    let report = open(config.clone()).unwrap().report().clone();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let mut w = WalWriter::<Sealing>::open(config).await.unwrap();
        let head = w.head().map_or(0, |h| h.id().get());
        let reader = w.reader();
        let mut all: Vec<Envelope> = Vec::new();
        loop {
            let rows = reader
                .rows_since_blocking(all.last().map(Envelope::id), Limit::new(1000).unwrap())
                .unwrap();
            if rows.is_empty() {
                break;
            }
            all.extend(rows);
        }
        assert_eq!(all.len() as u64, head);
        assert_eq!(verify(&sample_log(), &all).unwrap(), w.head());
        for envelope in &all {
            let id = envelope.id().get();
            assert_eq!(
                envelope.record(),
                &sample_records(id..id + 1)[0],
                "record {id} is not what the child wrote"
            );
        }
        if let Some((id, hash)) = acked {
            assert!(head >= id, "acknowledged {id} lost; head is {head}");
            assert_eq!(
                all[id as usize - 1].hash(),
                &hash,
                "acknowledged {id} changed"
            );
        }
        let next = head + 1;
        w.append(sample_records(next..next + 3)).await.unwrap();
        (report, head)
    })
}

fn tempdir() -> tempfile::TempDir {
    tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap()
}

fn segments(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.contains(".seg"))
        .collect();
    names.sort();
    names
}

fn ack_id(acked: Option<(u64, Hash32)>) -> u64 {
    acked.map_or(0, |(id, _)| id)
}

#[test]
fn killed_mid_batch_loses_only_the_unacknowledged_batch() {
    let dir = tempdir();
    let (child, rx) = spawn(dir.path(), "partial-small", 3);
    let acked = kill_when(child, rx, |line, _| matches!(line, Line::Hang));
    assert_eq!(ack_id(acked), 9);
    let (report, head) = verify_after_crash(dir.path(), acked);
    assert_eq!(head, 9, "nothing of the torn batch is kept");
    let q = report.quarantined.expect("the torn bytes are quarantined");
    assert_eq!(q.bytes, 20);
}

#[test]
fn killed_mid_batch_after_a_whole_frame_keeps_it_at_least_once() {
    let dir = tempdir();
    let (child, rx) = spawn(dir.path(), "partial-one-frame", 3);
    let acked = kill_when(child, rx, |line, _| matches!(line, Line::Hang));
    assert_eq!(ack_id(acked), 9);
    let (report, head) = verify_after_crash(dir.path(), acked);
    assert_eq!(head, 10, "the whole first frame of the torn batch is kept");
    // The child wrote frame 1's length plus 10 bytes; frame 10 is whole.
    let written = framed_len(&sample_records(1..2)[0]) + 10;
    let kept = framed_len(&sample_records(10..11)[0]);
    let torn = report.quarantined.expect("the rest is quarantined").bytes;
    assert_eq!(torn, (written - kept) as u64);
}

#[test]
fn killed_mid_rollover_before_the_rename() {
    let dir = tempdir();
    // A segment holds two batches: the third append rolls over.
    let (child, rx) = spawn(dir.path(), "rename", 2);
    let acked = kill_when(child, rx, |line, _| matches!(line, Line::Hang));
    assert_eq!(ack_id(acked), 6);
    assert_eq!(
        segments(dir.path()),
        ["00000000000000000001.seg", "00000000000000000007.seg.tmp"],
        "killed with the new segment still under its temporary name"
    );
    let (report, head) = verify_after_crash(dir.path(), acked);
    assert_eq!(head, 6);
    assert_eq!(report.temp_files_removed, 1);
    assert_eq!(
        segments(dir.path()),
        ["00000000000000000001.seg", "00000000000000000007.seg"],
        "the next append creates the segment properly"
    );
}

#[test]
fn killed_mid_rollover_before_the_directory_sync() {
    let dir = tempdir();
    let (child, rx) = spawn(dir.path(), "dirsync", 2);
    let acked = kill_when(child, rx, |line, _| matches!(line, Line::Hang));
    assert_eq!(ack_id(acked), 6);
    assert_eq!(
        segments(dir.path()),
        ["00000000000000000001.seg", "00000000000000000007.seg"],
        "renamed, holding only its header"
    );
    let (report, head) = verify_after_crash(dir.path(), acked);
    assert_eq!(head, 6);
    assert_eq!(
        report.segments, 2,
        "the empty segment is accepted and reused"
    );
    assert_eq!(segments(dir.path()).len(), 2);
}

#[test]
fn killed_at_random_moments_never_loses_an_acknowledged_batch() {
    let dir = tempdir();
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos() as u64;
    let mut state = seed | 1;
    let mut random = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let mut total_acked = None;
    for round in 0..8 {
        let delay = Duration::from_micros(random() % 20_000);
        let want = 2 + (random() % 4) as usize;
        let (child, rx) = spawn(dir.path(), "", u64::MAX);
        let acked = kill_when(child, rx, |_, acks| {
            if acks >= want {
                std::thread::sleep(delay);
                true
            } else {
                false
            }
        });
        let acked = acked.or(total_acked);
        let (_, head) = verify_after_crash(dir.path(), acked);
        assert!(
            head >= ack_id(acked),
            "seed {seed}, round {round}: head {head} below acknowledged {}",
            ack_id(acked)
        );
        total_acked = acked;
    }
    assert!(
        segments(dir.path()).len() > 3,
        "rollovers happened across kills"
    );
}
