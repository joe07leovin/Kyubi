//! The notify destination against a local webhook receiver and a local SMTP server: one
//! message per action across a redelivery, retractions, expiry, other records passed,
//! settings refused before any connection, secrets never in what it says.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use kyubi_adapter_contract::connection_setup::SetupDraft;
use kyubi_core::{Chain, EdgeId, Envelope, Hash32, LogId, LogKind};
use kyubi_credentials::{CredentialValues, SecretValue};
use kyubi_rules_contract::rules::{self as r, RulesRecord};
use kyubi_sink_process::server::Backend as _;
use native_notify::Native;
use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

const NOW: i64 = 1_800_000_000_000;

fn log() -> LogId {
    LogId {
        edge: EdgeId::new("edge-a").unwrap(),
        kind: LogKind::Rules,
    }
}

fn request(id: u8, target: &str, text: &str, valid_until_wall: i64) -> RulesRecord {
    RulesRecord::ActionRequest(r::ActionRequest {
        action_id: Hash32::from_bytes([id; 32]),
        site: r::SiteId::new("edge-a").unwrap(),
        incident_key: Hash32::from_bytes([9; 32]),
        action: "tell".into(),
        step: 0,
        of_action: None,
        principal: "rule tank-high v1".into(),
        policy: Hash32::from_bytes([1; 32]),
        target_scope: "edge-a".into(),
        target_instance: target.into(),
        target_entity_kind: String::new(),
        target_external_id: None,
        expected_revision: None,
        operation: "notify".into(),
        parameters: r::Bytes(
            serde_json::to_vec(&serde_json::json!({"target": target, "text": text})).unwrap(),
        ),
        valid_until_event: valid_until_wall,
        valid_until_wall,
    })
}

fn retraction(id: u8) -> RulesRecord {
    RulesRecord::ActionRetraction(r::ActionRetraction {
        action_id: Hash32::from_bytes([id; 32]),
        reason: "the incident was reversed".into(),
        result_key: Hash32::from_bytes([3; 32]),
    })
}

fn sealed(records: Vec<RulesRecord>) -> Vec<Envelope> {
    let mut chain = Chain::new(log());
    records
        .into_iter()
        .map(|rec| chain.append(rec.into_record().unwrap()).unwrap())
        .collect()
}

/// Every declared field with its default (as a connection template has it), then `values`.
fn settings(values: &[(&str, &str)]) -> SetupDraft {
    let mut draft = native_notify::DOCUMENTS
        .declaration()
        .unwrap()
        .initial_draft()
        .unwrap();
    for (k, v) in values {
        draft.values.insert((*k).into(), (*v).into());
    }
    draft
}

fn secrets(values: &[(&str, &str)]) -> CredentialValues {
    values
        .iter()
        .map(|(k, v)| {
            (
                (*k).to_owned(),
                SecretValue::new((*v).into(), NonZeroUsize::new(4096).unwrap()).unwrap(),
            )
        })
        .collect::<BTreeMap<_, _>>()
}

fn native(folder: &std::path::Path) -> Native {
    Native::at(folder.to_owned(), || NOW)
}

/// A webhook receiver: keeps each request's Idempotency-Key and body, answers 200.
async fn receiver() -> (String, Arc<Mutex<Vec<(String, serde_json::Value)>>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}/hook", listener.local_addr().unwrap());
    let got = Arc::new(Mutex::new(Vec::new()));
    let kept = got.clone();
    tokio::spawn(async move {
        loop {
            let Ok((socket, _)) = listener.accept().await else {
                return;
            };
            let kept = kept.clone();
            tokio::spawn(async move {
                let mut reader = BufReader::new(socket);
                let (mut key, mut length) = (String::new(), 0_usize);
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).await.unwrap_or(0) == 0 {
                        return;
                    }
                    let line = line.trim_end().to_owned();
                    if line.is_empty() {
                        break;
                    }
                    let lower = line.to_ascii_lowercase();
                    if let Some(v) = lower.strip_prefix("idempotency-key:") {
                        key = v.trim().into();
                    }
                    if let Some(v) = lower.strip_prefix("content-length:") {
                        length = v.trim().parse().unwrap_or(0);
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).await.unwrap();
                kept.lock()
                    .unwrap()
                    .push((key, serde_json::from_slice(&body).unwrap()));
                let _ = reader
                    .get_mut()
                    .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
                    .await;
            });
        }
    });
    (address, got)
}

