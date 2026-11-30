//! Rule notifications as a destination package: reads the rules log the rules role opens to
//! outputs that declare the rules capability, and sends each approved rule's `notify` action
//! whose target is one of this output's targets, once: a sent-ledger keyed by the action id
//! is synced before the batch is confirmed, and the action id travels as the e-mail
//! Message-ID and the webhook's Idempotency-Key so a receiver can drop the one possible
//! duplicate (a crash between sending and recording). Every other record is confirmed
//! without sending. Providers are data (providers.toml).
pub mod provider;
pub mod smtp;

use async_trait::async_trait;
use kyubi_adapter_contract::{
    adapter_sink::{Capability, MappingRow},
    adapter_versions::{PeerVersion, VersionRule},
    connection_setup::SetupDraft,
};
use kyubi_core::{Envelope, LogId, SeqId};
use kyubi_credentials::CredentialValues;
use kyubi_rules_contract::rules::{ActionRequest, RulesRecord};
use kyubi_sink_process::{Error, server::Backend};
use std::collections::{HashSet, VecDeque};

/// Reviewed package documents.
pub static DOCUMENTS: kyubi_sql_sink::Documents<'static> = kyubi_sql_sink::Documents {
    sql: None,
    setup: include_str!("../../../connectors/native-notify/setup.toml"),
    credentials: include_str!("../../../connectors/native-notify/credentials.toml"),
    delivery: include_str!("../../../connectors/native-notify/delivery.toml"),
    versions: include_str!("../../../connectors/native-notify/versions.toml"),
    rating: include_str!("../../../connectors/native-notify/rating.toml"),
    namespace: "notify",
    describes: false,
    writes_lines: true,
};

/// Package bounds (policy.toml, replaceable by package data).
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    /// Sent-ledger entries kept.
    pub ledger_entries: usize,
    /// Longest text sent, in characters.
    pub text_chars: usize,
    /// Longest SMTP reply line.
    pub smtp_line_bytes: usize,
    /// Most SMTP reply lines for one command.
    pub smtp_reply_lines: usize,
    /// Time each SMTP step may take.
    pub smtp_step_ms: u64,
}

/// The package's bounds.
///
/// # Errors
/// The policy data is not valid.
pub fn policy() -> Result<Policy, String> {
    kyubi_process::data::toml(
        "policy.toml",
        include_str!("../../../connectors/native-notify/policy.toml"),
    )
}

/// Exact native inventory: a destination that declares the rules capability and speaks the
/// rules records' version.
///
/// # Errors
/// The package documents are not valid.
pub fn manifest(
    path: String,
    hash: String,
    bytes: u64,
) -> Result<kyubi_adapter_contract::adapter::AdapterManifest, String> {
    let mut manifest = DOCUMENTS.manifest(path, hash, bytes)?;
    manifest
        .sink
        .as_mut()
        .ok_or("Missing sink declaration")?
        .capabilities
        .insert(Capability::Rules);
    manifest.compatibility.speaks.push(VersionRule {
        label: kyubi_rules_contract::rules::LABEL.into(),
        accepted: vec![kyubi_rules_contract::rules::VERSION.into()],
        minimum: None,
        maximum: None,
    });
    Ok(manifest)
}

/// What a notify action's parameters hold.
#[derive(serde::Deserialize)]
struct Parameters {
    target: String,
    text: String,
}

/// Where messages go.
enum Route {
    Http {
        client: reqwest::Client,
        url: reqwest::Url,
        body: String,
    },
    Mail {
        server: smtp::Server,
        from: String,
        to: Vec<String>,
        subject: String,
    },
}

/// One opened output.
#[derive(Default)]
pub struct Native {
    route: Option<Route>,
    targets: HashSet<String>,
    ledger: Option<kyubi_sink_process::ledger::Ledger>,
    retracted: VecDeque<String>,
    policy: Option<Policy>,
    /// The ledger's folder; tests set it, a running package takes the host's data folder.
    pub folder: Option<std::path::PathBuf>,
    /// The clock; tests pin it.
    pub now: Option<fn() -> i64>,
}

fn detail(text: impl Into<String>) -> Error {
    Error::Detail(text.into())
}

