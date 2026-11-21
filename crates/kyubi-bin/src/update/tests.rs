//! Kill at each step of an update: the next start runs a version that was runnable before, or
//! the new one only once it was proven healthy; the data folder is never touched.
use super::places::*;
use kyubi_security::release::{self, Manifest, Version};
use sha2::{Digest as _, Sha256};
use std::path::Path;

const CAP: u64 = 1 << 20;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A program folder with an installed program, and a separate data folder holding a file.
struct Box_ {
    _dir: tempfile::TempDir,
    places: Places,
    data: std::path::PathBuf,
}

fn installed() -> Box_ {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("program");
    let data = dir.path().join("data");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(data.join("log")).unwrap();
    std::fs::write(root.join("kyubi"), b"installed program").unwrap();
    std::fs::write(data.join("log").join("segment-1"), b"sealed records").unwrap();
    Box_ {
        _dir: dir,
        places: Places {
            root,
            program: "kyubi".into(),
        },
        data,
    }
}

/// A checked release of `version` (signature checked in kyubi-security's own tests).
fn release_of(version: &str, bytes: &[u8]) -> (tempfile::TempDir, release::Checked) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("kyubi"), bytes).unwrap();
    let manifest = Manifest {
        version: Version::parse(version).unwrap(),
        platform: release::this_platform(),
        program: "kyubi".into(),
        sha256: hex(&Sha256::digest(bytes)),
        size: bytes.len() as u64,
    };
    let program = dir.path().join("kyubi");
    (dir, release::Checked { manifest, program })
}

fn data_hash(dir: &Path) -> String {
    let mut files: Vec<_> = walk(dir);
    files.sort();
    let mut hasher = Sha256::new();
    for f in files {
        hasher.update(f.to_string_lossy().as_bytes());
        hasher.update(std::fs::read(&f).unwrap());
    }
    hex(&hasher.finalize())
}

fn walk(dir: &Path) -> Vec<std::path::PathBuf> {
    std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .flat_map(|e| {
            if e.path().is_dir() {
                walk(&e.path())
            } else {
                vec![e.path()]
            }
        })
        .collect()
}

fn v(text: &str) -> Version {
    Version::parse(text).unwrap()
}

/// What the next start runs, saving the state it chose, as the launcher does.
fn start(places: &Places, now: i64) -> Slot {
    let (slot, next) = at_start(places, &places.load().unwrap(), now);
    places.save(&next).unwrap();
    assert!(
        places.program_of(slot).is_file(),
        "{slot:?} is not runnable"
    );
    slot
}

#[test]
fn a_healthy_update_switches_and_stays_and_the_data_is_untouched() {
    let b = installed();
    let before = data_hash(&b.data);
    let (_r, checked) = release_of("1.3.0", b"new program");
    b.places.stage(&checked, CAP).unwrap();
    b.places
        .save(&switched(&b.places.load().unwrap(), v("1.3.0"), 10_000))
        .unwrap();
    assert_eq!(start(&b.places, 1_000), Slot::Version(v("1.3.0")));
    b.places
        .save(&confirmed(&b.places.load().unwrap()))
        .unwrap();
    // Every later start runs the confirmed version.
    assert_eq!(start(&b.places, 50_000), Slot::Version(v("1.3.0")));
    assert_eq!(start(&b.places, 60_000), Slot::Version(v("1.3.0")));
    assert_eq!(
        std::fs::read(b.places.program_of(Slot::Version(v("1.3.0")))).unwrap(),
        b"new program"
    );
    assert_eq!(data_hash(&b.data), before);
}