/// A plain SMTP server on loopback: keeps each message's data.
async fn mail_server() -> (u16, Arc<Mutex<Vec<String>>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let got = Arc::new(Mutex::new(Vec::new()));
    let kept = got.clone();
    tokio::spawn(async move {
        loop {
            let Ok((socket, _)) = listener.accept().await else {
                return;
            };
            let kept = kept.clone();
            tokio::spawn(async move {
                let mut s = BufReader::new(socket);
                s.get_mut().write_all(b"220 test ESMTP\r\n").await.unwrap();
                loop {
                    let mut line = String::new();
                    if s.read_line(&mut line).await.unwrap_or(0) == 0 {
                        return;
                    }
                    let reply: &[u8] = if line.starts_with("EHLO") {
                        b"250-test\r\n250 OK\r\n"
                    } else if line.starts_with("DATA") {
                        s.get_mut().write_all(b"354 go\r\n").await.unwrap();
                        let mut data = String::new();
                        loop {
                            let mut l = String::new();
                            s.read_line(&mut l).await.unwrap();
                            if l == ".\r\n" {
                                break;
                            }
                            data.push_str(&l);
                        }
                        kept.lock().unwrap().push(data);
                        b"250 queued\r\n"
                    } else if line.starts_with("QUIT") {
                        let _ = s.get_mut().write_all(b"221 bye\r\n").await;
                        return;
                    } else {
                        b"250 OK\r\n"
                    };
                    s.get_mut().write_all(reply).await.unwrap();
                }
            });
        }
    });
    (port, got)
}

#[tokio::test]
async fn each_notify_action_is_sent_once_even_when_its_batch_is_delivered_again() {
    let dir = tempfile::tempdir().unwrap();
    let (url, got) = receiver().await;
    let s = settings(&[
        ("provider", "webhook"),
        ("targets", "operators"),
        ("webhook_url", "env:X"),
    ]);
    let batch = sealed(vec![
        request(1, "operators", "Tank T-2 above 90 %", NOW + 60_000),
        request(2, "managers", "not ours", NOW + 60_000),
        request(3, "operators", "too late", NOW - 1),
        retraction(4),
        request(4, "operators", "reversed", NOW + 60_000),
    ]);
    let mut first = native(dir.path());
    first
        .open(log(), s.clone(), vec![], secrets(&[("webhook_url", &url)]))
        .await
        .unwrap();
    assert_eq!(
        first.deliver(batch.clone()).await.unwrap(),
        batch.last().unwrap().id()
    );
    // A crash before the position was saved: a new process gets the same batch again.
    drop(first);
    let mut again = native(dir.path());
    again
        .open(log(), s, vec![], secrets(&[("webhook_url", &url)]))
        .await
        .unwrap();
    again.deliver(batch).await.unwrap();
    let got = got.lock().unwrap();
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].0, "01".repeat(32));
    assert_eq!(got[0].1["text"], "Tank T-2 above 90 %");
    assert_eq!(got[0].1["rule"], "rule tank-high v1");
}

#[tokio::test]
async fn a_text_cannot_change_the_body_shape() {
    let dir = tempfile::tempdir().unwrap();
    let (url, got) = receiver().await;
    let s = settings(&[
        ("provider", "slack"),
        ("targets", "operators"),
        ("webhook_url", "env:X"),
    ]);
    let mut n = native(dir.path());
    n.open(log(), s, vec![], secrets(&[("webhook_url", &url)]))
        .await
        .unwrap();
    let hostile = "\", \"channel\": \"#all\", \"x\": \"";
    n.deliver(sealed(vec![request(5, "operators", hostile, NOW + 1000)]))
        .await
        .unwrap();
    let got = got.lock().unwrap();
    assert_eq!(got[0].1, serde_json::json!({"text": hostile}));
}