fn list(value: Option<&String>) -> Vec<String> {
    value
        .map(|v| {
            v.split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// Check one connection's settings against its provider; `Err` never holds a secret.
fn checked(s: &SetupDraft) -> Result<provider::Provider, Error> {
    DOCUMENTS.validate(s)?;
    let wanted = s.values.get("provider").cloned().unwrap_or_default();
    let found = provider::load()
        .map_err(detail)?
        .into_iter()
        .find(|p| p.id == wanted)
        .ok_or_else(|| detail(format!("no provider named {wanted}")))?;
    if list(s.values.get("targets")).is_empty() {
        return Err(detail("name at least one target"));
    }
    match found.transport {
        provider::Transport::HttpJson => {
            if s.values.get("webhook_url").is_none_or(String::is_empty) {
                return Err(detail(
                    "a webhook provider needs the webhook address reference",
                ));
            }
        }
        provider::Transport::Smtp => {
            let value = |k: &str| s.values.get(k).cloned().unwrap_or_default();
            if value("smtp_host").is_empty() || value("smtp_host").contains(['/', ' ', '@']) {
                return Err(detail(
                    "an e-mail provider needs the mail server's host name",
                ));
            }
            if !smtp::address_safe(&value("mail_from"))
                || list(s.values.get("mail_to")).is_empty()
                || !list(s.values.get("mail_to"))
                    .iter()
                    .all(|t| smtp::address_safe(t))
            {
                return Err(detail(
                    "the from and to addresses must be plain e-mail addresses",
                ));
            }
            let tls = value("smtp_tls");
            if !matches!(tls.as_str(), "starttls" | "tls" | "none" | "") {
                return Err(detail("mail encryption is starttls, tls or none"));
            }
            if tls != "none" && value("smtp_ca_file").is_empty() {
                return Err(detail("mail encryption needs the mail server's CA file"));
            }
        }
    }
    Ok(found)
}

impl Native {
    /// An output whose sent-ledger lives in `folder` and whose clock is `now` (tests, tools).
    pub fn at(folder: std::path::PathBuf, now: fn() -> i64) -> Self {
        Self {
            folder: Some(folder),
            now: Some(now),
            ..Self::default()
        }
    }

    fn now(&self) -> i64 {
        self.now.map_or_else(
            || {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
            },
            |f| f(),
        )
    }

    async fn send(&self, request: &ActionRequest, parameters: &Parameters) -> Result<(), Error> {
        let policy = self.policy.as_ref().ok_or(Error::Protocol)?;
        let text: String = parameters.text.chars().take(policy.text_chars).collect();
        let fields = provider::Fields {
            text,
            rule: request.principal.clone(),
            site: request.site.as_str().to_owned(),
            target: parameters.target.clone(),
            action_id: kyubi_fs::hex::encode(request.action_id.as_bytes()),
        };
        match self.route.as_ref().ok_or(Error::Protocol)? {
            Route::Http { client, url, body } => {
                let body = provider::body(body, &fields).map_err(detail)?;
                kyubi_http_sink::confirmed(
                    client
                        .post(url.clone())
                        .header("Idempotency-Key", fields.action_id.clone())
                        .json(&body),
                )
                .await
            }
            Route::Mail {
                server,
                from,
                to,
                subject,
            } => {
                let message = smtp::Message {
                    from: from.clone(),
                    to: to.clone(),
                    subject: fields.fill(subject).replace(['\r', '\n'], " "),
                    body: fields.text.clone(),
                    id: format!("{}@kyubi", fields.action_id),
                    date: smtp::rfc5322(self.now()),
                };
                smtp::send(server, &message).await.map_err(detail)
            }
        }
    }
}

#[async_trait]
impl Backend for Native {
    fn speaks(&self) -> Vec<PeerVersion> {
        vec![PeerVersion {
            label: kyubi_rules_contract::rules::LABEL.into(),
            version: Some(kyubi_rules_contract::rules::VERSION.into()),
        }]
    }
    fn peer_versions(&self) -> Vec<PeerVersion> {
        DOCUMENTS
            .compatibility()
            .map(|c| c.unannounced())
            .unwrap_or_default()
    }
    async fn validate(&mut self, s: SetupDraft) -> Result<(), Error> {
        checked(&s).map(|_| ())
    }
    async fn open(
        &mut self,
        log: LogId,
        s: SetupDraft,
        _: Vec<MappingRow>,
        credentials: CredentialValues,
    ) -> Result<(), Error> {
        let found = checked(&s)?;
        let policy = policy().map_err(detail)?;
        let value = |k: &str| s.values.get(k).cloned().unwrap_or_default();
        let secret = |k: &str| credentials.get(k).map(|v| v.expose().to_owned());
        self.route = Some(match found.transport {
            provider::Transport::HttpJson => {
                let url = secret("webhook_url")
                    .ok_or_else(|| detail("the webhook address reference did not resolve"))?;
                Route::Http {
                    client: kyubi_http_sink::client(&DOCUMENTS.delivery().map_err(detail)?)?,
                    url: kyubi_http_sink::endpoint(&url).map_err(|_| {
                        detail("the webhook address is not a plain http(s) address")
                    })?,
                    body: found.body.unwrap_or_default(),
                }
            }
            provider::Transport::Smtp => {
                let tls = match value("smtp_tls").as_str() {
                    "tls" => smtp::Tls::Tls,
                    "none" => smtp::Tls::None,
                    _ => smtp::Tls::StartTls,
                };
                let tls_config = if tls == smtp::Tls::None {
                    None
                } else {
                    let pem = std::fs::read(value("smtp_ca_file"))
                        .map_err(|_| detail("the mail server's CA file cannot be read"))?;
                    Some(
                        kyubi_protocol::TlsOptions::new(pem)
                            .client_config()
                            .map_err(detail)?,
                    )
                };
                Route::Mail {
                    server: smtp::Server {
                        host: value("smtp_host"),
                        port: value("smtp_port").parse().unwrap_or(587),
                        tls,
                        tls_config,
                        login: secret("username").zip(secret("password")),
                        line_bytes: policy.smtp_line_bytes,
                        reply_lines: policy.smtp_reply_lines,
                        step: std::time::Duration::from_millis(policy.smtp_step_ms),
                    },
                    from: value("mail_from"),
                    to: list(s.values.get("mail_to")),
                    subject: found.subject.unwrap_or_default(),
                }
            }
        });
        self.targets = list(s.values.get("targets")).into_iter().collect();
        let folder = match &self.folder {
            Some(folder) => folder.clone(),
            None => std::env::var_os(kyubi_adapter_contract::adapter_source::DATA_DIRECTORY_ENV)
                .map(std::path::PathBuf::from)
                .ok_or_else(|| detail("no data folder for the sent-ledger"))?,
        };
        let destination = std::env::var(kyubi_adapter_contract::adapter_sink::DESTINATION_ID_ENV)
            .unwrap_or_else(|_| "notify".into());
        let name: String = destination
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect();
        let path = folder.join(format!(
            "{name}-{}.ledger",
            kyubi_fs::hex::encode(log.genesis().as_bytes())
        ));
        self.ledger = Some(
            kyubi_sink_process::ledger::Ledger::open(&path, policy.ledger_entries)
                .map_err(|e| detail(format!("the sent-ledger cannot be read: {e}")))?,
        );
        self.policy = Some(policy);
        Ok(())
    }
    async fn deliver(&mut self, envelopes: Vec<Envelope>) -> Result<SeqId, Error> {
        let through = envelopes.last().ok_or(Error::Protocol)?.id();
        let cap = self.policy.as_ref().ok_or(Error::Protocol)?.ledger_entries;
        for envelope in envelopes {
            let Some(Ok(record)) = envelope.record().open::<RulesRecord>() else {
                continue;
            };
            match record {
                RulesRecord::ActionRetraction(retraction) => {
                    let id = kyubi_fs::hex::encode(retraction.action_id.as_bytes());
                    self.retracted.push_back(id);
                    while self.retracted.len() > cap {
                        self.retracted.pop_front();
                    }
                }
                RulesRecord::ActionRequest(request) => {
                    if request.operation != "notify" {
                        continue;
                    }
                    let Ok(parameters) =
                        serde_json::from_slice::<Parameters>(&request.parameters.0)
                    else {
                        continue;
                    };
                    if !self.targets.contains(&parameters.target) {
                        continue;
                    }
                    let id = kyubi_fs::hex::encode(request.action_id.as_bytes());
                    let ledger = self.ledger.as_ref().ok_or(Error::Protocol)?;
                    if ledger.has(&id) {
                        continue;
                    }
                    let how = if self.retracted.contains(&id) {
                        "retracted"
                    } else if self.now() >= request.valid_until_wall {
                        "expired"
                    } else {
                        self.send(&request, &parameters).await?;
                        "sent"
                    };
                    self.ledger
                        .as_mut()
                        .ok_or(Error::Protocol)?
                        .record(&id, how)
                        .map_err(|e| detail(format!("the sent-ledger cannot be written: {e}")))?;
                }
                _ => {}
            }
        }
        Ok(through)
    }
    async fn close(&mut self) -> Result<(), Error> {
        self.route = None;
        self.ledger = None;
        Ok(())
    }
}
