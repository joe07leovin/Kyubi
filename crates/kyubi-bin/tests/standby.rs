//! The ordinary CLI must never grant takeover using only independent local counters.
#![cfg(feature = "rules")]
#![allow(clippy::unwrap_used)]

#[test]
fn separate_collectors_refuse_unconfigured_takeover_after_restart_and_replay() {
    let root = tempfile::tempdir().unwrap();
    for edge in ["box-a", "box-b"] {
        let dir = root.path().join(edge);
        std::fs::create_dir(&dir).unwrap();
        let config = dir.join("channels.toml");
        std::fs::write(
            &config,
            format!(
                "[edge]\nid={edge:?}\nstate_dir={:?}\nlog_dir={:?}\n",
                dir.join("state"),
                dir.join("raw"),
            ),
        )
        .unwrap();
        let fence = dir.join("fence");
        std::fs::write(&fence, "7").unwrap();
        for _restart in 0..2 {
            let output = std::process::Command::new(env!("CARGO_BIN_EXE_kyubi"))
                .arg("--config")
                .arg(&config)
                .args(["standby", "take-over", "--copy"])
                .arg(dir.join("unreachable-copy"))
                .arg("--fence-file")
                .arg(&fence)
                .args(["--by", "operator"])
                .output()
                .unwrap();
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(!output.status.success());
            assert!(
                stderr.contains("configure a site exclusion verifier"),
                "{stderr}"
            );
            assert_eq!(std::fs::read_to_string(&fence).unwrap(), "7");
            assert!(!dir.join("state/rules/health").exists());
            assert!(!dir.join("fence.lock").exists());
        }
    }
}