#[test]
fn killed_at_each_step_the_next_start_runs_a_runnable_version() {
    let (_r, checked) = release_of("1.3.0", b"new program");
    // 1. Killed while staging: a half copy in the staging folder; the installed one runs and the
    //    leftover is cleared.
    let b = installed();
    let staging = b.places.root.join(VERSIONS).join("1.3.0.staging");
    std::fs::create_dir_all(&staging).unwrap();
    std::fs::write(staging.join("kyubi"), b"new pro").unwrap();
    assert_eq!(start(&b.places, 0), Slot::Installed);
    b.places.clear_leftovers().unwrap();
    assert!(!staging.exists());
    // 2. Killed after staging, before the switch: nothing switched, the installed one runs.
    b.places.stage(&checked, CAP).unwrap();
    assert_eq!(start(&b.places, 0), Slot::Installed);
    // 3. Killed after the switch, before the new one started: the new one starts once, on trial.
    b.places
        .save(&switched(&b.places.load().unwrap(), v("1.3.0"), 10_000))
        .unwrap();
    assert_eq!(start(&b.places, 1_000), Slot::Version(v("1.3.0")));
    // 4. Killed during the health check (started, never confirmed): the next start runs the
    //    previous version and raises one alarm.
    assert_eq!(start(&b.places, 2_000), Slot::Installed);
    let state = b.places.load().unwrap();
    assert_eq!(state.alarm.as_ref().map(|a| a.version), Some(v("1.3.0")));
    assert!(state.trial.is_none());
    // 5. A trial whose deadline passed without a start: back as well.
    let b = installed();
    b.places.stage(&checked, CAP).unwrap();
    b.places
        .save(&switched(&b.places.load().unwrap(), v("1.3.0"), 10_000))
        .unwrap();
    assert_eq!(start(&b.places, 20_000), Slot::Installed);
}

#[test]
fn a_bad_version_rolls_back_with_the_data_untouched() {
    let b = installed();
    let before = data_hash(&b.data);
    let (_r, good) = release_of("1.3.0", b"good program");
    b.places.stage(&good, CAP).unwrap();
    b.places
        .save(&switched(&b.places.load().unwrap(), v("1.3.0"), 10_000))
        .unwrap();
    start(&b.places, 1_000);
    b.places
        .save(&confirmed(&b.places.load().unwrap()))
        .unwrap();
    let (_r, bad) = release_of("1.4.0", b"bad program");
    b.places.stage(&bad, CAP).unwrap();
    b.places
        .save(&switched(&b.places.load().unwrap(), v("1.4.0"), 20_000))
        .unwrap();
    assert_eq!(start(&b.places, 11_000), Slot::Version(v("1.4.0")));
    // Not healthy in time: the updater switches back.
    b.places
        .save(&rolled_back(
            &b.places.load().unwrap(),
            "not healthy in 60 s",
            12_000,
        ))
        .unwrap();
    assert_eq!(start(&b.places, 13_000), Slot::Version(v("1.3.0")));
    assert_eq!(
        b.places.load().unwrap().alarm.map(|a| a.version),
        Some(v("1.4.0"))
    );
    assert_eq!(data_hash(&b.data), before);
}

#[test]
fn a_missing_or_tampered_staged_program_is_never_run_or_kept() {
    let b = installed();
    let (_r, checked) = release_of("1.3.0", b"new program");
    let target = b.places.stage(&checked, CAP).unwrap();
    // Tampered after staging: staging it again notices and refuses to reuse it.
    std::fs::write(target.join("kyubi"), b"new pr0gram").unwrap();
    assert!(b.places.stage(&checked, CAP).is_err());
    // A switched-to version whose file is gone: the previous one runs.
    std::fs::remove_file(target.join("kyubi")).unwrap();
    b.places
        .save(&switched(&b.places.load().unwrap(), v("1.3.0"), 10_000))
        .unwrap();
    assert_eq!(start(&b.places, 1_000), Slot::Installed);
}

#[test]
fn only_two_versions_are_kept_beside_the_installed_program() {
    let b = installed();
    let mut state = b.places.load().unwrap();
    for version in ["1.1.0", "1.2.0", "1.3.0", "1.4.0"] {
        let (_r, checked) = release_of(version, version.as_bytes());
        b.places.stage(&checked, CAP).unwrap();
        state = confirmed(&switched(&state, v(version), 0));
        b.places.prune(&state, 2).unwrap();
    }
    let mut kept: Vec<String> = std::fs::read_dir(b.places.root.join(VERSIONS))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    kept.sort();
    assert_eq!(kept, ["1.3.0", "1.4.0"]);
}
