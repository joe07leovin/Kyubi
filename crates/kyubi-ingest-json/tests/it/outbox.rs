//! Disposable native/Python recovery tests. No production database is opened.
#![allow(clippy::unwrap_used)]
use kyubi_adapter_contract::submission::DeliveryKey;
use kyubi_ingest_json::outbox::{Outbox, OutboxError, OutboxLimits};
use serde_json::json;
use std::{num::NonZeroUsize, path::Path, process::Command};

const BODY: &[u8] = include_bytes!("../../../../fixtures/business/submission-v1.json");
fn limits() -> OutboxLimits {
    OutboxLimits {
        items: NonZeroUsize::new(5).unwrap(),
        bytes: NonZeroUsize::new(262144).unwrap(),
        receipt_bytes: NonZeroUsize::new(8192).unwrap(),
        database_bytes: NonZeroUsize::new(1048576).unwrap(),
    }
}
fn open(path: &Path) -> Outbox {
    Outbox::open(path, "plant-a", "cmms-1", limits()).unwrap()
}
fn key() -> DeliveryKey {
    let value = kyubi_ingest_json::decode(BODY).unwrap();
    DeliveryKey {
        identity: value.identity.digest(),
        content: value.content_digest,
    }
}
fn receipt(seq: u64) -> Vec<u8> {
    serde_json::to_vec(&json!({"version":1,"durable":true,"identity_digest":key().identity.to_string(),"content_digest":key().content.to_string(),"record_ref":{"log":"demo/raw","seq":seq},"record_hash":"ab".repeat(32)})).unwrap()
}
#[test]
fn native_reopen_preserves_exact_bytes_and_requires_all_immutable_receipts() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("outbox.db");
    let mut box_ = open(&path);
    box_.stage([BODY], None, Some("next-page")).unwrap();
    assert_eq!(box_.finish(), Err(OutboxError::Incomplete));
    assert_eq!(box_.stage([BODY], None, None), Err(OutboxError::Stale));
    drop(box_);
    let mut box_ = open(&path);
    assert_eq!(box_.checkpoint().unwrap(), None);
    assert_eq!(box_.next_pending().unwrap().unwrap().body, BODY);
    box_.acknowledge(key(), &receipt(7)).unwrap();
    drop(box_);
    let mut box_ = open(&path);
    assert!(box_.has_page().unwrap());
    assert_eq!(box_.checkpoint().unwrap(), None);
    assert!(box_.next_pending().unwrap().is_none());
    box_.acknowledge(key(), &receipt(7)).unwrap();
    assert_eq!(
        box_.acknowledge(key(), &receipt(8)),
        Err(OutboxError::Changed)
    );
    box_.finish().unwrap();
    drop(box_);
    let mut box_ = open(&path);
    assert_eq!(box_.checkpoint().unwrap().as_deref(), Some("next-page"));
    assert!(!box_.has_page().unwrap());
    box_.stage(std::iter::empty(), Some("next-page"), None)
        .unwrap();
    box_.finish().unwrap();
    assert_eq!(box_.checkpoint().unwrap(), None);
}
#[test]
fn owner_binding_budget_and_corruption_fail_without_discarding_the_page() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("outbox.db");
    let mut box_ = open(&path);
    assert!(matches!(
        Outbox::open(&path, "plant-a", "cmms-1", limits()),
        Err(OutboxError::Busy)
    ));
    box_.stage([BODY], None, Some("keep-me")).unwrap();
    drop(box_);
    assert!(matches!(
        Outbox::open(&path, "plant-a", "other", limits()),
        Err(OutboxError::Invalid)
    ));
    let mut small = limits();
    small.bytes = NonZeroUsize::new(128).unwrap();
    small.receipt_bytes = small.bytes;
    assert!(matches!(
        Outbox::open(&path, "plant-a", "cmms-1", small),
        Err(OutboxError::Budget)
    ));
    assert_eq!(open(&path).next_pending().unwrap().unwrap().body, BODY);
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute("UPDATE pending SET content=?", ["00".repeat(32)])
        .unwrap();
    drop(db);
    assert!(matches!(
        Outbox::open(&path, "plant-a", "cmms-1", limits()),
        Err(OutboxError::Invalid)
    ));
    let db = rusqlite::Connection::open(&path).unwrap();
    let retained: Vec<u8> = db
        .query_row("SELECT body FROM pending", [], |r| r.get(0))
        .unwrap();
    assert_eq!(retained, BODY);
}
#[test]
fn bounded_scan_and_sqlite_full_leave_no_partial_page_or_cursor_advance() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("outbox.db");
    let mut config = limits();
    config.database_bytes = NonZeroUsize::new(32768).unwrap();
    let mut box_ = Outbox::open(&path, "plant-a", "cmms-1", config).unwrap();
    assert_eq!(
        box_.stage(std::iter::repeat_n(BODY, 6), None, None),
        Err(OutboxError::Budget)
    );
    let mut large = vec![b' '; 65536];
    large.extend_from_slice(BODY);
    assert_eq!(
        box_.stage([large.as_slice()], None, Some("must-not-advance")),
        Err(OutboxError::Storage)
    );
    assert!(!box_.has_page().unwrap());
    assert_eq!(box_.checkpoint().unwrap(), None);
    box_.stage([BODY], None, Some("fits")).unwrap();
    assert_eq!(box_.next_pending().unwrap().unwrap().body, BODY);
}
#[test]
fn duplicate_scan_uses_unique_byte_budget_and_accepts_non_cmms_identities() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = limits();
    config.bytes = NonZeroUsize::new(BODY.len()).unwrap();
    config.receipt_bytes = NonZeroUsize::new(BODY.len()).unwrap();
    let mut box_ = Outbox::open(&dir.path().join("one.db"), "plant-a", "cmms-1", config).unwrap();
    box_.stage(std::iter::repeat_n(BODY, 5), None, None)
        .unwrap();
    assert_eq!(box_.next_pending().unwrap().unwrap().body, BODY);
    let mut document: serde_json::Value = serde_json::from_slice(BODY).unwrap();
    document["scope"] = json!("commercial-europe");
    document["instance"] = json!("crm-contacts");
    document["entity_kind"] = json!("contact");
    document["external_id"] = json!("客户-42");
    let body = serde_json::to_vec(&document).unwrap();
    let mut other = Outbox::open(
        &dir.path().join("two.db"),
        "commercial-europe",
        "crm-contacts",
        limits(),
    )
    .unwrap();
    other
        .stage([body.as_slice()], None, Some("opaque-cursor"))
        .unwrap();
    drop(other);
    let other = Outbox::open(
        &dir.path().join("two.db"),
        "commercial-europe",
        "crm-contacts",
        limits(),
    )
    .unwrap();
    assert_eq!(other.next_pending().unwrap().unwrap().body, body);
}
fn python(path: &Path, script: &str, args: &[&Path]) -> Option<std::process::Output> {
    let executable = std::env::var_os("KYUBI_TEST_PLUGIN_PYTHON")
        .unwrap_or_else(|| panic!("set KYUBI_TEST_PLUGIN_PYTHON to the fixture Python executable"));
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let output = Command::new(executable)
        .args(["-I", "-c", script])
        .arg(root.join("connectors/python"))
        .arg(path)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "disposable Python outbox fixture failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Some(output)
}
#[test]
fn python_and_native_share_owner_fencing_and_recover_in_both_directions() {
    assert!(
        std::env::var_os("KYUBI_TEST_PLUGIN_PYTHON").is_some(),
        "set KYUBI_TEST_PLUGIN_PYTHON to the fixture Python executable"
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("outbox.db");
    let source = dir.path().join("submission.json");
    let ack = dir.path().join("receipt.json");
    std::fs::write(&source, BODY).unwrap();
    std::fs::write(&ack, receipt(7)).unwrap();
    let box_ = open(&path);
    python(
        &path,
        r#"
import sys
sys.path.insert(0,sys.argv[1])
from kyubi_connector.outbox import Outbox,OutboxError
try:
    with Outbox(sys.argv[2],scope='plant-a',instance='cmms-1'): pass
except OutboxError: pass
else: raise AssertionError('native ownership was not fenced')
"#,
        &[],
    )
    .unwrap();
    drop(box_);
    let executable = std::env::current_exe().unwrap();
    python(
        &path,
        r#"
import os,subprocess,sys
sys.path.insert(0,sys.argv[1])
from kyubi_connector.outbox import Outbox
with Outbox(sys.argv[2],scope='plant-a',instance='cmms-1'):
    env=dict(os.environ,KYUBI_OUTBOX_CHILD_PATH=sys.argv[2],KYUBI_OUTBOX_CHILD_MODE='busy')
    subprocess.run([sys.argv[3],'--ignored','--exact',sys.argv[4]],env=env,check=True,timeout=30)
"#,
        &[&executable, Path::new(&own_test!("outbox_process_helper"))],
    )
    .unwrap();
    let output = python(&path,r#"
import json,sys
from pathlib import Path
sys.path.insert(0,sys.argv[1])
from kyubi_connector.outbox import Outbox
with Outbox(sys.argv[2],scope='plant-a',instance='cmms-1') as box:
    box.stage([json.loads(Path(sys.argv[3]).read_bytes())],expected_checkpoint=None,next_token='from-python')
    sys.stdout.buffer.write(box.next_pending()[2])
"#,&[&source]).unwrap();
    let mut box_ = open(&path);
    assert_eq!(box_.next_pending().unwrap().unwrap().body, output.stdout);
    box_.acknowledge(key(), &receipt(7)).unwrap();
    drop(box_);
    python(
        &path,
        r#"
import json,sys
from pathlib import Path
sys.path.insert(0,sys.argv[1])
from kyubi_connector.outbox import Outbox
with Outbox(sys.argv[2],scope='plant-a',instance='cmms-1') as box:
    assert box.checkpoint is None and box.has_page and box.next_pending() is None
    box.acknowledge(json.loads(Path(sys.argv[3]).read_bytes()))
    box.finish()
"#,
        &[&ack],
    )
    .unwrap();
    let mut box_ = open(&path);
    assert_eq!(box_.checkpoint().unwrap().as_deref(), Some("from-python"));
    box_.stage([BODY], Some("from-python"), Some("from-native"))
        .unwrap();
    drop(box_);
    python(
        &path,
        r#"
import json,sys
from pathlib import Path
sys.path.insert(0,sys.argv[1])
from kyubi_connector.outbox import Outbox
with Outbox(sys.argv[2],scope='plant-a',instance='cmms-1') as box:
    assert box.checkpoint=='from-python' and box.has_page
    assert box.next_pending()[2]==Path(sys.argv[3]).read_bytes()
    box.acknowledge(json.loads(Path(sys.argv[4]).read_bytes()))
    box.finish()
"#,
        &[&source, &ack],
    )
    .unwrap();
    assert_eq!(
        open(&path).checkpoint().unwrap().as_deref(),
        Some("from-native")
    );
}

#[test]
#[ignore = "child entrypoint; exercised by the parent crash tests"]
fn outbox_process_helper() {
    let path = std::env::var_os("KYUBI_OUTBOX_CHILD_PATH")
        .unwrap_or_else(|| panic!("child entrypoint requires its parent fixture environment"));
    let path = Path::new(&path);
    match std::env::var("KYUBI_OUTBOX_CHILD_MODE").unwrap().as_str() {
        "busy" => assert!(matches!(
            Outbox::open(path, "plant-a", "cmms-1", limits()),
            Err(OutboxError::Busy)
        )),
        "stage-exit" => {
            let mut box_ = open(path);
            box_.stage([BODY], None, Some("after-process-exit"))
                .unwrap();
            std::process::exit(0);
        }
        "ack-exit" => {
            let mut box_ = open(path);
            box_.acknowledge(key(), &receipt(7)).unwrap();
            std::process::exit(0);
        }
        _ => panic!("unknown disposable child mode"),
    }
}
#[test]
fn process_exit_releases_owner_and_preserves_committed_page_then_ack() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("outbox.db");
    for mode in ["stage-exit", "ack-exit"] {
        let output = Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", &*own_test!("outbox_process_helper")])
            .env("KYUBI_OUTBOX_CHILD_PATH", &path)
            .env("KYUBI_OUTBOX_CHILD_MODE", mode)
            .output()
            .unwrap();
        assert!(output.status.success(), "disposable outbox child failed");
        let box_ = open(&path);
        assert_eq!(box_.checkpoint().unwrap(), None);
        assert!(box_.has_page().unwrap());
        assert_eq!(box_.next_pending().unwrap().is_some(), mode == "stage-exit");
    }
    let mut box_ = open(&path);
    box_.finish().unwrap();
    assert_eq!(
        box_.checkpoint().unwrap().as_deref(),
        Some("after-process-exit")
    );
}
