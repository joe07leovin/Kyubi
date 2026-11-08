//! Normal read-only gateway entry point over disposable configuration and policy state.
#![allow(clippy::unwrap_used)]
use kyubi_core::{ActorId, TimestampMs, configuration::*};
use std::{
    num::NonZeroUsize,
    path::Path,
    process::{Command, Output},
};

fn describe(config: &Path, database: Option<&Path>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_kyubi-gateway"));
    command.arg("--config").arg(config).arg("--describe");
    if let Some(path) = database {
        command.arg("--settings-database").arg(path);
    }
    command.output().unwrap()
}
fn fixture(root: &Path) -> Vec<u8> {
    toml::to_string(&serde_json::json!({
        "edge": "input-check",
        "write_dir": root.join("write"), "raw_dir": root.join("raw"),
        "pki_dir": root.join("pki"), "kill_switch": root.join("kill"),
        "acknowledge_insecure_simulator": true,
        "broker_host": "127.0.0.1", "broker_port": 1883,
        "gateway_user": "gateway", "password_env": "KYUBI_DISPOSABLE_PASSWORD",
        "requesters": ["requester"], "approvers": ["approver"],
        "points": [{
            "alias": "point", "device": "opc-plc",
            "endpoint": "opc.tcp://127.0.0.1:50000",
            "address": "nsu=http://microsoft.com/Opc/OpcPlc/ReferenceTest;s=Scalar_Static_Int16",
            "minimum": -100, "maximum": 100, "max_step": 10,
            "ttl_ms": 1000, "observation_age_ms": 1000,
            "write_timeout_ms": 1000, "confirmation_timeout_ms": 1000
        }]
    }))
    .unwrap()
    .into_bytes()
}
#[test]
fn describe_consumes_reviewed_byte_budget_and_preserves_digest_after_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("gateway.toml");
    let bytes = fixture(dir.path());
    std::fs::write(&config, &bytes).unwrap();
    let old = describe(&config, None);
    assert!(
        old.status.success(),
        "{}",
        String::from_utf8_lossy(&old.stderr)
    );
    let path = dir.path().join("settings.db");
    let mut policy = kyubi_config::bootstrap_policy().unwrap();
    policy.runtime.runtime_input_max_bytes = NonZeroUsize::new(bytes.len() - 1).unwrap();
    let mut store = kyubi_config::Database::open(&path, policy, TimestampMs::new(1)).unwrap();
    let initial = store.snapshot().unwrap();
    drop(store);
    let refused = describe(&config, Some(&path));
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("byte budget"));
    policy.runtime.runtime_input_max_bytes = NonZeroUsize::new(bytes.len()).unwrap();
    store = kyubi_config::Database::open(&path, policy, TimestampMs::new(2)).unwrap();
    let updated = store
        .update(
            initial.revision,
            policy,
            ActorId::new("input-check").unwrap(),
            TimestampMs::new(2),
        )
        .unwrap();
    assert_eq!(
        store.update(
            initial.revision,
            policy,
            ActorId::new("stale-editor").unwrap(),
            TimestampMs::new(3)
        ),
        Err(ConfigurationError::Stale)
    );
    drop(store);
    let admitted = describe(&config, Some(&path));
    assert!(
        admitted.status.success(),
        "{}",
        String::from_utf8_lossy(&admitted.stderr)
    );
    assert_eq!(admitted.stdout, old.stdout);
    assert_eq!(std::fs::read(&config).unwrap(), bytes);
    assert_eq!(
        kyubi_config::Database::read(&path)
            .unwrap()
            .snapshot()
            .unwrap(),
        updated
    );
    for effect in ["write", "raw", "pki", "kill"] {
        assert!(!dir.path().join(effect).exists());
    }
}
#[test]
fn describe_rejects_selected_missing_or_corrupt_store_instead_of_using_defaults() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("gateway.toml");
    std::fs::write(&config, fixture(dir.path())).unwrap();
    let database = dir.path().join("settings.db");
    assert!(!describe(&config, Some(&database)).status.success());
    assert!(!database.exists());
    let corrupt = b"disposable invalid database";
    std::fs::write(&database, corrupt).unwrap();
    assert!(!describe(&config, Some(&database)).status.success());
    assert_eq!(std::fs::read(&database).unwrap(), corrupt);
    assert!(!dir.path().join("write").exists());
}
#[test]
fn describe_never_echoes_invalid_input_and_rejects_nonregular_missing_or_non_utf8() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("invalid.toml");
    for bytes in [
        b"edge = 'redaction-canary'\nedge = 'redaction-canary'\n".as_slice(),
        b"edge = ['redaction-canary']\n",
        b"\xff\xfegateway-canary",
    ] {
        std::fs::write(&config, bytes).unwrap();
        let result = describe(&config, None);
        assert!(!result.status.success());
        let message = String::from_utf8_lossy(&result.stderr);
        assert!(!message.contains("canary"), "{message}");
        assert!(!message.contains("edge ="), "{message}");
        assert_eq!(std::fs::read(&config).unwrap(), bytes);
    }
    assert!(!describe(dir.path(), None).status.success());
    assert!(
        !describe(&dir.path().join("missing.toml"), None)
            .status
            .success()
    );
}
