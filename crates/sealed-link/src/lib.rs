//! Installed, outbound-only sealed-log link. The host owns retries and its durable bookmark.
use async_trait::async_trait;
use kyubi_adapter_contract::adapter::{AdapterManifest, PackageFile};
use kyubi_adapter_contract::adapter_sink::{DeliveryPolicy, MappingRow};
use kyubi_adapter_contract::adapter_versions::{Compatibility, PeerVersion};
use kyubi_adapter_contract::connection_setup::{SetupAdapter, SetupDraft};
use kyubi_core::{Envelope, LogId, SeqId};
use kyubi_credentials::{CredentialDeclaration, CredentialValues};
use kyubi_engine_api::link::{Reply, Request};
use kyubi_engine_api::{LogName, Name};
use kyubi_sink_process::server::Backend;
use std::num::NonZeroUsize;

/// Package errors retain their original causes without exposing private material.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Existing package-data APIs return diagnostic text, retained unchanged here.
    #[error("Package data: {0}")]
    Document(String),
    /// The settings do not match the package's declared setup.
    #[error("Package setup: {0}")]
    Setup(#[from] kyubi_adapter_contract::connection_setup::SetupError),
    /// The selected peer versions are not compatible.
    #[error("Package versions: {0}")]
    Version(#[from] kyubi_adapter_contract::adapter_versions::VersionError),
    /// Invalid settings or a mismatched confirmation.
    #[error("Link refused: {0}")]
    Refused(&'static str),
    /// The plant names a different site than the one its certificate was approved for.
    #[error(
        "Link refused: this plant's site is {plant} but its approved certificate is for site {certificate}; restore the site or enrol the box again for the new site"
    )]
    Site {
        /// Site in the plant's settings or sealed into its records.
        plant: String,
        /// Site the central approved and wrote into the certificate.
        certificate: String,
    },
    /// Public certificate admission failed.
    #[error("Certificate admission failed: {0}")]
    Certificate(#[from] kyubi_security::Error),
    /// HTTP client or TLS preparation failed.
    #[error("Link transport failed: {0}")]
    Transport(#[from] reqwest::Error),
    /// Confirmed response failed admission.
    #[error("Link response failed: {0}")]
    Response(#[from] kyubi_http_sink::ResponseError),
    /// Typed protocol encoding/decoding failed.
    #[error("Invalid link document: {0}")]
    Json(#[from] serde_json::Error),
    /// Setup identities must satisfy the existing engine grammar.
    #[error("Invalid link identity: {0}")]
    Identity(#[from] kyubi_engine_api::Error),
    /// Off-worker certificate preparation did not finish.
    #[error("Certificate preparation task failed: {0}")]
    Task(#[from] tokio::task::JoinError),
    /// Standard private process contract failed.
    #[error("Destination host failed: {0}")]
    Host(#[from] kyubi_sink_process::Error),
}
#[derive(Debug, serde::Deserialize)]
struct Policy {
    runtime_threads: NonZeroUsize,
    material_bytes: NonZeroUsize,
    protocol: String,
}
fn policy() -> Result<Policy, Error> {
    kyubi_sink_process::data::toml(
        "policy.toml",
        include_str!("../../../connectors/sealed-link/policy.toml"),
    )
    .map_err(Error::Document)
}
fn delivery() -> Result<DeliveryPolicy, Error> {
    kyubi_sink_process::data::toml(
        "delivery.toml",
        include_str!("../../../connectors/sealed-link/delivery.toml"),
    )
    .map_err(Error::Document)
}
fn compatibility() -> Result<Compatibility, Error> {
    kyubi_sink_process::data::toml(
        "versions.toml",
        include_str!("../../../connectors/sealed-link/versions.toml"),
    )
    .map_err(Error::Document)
}
fn declaration() -> Result<SetupAdapter, Error> {
    Ok(compatibility()?.setup(
        kyubi_sink_process::data::toml(
            "setup.toml",
            include_str!("../../../connectors/sealed-link/setup.toml"),
        )
        .map_err(Error::Document)?,
    ))
}
/// Build the standard installed-package manifest from captured package documents.
///
/// # Errors
/// Refuses malformed package documents, unsupported declarations and invalid artifact identity.
pub fn manifest(path: String, sha256: String, bytes: u64) -> Result<AdapterManifest, Error> {
    #[derive(serde::Deserialize)]
    struct Credentials {
        credentials: Vec<CredentialDeclaration>,
    }
    let credentials: Credentials = kyubi_sink_process::data::toml(
        "credentials.toml",
        include_str!("../../../connectors/sealed-link/credentials.toml"),
    )
    .map_err(Error::Document)?;
    let mut manifest = kyubi_sink_process::package::manifest(
        kyubi_sink_process::package::NativeArtifact {
            file: PackageFile {
                path,
                sha256,
                bytes,
            },
            version: env!("CARGO_PKG_VERSION").into(),
        },
        declaration()?,
        delivery()?,
        kyubi_sink_process::data::toml(
            "rating.toml",
            include_str!("../../../connectors/sealed-link/rating.toml"),
        )
        .map_err(Error::Document)?,
        credentials.credentials,
        vec![policy()?.protocol],
        compatibility()?,
    )
    .map_err(Error::Document)?;
    kyubi_sink_context::enable(&mut manifest).map_err(Error::Document)?;
    Ok(manifest)
}
fn setting<'a>(settings: &'a SetupDraft, key: &str) -> Result<&'a str, Error> {
    settings
        .values
        .get(key)
        .map(String::as_str)
        .ok_or(Error::Refused("missing captured setting"))
}
fn endpoint(settings: &SetupDraft) -> Result<reqwest::Url, Error> {
    let url = kyubi_http_sink::endpoint(setting(settings, "endpoint")?)?;
    let local = url.host_str().is_some_and(|h| {
        h == "localhost"
            || h.parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
    });
    if url.scheme() != "https" || (!local && url.port_or_known_default() != Some(443)) {
        return Err(Error::Refused(
            "the link requires HTTPS on port 443 (loopback may use a test port)",
        ));
    }
    Ok(url)
}
/// The site the approved certificate names must be the site the settings name; never relabel.
fn certified_site(certificate: &kyubi_security::Material, settings: &Name) -> Result<Name, Error> {
    let certified = certificate
        .inspect(kyubi_security::Encoding::Pem)?
        .first()
        .and_then(|info| kyubi_engine_api::link::certificate_site(&info.subject))
        .ok_or(Error::Refused(
            "the approved certificate names no site; enrol the box again",
        ))?;
    if &certified != settings {
        return Err(Error::Site {
            plant: settings.as_str().into(),
            certificate: certified.as_str().into(),
        });
    }
    Ok(certified)
}
fn validate(settings: &SetupDraft) -> Result<(), Error> {
    declaration()?.validate_draft_details(settings)?;
    compatibility()?.check_selection(settings)?;
    endpoint(settings)?;
    Name::new(setting(settings, "site")?)?;
    Ok(())
}
#[derive(Debug)]
struct Session {
    client: reqwest::Client,
    endpoint: reqwest::Url,
    log: LogId,
    site: Name,
    policy: DeliveryPolicy,
    protocol: String,
}
impl Session {
    /// First record sealed for another site than the certified one (records sealed before
    /// enrolment carry the box itself and are left to the central's boundary check).
    fn foreign_site(&self, envelopes: &[Envelope]) -> Option<(SeqId, Error)> {
        envelopes.iter().find_map(|envelope| {
            let sealed = envelope.assigned_site()?;
            (sealed != &self.log.edge && sealed.as_str() != self.site.as_str()).then(|| {
                (
                    envelope.id(),
                    Error::Site {
                        plant: sealed.as_str().into(),
                        certificate: self.site.as_str().into(),
                    },
                )
            })
        })
    }
    async fn exchange(&self, request: Request) -> Result<Reply, Error> {
        let bytes = kyubi_process::encode_bounded(&request, self.policy.request_bytes.get())?;
        let body = kyubi_http_sink::confirmed_body(
            self.client
                .post(self.endpoint.clone())
                .header("content-type", "application/json")
                .body(bytes),
            self.policy.response_bytes,
        )
        .await?;
        if !kyubi_process::json::within_depth(&body, self.policy.json_depth.get()) {
            return Err(Error::Refused("response nesting exceeds its budget"));
        }
        Ok(serde_json::from_slice(&body)?)
    }
}
/// One package session; authentication material is owned by the TLS client and never formatted.
#[derive(Default)]
struct Native {
    session: Option<Session>,
    peers: Vec<PeerVersion>,
}
impl Native {
    async fn connect(
        &mut self,
        log: LogId,
        settings: SetupDraft,
        credentials: CredentialValues,
    ) -> Result<(), Error> {
        let captured = settings.clone();
        let session = tokio::task::spawn_blocking(move || -> Result<Session, Error> {
            validate(&captured)?;
            let protocol = policy()?.protocol;
            let policy = delivery()?;
            let limits = policy_material()?;
            let ca = kyubi_security::Material::read_pinned(
                std::path::Path::new(setting(&captured, "ca")?),
                setting(&captured, "ca_sha256")?,
                limits,
            )?;
            let certificate = kyubi_security::Material::read_pinned(
                std::path::Path::new(setting(&captured, "certificate")?),
                setting(&captured, "certificate_sha256")?,
                limits,
            )?;
            let site = certified_site(&certificate, &Name::new(setting(&captured, "site")?)?)?;
            let key = credentials
                .get("client_key")
                .ok_or(Error::Refused("missing private-key credential"))?;
            let tls = kyubi_protocol::http_client_config(
                kyubi_protocol::HttpTrust::Pem(&[ca.bytes().to_vec()]),
                Some((certificate.bytes(), key.expose().as_bytes())),
            )
            .map_err(|_| Error::Refused("the TLS roots or client certificate are not usable"))?;
            let client = kyubi_http_sink::builder(&policy)
                .map_err(|_| Error::Refused("the system certificate verifier cannot start"))?
                .tls_backend_preconfigured(tls)
                .build()?;
            Ok(Session {
                client,
                endpoint: endpoint(&captured)?,
                log,
                site,
                policy,
                protocol,
            })
        })
        .await??;
        let Reply::Ready { version } = session
            .exchange(Request::Hello {
                log: LogName(session.log.clone()),
                site: session.site.clone(),
            })
            .await?
        else {
            return Err(Error::Refused(
                "peer did not confirm an authenticated session",
            ));
        };
        self.peers = vec![PeerVersion {
            label: session.protocol.clone(),
            version: Some(version),
        }];
        self.session = Some(session);
        Ok(())
    }
    async fn send(&mut self, envelopes: Vec<Envelope>) -> Result<SeqId, Error> {
        let session = self
            .session
            .as_ref()
            .ok_or(Error::Refused("session is closed"))?;
        let last = envelopes.last().ok_or(Error::Refused("empty batch"))?;
        let (sequence, hash) = (last.id(), last.hash().to_string());
        let response = session
            .exchange(Request::Import {
                log: LogName(session.log.clone()),
                site: session.site.clone(),
                envelopes: envelopes.iter().map(Envelope::to_wire).collect(),
            })
            .await?;
        match response {
            Reply::Confirmed {
                sequence: confirmed,
                hash: confirmed_hash,
            } if confirmed == sequence.get() && confirmed_hash == hash => Ok(sequence),
            _ => Err(Error::Refused(
                "confirmation does not match the submitted seal head",
            )),
        }
    }
}
fn policy_material() -> Result<NonZeroUsize, Error> {
    Ok(policy()?.material_bytes)
}
#[async_trait]
impl Backend for Native {
    fn speaks(&self) -> Vec<kyubi_adapter_contract::adapter_versions::PeerVersion> {
        kyubi_sink_context::speaks()
    }
    fn peer_versions(&self) -> Vec<PeerVersion> {
        self.peers.clone()
    }
    async fn validate(&mut self, settings: SetupDraft) -> Result<(), kyubi_sink_process::Error> {
        tokio::task::spawn_blocking(move || validate(&settings))
            .await
            .map_err(kyubi_sink_process::Error::cause)?
            .map_err(kyubi_sink_process::Error::cause)
    }
    async fn open(
        &mut self,
        log: LogId,
        settings: SetupDraft,
        _: Vec<MappingRow>,
        credentials: CredentialValues,
    ) -> Result<(), kyubi_sink_process::Error> {
        self.connect(log, settings, credentials)
            .await
            .map_err(kyubi_sink_process::Error::cause)
    }
    async fn deliver(
        &mut self,
        envelopes: Vec<Envelope>,
    ) -> Result<SeqId, kyubi_sink_process::Error> {
        let first = envelopes.first().map(Envelope::id);
        if let Some((at, cause)) = self
            .session
            .as_ref()
            .and_then(|session| session.foreign_site(&envelopes))
        {
            return Err(kyubi_sink_process::Error::Refused {
                at,
                reason: cause.to_string(),
            });
        }
        match self.send(envelopes).await {
            // Nexo answers 400 only for a batch it will never accept as sent (it does not
            // continue the copy's seal chain, or claims another box or site). The link is an
            // ordered destination: the host stops on this, sends nothing after it and
            // continues from this record once a person fixed the cause.
            Err(Error::Response(kyubi_http_sink::ResponseError::Status(status)))
                if status == reqwest::StatusCode::BAD_REQUEST =>
            {
                Err(kyubi_sink_process::Error::Refused {
                    at: first.ok_or(kyubi_sink_process::Error::Protocol)?,
                    reason: "Nexo refused the batch: it does not continue the verified copy".into(),
                })
            }
            result => result.map_err(kyubi_sink_process::Error::cause),
        }
    }
    async fn maintain(&mut self) -> Result<(), kyubi_sink_process::Error> {
        let session = self
            .session
            .as_ref()
            .ok_or_else(|| kyubi_sink_process::Error::cause(Error::Refused("session is closed")))?;
        let reply = session
            .exchange(Request::Hello {
                log: LogName(session.log.clone()),
                site: session.site.clone(),
            })
            .await
            .map_err(kyubi_sink_process::Error::cause)?;
        if !matches!(reply, Reply::Ready { version } if self.peers.first().is_some_and(|peer| peer.version.as_ref() == Some(&version)))
        {
            return Err(kyubi_sink_process::Error::cause(Error::Refused(
                "peer no longer confirms the authenticated session",
            )));
        }
        Ok(())
    }
    async fn close(&mut self) -> Result<(), kyubi_sink_process::Error> {
        self.session = None;
        Ok(())
    }
}
/// Run the standard installed destination protocol.
///
/// # Errors
/// Returns configuration, runtime construction or private contract failures with their causes.
pub fn run() -> Result<(), Error> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(policy()?.runtime_threads.get())
        .enable_all()
        .build()
        .map_err(|e| Error::Host(kyubi_sink_process::Error::cause(e)))?;
    let delivery = delivery()?;
    runtime.block_on(async {
        kyubi_sink_process::server::serve(
            tokio::io::stdin(),
            tokio::io::stdout(),
            &mut Native::default(),
            delivery,
        )
        .await?;
        Ok(())
    })
}
