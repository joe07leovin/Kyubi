//! TLS against a real rustls listener: a trusted certificate works; an unknown authority, an
//! expired certificate and a wrong name are refused as TLS failures and never retried; a
//! listener that requires a client certificate accepts only the configured one (mTLS).
#![allow(clippy::unwrap_used, clippy::expect_used, missing_docs)]
use kyubi_credentials::{CredentialError, CredentialProvider, SecretValue};
use kyubi_http_common::{
    Error,
    auth::Mtls,
    client::{Client, ClientConfig, Method, Request, Trust},
    retry::MonotonicClock,
    secret::{SecretRef, Secrets},
    settings::HttpSettings,
    test_support::{Reply, TestServer},
};
use kyubi_security::issue::{Identity, KeyUsages, Request as Issue};
use std::{
    collections::BTreeMap,
    net::{IpAddr, Ipv4Addr},
    num::NonZeroUsize,
    sync::{Arc, atomic::Ordering},
    time::{Duration, SystemTime},
};
use tokio_rustls::rustls::{
    self, RootCertStore,
    pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer},
    server::WebPkiClientVerifier,
};

const DAY: Duration = Duration::from_secs(86_400);

fn issue(subject: &str, issuer: Option<&Identity>, ca: bool, ip: bool, valid: bool) -> Identity {
    let now = SystemTime::now();
    let ips = [IpAddr::V4(Ipv4Addr::LOCALHOST)];
    Identity::issue(
        &Issue {
            subject,
            not_before: now - DAY * 2,
            not_after: if valid { now + DAY } else { now - DAY },
            serial: 0,
            ca,
            key_usage: if ca {
                KeyUsages::KeyCertSign | KeyUsages::CRLSign
            } else {
                KeyUsages::DigitalSignature | KeyUsages::KeyEncipherment
            },
            extended: if ca {
                &[]
            } else {
                &["1.3.6.1.5.5.7.3.1", "1.3.6.1.5.5.7.3.2"]
            },
            dns: &[],
            ips: if ip { &ips } else { &[] },
            uris: &[],
        },
        2048,
        issuer,
    )
    .unwrap()
}

fn der(identity: &Identity) -> CertificateDer<'static> {
    CertificateDer::from(identity.certificate_der().to_vec())
}

fn acceptor(leaf: &Identity, client_ca: Option<&Identity>) -> tokio_rustls::TlsAcceptor {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let builder = rustls::ServerConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .unwrap();
    let builder = match client_ca {
        None => builder.with_no_client_auth(),
        Some(ca) => {
            let mut roots = RootCertStore::empty();
            roots.add(der(ca)).unwrap();
            let verifier = WebPkiClientVerifier::builder_with_provider(Arc::new(roots), provider)
                .build()
                .unwrap();
            builder.with_client_cert_verifier(verifier)
        }
    };
    let config = builder
        .with_single_cert(
            vec![der(leaf)],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(
                leaf.private_key_der().unwrap().to_vec(),
            )),
        )
        .unwrap();
    tokio_rustls::TlsAcceptor::from(Arc::new(config))
}

struct Map(BTreeMap<String, String>);
impl CredentialProvider for Map {
    fn resolve(
        &self,
        reference: &str,
        limit: NonZeroUsize,
    ) -> Result<SecretValue, CredentialError> {
        SecretValue::new(
            self.0
                .get(reference)
                .cloned()
                .ok_or(CredentialError::Unavailable)?,
            limit,
        )
    }
}

fn client(port: u16, trust: &Identity, mtls: Option<&Identity>) -> Client {
    let mut map = BTreeMap::new();
    if let Some(id) = mtls {
        map.insert("env:CERT".to_owned(), id.certificate_pem().unwrap());
        map.insert(
            "env:KEY".to_owned(),
            id.private_key_pem().unwrap().to_string(),
        );
    }
    let secrets = Secrets::new(Arc::new(Map(map)), NonZeroUsize::new(8192).unwrap());
    Client::new(
        ClientConfig {
            base_url: format!("https://127.0.0.1:{port}/api/"),
            trust: Trust::Pem(trust.certificate_pem().unwrap().into_bytes()),
            mtls: mtls.map(|_| Mtls {
                certificate: SecretRef::parse("env:CERT").unwrap(),
                key: SecretRef::parse("env:KEY").unwrap(),
            }),
            ..ClientConfig::default()
        },
        HttpSettings::from_toml(include_str!("../settings.toml")).unwrap(),
        &secrets,
        Arc::new(MonotonicClock::default()),
    )
    .unwrap()
}

fn get() -> Request {
    Request::new(Method::Get, vec!["a".into()])
}

#[tokio::test]
async fn trusted_certificates_work_and_broken_tls_is_refused_and_not_retried() {
    let ca = issue("CN=Test CA", None, true, false, true);
    let stranger = issue("CN=Other CA", None, true, false, true);
    let good = issue("CN=server", Some(&ca), false, true, true);
    let expired = issue("CN=server", Some(&ca), false, true, false);
    let wrong_name = issue("CN=server", Some(&ca), false, false, true);

    let server =
        TestServer::start_tls(|_| Reply::ok("text/plain", "tls ok"), acceptor(&good, None)).await;
    let ok = client(server.port, &ca, None).send(&get()).await.unwrap();
    assert_eq!(ok.body, b"tls ok");

    for (leaf, trust) in [(&good, &stranger), (&expired, &ca), (&wrong_name, &ca)] {
        let server =
            TestServer::start_tls(|_| Reply::ok("text/plain", "no"), acceptor(leaf, None)).await;
        let error = client(server.port, trust, None)
            .send(&get())
            .await
            .unwrap_err();
        assert_eq!(error, Error::Tls);
        assert_eq!(
            server.count(),
            0,
            "no request is sent over a refused connection"
        );
        assert_eq!(
            server.accepted.load(Ordering::SeqCst),
            1,
            "TLS failures are not retried"
        );
    }
}

#[tokio::test]
async fn a_listener_requiring_a_client_certificate_accepts_only_the_configured_one() {
    let ca = issue("CN=Test CA", None, true, false, true);
    let clients = issue("CN=Client CA", None, true, false, true);
    let leaf = issue("CN=server", Some(&ca), false, true, true);
    let mine = issue("CN=kyubi", Some(&clients), false, false, true);
    let foreign_ca = issue("CN=Foreign", None, true, false, true);
    let foreign = issue("CN=kyubi", Some(&foreign_ca), false, false, true);
    let server = TestServer::start_tls(
        |_| Reply::ok("text/plain", "mtls ok"),
        acceptor(&leaf, Some(&clients)),
    )
    .await;
    let ok = client(server.port, &ca, Some(&mine))
        .send(&get())
        .await
        .unwrap();
    assert_eq!(ok.body, b"mtls ok");
    for identity in [None, Some(&foreign)] {
        let error = client(server.port, &ca, identity)
            .send(&get())
            .await
            .unwrap_err();
        assert!(
            matches!(error, Error::Tls | Error::Transport),
            "refused without the right certificate: {error:?}"
        );
    }
    assert_eq!(server.count(), 1);
}
