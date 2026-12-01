//! The MQTT client's certificate checking against a real TLS listener: a broker
//! certificate that is expired, for another name, from an unknown authority, or
//! at the end of a chain longer than the checker's limit is refused with a plain
//! cause; a good one connects, and connections share no secret state.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

use kyubi_mqtt::{BrokerAddr, KokonoeTransport, MqttKokonoeTransportBuilder, TlsOptions};
use kyubi_security::issue::{Identity, KeyUsages, Request};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::{
    self, HandshakeKind,
    pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer},
};

const DAY: Duration = Duration::from_secs(86400);

/// Resident memory on Linux, where the kernel reports it as plain text.
fn resident_bytes() -> Option<usize> {
    let statm = std::fs::read_to_string("/proc/self/statm").ok()?;
    let pages: usize = statm.split_whitespace().nth(1)?.parse().ok()?;
    Some(pages * 4096)
}
/// The tests in this file run one at a time so the counts are theirs alone.
static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn authority(name: &str, issuer: Option<&Identity>) -> Identity {
    let subject = format!("CN={name}");
    Identity::issue(
        &Request {
            subject: &subject,
            not_before: SystemTime::now() - DAY,
            not_after: SystemTime::now() + DAY,
            serial: 0,
            ca: true,
            key_usage: KeyUsages::KeyCertSign | KeyUsages::CRLSign,
            extended: &[],
            dns: &[],
            ips: &[],
            uris: &[],
        },
        2048,
        issuer,
    )
    .unwrap()
}

fn broker_certificate(
    issuer: &Identity,
    dns: &str,
    not_before: SystemTime,
    not_after: SystemTime,
) -> Identity {
    Identity::issue(
        &Request {
            subject: "CN=broker",
            not_before,
            not_after,
            serial: 0,
            ca: false,
            key_usage: KeyUsages::DigitalSignature | KeyUsages::KeyEncipherment,
            extended: &["1.3.6.1.5.5.7.3.1"],
            dns: &[dns],
            ips: &[IpAddr::V4(Ipv4Addr::LOCALHOST)],
            uris: &[],
        },
        2048,
        Some(issuer),
    )
    .unwrap()
}

struct Broker {
    port: u16,
    full: Arc<AtomicUsize>,
    resumed: Arc<AtomicUsize>,
    open: Arc<AtomicUsize>,
}

/// A TLS listener that answers one MQTT CONNECT with CONNACK and then holds the
/// session until the client closes it. `chain` is leaf first.
async fn broker(chain: &[&Identity], key: &Identity) -> Broker {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            chain
                .iter()
                .map(|c| CertificateDer::from(c.certificate_der().to_vec()))
                .collect(),
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(
                key.private_key_der().unwrap().to_vec(),
            )),
        )
        .unwrap();
    let acceptor = TlsAcceptor::from(Arc::new(config));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (full, resumed, open) = Default::default();
    let broker = Broker {
        port,
        full: Arc::clone(&full),
        resumed: Arc::clone(&resumed),
        open: Arc::clone(&open),
    };
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let acceptor = acceptor.clone();
            let (full, resumed, open): (Arc<AtomicUsize>, Arc<AtomicUsize>, Arc<AtomicUsize>) =
                (Arc::clone(&full), Arc::clone(&resumed), Arc::clone(&open));
            tokio::spawn(async move {
                let Ok(mut tls) = acceptor.accept(stream).await else {
                    return;
                };
                match tls.get_ref().1.handshake_kind() {
                    Some(HandshakeKind::Full) => full.fetch_add(1, Ordering::SeqCst),
                    _ => resumed.fetch_add(1, Ordering::SeqCst),
                };
                open.fetch_add(1, Ordering::SeqCst);
                let mut buf = [0u8; 512];
                if tls.read(&mut buf).await.unwrap_or(0) > 0 {
                    let _ = tls.write_all(&[0x20, 0x02, 0x00, 0x00]).await;
                    let _ = tls.flush().await;
                    loop {
                        match tls.read(&mut buf).await {
                            Ok(0) | Err(_) => break,
                            Ok(_) => {}
                        }
                    }
                }
                open.fetch_sub(1, Ordering::SeqCst);
            });
        }
    });
    broker
}

