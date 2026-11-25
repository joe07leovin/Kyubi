//! A witness package that is slow, killed mid-renew, says too much, answers another request,
//! opens another place, goes back a generation or is not the pinned one (audit N02): every call
//! ends within its bound, the box's holder stops writing when its lease runs out, and nothing
//! waits on the package. The packages here are small shell scripts.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use kyubi_lease::package::{PackageSettings, PackageWitness};
use kyubi_lease::{Holder, Renewal, Timing};
use kyubi_lease_contract::{Witness, WitnessError};

const READY: &str = r#"printf '%s\n' '{"frame":"ready","place":"witness.example:8883"}'"#;
const CALL: Duration = Duration::from_millis(500);

/// A package script: reads the open frame, says `ready`, then runs `body` for each request
/// (`$id` is the request's id, `$n` counts requests from 1).
fn package(dir: &Path, name: &str, ready: &str, body: &str) -> (PathBuf, String) {
    let path = dir.join(name);
    std::fs::write(
        &path,
        format!(
            "#!/bin/sh\nread -r open\n{ready}\nn=0\nwhile read -r line; do\n  n=$((n+1))\n  id=$(printf '%s' \"$line\" | /bin/sed -n 's/.*\"id\":\\([0-9]*\\).*/\\1/p')\n  {body}\ndone\n"
        ),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    use sha2::Digest as _;
    let digest = sha2::Sha256::digest(std::fs::read(&path).unwrap())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    (path, digest)
}

fn witness(executable: PathBuf, sha256: String) -> PackageWitness {
    PackageWitness::new(PackageSettings {
        executable,
        sha256,
        place: "witness.example:8883".into(),
        holder: "box-a".into(),
        settings: serde_json::json!({}),
        secret: "example-secret".into(),
        call: CALL,
        frame_bytes: NonZeroUsize::new(4096).unwrap(),
    })
    .unwrap()
}

const GRANT: &str = r#"printf '{"frame":"answer","id":%s,"answer":"granted","holder":"box-a","generation":1}\n' "$id""#;

#[tokio::test(flavor = "multi_thread")]
async fn an_honest_package_answers_and_a_dishonest_one_is_never_believed() {
    let dir = tempfile::tempdir().unwrap();
    let (path, digest) = package(dir.path(), "honest.sh", READY, GRANT);
    let honest = witness(path, digest);
    assert!(
        matches!(honest.acquire("box-a", Duration::from_secs(9)).await.unwrap(), kyubi_lease_contract::Answer::Granted(l) if l.generation == 1)
    );
    // Not the pinned executable: refused before it starts.
    let (path, _) = package(dir.path(), "changed.sh", READY, GRANT);
    let unpinned = witness(path, "0".repeat(64));
    assert!(
        matches!(unpinned.read().await, Err(WitnessError::Refused(w)) if w.contains("not the pinned one"))
    );
    // Another place than the settings name: refused at open.
    let (path, digest) = package(
        dir.path(),
        "elsewhere.sh",
        r#"printf '%s\n' '{"frame":"ready","place":"other.example:1"}'"#,
        GRANT,
    );
    assert!(matches!(
        witness(path, digest).read().await,
        Err(WitnessError::Contract(_))
    ));
    // An answer to another request.
    let (path, digest) = package(
        dir.path(),
        "other-id.sh",
        READY,
        r#"printf '{"frame":"answer","id":999,"answer":"granted","holder":"box-a","generation":1}\n'"#,
    );
    assert!(matches!(
        witness(path, digest).read().await,
        Err(WitnessError::Contract(_))
    ));
    // A frame larger than the limit (no newline within it).
    let (path, digest) = package(
        dir.path(),
        "huge.sh",
        READY,
        r#"i=0; while [ $i -lt 600 ]; do printf 'xxxxxxxxxx'; i=$((i+1)); done; printf '\n'"#,
    );
    assert!(matches!(
        witness(path, digest).read().await,
        Err(WitnessError::Contract(_))
    ));
    // Garbage.
    let (path, digest) = package(
        dir.path(),
        "garbage.sh",
        READY,
        r#"printf '{not a frame\n'"#,
    );
    assert!(matches!(
        witness(path, digest).read().await,
        Err(WitnessError::Contract(_))
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_slow_or_killed_package_ends_the_call_in_time_and_the_box_stops_writing() {
    let dir = tempfile::tempdir().unwrap();
    let timing = Timing::new(
        Duration::from_millis(3_000),
        Duration::from_millis(800),
        Duration::from_millis(100),
        Duration::from_millis(200),
    )
    .unwrap();
    for (name, body) in [
        // Grants once, then never answers again.
        (
            "slow.sh",
            format!("if [ $n -eq 1 ]; then {GRANT}; else /bin/sleep 600; fi"),
        ),
        // Grants once, then dies in the middle of the next request.
        (
            "killed.sh",
            format!("if [ $n -eq 1 ]; then {GRANT}; else exit 1; fi"),
        ),
    ] {
        let (path, digest) = package(dir.path(), name, READY, &body);
        let w = witness(path, digest);
        let mut holder = Holder::new("box-a", timing);
        let sent = Instant::now();
        assert_eq!(holder.renew(&w, true, sent).await, Renewal::Holds(1));
        assert_eq!(holder.may_write(Instant::now()), Some(1));
        let asked = Instant::now();
        let renewal = holder.renew(&w, true, asked).await;
        assert!(
            matches!(renewal, Renewal::NoAnswer(WitnessError::Unreachable(_))),
            "{name}: {renewal:?}"
        );
        assert!(
            asked.elapsed() < CALL + Duration::from_millis(500),
            "{name}: the call took {:?}",
            asked.elapsed()
        );
        // The last grant runs out on its own: no write after ttl - margin, whatever the package.
        assert_eq!(
            holder.may_write(sent + Duration::from_millis(2_200)),
            None,
            "{name}"
        );
        // The next call starts the package again (and it is slow or dies again: no answer).
        assert!(matches!(
            holder.renew(&w, true, Instant::now()).await,
            Renewal::Holds(1) | Renewal::NoAnswer(_)
        ));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_package_that_goes_back_a_generation_is_not_believed() {
    let dir = tempfile::tempdir().unwrap();
    let (path, digest) = package(
        dir.path(),
        "backwards.sh",
        READY,
        r#"if [ $n -eq 1 ]; then g=5; else g=3; fi; printf '{"frame":"answer","id":%s,"answer":"granted","holder":"box-a","generation":%s}\n' "$id" "$g""#,
    );
    let w = witness(path, digest);
    let timing = Timing::new(
        Duration::from_millis(3_000),
        Duration::from_millis(800),
        Duration::from_millis(100),
        Duration::from_millis(200),
    )
    .unwrap();
    let mut holder = Holder::new("box-a", timing);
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
