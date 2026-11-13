//! Run one test with run-time package documents, the way an installed package gets them.
#![allow(
    clippy::expect_used,
    reason = "test support: a broken fixture must stop the test"
)]
use sha2::Digest as _;
use std::collections::BTreeMap;

/// Run the calling test again in a child process whose package data pins `documents`
/// (key and text), exactly as the host hands reviewed documents to a package. Returns
/// `true` inside that child, where the test goes on; in the parent it waits for the
/// child, fails when the child fails or did not run the test, and returns `false`.
/// `test` is the test's full libtest name (for example `tests::my_test`).
pub fn with_documents(test: &str, documents: &[(&str, &str)]) -> bool {
    let env = kyubi_sink_process::data::ENV;
    if std::env::var_os(env).is_some() {
        return true;
    }
    let directory = tempfile::tempdir().expect("temporary folder for package data");
    let mut pins = BTreeMap::new();
    for (key, text) in documents {
        let path = directory.path().join(key);
        std::fs::write(&path, text).expect("package data document written");
        let sha256 = sha2::Sha256::digest(text.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        pins.insert(
            *key,
            kyubi_fs::PinnedText {
                path,
                sha256,
                bytes: std::num::NonZeroUsize::new(text.len()).expect("nonempty document"),
            },
        );
    }
    let output = std::process::Command::new(std::env::current_exe().expect("test binary"))
        .args(["--exact", test, "--nocapture", "--test-threads=1"])
        .env(
            env,
            serde_json::to_string(&pins).expect("package data envelope"),
        )
        .output()
        .expect("child test started");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains("1 passed"),
        "{test} with package data failed:\n{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    false
}
