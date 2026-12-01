//! Actual mTLS and installed process path over the shared verified in-memory import fixture.
#![expect(
    clippy::unwrap_used,
    reason = "Controlled fixture inputs and expected outcomes are assertions"
)]
use async_trait::async_trait;
use kyubi_core::{Chain, LogId, SeqId};
use kyubi_credentials::{CredentialError, CredentialProvider, CredentialValues, SecretValue};
use kyubi_engine_api::link::{AdminReply, Administration, Reply, Request};
use kyubi_engine_api::{LogName, Name};
use kyubi_security::issue::{Identity, KeyUsages, Request as CertificateRequest};
use kyubi_sink_process::{
    Delivery, DeliveryFactory, Host,
    conformance::{self, Fixture, RecordedDelivery},
};
use std::{
    collections::BTreeMap,
    num::NonZeroUsize,
    path::Path,
    sync::{Arc, Mutex, atomic::AtomicI64},
    time::{Duration, UNIX_EPOCH},
};

#[derive(Debug)]
struct Secrets(BTreeMap<String, SecretValue>);
impl CredentialProvider for Secrets {
    fn resolve(
        &self,
        reference: &str,
        limit: NonZeroUsize,
    ) -> Result<SecretValue, CredentialError> {
        SecretValue::new(
            self.0
                .get(reference)
                .ok_or(CredentialError::Unavailable)?
                .expose()
                .to_owned(),
            limit,
        )
    }
}
fn secret(value: impl Into<String>) -> SecretValue {
    SecretValue::new(value.into(), NonZeroUsize::new(65536).unwrap()).unwrap()
}
fn identity(subject: &str, ca: bool, server: bool, issuer: Option<&Identity>) -> Identity {
    Identity::issue(
        &CertificateRequest {
            subject,
            not_before: UNIX_EPOCH + Duration::from_secs(1_577_836_800),
            not_after: UNIX_EPOCH + Duration::from_secs(1_893_456_000),
            serial: 0,
            ca,
            key_usage: if ca {
                KeyUsages::KeyCertSign.into()
            } else {
                KeyUsages::DigitalSignature.into()
            },
            extended: if server { &["1.3.6.1.5.5.7.3.1"] } else { &[] },
            dns: if server { &["localhost"] } else { &[] },
            ips: if server {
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
struct Installed {
    installation: Arc<conformance::InstalledFixture>,
    host: Host,
    /// Every other log the shared contract opens, enrolled and approved at first use with
    /// its own box certificate, exactly as a second plant box would be.
    hosts: tokio::sync::Mutex<BTreeMap<LogId, Host>>,
    ca_bytes: Vec<u8>,
    directory: tempfile::TempDir,
    copies: kyubi_nexo::testing::MemoryCopies,
    confirmed: Arc<Mutex<Vec<SeqId>>>,
    service: Arc<kyubi_nexo::Service>,
    server: tokio::task::JoinHandle<Result<(), kyubi_front_door::settings::StartError>>,
    /// Nexo and its front door run on their own runtime: the far side keeps real time while
    /// the delivery contract advances the host's clock.
    far: Option<tokio::runtime::Runtime>,
    admin: reqwest::Client,
    box_client: reqwest::Client,
    draft: kyubi_adapter_contract::connection_setup::SetupDraft,
    key: String,
    endpoint: String,
    log: LogName,
    site: Name,
}
/// The box as enrolment left it: installed host, its own mTLS client, and the settings and
/// key the host was opened with (so a test can reopen it with changed settings).
struct Enrolled {
    host: Host,
    client: reqwest::Client,
    draft: kyubi_adapter_contract::connection_setup::SetupDraft,
    key: String,
}
/// Invite, enrol, approve and certify one box log at Nexo; return its installed host and
/// the box's own mTLS client.
async fn enrol(
    admin: &reqwest::Client,
    endpoint: &str,
    directory: &Path,
    ca_bytes: &[u8],
    installation: Arc<conformance::InstalledFixture>,
    log: &LogName,
) -> Enrolled {
    let site = Name::new(log.0.edge.as_str()).unwrap();
    let box_identity =
        tokio::task::spawn_blocking(|| identity("CN=Fixture box", false, false, None))
            .await
            .unwrap();
    let AdminReply::Invitation { code, .. } = post(
        admin,
        &format!("{endpoint}/admin"),
        &Administration::Invite { site: site.clone() },
        true,
    )
    .await
    else {
        panic!("invitation expected")
    };
    let Reply::Pending { request, .. } = post(
        admin,
        endpoint,
        &Request::Enrol {
            code,
            log: log.clone(),
            valid_from: 1,
            request: box_identity.request_der().unwrap(),
        },
        false,
    )
    .await
    else {
        panic!("pending request expected")
    };
    let response: AdminReply = post(
        admin,
        &format!("{endpoint}/admin"),
        &Administration::Approve {
            request: request.clone(),
        },
        true,
    )
    .await;
    assert!(matches!(response, AdminReply::Recorded {}));
    let Reply::Certificate { certificate, .. } =
        post(admin, endpoint, &Request::Certificate { request }, false).await
    else {
        panic!("certificate expected")
    };
    let pem = Identity::certificate_to_pem(&certificate).unwrap();
    let client_key = box_identity.private_key_pem().unwrap();
    let box_client = reqwest::Client::builder()
        .tls_backend_preconfigured(
            kyubi_protocol::http_client_config(
                kyubi_protocol::HttpTrust::Pem(&[ca_bytes.to_vec()]),
                Some((pem.as_bytes(), client_key.as_bytes())),
            )
            .unwrap(),
        )
        .no_proxy()
        .build()
        .unwrap();
    let certificate_path = directory.join(format!("box-{}.pem", log.0.edge.as_str()));
    let write_path = certificate_path.clone();
    let public = pem.clone();
    tokio::task::spawn_blocking(move || std::fs::write(write_path, public))
        .await
        .unwrap()
        .unwrap();
    let mut draft = installation.package.manifest.setup.initial_draft().unwrap();
    for (key, value) in [
        ("endpoint", endpoint.to_owned()),
        ("site", site.as_str().into()),
        (
            "ca",
            directory.join("ca.pem").to_string_lossy().into_owned(),
        ),
        ("ca_sha256", kyubi_security::fingerprint(ca_bytes)),
        (
            "certificate",
            certificate_path.to_string_lossy().into_owned(),
        ),
        (
            "certificate_sha256",
            kyubi_security::fingerprint(pem.as_bytes()),
        ),
        ("client_key", "fixture:client".into()),
    ] {
        draft.values.insert(key.into(), value);
    }
    let key = client_key.to_string();
    let host = installed_host(installation, draft.clone(), key.clone()).await;
    Enrolled {
        host,
        client: box_client,
        draft,
        key,
    }
}
async fn installed_host(
    installation: Arc<conformance::InstalledFixture>,
    draft: kyubi_adapter_contract::connection_setup::SetupDraft,
    key: String,
) -> Host {
    tokio::task::spawn_blocking(move || {
        conformance::installed_host(
            &installation,
            draft,
            CredentialValues::from([("client_key".into(), secret(key))]),
        )
        .unwrap()
    })
    .await
    .unwrap()
}
async fn post<T: serde::Serialize, R: serde::de::DeserializeOwned>(
    client: &reqwest::Client,
    endpoint: &str,
    value: &T,
    human: bool,
) -> R {
    let mut request = client
        .post(endpoint)
        .header("content-type", "application/json")
        .body(serde_json::to_vec(value).unwrap());
    if human {
        request = request.bearer_auth("fixture-human-token");
    }
    let bytes = kyubi_http_sink::confirmed_body(request, NonZeroUsize::new(8_388_608).unwrap())
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}
impl Installed {
    async fn new() -> Arc<Self> {
        Self::with_bad_confirmation(false).await
    }
    async fn with_bad_confirmation(bad: bool) -> Arc<Self> {
        let directory = tempfile::tempdir().unwrap();
        let directory_path = directory.path().to_owned();
        // Key generation, public file publication and package installation are off-worker.
        let (ca, server_identity, installation) = tokio::task::spawn_blocking(move || {
            let ca = identity("CN=Fixture CA", true, false, None);
            let server = identity("CN=localhost", false, true, Some(&ca));
            std::fs::write(directory_path.join("ca.pem"), ca.certificate_pem().unwrap()).unwrap();
            std::fs::write(
                directory_path.join("server.pem"),
                server.certificate_pem().unwrap(),
            )
            .unwrap();
            let installation = conformance::install_native(
                &directory_path,
                Path::new(env!("CARGO_BIN_EXE_sealed-link")),
                |p, h, b| sealed_link::manifest(p, h, b).map_err(|e| e.to_string()),
            )
            .unwrap();
            (ca, server, installation)
        })
        .await
        .unwrap();
        #[derive(serde::Deserialize)]
        struct Seed {
            engine: kyubi_nexo::settings::Settings,
        }
        let mut settings = toml::from_str::<Seed>(include_str!("../../../config/nexo.toml"))
            .unwrap()
            .engine;
        settings.directory = directory.path().join("central");
        // Clock injection happens at fixture composition, never inside receiver logic.
        let now = std::time::SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;
        let clock = Arc::new(kyubi_nexo::testing::TestClock(AtomicI64::new(now)));
        let far = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let certificates = directory.path().to_owned();
        let (copies, service, server, endpoint) = far
            .spawn(async move {
                let copies = kyubi_nexo::testing::MemoryCopies::default();
                let service =
                    kyubi_nexo::Service::start(settings, clock, ca, Box::new(copies.clone()))
                        .await
                        .unwrap();
                let mut door = kyubi_front_door::settings::Settings::bundled().unwrap();
                door.bind = "127.0.0.1:0".parse().unwrap();
                door.identities[0].reference = "fixture:admin".into();
                door.tls = Some(kyubi_front_door::settings::Tls {
                    certificate: certificates.join("server.pem"),
                    private_key_reference: "fixture:server".into(),
                    client_ca: Some(certificates.join("ca.pem")),
                });
                door.limits.body_bytes = NonZeroUsize::new(8_388_608).unwrap();
                door.limits.reply_bytes = door.limits.body_bytes;
                let credentials = Secrets(BTreeMap::from([
                    ("fixture:admin".into(), secret("fixture-human-token")),
                    (
                        "fixture:server".into(),
                        secret(server_identity.private_key_pem().unwrap().to_string()),
                    ),
                ]));
                let engine = kyubi_front_door::Engine {
                    link: Some(if bad {
                        Arc::new(WrongConfirmation(service.clone()))
                    } else {
                        service.clone()
                    }),
                    link_admin: Some(service.clone()),
                    look: service.clone(),
                    audit: service.clone(),
                    jobs: None,
                    run: None,
                    setup: None,
                    context: None,
                    act: None,
                    move_data: None,
                    schemas: None,
                    ask_schemas: None,
                    ask_setup: None,
                    ask_uploads: None,
                    ask_field: None,
                    data: None,
                    ask_data: None,
                    uploads: None,
                    rules: None,
                    learning: None,
                    writes: None,
                    ask: None,
                };
                let server = kyubi_front_door::Server::bind(door, engine, Arc::new(credentials))
                    .await
                    .unwrap();
                let endpoint = format!("https://{}/v1/link", server.local_addr().unwrap());
                let server = tokio::spawn(server.serve(std::future::pending()));
                (copies, service, server, endpoint)
            })
            .await
            .unwrap();
        let ca_bytes = tokio::fs::read(directory.path().join("ca.pem"))
            .await
            .unwrap();
        let admin = reqwest::Client::builder()
            .tls_backend_preconfigured(
                kyubi_protocol::http_client_config(
                    kyubi_protocol::HttpTrust::Pem(std::slice::from_ref(&ca_bytes)),
                    None,
                )
                .unwrap(),
            )
            .no_proxy()
            .build()
            .unwrap();
        let installation = Arc::new(installation);
        let log = LogName(kyubi_core::testing::sample_log());
        let site = Name::new(log.0.edge.as_str()).unwrap();
        let enrolled = enrol(
            &admin,
            &endpoint,
            directory.path(),
            &ca_bytes,
            installation.clone(),
            &log,
        )
        .await;
        Arc::new(Self {
            installation,
            host: enrolled.host,
            hosts: tokio::sync::Mutex::default(),
            ca_bytes,
            directory,
            copies,
            confirmed: Arc::default(),
            service,
            server,
            far: Some(far),
            admin,
            box_client: enrolled.client,
            draft: enrolled.draft,
            key: enrolled.key,
            endpoint,
            log,
            site,
        })
    }
}
impl Drop for Installed {
    fn drop(&mut self) {
        self.copies.available(true);
        self.server.abort();
        if let Some(far) = self.far.take() {
            far.shutdown_background();
        }
    }
}
#[async_trait]
impl DeliveryFactory for Installed {
    async fn open(&self, log: &LogId) -> Result<Box<dyn Delivery>, kyubi_sink_process::Error> {
        let session = if log == &self.log.0 {
            self.host.open(log).await?
        } else {
            let mut hosts = self.hosts.lock().await;
            if !hosts.contains_key(log) {
                let enrolled = enrol(
                    &self.admin,
                    &self.endpoint,
                    self.directory.path(),
                    &self.ca_bytes,
                    self.installation.clone(),
                    &LogName(log.clone()),
                )
                .await;
                hosts.insert(log.clone(), enrolled.host);
            }
            hosts.get(log).unwrap().open(log).await?
        };
        Ok(Box::new(RecordedDelivery::new(
            session,
            self.policy(),
            self.confirmed.clone(),
        )))
    }
}
impl Fixture for Installed {
    fn installation(&self) -> Option<&conformance::InstalledFixture> {
        Some(&self.installation)
    }
    fn policy(&self) -> kyubi_adapter_contract::adapter_sink::DeliveryPolicy {
        self.installation
            .package
            .manifest
            .sink
            .as_ref()
            .unwrap()
            .policy
            .clone()
    }
    fn available(&self, available: bool) {
        self.copies.available(available);
    }
    fn confirmed(&self) -> Vec<SeqId> {
        self.confirmed.lock().unwrap().clone()
    }
    fn directory(&self) -> &Path {
        self.directory.path()
    }
    /// The link already runs at its shipped batch. The load scenario then seals a second,
    /// different log under the same name; one Nexo rightly refuses that as a replay of a
    /// log it holds, so the shipped-size case gets its own Nexo.
    fn shipped(&self) -> Option<Arc<Self>> {
        Some(tokio::runtime::Handle::current().block_on(Self::new()))
    }
}
#[tokio::test(flavor = "multi_thread")]
async fn installed_link_mtls_confirmation_outage_and_reconnect_keep_exact_evidence() {
    let fixture = Installed::new().await;
    let log = fixture.log.0.clone();
    let mut chain = Chain::new(log.clone());
    let first: Vec<_> = (1..4)
        .map(|n| kyubi_context_contract::testing::reading(1_794_000_000_000, n, true))
        .map(|r| chain.append(r).unwrap())
        .collect();
    let mut session = fixture.open(&log).await.unwrap();
    session
        .deliver(first.iter().map(kyubi_core::Envelope::to_wire).collect())
        .await
        .unwrap();
    fixture.available(false);
    let next: Vec<_> = (4..7)
        .map(|n| kyubi_context_contract::testing::reading(1_794_000_000_000, n, true))
        .map(|r| chain.append(r).unwrap())
        .collect();
    assert!(
        tokio::time::timeout(
            Duration::from_millis(50),
            session.deliver(next.iter().map(kyubi_core::Envelope::to_wire).collect())
        )
        .await
        .is_err()
    );
    fixture.available(true);
    let _ = session.close().await;
    let mut session = fixture.open(&log).await.unwrap();
    let confirmed = session
        .deliver(next.iter().map(kyubi_core::Envelope::to_wire).collect())
        .await
        .unwrap();
    assert_eq!(confirmed.get(), 6);
    let page: kyubi_engine_api::Page<kyubi_engine_api::sites::Site> = post(
        &fixture.admin,
        &fixture.endpoint.replace("/v1/link", "/v1/look"),
        &kyubi_engine_api::LookQuery::Sites {
            after: None,
            limit: NonZeroUsize::MIN,
        },
        true,
    )
    .await;
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].head.as_ref().unwrap().sequence, 6);
    assert_eq!(
        page.items[0].head.as_ref().unwrap().hash,
        chain.head().unwrap().hash().to_string()
    );
    assert!(page.items[0].last_contact.is_some());
    assert!(page.items[0].delay_ms.is_some());
    session.close().await.unwrap();
    let logs = fixture.copies.logs.lock().await;
    let rows = kyubi_core::testing::replay_all(&logs[&log], SeqId::FIRST).await;
    assert_eq!(rows.len(), 6);
    assert_eq!(kyubi_core::verify(&log, &rows).unwrap(), chain.head());
    conformance::forward_only(
        &rows
            .iter()
            .map(|row| conformance::Received {
                key: log.to_string(),
                sequence: row.id().get(),
                evidence: row.to_bytes(),
            })
            .collect::<Vec<_>>(),
        &(1..=6).collect::<Vec<_>>(),
    )
    .unwrap();
    drop(logs);
    fixture.service.shutdown().await.unwrap();
}
#[tokio::test(flavor = "multi_thread")]
async fn the_shared_http_builder_trusts_exactly_the_private_authority_it_is_given() {
    let fixture = Installed::new().await;
    let policy = fixture.policy();
    let ca = tokio::fs::read(fixture.directory.path().join("ca.pem"))
        .await
        .unwrap();
    let trusting = kyubi_http_sink::builder(
        &policy,
        kyubi_protocol::http_client_config(
            kyubi_protocol::HttpTrust::Pem(std::slice::from_ref(&ca)),
            None,
        )
        .unwrap(),
    )
    .no_proxy()
    .build()
    .unwrap();
    // The private authority is trusted, so the handshake completes and the server answers
    // that no client certificate was presented (a well-formed request, so the body is not
    // refused first).
    let hello = serde_json::to_vec(&Request::Hello {
        log: fixture.log.clone(),
        site: fixture.site.clone(),
    })
    .unwrap();
    assert_eq!(
        trusting
            .post(&fixture.endpoint)
            .body(hello)
            .send()
            .await
            .unwrap()
            .status(),
        reqwest::StatusCode::UNAUTHORIZED
    );
    let stranger = identity("CN=stranger", true, false, None);
    let other = stranger.certificate_pem().unwrap().into_bytes();
    let distrusting = kyubi_http_sink::builder(
        &policy,
        kyubi_protocol::http_client_config(kyubi_protocol::HttpTrust::Pem(&[other]), None).unwrap(),
    )
    .no_proxy()
    .build()
    .unwrap();
    // A server certificate from an authority the client does not trust fails the TLS handshake
    // itself: a connect error whose cause names the certificate, never a refused request.
    let refused = distrusting
        .post(&fixture.endpoint)
        .body("{}")
        .send()
        .await
        .expect_err("an untrusted server certificate must fail the handshake");
    let mut causes = format!("{refused:?}");
    let mut source = std::error::Error::source(&refused);
    while let Some(cause) = source {
        causes.push_str(&format!(" | {cause}"));
        source = cause.source();
    }
    assert!(refused.is_connect(), "not a connect failure: {causes}");
    assert!(
        causes.to_lowercase().contains("certificate"),
        "not a certificate failure: {causes}"
    );
}
#[tokio::test(flavor = "multi_thread")]
async fn tls_forgery_cross_site_revocation_and_oversized_body_are_refused() {
    let fixture = Installed::new().await;
    let request = Request::Hello {
        log: fixture.log.clone(),
        site: fixture.site.clone(),
    };
    let unauthenticated = fixture
        .admin
        .post(&fixture.endpoint)
        .body(serde_json::to_vec(&request).unwrap())
        .send()
        .await
        .unwrap();
    assert_eq!(unauthenticated.status(), reqwest::StatusCode::UNAUTHORIZED);
    let forged = identity("CN=forged", false, false, None);
    let forged_certificate = forged.certificate_pem().unwrap();
    let forged_key = zeroize::Zeroizing::new(forged.private_key_pem().unwrap());
    let ca = tokio::fs::read(fixture.directory.path().join("ca.pem"))
        .await
        .unwrap();
    let forged_client = reqwest::Client::builder()
        .tls_backend_preconfigured(
            kyubi_protocol::http_client_config(
                kyubi_protocol::HttpTrust::Pem(std::slice::from_ref(&ca)),
                Some((forged_certificate.as_bytes(), forged_key.as_bytes())),
            )
            .unwrap(),
        )
        .no_proxy()
        .build()
        .unwrap();
    assert!(
        forged_client
            .post(&fixture.endpoint)
            .body(serde_json::to_vec(&request).unwrap())
            .send()
            .await
            .is_err()
    );
    let cross = Request::Hello {
        log: fixture.log.clone(),
        site: Name::new("other-site").unwrap(),
    };
    assert_eq!(
        fixture
            .box_client
            .post(&fixture.endpoint)
            .body(serde_json::to_vec(&cross).unwrap())
            .send()
            .await
            .unwrap()
            .status(),
        reqwest::StatusCode::BAD_REQUEST
    );
    assert_eq!(
        fixture
            .box_client
            .post(&fixture.endpoint)
            .body(vec![b'x'; 8_388_609])
            .send()
            .await
            .unwrap()
            .status(),
        reqwest::StatusCode::PAYLOAD_TOO_LARGE
    );
    let response: AdminReply = post(
        &fixture.admin,
        &format!("{}/admin", fixture.endpoint),
        &Administration::Revoke {
            log: fixture.log.clone(),
        },
        true,
    )
    .await;
    assert!(matches!(response, AdminReply::Recorded {}));
    assert_eq!(
        fixture
            .box_client
            .post(&fixture.endpoint)
            .body(serde_json::to_vec(&request).unwrap())
            .send()
            .await
            .unwrap()
            .status(),
        reqwest::StatusCode::BAD_REQUEST
    );
    fixture.service.shutdown().await.unwrap();
    let registry = fixture.directory.path().join("central/registry.sqlite");
    tokio::task::spawn_blocking(move || {
        let db = rusqlite::Connection::open(registry).unwrap();
        let bytes: Vec<u8> = db
            .query_row("SELECT document FROM registry WHERE id=1", [], |row| {
                row.get(0)
            })
            .unwrap();
        let state: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert!(state["refusals"].as_u64().unwrap() >= 5);
        let entry = state["enrolments"]
            .as_object()
            .unwrap()
            .values()
            .next()
            .unwrap();
        assert!(entry["status"]["refusals"].as_u64().unwrap() >= 2);
        assert_eq!(entry["status"]["revoked"], true);
    })
    .await
    .unwrap();
}
#[tokio::test]
async fn installed_link_passes_the_shared_destination_contract() {
    conformance::contract(
        Installed::new().await,
        Installed::new().await,
        Installed::new().await,
    )
    .await;
}

struct WrongConfirmation(Arc<kyubi_nexo::Service>);
#[async_trait]
impl kyubi_engine_api::link::Link for WrongConfirmation {
    async fn exchange(
        &self,
        peer: kyubi_engine_api::link::Peer,
        request: Request,
    ) -> Result<Reply, kyubi_engine_api::Error> {
        match request {
            Request::Import { envelopes, .. } => {
                let last = kyubi_core::Envelope::from_wire(envelopes.last().unwrap()).unwrap();
                Ok(Reply::Confirmed {
                    sequence: last.id().get(),
                    hash: "0".repeat(64),
                })
            }
            request => self.0.exchange(peer, request).await,
        }
    }
}
#[tokio::test(flavor = "multi_thread")]
async fn successful_http_with_wrong_seal_never_confirms_delivery() {
    let fixture = Installed::with_bad_confirmation(true).await;
    let mut chain = Chain::new(fixture.log.0.clone());
    let row = chain
        .append(kyubi_core::testing::sample_records(1..2).remove(0))
        .unwrap();
    let mut session = fixture.open(&fixture.log.0).await.unwrap();
    assert!(session.deliver(vec![row.to_wire()]).await.is_err());
    assert!(fixture.confirmed().is_empty());
    assert!(fixture.copies.logs.lock().await.is_empty());
    assert!(session.close().await.is_err());
    fixture.service.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_site_changed_away_from_the_certificate_is_refused_with_its_cause() {
    let fixture = Installed::new().await;
    let log = fixture.log.0.clone();
    let mut chain = Chain::new(log.clone());
    let approved = kyubi_core::EdgeId::new(fixture.site.as_str()).unwrap();
    let before: Vec<_> = (1..3)
        .map(|n| kyubi_context_contract::testing::reading(1_794_000_000_000, n, true))
        .map(|r| chain.append_at_site(r, Some(&approved)).unwrap())
        .collect();
    let mut session = fixture.open(&log).await.unwrap();
    session
        .deliver(before.iter().map(kyubi_core::Envelope::to_wire).collect())
        .await
        .unwrap();
    // A person changed the plant's site through review and apply; the next records are
    // sealed for the new site. The link stops at the first of them and says why.
    let moved = kyubi_core::EdgeId::new("plant-elsewhere").unwrap();
    let after: Vec<_> = (3..5)
        .map(|n| kyubi_context_contract::testing::reading(1_794_000_000_000, n, true))
        .map(|r| chain.append_at_site(r, Some(&moved)).unwrap())
        .collect();
    let refused = session
        .deliver(after.iter().map(kyubi_core::Envelope::to_wire).collect())
        .await
        .unwrap_err();
    let cause = refused.to_string();
    assert!(
        matches!(refused, kyubi_sink_process::Error::Refused { at, .. } if at.get() == 3),
        "{cause}"
    );
    assert!(
        cause.contains("plant-elsewhere") && cause.contains(fixture.site.as_str()),
        "{cause}"
    );
    assert!(cause.contains("certificate"), "{cause}");
    let _ = session.close().await;
    let logs = fixture.copies.logs.lock().await;
    assert_eq!(
        kyubi_core::testing::replay_all(&logs[&log], SeqId::FIRST)
            .await
            .len(),
        2
    );
    drop(logs);
    // The link's own site setting changed the same way: no session starts at all.
    let mut draft = fixture.draft.clone();
    draft.values.insert("site".into(), "plant-elsewhere".into());
    let host = installed_host(fixture.installation.clone(), draft, fixture.key.clone()).await;
    let cause = host.open(&log).await.err().unwrap().to_string();
    assert!(
        cause.contains("plant-elsewhere") && cause.contains(fixture.site.as_str()),
        "{cause}"
    );
    fixture.service.shutdown().await.unwrap();
}