fn transport(port: u16, trusted: &Identity) -> kyubi_mqtt::MqttKokonoeTransport {
    let ca = trusted.certificate_pem().unwrap();
    MqttKokonoeTransportBuilder::new("edge-tls")
        .broker(BrokerAddr::new("localhost", port, true).unwrap())
        .tls(TlsOptions::new(ca.into_bytes()))
        .connect_timeout(Duration::from_secs(5))
        .build()
        .unwrap()
}

async fn refusal(chain: &[&Identity], key: &Identity, trusted: &Identity) -> String {
    let broker = broker(chain, key).await;
    let mut client = transport(broker.port, trusted);
    let error = client
        .connect()
        .await
        .expect_err("the broker must be refused");
    assert!(!client.is_connected());
    assert_eq!(
        broker.open.load(Ordering::SeqCst),
        0,
        "no MQTT session opened"
    );
    error.to_string()
}

#[tokio::test]
async fn broker_certificates_that_fail_the_check_are_refused_with_a_plain_cause() {
    let _serial = SERIAL.lock().await;
    let ca = authority("Kyubi test broker CA", None);
    let now = SystemTime::now();

    // A good certificate connects: the check itself works.
    let good = broker_certificate(&ca, "localhost", now - DAY, now + DAY);
    let broker_up = broker(&[&good], &good).await;
    let mut client = transport(broker_up.port, &ca);
    client.connect().await.unwrap();
    client.disconnect().await.unwrap();

    let expired = broker_certificate(&ca, "localhost", now - 3 * DAY, now - DAY);
    let cause = refusal(&[&expired], &expired, &ca).await;
    assert!(cause.contains("certificate expired"), "{cause}");

    let elsewhere = broker_certificate(&ca, "broker.example", now - DAY, now + DAY);
    let cause = refusal(&[&elsewhere], &elsewhere, &ca).await;
    assert!(cause.contains("not valid for name"), "{cause}");

    let stranger_ca = authority("Unknown CA", None);
    let stranger = broker_certificate(&stranger_ca, "localhost", now - DAY, now + DAY);
    let cause = refusal(&[&stranger], &stranger, &ca).await;
    assert!(
        cause.contains("UnknownIssuer") || cause.contains("unknown issuer"),
        "{cause}"
    );

    // Seven intermediates: one more than the checker allows between leaf and root.
    let mut intermediates = vec![authority("intermediate 1", Some(&ca))];
    for n in 2..=7 {
        let next = authority(&format!("intermediate {n}"), intermediates.last());
        intermediates.push(next);
    }
    let deep = broker_certificate(
        intermediates.last().unwrap(),
        "localhost",
        now - DAY,
        now + DAY,
    );
    let mut chain = vec![&deep];
    chain.extend(intermediates.iter().rev());
    let cause = refusal(&chain, &deep, &ca).await;
    assert!(cause.contains("MaximumPathDepthExceeded"), "{cause}");
}

async fn closed(broker: &Broker) {
    for _ in 0..500 {
        if broker.open.load(Ordering::SeqCst) == 0 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the broker session did not close");
}

/// Resident memory is a property of a whole process, so the load runs in a process of its own: in
/// the crate's shared test process, other tests grow and shrink the same number.
const LOAD_CHILD: &str = "KYUBI_TLS_LOAD_CHILD";

#[test]
fn two_hundred_connections_resume_nothing_and_leave_bounded_memory() {
    let name = own_test!("two_hundred_connections_in_their_own_process");
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name.as_str(), "--ignored", "--nocapture"])
        .env(LOAD_CHILD, "1")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && text.contains("1 passed"),
        "{text}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "run by two_hundred_connections_resume_nothing_and_leave_bounded_memory, in its own process"]