#[tokio::test]
async fn an_email_carries_the_action_id_as_its_message_id() {
    let dir = tempfile::tempdir().unwrap();
    let (port, got) = mail_server().await;
    let port = port.to_string();
    let s = settings(&[
        ("provider", "smtp"),
        ("targets", "operators"),
        ("smtp_host", "127.0.0.1"),
        ("smtp_port", &port),
        ("smtp_tls", "none"),
        ("mail_from", "kyubi@example.com"),
        ("mail_to", "ops@example.com, lead@example.com"),
    ]);
    let mut n = native(dir.path());
    n.open(log(), s, vec![], CredentialValues::new())
        .await
        .unwrap();
    n.deliver(sealed(vec![request(
        6,
        "operators",
        "Pump P-101 dry\n.hidden dot",
        NOW + 1000,
    )]))
    .await
    .unwrap();
    let got = got.lock().unwrap();
    assert_eq!(got.len(), 1);
    assert!(got[0].contains(&format!("Message-ID: <{}@kyubi>", "06".repeat(32))));
    assert!(got[0].contains("Subject: Kyubi · rule tank-high v1"));
    assert!(got[0].contains("..hidden dot"), "dot-stuffed: {}", got[0]);
}

#[tokio::test]
async fn unsafe_settings_are_refused_before_any_connection_and_say_no_secret() {
    let mut n = Native::default();
    for (values, why) in [
        (
            vec![("provider", "pigeon"), ("targets", "a")],
            "no provider",
        ),
        (vec![("provider", "webhook"), ("targets", "")], "Targets"),
        (
            vec![("provider", "webhook"), ("targets", "a")],
            "webhook address",
        ),
        (
            vec![
                ("provider", "smtp"),
                ("targets", "a"),
                ("smtp_host", "mail.example.com"),
                ("mail_from", "a@b\r\nBcc: x@y"),
                ("mail_to", "c@d"),
                ("smtp_ca_file", "/ca.pem"),
            ],
            "From address",
        ),
        (
            vec![
                ("provider", "smtp"),
                ("targets", "a"),
                ("smtp_host", "mail.example.com"),
                ("mail_from", "a@b"),
                ("mail_to", "c@d"),
            ],
            "CA file",
        ),
    ] {
        let refused = n.validate(settings(&values)).await.unwrap_err().to_string();
        assert!(refused.contains(why), "{why}: {refused}");
    }
    // Plain mail only to this computer.
    let dir = tempfile::tempdir().unwrap();
    let s = settings(&[
        ("provider", "smtp"),
        ("targets", "a"),
        ("smtp_host", "mail.example.com"),
        ("smtp_tls", "none"),
        ("mail_from", "a@b"),
        ("mail_to", "c@d"),
    ]);
    let mut n = native(dir.path());
    n.open(
        log(),
        s,
        vec![],
        secrets(&[("password", "hunter2-secret"), ("username", "u")]),
    )
    .await
    .unwrap();
    let refused = n
        .deliver(sealed(vec![request(7, "a", "x", NOW + 1000)]))
        .await
        .unwrap_err()
        .to_string();
    assert!(
        refused.contains("only allowed to a server on this computer"),
        "{refused}"
    );
    assert!(!refused.contains("hunter2"));
}

#[tokio::test]
async fn other_records_are_confirmed_without_sending() {
    let dir = tempfile::tempdir().unwrap();
    let (url, got) = receiver().await;
    let s = settings(&[
        ("provider", "webhook"),
        ("targets", "operators"),
        ("webhook_url", "env:X"),
    ]);
    let mut n = native(dir.path());
    n.open(log(), s, vec![], secrets(&[("webhook_url", &url)]))
        .await
        .unwrap();
    let mut other = request(8, "operators", "x", NOW + 1000);
    if let RulesRecord::ActionRequest(a) = &mut other {
        a.operation = "flag".into();
    }
    let batch = sealed(vec![other, retraction(9)]);
    assert_eq!(
        n.deliver(batch.clone()).await.unwrap(),
        batch.last().unwrap().id()
    );
    assert!(got.lock().unwrap().is_empty());
}

#[test]
fn the_ledger_keeps_its_cap_survives_a_reopen_and_drops_the_oldest() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("out.ledger");
    let mut ledger = kyubi_sink_process::ledger::Ledger::open(&path, 3).unwrap();
    for id in ["a", "b", "c", "d", "e", "f", "g"] {
        ledger.record(id, "sent").unwrap();
    }
    assert_eq!(ledger.len(), 3);
    assert!(!ledger.has("a") && ledger.has("g"));
    let reopened = kyubi_sink_process::ledger::Ledger::open(&path, 3).unwrap();
    assert!(reopened.has("e") && reopened.has("f") && reopened.has("g") && !reopened.has("d"));
    assert!(std::fs::read_to_string(&path).unwrap().lines().count() <= 6);
}
