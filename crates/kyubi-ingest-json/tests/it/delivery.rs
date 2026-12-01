//! Durable delivery uses exact bytes, bounded receipts and explicit ambiguity.
#![allow(clippy::unwrap_used)]
use kyubi_adapter_contract::submission::DeliveryKey;
use kyubi_ingest_json::{delivery::*, http_read::HttpReadLimits, outbox::*};
use std::{
    net::SocketAddr,
    num::{NonZeroU64, NonZeroUsize},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::oneshot,
};
use tokio_util::sync::CancellationToken;
async fn read_request(socket: &mut tokio::net::TcpStream) -> Vec<u8> {
    let mut request = Vec::new();
    loop {
        request.push(socket.read_u8().await.unwrap());
        assert!(request.len() < 4096);
        if request.ends_with(b"\r\n\r\n") {
            break;
        }
    }
    let header = String::from_utf8(request.clone()).unwrap();
    let length: usize = header
        .lines()
        .find_map(|line| {
            line.to_ascii_lowercase()
                .strip_prefix("content-length: ")
                .map(str::to_owned)
        })
        .unwrap()
        .parse()
        .unwrap();
    assert!(length <= kyubi_ingest_json::MAX_BODY_BYTES);
    let mut payload = vec![0; length];
    socket.read_exact(&mut payload).await.unwrap();
    request.extend(payload);
    request
}
const BODY: &[u8] = include_bytes!("../../../../fixtures/business/submission-v1.json");
fn limits() -> HttpReadLimits {
    HttpReadLimits {
        timeout_ms: NonZeroU64::new(2000).unwrap(),
        response_bytes: NonZeroUsize::new(8192).unwrap(),
        response_header_bytes: NonZeroUsize::new(4096).unwrap(),
        request_target_bytes: NonZeroUsize::new(1024).unwrap(),
        max_in_flight: NonZeroUsize::new(1).unwrap(),
        request_body_bytes: None,
    }
}
fn pending(body: Vec<u8>) -> PendingSubmission {
    let value = kyubi_ingest_json::decode(&body).unwrap();
    PendingSubmission {
        key: DeliveryKey {
            identity: value.identity.digest(),
            content: value.content_digest,
        },
        body,
    }
}
fn receipt(key: DeliveryKey) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({"version":1,"durable":true,"identity_digest":key.identity.to_string(),"content_digest":key.content.to_string(),"record_ref":{"log":"demo/raw","seq":7},"record_hash":"ab".repeat(32)})).unwrap()
}
async fn fixture(
    status: u16,
    body: Vec<u8>,
    lose_reply: bool,
) -> (
    SocketAddr,
    oneshot::Receiver<Vec<u8>>,
    tokio::task::JoinHandle<()>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let (sent, received) = oneshot::channel();
    let task = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut request = Vec::new();
        loop {
            request.push(socket.read_u8().await.unwrap());
            assert!(request.len() < 4096);
            if request.ends_with(b"\r\n\r\n") {
                break;
            }
        }
        let header = String::from_utf8(request.clone()).unwrap();
        let length: usize = header
            .lines()
            .find_map(|line| {
                line.to_ascii_lowercase()
                    .strip_prefix("content-length: ")
                    .map(str::to_owned)
            })
            .unwrap()
            .parse()
            .unwrap();
        let mut payload = vec![0; length];
        socket.read_exact(&mut payload).await.unwrap();
        request.extend(payload);
        sent.send(request).unwrap();
        if !lose_reply {
            let header = format!(
                "HTTP/1.1 {status} Fixture\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            socket.write_all(header.as_bytes()).await.unwrap();
            socket.write_all(&body).await.unwrap();
        }
    });
    (address, received, task)
}
#[tokio::test]
async fn exact_authenticated_submission_and_known_or_ambiguous_replies() {
    let item = pending(BODY.to_vec());
    for (status, body, expected) in [
        (201, receipt(item.key), None),
        (200, receipt(item.key), None),
        (200, b"{}".to_vec(), Some(DeliveryError::Uncertain)),
        (409, b"{}".to_vec(), Some(DeliveryError::Conflict)),
        (401, b"{}".to_vec(), Some(DeliveryError::Refused(401))),
        (302, b"{}".to_vec(), Some(DeliveryError::Refused(302))),
    ] {
        let (address, request, task) = fixture(status, body.clone(), false).await;
        let sender = IngressSender::new(address, "fixture-token".repeat(3), limits()).unwrap();
        let result = sender.send(&item, &CancellationToken::new()).await;
        if let Some(error) = expected {
            assert_eq!(result, Err(error));
        } else {
            assert_eq!(result.unwrap(), body);
        }
        let request = request.await.unwrap();
        let boundary = request
            .windows(4)
            .position(|part| part == b"\r\n\r\n")
            .unwrap()
            + 4;
        assert_eq!(&request[boundary..], BODY);
        let header = String::from_utf8(request[..boundary].to_vec())
            .unwrap()
            .to_ascii_lowercase();
        assert!(header.starts_with("post /business/v1/observations http/1.1\r\n"));
        assert!(
            header.contains("authorization: bearer fixture-tokenfixture-tokenfixture-token\r\n")
        );
        task.await.unwrap();
    }
}
#[tokio::test]
async fn lost_reply_and_pre_cancelled_attempt_never_claim_success() {
    let item = pending(BODY.to_vec());
    let (address, request, task) = fixture(201, Vec::new(), true).await;
    let sender = IngressSender::new(address, "fixture-token".repeat(3), limits()).unwrap();
    assert_eq!(
        sender.send(&item, &CancellationToken::new()).await,
        Err(DeliveryError::Uncertain)
    );
    request.await.unwrap();
    task.await.unwrap();
    let stop = CancellationToken::new();
    stop.cancel();
    assert_eq!(
        sender.send(&item, &stop).await,
        Err(DeliveryError::Cancelled)
    );
    assert!(matches!(
        IngressSender::new(
            "192.0.2.1:80".parse().unwrap(),
            "fixture-token".repeat(3),
            limits()
        ),
        Err(DeliveryError::Configuration)
    ));
    assert!(matches!(
        IngressSender::new(address, "short".into(), limits()),
        Err(DeliveryError::Configuration)
    ));
}
fn box_limits() -> OutboxLimits {
    OutboxLimits {
        items: NonZeroUsize::new(5).unwrap(),
        bytes: NonZeroUsize::new(262144).unwrap(),
        receipt_bytes: NonZeroUsize::new(8192).unwrap(),
        database_bytes: NonZeroUsize::new(1048576).unwrap(),
    }
}
#[test]
fn recovery_retains_partial_page_and_only_commits_after_the_last_receipt() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("outbox.db");
    let mut document: serde_json::Value = serde_json::from_slice(BODY).unwrap();
    document["external_id"] = serde_json::json!("second-resource");
    let second = serde_json::to_vec(&document).unwrap();
    let mut box_ = Outbox::open(&path, "plant-a", "cmms-1", box_limits()).unwrap();
    box_.stage([BODY, second.as_slice()], None, Some("after-both"))
        .unwrap();
    let mut attempts = 0;
    let result = recover_page(
        &mut box_,
        |item| {
            attempts += 1;
            if attempts == 1 {
                Ok(receipt(item.key))
            } else {
                Err(DeliveryError::Uncertain)
            }
        },
        || false,
    );
    assert_eq!(result, Err(DeliveryError::Uncertain));
    assert_eq!(box_.checkpoint().unwrap(), None);
    drop(box_);
    let mut box_ = Outbox::open(&path, "plant-a", "cmms-1", box_limits()).unwrap();
    assert_eq!(box_.next_pending().unwrap().unwrap().body, second);
    assert_eq!(
        recover_page(
            &mut box_,
            |_| panic!("must not send after cancellation"),
            || true
        ),
        Err(DeliveryError::Cancelled)
    );
    assert_eq!(
        recover_page(&mut box_, |_| Err(DeliveryError::Conflict), || false),
        Err(DeliveryError::Conflict)
    );
    assert_eq!(box_.checkpoint().unwrap(), None);
    let report = recover_page(&mut box_, |item| Ok(receipt(item.key)), || false).unwrap();
    assert_eq!(
        report,
        RecoveryReport {
            acknowledged: 1,
            completed: true
        }
    );
    assert_eq!(box_.checkpoint().unwrap().as_deref(), Some("after-both"));
    let report = recover_page(&mut box_, |_| panic!("no page must not send"), || false).unwrap();
    assert!(!report.completed);
}
#[test]
fn cancellation_after_sender_completion_retains_unacknowledged_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let mut box_ = Outbox::open(
        &dir.path().join("outbox.db"),
        "plant-a",
        "cmms-1",
        box_limits(),
    )
    .unwrap();
    box_.stage([BODY], None, Some("not-yet")).unwrap();
    let stop = std::cell::Cell::new(false);
    let result = recover_page(
        &mut box_,
        |item| {
            stop.set(true);
            Ok(receipt(item.key))
        },
        || stop.get(),
    );
    assert_eq!(result, Err(DeliveryError::Uncertain));
    assert_eq!(box_.next_pending().unwrap().unwrap().body, BODY);
    assert_eq!(box_.checkpoint().unwrap(), None);
}

