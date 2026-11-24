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
pub(super) struct Box_ {
    pub(super) _dir: tempfile::TempDir,
    pub(super) places: Places,
    pub(super) data: std::path::PathBuf,
}

pub(super) fn installed() -> Box_ {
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

pub(super) fn data_hash(dir: &Path) -> String {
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

// ---- The whole update: check, stage, switch, restart, probe, keep or switch back.
mod apply {
    use super::super::health::Probe;
    use super::super::settings::Settings;
    use super::super::{Outcome, Steps, apply};
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::time::Duration;

    /// A signed release folder of `version`, and the settings that trust its key.
    fn signed(version: &str, bytes: &[u8]) -> (tempfile::TempDir, Settings) {
        let (pkcs8, public) = release::new_key().unwrap();
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("kyubi"), bytes).unwrap();
        let manifest = serde_json::to_vec(&Manifest {
            version: v(version),
            platform: release::this_platform(),
            program: "kyubi".into(),
            sha256: hex(&Sha256::digest(bytes)),
            size: bytes.len() as u64,
        })
        .unwrap();
        std::fs::write(dir.path().join(release::MANIFEST), &manifest).unwrap();
        std::fs::write(
            dir.path().join(release::SIGNATURE),
            release::sign(&manifest, &pkcs8).unwrap(),
        )
        .unwrap();
        let settings = Settings::parse(
            &include_str!("../../update.toml")
                .replace("keys = []", &format!("keys = [\"{public}\"]")),
        )
        .unwrap();
        (dir, settings)
    }

    /// The service manager and the run, stood in: a restart starts what `launch` would start;
    /// the probe answers healthy only for programs whose bytes say "good".
    struct Stand<'a> {
        places: &'a Places,
        clock: Cell<i64>,
        restarts: Cell<u32>,
        running: RefCell<Option<std::path::PathBuf>>,
    }

    struct Fake {
        healthy: bool,
    }
    impl Probe for Fake {
        fn instance(&self) -> Option<u64> {
            Some(1)
        }
        fn healthy(&self, _: i64, _: Option<u64>) -> Result<(), String> {
            if self.healthy {
                Ok(())
            } else {
                Err("the run is failed".into())
            }
        }
    }

    fn update(
        stand: &Stand<'_>,
        settings: &Settings,
        folder: &Path,
        downgrade: bool,
    ) -> anyhow::Result<Outcome> {
        let restart = || -> anyhow::Result<()> {
            stand.restarts.set(stand.restarts.get() + 1);
            let (slot, next) = at_start(stand.places, &stand.places.load()?, stand.clock.get());
            stand.places.save(&next)?;
            *stand.running.borrow_mut() = Some(stand.places.program_of(slot));
            Ok(())
        };
        let probe = |program: &Path| -> Box<dyn Probe> {
            let bytes = std::fs::read(program).unwrap_or_default();
            Box::new(Fake {
                healthy: bytes.starts_with(b"good"),
            })
        };
        let now = || stand.clock.get();
        let sleep = |d: Duration| {
            stand
                .clock
                .set(stand.clock.get() + i64::try_from(d.as_millis()).unwrap())
        };
        let steps = Steps {
            places: stand.places,
            settings,
            restart: &restart,
            probe: &probe,
            now: &now,
            sleep: &sleep,
        };
        apply(&steps, folder, v("1.2.0"), downgrade)
    }

    fn stand(places: &Places) -> Stand<'_> {
        Stand {
            places,
            clock: Cell::new(1_000_000),
            restarts: Cell::new(0),
            running: RefCell::new(None),
        }
    }

    #[test]
    fn a_healthy_new_version_is_switched_to_and_stays() {
        let b = installed();
        let before = data_hash(&b.data);
        let (r, settings) = signed("1.3.0", b"good new program");
        let s = stand(&b.places);
        assert_eq!(
            update(&s, &settings, r.path(), false).unwrap(),
            Outcome::Updated(v("1.3.0"))
        );
        let state = b.places.load().unwrap();
        assert_eq!(
            (state.active, state.trial),
            (Slot::Version(v("1.3.0")), None)
        );
        assert_eq!(
            s.running.borrow().as_deref(),
            Some(b.places.program_of(Slot::Version(v("1.3.0"))).as_path())
        );
        assert_eq!(s.restarts.get(), 1);
        assert_eq!(data_hash(&b.data), before);
    }

    #[test]
    fn a_bad_new_version_is_switched_back_by_itself_with_one_alarm_and_the_data_untouched() {
        let b = installed();
        let before = data_hash(&b.data);
        let (r, settings) = signed("1.3.0", b"bad new program");
        let s = stand(&b.places);
        let outcome = update(&s, &settings, r.path(), false).unwrap();
        assert!(
            matches!(outcome, Outcome::RolledBack { version, .. } if version == v("1.3.0")),
            "{outcome:?}"
        );
        let state = b.places.load().unwrap();
        assert_eq!(state.active, Slot::Installed);
        assert_eq!(state.alarm.map(|a| a.version), Some(v("1.3.0")));
        // Switched to it, then back: two restarts; the installed program runs again.
        assert_eq!(s.restarts.get(), 2);
        assert_eq!(
            s.running.borrow().as_deref(),
            Some(b.places.program_of(Slot::Installed).as_path())
        );
        // It gave up only after the health time.
        assert!(
            s.clock.get() - 1_000_000
                >= i64::try_from(settings.health_seconds * 1000).unwrap() - 5000
        );
        assert_eq!(data_hash(&b.data), before);
    }

    #[test]
    fn a_tampered_unsigned_or_older_release_changes_nothing() {
        let b = installed();
        let (r, settings) = signed("1.3.0", b"good new program");
        std::fs::write(r.path().join("kyubi"), b"good new pr0gram").unwrap();
        assert!(update(&stand(&b.places), &settings, r.path(), false).is_err());
        let (r, settings) = signed("1.3.0", b"good new program");
        std::fs::remove_file(r.path().join(release::SIGNATURE)).unwrap();
        assert!(update(&stand(&b.places), &settings, r.path(), false).is_err());
        assert!(!b.places.root.join(VERSIONS).exists(), "nothing was staged");
        assert_eq!(b.places.load().unwrap(), State::default());
        // An older release: refused, unless a downgrade is asked for.
        let (r, settings) = signed("1.1.0", b"good old program");
        let s = stand(&b.places);
        assert!(
            update(&s, &settings, r.path(), false)
                .unwrap_err()
                .to_string()
                .contains("downgrade")
        );
        assert_eq!(
            update(&s, &settings, r.path(), true).unwrap(),
            Outcome::Updated(v("1.1.0"))
        );
    }

    /// Time and disk for an update of a program the size of a release build, printed for Result.
    #[test]
    fn an_update_of_a_release_sized_program_fits_in_time_and_disk() {
        const PROGRAM_BYTES: usize = 64 * 1024 * 1024;
        let b = installed();
        let mut program = vec![0_u8; PROGRAM_BYTES];
        program[..4].copy_from_slice(b"good");
        for (i, byte) in program.iter_mut().enumerate().skip(4) {
            *byte = u8::try_from(i % 251).unwrap();
        }
        let (r, settings) = signed("1.3.0", &program);
        let started = std::time::Instant::now();
        assert_eq!(
            update(&stand(&b.places), &settings, r.path(), false).unwrap(),
            Outcome::Updated(v("1.3.0"))
        );
        let took = started.elapsed();
        let disk: u64 = walk(&b.places.root)
            .iter()
            .map(|f| std::fs::metadata(f).unwrap().len())
            .sum();
        println!(
            "UPDATE-MEASURE program {} MiB: check, stage and switch in {} ms; program folder {} MiB",
            PROGRAM_BYTES >> 20,
            took.as_millis(),
            disk >> 20
        );
        assert!(took < Duration::from_secs(30), "{took:?}");
        // The installed program, one staged version and the state: no more than one extra copy.
        assert!(disk < (PROGRAM_BYTES as u64) * 2, "{disk}");
    }
}
