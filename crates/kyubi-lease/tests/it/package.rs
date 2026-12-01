//! A witness package that is slow, killed mid-renew, says too much, answers another request,
//! opens another place, goes back a generation or is not the pinned one (audit N02): every call
//! ends within its bound, the box's holder stops writing when its lease runs out, and nothing
//! waits on the package. The package is a small Rust program (tests/witness_fixture.rs), the
//! same on every system.
#![allow(clippy::unwrap_used)]

use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use kyubi_lease::package::{PackageSettings, PackageWitness};
use kyubi_lease::{Holder, Renewal, Timing};
use kyubi_lease_contract::{Witness, WitnessError};

// Every iteration must pass on its first attempt with a fresh fixture.
const RUNS: usize = 20;
const CALL: Duration = Duration::from_millis(500);

/// The fixture package and its SHA-256, built once for this test binary.
fn fixture() -> &'static (PathBuf, String) {
    static BUILT: OnceLock<(PathBuf, String)> = OnceLock::new();
    BUILT.get_or_init(|| {
        let path = kyubi_lease::testing::test_program("kyubi-lease", "witness_fixture");
        use sha2::Digest as _;
        let digest = sha2::Sha256::digest(std::fs::read(&path).unwrap())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        (path, digest)
    })
}

/// The fixture package answering as `mode` says.
fn witness(mode: &str) -> PackageWitness {
    let (path, digest) = fixture();
    pinned(mode, path.clone(), digest.clone())
}

fn pinned(mode: &str, executable: PathBuf, sha256: String) -> PackageWitness {
    PackageWitness::new(PackageSettings {
        executable,
        sha256,
        place: "witness.example:8883".into(),
        holder: "box-a".into(),
        settings: serde_json::json!({ "mode": mode }),
        secret: "example-secret".into(),
        call: CALL,
        frame_bytes: NonZeroUsize::new(4096).unwrap(),
    })
    .unwrap()
}

fn timing() -> Timing {
    Timing::new(
        Duration::from_millis(3_000),
        Duration::from_millis(800),
        Duration::from_millis(100),
        Duration::from_millis(200),
    )
    .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn an_honest_package_answers_and_a_dishonest_one_is_never_believed() {
    for _ in 0..RUNS {
        check_answers().await;
    }
}

async fn check_answers() {
    assert!(
        matches!(witness("honest").ready_for_test().await.unwrap().acquire("box-a", Duration::from_secs(9), 0).await.unwrap(), kyubi_lease_contract::Answer::Granted(l) if l.generation == 1)
    );
    // Not the pinned executable: refused before it starts.
    let unpinned = pinned("honest", fixture().0.clone(), "0".repeat(64));
    assert!(
        matches!(unpinned.ready_for_test().await, Err(WitnessError::Refused(w)) if w.contains("not the pinned one"))
    );
    // Another place than the settings name, an answer to another request, a frame larger
    // than the limit (no newline within it), garbage: never believed.
    assert!(matches!(
        witness("elsewhere").ready_for_test().await,
        Err(WitnessError::Contract(_))
    ));
    for mode in ["other-id", "huge", "garbage"] {
        let read = witness(mode).ready_for_test().await.unwrap().read().await;
        assert!(
            matches!(read, Err(WitnessError::Contract(_))),
            "{mode}: {read:?}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_slow_or_killed_package_ends_the_call_in_time_and_the_box_stops_writing() {
    for _ in 0..RUNS {
        check_write_deadline().await;
    }
}

async fn check_write_deadline() {
    // Grants once, then never answers again; grants once, then dies mid-request.
    for mode in ["slow", "killed"] {
        let w = witness(mode).ready_for_test().await.unwrap();
        let mut holder = Holder::new("box-a", timing());
        let sent = Instant::now();
        assert_eq!(holder.renew(&w, true, sent).await, Renewal::Holds(1));
        assert_eq!(holder.may_write(Instant::now()), Some(1));
        let asked = Instant::now();
        let renewal = holder.renew(&w, true, asked).await;
        assert!(
            matches!(renewal, Renewal::NoAnswer(WitnessError::Unreachable(_))),
            "{mode}: {renewal:?}"
        );
        assert!(
            asked.elapsed() < CALL + Duration::from_millis(500),
            "{mode}: the call took {:?}",
            asked.elapsed()
        );
        // The last grant runs out on its own: no write after ttl - margin, whatever the package.
        let stop = sent + (timing().ttl - timing().margin);
        assert_eq!(
            holder.may_write(stop - Duration::from_nanos(1)),
            Some(1),
            "{mode}"
        );
        assert_eq!(holder.may_write(stop), None, "{mode}");
        // The next call starts the package again (it grants once more, then fails again).
        assert!(matches!(
            holder.renew(&w, true, Instant::now()).await,
            Renewal::Holds(1) | Renewal::NoAnswer(_)
        ));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_package_that_goes_back_a_generation_is_not_believed() {
    for _ in 0..RUNS {
        check_generation().await;
    }
}

async fn check_generation() {
    let w = witness("backwards").ready_for_test().await.unwrap();
    let mut holder = Holder::new("box-a", timing());
    assert_eq!(
        holder.renew(&w, true, Instant::now()).await,
        Renewal::Holds(5)
    );
    let renewal = holder.renew(&w, true, Instant::now()).await;
    assert!(
        matches!(renewal, Renewal::NoAnswer(WitnessError::Contract(_))),
        "{renewal:?}"
    );
    assert_eq!(holder.may_write(Instant::now()), None);
    assert_eq!(holder.seen(), 5);
}