#[tokio::test]
async fn in_flight_cancellation_is_uncertain_and_releases_request_capacity() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let (received, request_received) = oneshot::channel();
    let (release, wait_release) = oneshot::channel();
    let item = pending(BODY.to_vec());
    let reply = receipt(item.key);
    let task = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        read_request(&mut socket).await;
        received.send(()).unwrap();
        wait_release.await.unwrap();
        drop(socket);
        let (mut socket, _) = listener.accept().await.unwrap();
        read_request(&mut socket).await;
        let header = format!(
            "HTTP/1.1 201 Created\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            reply.len()
        );
        socket.write_all(header.as_bytes()).await.unwrap();
        socket.write_all(&reply).await.unwrap();
    });
    let sender = std::sync::Arc::new(
        IngressSender::new(address, "fixture-token".repeat(3), limits()).unwrap(),
    );
    let stop = CancellationToken::new();
    let sending = {
        let sender = sender.clone();
        let stop = stop.clone();
        tokio::spawn(async move { sender.send(&item, &stop).await })
    };
    request_received.await.unwrap();
    stop.cancel();
    assert_eq!(sending.await.unwrap(), Err(DeliveryError::Uncertain));
    release.send(()).unwrap();
    sender
        .send(&pending(BODY.to_vec()), &CancellationToken::new())
        .await
        .unwrap();
    task.await.unwrap();
}