async fn two_hundred_connections_in_their_own_process() {
    assert!(
        std::env::var_os(LOAD_CHILD).is_some(),
        "this test is started by its parent, in a process of its own"
    );
    let _serial = SERIAL.lock().await;
    let ca = authority("Kyubi load CA", None);
    let now = SystemTime::now();
    let good = broker_certificate(&ca, "localhost", now - DAY, now + DAY);
    let broker = broker(&[&good], &good).await;
    let tasks = || {
        tokio::runtime::Handle::current()
            .metrics()
            .num_alive_tasks()
    };
    let (mut baseline_tasks, mut baseline_memory) = (0, None);
    for n in 1..=200 {
        let mut client = transport(broker.port, &ca);
        client.connect().await.unwrap();
        client.disconnect().await.unwrap();
        drop(client);
        closed(&broker).await;
        if n == 20 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            (baseline_tasks, baseline_memory) = (tasks(), resident_bytes());
        }
    }
    tokio::time::sleep(Duration::from_millis(50)).await;
    // Every connection was a full handshake: no ticket or session key was reused.
    assert_eq!(broker.full.load(Ordering::SeqCst), 200);
    assert_eq!(broker.resumed.load(Ordering::SeqCst), 0);
    // Nothing per connection outlives it: no driver or session task is left.
    assert_eq!(tasks(), baseline_tasks);
    // 180 more connections after the warm-up stay within a fixed memory bound.
    if let (Some(before), Some(after)) = (baseline_memory, resident_bytes()) {
        let growth = after.saturating_sub(before);
        assert!(
            growth < 8 * 1024 * 1024,
            "resident memory grew {growth} bytes"
        );
    }
}

#[tokio::test]
async fn hostile_certificate_files_are_refused_bounded_and_without_a_crash() {
    let _serial = SERIAL.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let limit = std::num::NonZeroUsize::new(64 * 1024).unwrap();
    let ca = authority("Kyubi hostile CA", None);
    let ca_path = dir.path().join("ca.pem");
    std::fs::write(&ca_path, ca.certificate_pem().unwrap()).unwrap();
    let now = SystemTime::now();
    let client = broker_certificate(&ca, "client", now - DAY, now + DAY);
    let cert_path = dir.path().join("client.pem");
    std::fs::write(&cert_path, client.certificate_pem().unwrap()).unwrap();
    let key = client.private_key_pem().unwrap().as_bytes().to_vec();
    // The honest files are accepted, so each refusal below is about its input.
    TlsOptions::from_files(&ca_path, Some((&cert_path, key.clone())), limit).unwrap();

    // 1 MB certificate file: refused by size before it is parsed.
    let big = dir.path().join("big.pem");
    let mut bytes = b"-----BEGIN CERTIFICATE-----\n".to_vec();
    bytes.resize(1024 * 1024, b'A');
    std::fs::write(&big, &bytes).unwrap();
    assert!(matches!(
        TlsOptions::from_files(&big, None, limit),
        Err(kyubi_security::Error::Budget)
    ));
    // Even with room for it, it is not a certificate.
    let roomy = std::num::NonZeroUsize::new(2 * 1024 * 1024).unwrap();
    assert!(TlsOptions::from_files(&big, None, roomy).is_err());
    // The transport given those bytes directly refuses them too, without a panic.
    let mut direct = MqttKokonoeTransportBuilder::new("edge-hostile")
        .broker(BrokerAddr::new("localhost", 1, true).unwrap())
        .tls(TlsOptions::new(bytes))
        .connect_timeout(Duration::from_millis(500))
        .build()
        .unwrap();
    assert!(direct.connect().await.is_err());

    // A key file that is not a key.
    for not_a_key in [
        b"not a key".to_vec(),
        client.certificate_pem().unwrap().into_bytes(),
        vec![0u8; 4096],
    ] {
        assert!(matches!(
            TlsOptions::from_files(&ca_path, Some((&cert_path, not_a_key)), limit),
            Err(kyubi_security::Error::Material)
        ));
    }

    // A certificate whose name is full of control characters.
    let control = Identity::issue(
        &Request {
            subject: "CN=\u{1}\u{7}\u{1b}[2Jbroker\u{8}\u{8}",
            not_before: now - DAY,
            not_after: now + DAY,
            serial: 0,
            ca: true,
            key_usage: KeyUsages::KeyCertSign.into(),
            extended: &[],
            dns: &[],
            ips: &[],
            uris: &[],
        },
        2048,
        None,
    )
    .unwrap();
    let control_path = dir.path().join("control.pem");
    std::fs::write(&control_path, control.certificate_pem().unwrap()).unwrap();
    assert!(matches!(
        TlsOptions::from_files(&control_path, None, limit),
        Err(kyubi_security::Error::Material)
    ));
}
