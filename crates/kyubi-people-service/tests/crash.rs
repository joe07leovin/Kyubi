//! A crash after a people record is sealed but before the log's `ACKED` head moves past it: the
//! start-up check reads up to the verified tail the log's own recovery finds, so the change is
//! not lost and the store is not called "changed outside Kyubi".
//!
//! The crash is a copy of the state folder taken while the log is still open (the bytes on disk
//! at that moment), opened afresh. Each test first shows that a reader stopping at `ACKED` does
//! not see the record in that copy, so it would fail on such a reader.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use kyubi_people_service::changer::{self, Start};
use kyubi_people_service::seal::Seal as _;
use kyubi_people_service::wal_seal::WalSeal;
use kyubi_security::people::store::{Store, StoreFiles};
use kyubi_security::people::{Action, By, PeopleChange, Policy};
use kyubi_wal::{LogMode, WalConfig, WalReader};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

const NOW: i64 = 1_800_000_000_000;

/// The access log in `state`, with `ACKED` written only at close (as when appends are quick and
/// the interval has not passed).
fn config(state: &Path) -> WalConfig {
    WalConfig::builder(
        state.join("access-log"),
        kyubi_core::LogId::access(kyubi_core::EdgeId::new("edge-1").unwrap()),
        LogMode::Sealing,
        Arc::new(kyubi_core::testing::RecordingAlarms::new()),
    )
    .owners(Arc::new(kyubi_security::owners()))
    .plaintext("test: the crash image is compared byte for byte")
    .acked_interval(Duration::from_secs(3600))
    .acked_every_batches(1_000_000)
    .build()
    .unwrap()
}

fn record(version: u64, digest: &[u8; 32]) -> PeopleChange {
    PeopleChange {
        at_ms: NOW,
        account: "Anna".into(),
        action: Action::Disabled,
        by: By::BoxLocal {
            os_account: "root".into(),
            os_id: "0".into(),
            how: "offline".into(),
        },
        store_version: version,
        store_digest: kyubi_fs::hex::encode(digest),
    }
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// What a reader that stops at `ACKED` sees in `state`: the newest people record.
fn up_to_acked(state: &Path) -> Option<PeopleChange> {
    let reader = WalReader::open_detached(config(state)).unwrap();
    kyubi_people_service::seal::last_in(&reader).unwrap()
}

fn store(version: u64) -> Store {
    Store {
        version,
        people: Vec::new(),
    }
}

/// A store at version 1 sealed and saved, the log closed cleanly: the state before the change.
fn before(state: &Path) -> StoreFiles {
    let files = StoreFiles::new(state, &Policy::default());
    let log = WalSeal::open(config(state)).unwrap();
    let digest = files.stage(&store(1), None).unwrap();
    log.seal(&record(1, &digest)).unwrap();
    files.commit().unwrap();
    kyubi_people_service::offline::OfflineLog::close(&log).unwrap();
    files
}

#[test]
fn a_change_sealed_but_not_saved_before_the_crash_is_saved_at_the_next_start() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let files = before(&state);
    // The change: staged, sealed; the crash comes before the rename and before ACKED moves.
    let log = WalSeal::open(config(&state)).unwrap();
    let staged = files.stage(&store(2), None).unwrap();
    log.seal(&record(2, &staged)).unwrap();
    let image = dir.path().join("after-crash");
    copy_tree(&state, &image);
    drop(log);

    // A reader that stops at ACKED misses the record: such a check would drop the change.
    assert_eq!(up_to_acked(&image).map(|r| r.store_version), Some(1));

    let log = WalSeal::open(config(&image)).unwrap();
    assert_eq!(log.last().unwrap().map(|r| r.store_version), Some(2));
    let files = StoreFiles::new(&image, &Policy::default());
    let (how, found, current) = changer::recover(&files, &log).unwrap();
    assert_eq!(how, Start::Reapplied, "the sealed change was lost");
    assert_eq!(found.version, 2);
    assert_eq!(current, staged);
    assert!(!files.next_path().exists());
}

#[test]
fn a_change_sealed_and_saved_before_the_crash_is_not_called_changed_outside_kyubi() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let files = before(&state);
    // The change: staged, sealed, renamed into place; the crash comes before ACKED moves.
    let log = WalSeal::open(config(&state)).unwrap();
    let staged = files.stage(&store(2), None).unwrap();
    log.seal(&record(2, &staged)).unwrap();
    files.commit().unwrap();
    let image = dir.path().join("after-crash");
    copy_tree(&state, &image);
    drop(log);

    // A reader that stops at ACKED sees only version 1, which is not the store on disk: such a
    // check would hold password sign-in as "the people file changed outside Kyubi".
    assert_eq!(up_to_acked(&image).map(|r| r.store_version), Some(1));

    let log = WalSeal::open(config(&image)).unwrap();
    let files = StoreFiles::new(&image, &Policy::default());
    let (how, found, current) = changer::recover(&files, &log).unwrap();
    assert_eq!(
        how,
        Start::Agree,
        "a sealed change was called a change outside Kyubi"
    );
    assert_eq!(found.version, 2);
    assert_eq!(current, staged);
}
