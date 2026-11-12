#![allow(clippy::unwrap_used)]
use super::*;
use kyubi_core::adapter_capabilities::SetupContext;
use kyubi_security::{Encoding, Material};
use rsa::{
    RsaPrivateKey,
    pkcs1v15::{Signature, SigningKey},
    pkcs8::{EncodePrivateKey, EncodePublicKey},
    sha2::Sha256,
};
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
use x509_cert::{
    builder::{Builder, CertificateBuilder, Profile},
    der::{
        Decode, Encode,
        asn1::{Ia5String, ObjectIdentifier, OctetString},
    },
    ext::pkix::{
        BasicConstraints, ExtendedKeyUsage, KeyUsage, KeyUsages, SubjectAltName, name::GeneralName,
    },
    name::Name,
    serial_number::SerialNumber,
    spki::SubjectPublicKeyInfoOwned,
    time::{Time, Validity},
};
struct Identity {
    cert: Vec<u8>,
    key: RsaPrivateKey,
    name: Name,
}
fn certificate(name: &str, issuer: Option<&Identity>) -> Identity {
    let key = RsaPrivateKey::new(&mut rand::rngs::OsRng, 2048).unwrap();
    let name: Name = format!("CN={name}").parse().unwrap();
    let signer = SigningKey::<Sha256>::new(issuer.map_or(&key, |i| &i.key).clone());
    let public = key.to_public_key().to_public_key_der().unwrap();
    let spki = SubjectPublicKeyInfoOwned::from_der(public.as_bytes()).unwrap();
    let start = SystemTime::now() - Duration::from_secs(60);
    let end = SystemTime::now() + Duration::from_secs(86400);
    let mut builder = CertificateBuilder::new(
        Profile::Manual {
            issuer: Some(issuer.map_or(&name, |i| &i.name).clone()),
        },
        SerialNumber::from(rand::random::<u64>().max(1)),
        Validity {
            not_before: Time::try_from(start).unwrap(),
            not_after: Time::try_from(end).unwrap(),
        },
        name.clone(),
        spki,
        &signer,
    )
    .unwrap();
    builder
        .add_extension(&BasicConstraints {
            ca: issuer.is_none(),
            path_len_constraint: None,
        })
        .unwrap();
    builder
        .add_extension(&KeyUsage(if issuer.is_none() {
            KeyUsages::KeyCertSign | KeyUsages::CRLSign
        } else {
            KeyUsages::DigitalSignature | KeyUsages::KeyEncipherment
        }))
        .unwrap();
    if issuer.is_some() {
        builder
            .add_extension(&ExtendedKeyUsage(vec![
                ObjectIdentifier::new_unwrap("1.3.6.1.5.5.7.3.1"),
                ObjectIdentifier::new_unwrap("1.3.6.1.5.5.7.3.2"),
            ]))
            .unwrap();
        builder
            .add_extension(&SubjectAltName(vec![
                GeneralName::DnsName(Ia5String::new("localhost").unwrap()),
                GeneralName::IpAddress(OctetString::new([127, 0, 0, 1]).unwrap()),
            ]))
            .unwrap();
    }
    Identity {
        cert: builder.build::<Signature>().unwrap().to_der().unwrap(),
        key,
        name,
    }
}
fn install(directory: &Path, client: &Identity, ca: &Identity) {
    let pki = directory.join("pki");
    std::fs::create_dir_all(pki.join("own/private")).unwrap();
    std::fs::create_dir_all(pki.join("trusted")).unwrap();
    std::fs::write(pki.join("own/cert.der"), &client.cert).unwrap();
    std::fs::write(
        pki.join("own/private/key.der"),
        client.key.to_pkcs8_der().unwrap().as_bytes(),
    )
    .unwrap();
    kyubi_fs::owner_only(&pki.join("own/private/key.der")).unwrap();
    std::fs::write(pki.join("trusted/ca.der"), &ca.cert).unwrap();
}
async fn tls_server(
    server: &Identity,
    ca: &Identity,
    tls12: bool,
) -> (simulator::Server, Arc<AtomicUsize>) {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut roots = rustls::RootCertStore::empty();
    roots.add(CertificateDer::from(ca.cert.clone())).unwrap();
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
            vec![CertificateDer::from(server.cert.clone())],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(
                server.key.to_pkcs8_der().unwrap().as_bytes().to_vec(),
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
    std::fs::write(&ca_path, &ca.cert).unwrap();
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
            .join(format!("{}.der", kyubi_security::fingerprint(&ca.cert)))
            .exists()
    );
    assert!(
        std::fs::read_dir(dir.path().join("preparation-receipts"))
            .unwrap()
            .count()
            >= 4
    );
}
