#![allow(clippy::unwrap_used)]
use super::*;
use kyubi_adapter_contract::adapter_capabilities::SetupContext;
use kyubi_security::issue::{Identity, KeyUsages, Request};
use kyubi_security::{Encoding, Material};
use std::{
    path::Path,
    sync::{Arc, atomic::AtomicUsize},
    time::SystemTime,
};
use tokio_rustls::{
    TlsAcceptor,
    rustls::{
        self,
        pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer},
    },
};
fn certificate(name: &str, issuer: Option<&Identity>) -> Identity {
    let subject = format!("CN={name}");
    let leaf = issuer.is_some();
    Identity::issue(
        &Request {
            subject: &subject,
            not_before: SystemTime::now() - Duration::from_secs(60),
            not_after: SystemTime::now() + Duration::from_secs(86400),
            serial: 0,
            ca: !leaf,
            key_usage: if leaf {
                KeyUsages::DigitalSignature | KeyUsages::KeyEncipherment
            } else {
                KeyUsages::KeyCertSign | KeyUsages::CRLSign
            },
            extended: if leaf {
                &["1.3.6.1.5.5.7.3.1", "1.3.6.1.5.5.7.3.2"]
            } else {
                &[]
            },
            dns: if leaf { &["localhost"] } else { &[] },
            ips: if leaf {
                &[std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)]
            } else {
                &[]
            },
            uris: &[],
        },
        2048,
        issuer,
    )
    .unwrap()
}
fn install(directory: &Path, client: &Identity, ca: &Identity) {
    install_files(
        directory,
        client.certificate_der(),
        &client.private_key_der().unwrap(),
        ca.certificate_der(),
    );
}
fn install_files(directory: &Path, certificate: &[u8], key: &[u8], ca: &[u8]) {
    let pki = directory.join("pki");
    std::fs::create_dir_all(pki.join("own/private")).unwrap();
    std::fs::create_dir_all(pki.join("trusted")).unwrap();
    std::fs::write(pki.join("own/cert.der"), certificate).unwrap();
    std::fs::write(pki.join("own/private/key.der"), key).unwrap();
    kyubi_fs::owner_only(&pki.join("own/private/key.der")).unwrap();
    std::fs::write(pki.join("trusted/ca.der"), ca).unwrap();
}
async fn tls_server(
    server: &Identity,
    ca: &Identity,
    tls12: bool,
) -> (simulator::Server, Arc<AtomicUsize>) {
    tls_server_trusting(server, ca.certificate_der(), tls12).await
}
/// A TLS 104 server presenting `server`, accepting clients that chain to `trusted`.
async fn tls_server_trusting(
    server: &Identity,
    trusted: &[u8],
    tls12: bool,
) -> (simulator::Server, Arc<AtomicUsize>) {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut roots = rustls::RootCertStore::empty();
    roots.add(CertificateDer::from(trusted.to_vec())).unwrap();
    let verifier = rustls::server::WebPkiClientVerifier::builder_with_provider(
        Arc::new(roots),
        provider.clone(),
    )
    .build()
    .unwrap();
    let tls12_only = [&rustls::version::TLS12];
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(if tls12 {
            &tls12_only
        } else {
            rustls::DEFAULT_VERSIONS
        })
        .unwrap()
        .with_client_cert_verifier(verifier)
        .with_single_cert(
            vec![CertificateDer::from(server.certificate_der().to_vec())],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(
                server.private_key_der().unwrap().to_vec(),
            )),
        )
        .unwrap();
    let acceptor = TlsAcceptor::from(Arc::new(config));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let refused = Arc::new(AtomicUsize::new(0));
    let rejected = refused.clone();
    let starts = Arc::new(AtomicUsize::new(0));
    let s = starts.clone();
    let interrogations = Arc::new(AtomicUsize::new(0));
    let i = interrogations.clone();
    let task = tokio::spawn(async move {
        let mut children = tokio::task::JoinSet::new();
        while let Ok((stream, _)) = listener.accept().await {
            let acceptor = acceptor.clone();
            let rejected = rejected.clone();
            let s = s.clone();
            let i = i.clone();
            children.spawn(async move {
                match acceptor.accept(stream).await {
                    Ok(socket) => {
                        let _ =
                            simulator::session(socket, simulator::Mode::Live, false, s, i).await;
                    }
                    Err(_) => {
                        rejected.fetch_add(1, Ordering::SeqCst);
                    }
                }
            });
        }
    });
    (
        simulator::Server {
            address,
            starts,
            interrogations,
            task,
        },
        refused,
    )
}
#[tokio::test]
async fn mutual_tls12_and_tls13_read_but_wrong_client_or_server_is_refused() {
    let ca = certificate("good CA", None);
    let server_cert = certificate("server", Some(&ca));
    let client = certificate("client", Some(&ca));
    let other_ca = certificate("other CA", None);
    let wrong = certificate("wrong client", Some(&other_ca));
    for tls12 in [true, false] {
        let (server, refused) = tls_server(&server_cert, &ca, tls12).await;
        let mut d = draft(&server.address);
        d.values.insert("transport".into(), "tls".into());
        d.values.insert("t0_ms".into(), "2000".into());
        let (dir, mut native) = open(d.clone(), SourcePurpose::Collect).await;
        install(dir.path(), &client, &ca);
        let events = until(&mut native, |e| matches!(e, WireEvent::Reading { .. })).await;
        assert!(events.iter().any(|e|matches!(e,WireEvent::Reading{sample,..}if sample.source_time_ms==Some(1767225600000))));
        native.shutdown().await.unwrap();
        assert_eq!(refused.load(Ordering::SeqCst), 0);
        let (dir, mut native) = open(d.clone(), SourcePurpose::Collect).await;
        install(dir.path(), &wrong, &ca);
        let events = until(&mut native, |e| matches!(e, WireEvent::Loss { .. })).await;
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, WireEvent::Reading { .. }))
        );
        tokio::task::yield_now().await;
        assert!(refused.load(Ordering::SeqCst) > 0);
        let (dir, mut native) = open(d.clone(), SourcePurpose::Collect).await;
        install(dir.path(), &client, &other_ca);
        let events = until(&mut native, |e| matches!(e, WireEvent::Loss { .. })).await;
        assert!(events.iter().any(|e| matches!(
            e,
            WireEvent::Notice {
                notice: SourceNotice::ServerCertificateRejected { .. }
            }
        )));
        assert!(dir.path().join("pki/rejected/server.der").exists());
    }
}
#[tokio::test]
async fn identities_made_before_and_after_the_rsa_change_load_and_are_accepted() {
    use kyubi_security::CertificateProfile;
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src/tests/fixtures/identity-made-before-rsa-0.10");
    let made = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(made.path().join("own/private")).unwrap();
    let profile = crate::tls::Profile {
        directory: made.path().to_owned(),
        binding: "test".into(),
    };
    profile
        .generate_identity(std::num::NonZeroU32::new(30).unwrap())
        .unwrap();
    let ca = certificate("good CA", None);
    let server_cert = certificate("server", Some(&ca));
    for (label, directory) in [
        ("made before", fixture),
        ("made now", made.path().to_owned()),
    ] {
        let certificate = std::fs::read(directory.join("own/cert.der")).unwrap();
        let key = std::fs::read(directory.join("own/private/key.der")).unwrap();
        // Loads: the profile's own checks accept it.
        let material = Material::read(
            &directory.join("own/cert.der"),
            security().certificate_bytes,
        )
        .unwrap();
        profile.validate_identity(&material).unwrap();
        // Accepted: a peer that trusts this certificate completes mutual TLS with it.
        let (server, refused) = tls_server_trusting(&server_cert, &certificate, false).await;
        let mut d = draft(&server.address);
        d.values.insert("transport".into(), "tls".into());
        d.values.insert("t0_ms".into(), "2000".into());
        let (dir, mut native) = open(d, SourcePurpose::Collect).await;
        install_files(dir.path(), &certificate, &key, ca.certificate_der());
        let events = until(&mut native, |e| {
            matches!(e, WireEvent::Reading { .. } | WireEvent::Loss { .. })
        })
        .await;
        assert!(
            events
                .iter()
                .any(|e| matches!(e, WireEvent::Reading { .. })),
            "{label}: {events:?}"
        );
        native.shutdown().await.unwrap();
        assert_eq!(refused.load(Ordering::SeqCst), 0, "{label}");
    }
}
#[tokio::test]
async fn setup_identity_and_ca_require_exact_review_and_keep_receipts() {
    let dir = tempfile::tempdir().unwrap();
    let mut native = package::Native::new(dir.path().to_owned(), "test".into(), security());
    let mut d = draft("127.0.0.1:2404");
    d.values.insert("transport".into(), "tls".into());
    let context = SetupContext {
        connection: "test".into(),
        actor: "operator".into(),
        configuration: "ab".repeat(32),
        now_ms: 0,
    };
    let reply = native
        .handle(
            SourceOperation::ReviewSetup {
                settings: d.clone(),
                action: "client_identity".into(),
                context: context.clone(),
            },
            ctx(),
        )
        .await;
    let SourceResult::SetupReviewed { review } = reply else {
        panic!("{reply:?}")
    };
    assert!(!dir.path().join("pki").exists());
    let mut changed = d.clone();
    changed.values.insert("casdu".into(), "2".into());
    assert!(matches!(
        native
            .handle(
                SourceOperation::ConfirmSetup {
                    settings: changed,
                    action: "client_identity".into(),
                    context: context.clone(),
                    digest: review.digest.clone()
                },
                ctx()
            )
            .await,
        SourceResult::Failed { .. }
    ));
    let reply = native
        .handle(
            SourceOperation::ConfirmSetup {
                settings: d.clone(),
                action: "client_identity".into(),
                context: context.clone(),
                digest: review.digest,
            },
            ctx(),
        )
        .await;
    assert!(
        matches!(reply, SourceResult::SetupConfirmed { .. }),
        "{reply:?}"
    );
    let material = Material::read(
        &dir.path().join("pki/own/cert.der"),
        security().certificate_bytes,
    )
    .unwrap();
    assert!(!material.inspect(Encoding::Der).unwrap()[0].is_ca);
    let ca = certificate("owner verified CA", None);
    let ca_path = dir.path().join("import.der");
    std::fs::write(&ca_path, ca.certificate_der()).unwrap();
    d.values
        .insert("server_ca".into(), ca_path.display().to_string());
    let reply = native
        .handle(
            SourceOperation::ReviewSetup {
                settings: d.clone(),
                action: "trust_server".into(),
                context: context.clone(),
            },
            ctx(),
        )
        .await;
    let SourceResult::SetupReviewed { review } = reply else {
        panic!("{reply:?}")
    };
    assert!(!dir.path().join("pki/trusted").exists());
    assert!(matches!(
        native
            .handle(
                SourceOperation::ConfirmSetup {
                    settings: d,
                    action: "trust_server".into(),
                    context,
                    digest: review.digest
                },
                ctx()
            )
            .await,
        SourceResult::SetupConfirmed { .. }
    ));
    assert!(
        dir.path()
            .join("pki/trusted")
            .join(format!(
                "{}.der",
                kyubi_security::fingerprint(ca.certificate_der())
            ))
            .exists()
    );
    assert!(
        std::fs::read_dir(dir.path().join("preparation-receipts"))
            .unwrap()
            .count()
            >= 4
    );
}
