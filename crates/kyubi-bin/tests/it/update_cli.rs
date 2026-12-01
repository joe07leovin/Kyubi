//! `kyubi update` end to end with the real program: a program folder holding a copy of `kyubi`,
//! a signed release whose new version is a small script answering the health probe, and the
//! data folder hashed before and after. Unix only (the stand-in versions are shell scripts); the
//! Windows steps are listed in self-update (removed, in git history) for the laptop.
#![cfg(unix)]
// Test-only file: a failed fixture should fail the test.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use kyubi_security::release::{self, Manifest, Version};
use sha2::{Digest as _, Sha256};

/// Tests in this file run in parallel threads of one process. A thread that forks while another
/// holds an executable open for writing hands the child that write handle until its exec, and
/// executing that file then fails (ETXTBSY). Writing an executable takes this lock exclusively,
/// starting a process takes it shared: no fork ever sees an executable being written.
static EXECUTABLES: std::sync::RwLock<()> = std::sync::RwLock::new(());

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

struct Site {
    _dir: tempfile::TempDir,
    root: PathBuf,
    data: PathBuf,
    config: PathBuf,
    public: String,
    pkcs8: Vec<u8>,
}

/// A program folder with the real `kyubi` and an update.toml trusting a fresh key; a data folder.
fn site(health_seconds: u64) -> Site {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("program");
    let data = dir.path().join("data");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(data.join("raw")).unwrap();
    std::fs::write(data.join("raw").join("segment-1"), b"sealed records").unwrap();
    {
        let _writing = EXECUTABLES.write().unwrap();
        std::fs::copy(env!("CARGO_BIN_EXE_kyubi"), root.join("kyubi")).unwrap();
    }
    let config = dir.path().join("kyubi.toml");
    std::fs::write(&config, "[edge]\nid = \"edge\"\n").unwrap();
    let (pkcs8, public) = release::new_key().unwrap();
    let settings = include_str!("../../../kyubi-host/update.toml")
        .replace("keys = []", &format!("keys = [\"{public}\"]"))
        .replace(
            "health_seconds = 120",
            &format!("health_seconds = {health_seconds}"),
        )
        .replace("probe_every_seconds = 5", "probe_every_seconds = 1")
        .replace(
            "linux = [\"systemctl\", \"restart\", \"kyubi.service\"]",
            "linux = [\"true\"]",
        );
    std::fs::write(root.join("update.toml"), settings).unwrap();
    Site {
        _dir: dir,
        root,
        data,
        config,
        public,
        pkcs8,
    }
}

/// A signed release whose program is a script: healthy prints a running status written now by a
/// new instance; unhealthy fails. Any other call prints which version ran.
fn signed(site: &Site, version: &str, healthy: bool) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let status = if healthy {
        // POSIX shell only: `date +%N` is GNU (macOS prints "N"). The status is dated the last
        // millisecond of the second it is written in, never before the switch it follows.
        // Pad the valid JSON beyond the pipe capacity to exercise concurrent draining.
        "printf '%*s' 2097152 ''; printf '{\"phase\":\"running\",\"at_ms\":%s,\"instance\":424242}' \"$(( $(date +%s) * 1000 + 999 ))\"; exit 0".to_owned()
    } else {
        "exit 1".into()
    };
    let script =
        format!("#!/bin/sh\nif [ \"$1\" = status ]; then {status}; fi\necho \"ran {version}\"\n");
    {
        let _writing = EXECUTABLES.write().unwrap();
        std::fs::write(dir.path().join("kyubi"), &script).unwrap();
    }
    let manifest = serde_json::to_vec(&Manifest {
        version: Version::parse(version).unwrap(),
        platform: release::this_platform(),
        program: "kyubi".into(),
        sha256: hex(&Sha256::digest(script.as_bytes())),
        size: script.len() as u64,
    })
    .unwrap();
    std::fs::write(dir.path().join(release::MANIFEST), &manifest).unwrap();
    std::fs::write(
        dir.path().join(release::SIGNATURE),
        release::sign(&manifest, &site.pkcs8).unwrap(),
    )
    .unwrap();
    let _ = &site.public;
    dir
}

