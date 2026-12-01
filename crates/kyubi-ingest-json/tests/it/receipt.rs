//! Recovery acknowledgement guards against advancing an unrelated page.
#![allow(clippy::unwrap_used)]
use kyubi_adapter_contract::submission::DeliveryKey;
use kyubi_ingest_json::receipt::{AcceptedReceipt, ReceiptError};
use serde_json::{Value, json};
use std::num::NonZeroUsize;

fn key() -> DeliveryKey {
    let submission = kyubi_ingest_json::decode(include_bytes!(
        "../../../../fixtures/business/submission-v1.json"
    ))
    .unwrap();
    DeliveryKey {
        identity: submission.identity.digest(),
        content: submission.content_digest,
    }
}
fn fixture() -> Value {
    json!({"version":1,"durable":true,"identity_digest":key().identity.to_string(),
        "content_digest":key().content.to_string(),"record_ref":{"log":"demo/raw","seq":7},
        "record_hash":"ab".repeat(32)})
}
fn decode(value: &Value) -> Result<AcceptedReceipt, ReceiptError> {
    AcceptedReceipt::decode(
        &serde_json::to_vec(value).unwrap(),
        key(),
        NonZeroUsize::new(8192).unwrap(),
    )
}
#[test]
fn exact_ack_and_repeated_ack_preserve_sealed_reference() {
    let accepted = decode(&fixture()).unwrap();
    assert_eq!(accepted.record.to_string(), "demo/raw#7");
    accepted.check_repeat(&decode(&fixture()).unwrap()).unwrap();
    for (field, replacement) in [
        ("record_hash", json!("cd".repeat(32))),
        ("record_ref", json!({"log":"other/raw","seq":7})),
        ("record_ref", json!({"log":"demo/raw","seq":8})),
    ] {
        let mut changed = fixture();
        changed[field] = replacement;
        assert_eq!(
            decode(&changed).unwrap().check_repeat(&accepted),
            Err(ReceiptError::Changed)
        );
    }
}
#[test]
fn mismatched_identity_or_content_cannot_acknowledge_retained_bytes() {
    for field in ["identity_digest", "content_digest"] {
        let mut value = fixture();
        value[field] = json!("00".repeat(32));
        assert_eq!(decode(&value), Err(ReceiptError::Mismatch));
    }
}
#[test]
fn malformed_or_non_durable_acknowledgements_fail_closed() {
    for (field, replacement) in [
        ("version", json!(2)),
        ("version", json!(true)),
        ("durable", json!(false)),
        ("record_hash", json!("AB".repeat(32))),
        ("record_ref", json!({"log":"demo/write","seq":7})),
        ("record_ref", json!({"log":"demo/raw","seq":0})),
        ("record_ref", json!({"log":"demo/raw","seq":7,"extra":true})),
        ("record_ref", json!({"log":"demo/raw","seq":7.0})),
    ] {
        let mut value = fixture();
        value[field] = replacement;
        assert_eq!(decode(&value), Err(ReceiptError::Invalid));
    }
    let mut unknown = fixture();
    unknown["secret"] = json!("must not echo");
    assert_eq!(
        decode(&unknown).unwrap_err().to_string(),
        "invalid durable receipt"
    );
    for field in [
        "version",
        "durable",
        "identity_digest",
        "content_digest",
        "record_ref",
        "record_hash",
    ] {
        let mut missing = fixture();
        missing.as_object_mut().unwrap().remove(field);
        assert_eq!(decode(&missing), Err(ReceiptError::Invalid));
    }
}
#[test]
fn duplicate_fields_trailing_documents_and_byte_overflow_are_rejected() {
    let body = serde_json::to_string(&fixture()).unwrap();
    for malformed in [
        body.replacen('{', "{\"durable\":true,", 1),
        body.replace("\"seq\":7", "\"seq\":7,\"seq\":7"),
        format!("{body}{{}}"),
    ] {
        assert_eq!(
            AcceptedReceipt::decode(
                malformed.as_bytes(),
                key(),
                NonZeroUsize::new(8192).unwrap()
            ),
            Err(ReceiptError::Invalid)
        );
    }
    assert_eq!(
        AcceptedReceipt::decode(
            body.as_bytes(),
            key(),
            NonZeroUsize::new(body.len() - 1).unwrap()
        ),
        Err(ReceiptError::Budget)
    );
    assert!(
        AcceptedReceipt::decode(
            body.as_bytes(),
            key(),
            NonZeroUsize::new(body.len()).unwrap()
        )
        .is_ok()
    );
}

#[test]
fn native_receipt_matches_python_outbox_recovery_without_changing_its_format() {
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    let python = std::env::var_os("KYUBI_TEST_PLUGIN_PYTHON")
        .unwrap_or_else(|| panic!("set KYUBI_TEST_PLUGIN_PYTHON to the fixture Python executable"));
    let receipt = fixture();
    decode(&receipt).unwrap();
    let script = r#"
import json, sys, tempfile
from pathlib import Path
sys.path.insert(0, sys.argv[1])
from kyubi_connector.outbox import Outbox
submission = json.loads(Path(sys.argv[2]).read_text())
receipt = json.load(sys.stdin)
with tempfile.TemporaryDirectory(prefix='kyubi-receipt-') as directory:
    path = Path(directory) / 'outbox.db'
    with Outbox(path, scope=submission['scope'], instance=submission['instance']) as box:
        box.stage([submission], expected_checkpoint=None, next_token='next-page')
    # Simulate restart before ACK: original body is still pending.
    with Outbox(path, scope=submission['scope'], instance=submission['instance']) as box:
        assert json.loads(box.next_pending()[2]) == submission
        box.acknowledge(receipt)
    # Simulate restart after ACK but before cursor commit.
    with Outbox(path, scope=submission['scope'], instance=submission['instance']) as box:
        assert box.checkpoint is None and box.has_page
        assert box.next_pending() is None
        box.acknowledge(receipt)
        box.finish()
    with Outbox(path, scope=submission['scope'], instance=submission['instance']) as box:
        assert box.checkpoint == 'next-page' and not box.has_page
print('recovered')
"#;
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut command = Command::new(python);
    command
        .args(["-I", "-c", script])
        .arg(root.join("connectors/python"))
        .arg(root.join("fixtures/business/submission-v1.json"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command.spawn().unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(&serde_json::to_vec(&receipt).unwrap())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "disposable Python recovery fixture failed"
    );
    assert_eq!(
        String::from_utf8(output.stdout).unwrap().trim(),
        "recovered"
    );
}