fn kyubi(site: &Site, args: &[&str]) -> Output {
    let child = {
        let _starting = EXECUTABLES.read().unwrap();
        Command::new(site.root.join("kyubi"))
            .arg("update")
            .args(args)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap()
    };
    child.wait_with_output().unwrap()
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn data_hash(dir: &Path) -> String {
    let mut files: Vec<PathBuf> = walk(dir);
    files.sort();
    let mut hasher = Sha256::new();
    for f in files {
        hasher.update(f.to_string_lossy().as_bytes());
        hasher.update(std::fs::read(&f).unwrap());
    }
    hex(&hasher.finalize())
}

fn walk(dir: &Path) -> Vec<PathBuf> {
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

#[test]
fn an_update_from_a_file_switches_and_the_launcher_runs_the_new_version() {
    let site = site(10);
    let before = data_hash(&site.data);
    let release = signed(&site, "9.0.0", true);
    let applied = kyubi(
        &site,
        &[
            "apply",
            "--file",
            release.path().to_str().unwrap(),
            "--config",
            site.config.to_str().unwrap(),
        ],
    );
    assert!(applied.status.success(), "{}", text(&applied));
    assert!(
        text(&applied).contains("Updated to 9.0.0"),
        "{}",
        text(&applied)
    );
    // The launcher the service manager runs starts the active version.
    let launched = kyubi(&site, &["launch", "--", "version-check"]);
    assert_eq!(text(&launched).trim(), "ran 9.0.0");
    assert!(text(&kyubi(&site, &["status"])).contains("Active: 9.0.0"));
    assert_eq!(
        data_hash(&site.data),
        before,
        "the data folder is untouched"
    );
}

#[test]
fn a_bad_version_rolls_back_by_itself_with_one_alarm() {
    let site = site(2);
    let before = data_hash(&site.data);
    let release = signed(&site, "9.0.0", false);
    let applied = kyubi(
        &site,
        &[
            "apply",
            "--file",
            release.path().to_str().unwrap(),
            "--config",
            site.config.to_str().unwrap(),
        ],
    );
    assert!(!applied.status.success());
    assert!(
        text(&applied).contains("was not healthy"),
        "{}",
        text(&applied)
    );
    let status = text(&kyubi(&site, &["status"]));
    assert!(status.contains("Active: the installed version"), "{status}");
    assert!(
        status.contains("Alarm: the update to 9.0.0 was rolled back"),
        "{status}"
    );
    // The alarm is said once.
    assert!(!text(&kyubi(&site, &["status"])).contains("Alarm"));
    assert_eq!(
        data_hash(&site.data),
        before,
        "the data folder is untouched"
    );
}

#[test]
fn a_tampered_or_unsigned_release_or_a_downgrade_is_refused_and_nothing_is_staged() {
    let site = site(10);
    let config = site.config.to_str().unwrap();
    let tampered = signed(&site, "9.0.0", true);
    {
        let _writing = EXECUTABLES.write().unwrap();
        std::fs::write(tampered.path().join("kyubi"), "#!/bin/sh\necho evil\n").unwrap();
    }
    let out = kyubi(
        &site,
        &[
            "apply",
            "--file",
            tampered.path().to_str().unwrap(),
            "--config",
            config,
        ],
    );
    assert!(
        !out.status.success() && text(&out).contains("does not match"),
        "{}",
        text(&out)
    );
    let unsigned = signed(&site, "9.0.0", true);
    std::fs::remove_file(unsigned.path().join(release::SIGNATURE)).unwrap();
    let out = kyubi(
        &site,
        &[
            "apply",
            "--file",
            unsigned.path().to_str().unwrap(),
            "--config",
            config,
        ],
    );
    assert!(
        !out.status.success() && text(&out).contains("no signature"),
        "{}",
        text(&out)
    );
    let older = signed(&site, "0.0.1", true);
    let out = kyubi(
        &site,
        &[
            "apply",
            "--file",
            older.path().to_str().unwrap(),
            "--config",
            config,
        ],
    );
    assert!(
        !out.status.success() && text(&out).contains("downgrade"),
        "{}",
        text(&out)
    );
    assert!(!site.root.join("versions").exists(), "nothing was staged");
}

#[test]
fn killed_during_the_health_check_the_next_starts_run_the_new_version_once_then_the_old_one() {
    let site = site(60);
    let release = signed(&site, "9.0.0", false);
    let starting = EXECUTABLES.read().unwrap();
    let mut apply = Command::new(site.root.join("kyubi"))
        .args([
            "update",
            "apply",
            "--file",
            release.path().to_str().unwrap(),
            "--config",
            site.config.to_str().unwrap(),
        ])
        .spawn()
        .unwrap();
    drop(starting);
    // Wait for the switch, then kill the update the way a power cut would.
    let state = site.root.join("update").join("state.json");
    let started = std::time::Instant::now();
    while !std::fs::read_to_string(&state).is_ok_and(|s| s.contains("\"trial\": {")) {
        assert!(
            started.elapsed() < std::time::Duration::from_secs(30),
            "the update never switched"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    apply.kill().unwrap();
    apply.wait().unwrap();
    // The first start after the cut runs the version on trial (it never started); a second start
    // before it was proven healthy runs the installed one again, with one alarm.
    assert_eq!(
        text(&kyubi(&site, &["launch", "--", "x"])).trim(),
        "ran 9.0.0"
    );
    let second = kyubi(&site, &["launch", "--", "--version"]);
    assert!(
        text(&second).contains("alarm: the update to 9.0.0 was rolled back"),
        "{}",
        text(&second)
    );
    assert!(text(&kyubi(&site, &["status"])).contains("Active: the installed version"));
}

#[test]
fn the_permissions_of_a_staged_version_let_it_run() {
    let site = site(10);
    let release = signed(&site, "9.0.0", true);
    let out = kyubi(
        &site,
        &[
            "apply",
            "--file",
            release.path().to_str().unwrap(),
            "--config",
            site.config.to_str().unwrap(),
        ],
    );
    assert!(out.status.success(), "{}", text(&out));
    let mode = std::fs::metadata(site.root.join("versions/9.0.0/kyubi"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o755);
}

#[test]
fn a_downgrade_is_judged_against_the_active_version_and_failed_versions_are_not_kept() {
    let site = site(2);
    let config = site.config.to_str().unwrap();
    let good = signed(&site, "9.0.0", true);
    assert!(
        kyubi(
            &site,
            &[
                "apply",
                "--file",
                good.path().to_str().unwrap(),
                "--config",
                config
            ]
        )
        .status
        .success()
    );
    // The program asked is the installed 0.1.0, but 9.0.0 runs: 8.0.0 is a downgrade.
    let older = signed(&site, "8.0.0", true);
    let out = kyubi(
        &site,
        &[
            "apply",
            "--file",
            older.path().to_str().unwrap(),
            "--config",
            config,
        ],
    );
    assert!(
        !out.status.success() && text(&out).contains("older than the running 9.0.0"),
        "{}",
        text(&out)
    );
    // A version that failed its health check is not left beside the program.
    let bad = signed(&site, "9.1.0", false);
    assert!(
        !kyubi(
            &site,
            &[
                "apply",
                "--file",
                bad.path().to_str().unwrap(),
                "--config",
                config
            ]
        )
        .status
        .success()
    );
    let mut kept: Vec<String> = std::fs::read_dir(site.root.join("versions"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    kept.sort();
    assert_eq!(kept, ["9.0.0"]);
}

/// The healthy stand-in's status is read with a POSIX `date` (no `%N`, as on macOS): its
/// answer is JSON with a time not before it was asked.
#[test]
fn the_stand_in_status_is_readable_with_a_posix_date() {
    let site = site(5);
    let release = signed(&site, "9.0.0", true);
    // A `date` that knows no `%N`: it prints the rest of the format as given, as BSD date does.
    let shims = tempfile::tempdir().unwrap();
    let shim = shims.path().join("date");
    {
        let _writing = EXECUTABLES.write().unwrap();
        std::fs::write(
            &shim,
            "#!/bin/sh\nfor real in /bin/date /usr/bin/date; do [ -x \"$real\" ] && break; done\n\
             exec \"$real\" \"$(printf '%s' \"$1\" | sed 's/%\\([0-9]*\\)N/\\1N/g')\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&shim, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::set_permissions(
            release.path().join("kyubi"),
            std::fs::Permissions::from_mode(0o755),
        )
        .unwrap();
    }
    let asked = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis();
    let output = {
        let _starting = EXECUTABLES.read().unwrap();
        Command::new(release.path().join("kyubi"))
            .args(["status", "--json"])
            .env("PATH", format!("{}:/usr/bin:/bin", shims.path().display()))
            .output()
            .unwrap()
    };
    let status: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|e| {
        panic!(
            "not readable ({e}): {}",
            String::from_utf8_lossy(&output.stdout)
        )
    });
    assert!(
        status["at_ms"].as_u64().unwrap() as u128 >= asked,
        "{status}"
    );
}
