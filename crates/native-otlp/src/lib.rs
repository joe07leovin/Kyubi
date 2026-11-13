//! OpenTelemetry destination: each sealed envelope becomes one OTLP log record, posted
//! to a receiver's `/v1/logs` in the OTLP/HTTP JSON encoding. A batch counts as sent
//! only after every export request got an HTTP 2xx reply whose `partialSuccess` rejects
//! no record. OTLP announces no receiver version; it is reported as not announced.
use async_trait::async_trait;
use kyubi_core::{
    Envelope, LogId, SeqId, adapter::*, adapter_sink::*, adapter_versions::*, connection_setup::*,
    credentials::CredentialValues,
};
use kyubi_sink_process::{Error, server::Backend};
use reqwest::{
    Client, StatusCode, Url,
    header::{CONTENT_TYPE, HeaderName, HeaderValue, RETRY_AFTER},
};
use std::{path::PathBuf, sync::Arc};
use tokio::{
    net::TcpListener,
    time::{Duration, Instant, timeout_at},
};

pub mod otlp;
mod simulator;
pub use simulator::{Answer, Control, simulate};

/// Package-owned HTTP bounds.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    /// Package-owned protocol namespace.
    pub namespace: String,
    /// Package/simulator worker threads.
    pub runtime_threads: std::num::NonZeroUsize,
    /// Largest export request body.
    pub body_bytes: std::num::NonZeroUsize,
    /// Largest reply body read from the receiver.
    pub reply_bytes: std::num::NonZeroUsize,
    /// Request line and headers the simulator accepts.
    pub header_bytes: std::num::NonZeroUsize,
    /// Connect deadline in milliseconds.
    pub timeout_ms: std::num::NonZeroU64,
    /// Instrumentation scope name of every export.
    pub scope_name: String,
}
/// Captured protocol bounds.
pub fn policy() -> Result<Policy, String> {
    kyubi_sink_process::data::toml(
        "policy.toml",
        include_str!("../../../connectors/native-otlp/policy.toml"),
    )
    .map_err(|e| e.to_string())
}
/// Package-owned destination budgets.
pub fn delivery() -> Result<DeliveryPolicy, String> {
    kyubi_sink_process::data::toml(
        "delivery.toml",
        include_str!("../../../connectors/native-otlp/delivery.toml"),
    )
    .map_err(|e| e.to_string())
}
/// Far-side declarations and served representations.
pub fn compatibility() -> Result<Compatibility, String> {
    kyubi_sink_process::data::toml(
        "versions.toml",
        include_str!("../../../connectors/native-otlp/versions.toml"),
    )
    .map_err(|e| e.to_string())
}
/// Setup descriptor; representation choices come from the compatibility data.
pub fn declaration() -> Result<SetupAdapter, String> {
    Ok(compatibility()?.setup(
        kyubi_sink_process::data::toml(
            "setup.toml",
            include_str!("../../../connectors/native-otlp/setup.toml"),
        )
        .map_err(|e| e.to_string())?,
    ))
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct CredentialMetadata {
    credentials: Vec<kyubi_core::credentials::CredentialDeclaration>,
}
fn credentials() -> Result<Vec<kyubi_core::credentials::CredentialDeclaration>, String> {
    kyubi_sink_process::data::toml::<CredentialMetadata>(
        "credentials.toml",
        include_str!("../../../connectors/native-otlp/credentials.toml"),
    )
    .map(|metadata| metadata.credentials)
    .map_err(|_| "Invalid credential declaration".into())
}
/// The standard inventory/manifest builder.
pub fn manifest(path: String, sha256: String, bytes: u64) -> Result<AdapterManifest, String> {
    kyubi_sink_process::package::manifest(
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
            include_str!("../../../connectors/native-otlp/rating.toml"),
        )
        .map_err(|e| e.to_string())?,
        credentials()?,
        vec![policy()?.namespace],
        compatibility()?,
    )
}

fn value<'a>(settings: &'a SetupDraft, name: &str) -> &'a str {
    settings.values.get(name).map(String::as_str).unwrap_or("")
}
/// Headers the HTTP client owns; the authentication header may not replace them.
const RESERVED: [&str; 12] = [
    "host",
    "content-type",
    "content-length",
    "content-encoding",
    "transfer-encoding",
    "connection",
    "proxy-authorization",
    "proxy-connection",
    "te",
    "trailer",
    "upgrade",
    "expect",
];
/// The logs URL below the base address, after the package's own address rules.
fn target(endpoint: &str) -> Result<Url, Error> {
    let bad = |why: &str| Error::Detail(format!("Receiver {why}"));
    // The shared HTTP destination rules: http or https, no credentials, query or fragment.
    let base = kyubi_http_sink::endpoint(endpoint).map_err(|_| {
        bad("must be an http or https address without credentials (use the header reference), query or fragment")
    })?;
    if base.host_str().is_none() {
        return Err(bad("must be an http or https address with a host"));
    }
    let path = format!("{}/{}", base.path().trim_end_matches('/'), otlp::LOGS_PATH);
    let mut logs = base;
    logs.set_path(&path);
    Ok(logs)
}
fn loopback(url: &Url) -> bool {
    let host = url.host_str().unwrap_or("");
    host.eq_ignore_ascii_case("localhost")
        || host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}
fn header_name(settings: &SetupDraft) -> Result<HeaderName, Error> {
    HeaderName::from_bytes(value(settings, "header_name").as_bytes())
        .ok()
        .filter(|name| !RESERVED.contains(&name.as_str()))
        .ok_or_else(|| {
            Error::Detail(
                "Authentication header must be an HTTP header name the client does not own".into(),
            )
        })
}
/// Package-owned field rules on top of the declared setup form.
fn validate_settings(settings: &SetupDraft) -> Result<Url, Error> {
    declaration()
        .map_err(Error::Detail)?
        .validate_draft_details(settings)
        .map_err(Error::Detail)?;
    compatibility()
        .map_err(Error::Detail)?
        .check_selection(settings)
        .map_err(Error::Detail)?;
    let logs = target(value(settings, "endpoint"))?;
    if value(settings, "service_name").trim().is_empty() {
        return Err(Error::Detail("Service name must not be empty".into()));
    }
    header_name(settings)?;
    otlp::layout(value(settings, kyubi_sink_layout::SETTING)).map_err(Error::Detail)?;
    if !value(settings, "header_value").is_empty() && logs.scheme() == "http" && !loopback(&logs) {
        return Err(Error::Detail(
            "An authentication header is sent only over https, or over http to a loopback receiver"
                .into(),
        ));
    }
    Ok(logs)
}

/// One configured receiver; requests reuse the client's connection.
struct Session {
    client: Client,
    logs: Url,
    log: LogId,
    service: String,
    scope: String,
    layout: kyubi_sink_layout::Layout,
    header: Option<(HeaderName, HeaderValue)>,
    secrets: CredentialValues,
    per_request: usize,
    body_bytes: usize,
    reply_bytes: usize,
}
impl Session {
    /// Post one export request and decide whether every record in it was accepted.
    async fn export(&self, envelopes: &[Envelope]) -> Result<(), Error> {
        let first = envelopes.first().ok_or(Error::Protocol)?.id().get();
        let last = envelopes.last().ok_or(Error::Protocol)?.id().get();
        let records = format!("records {}:{first}..={last}", self.log);
        let names = otlp::Names {
            layout: &self.layout,
            service: &self.service,
            scope: &self.scope,
        };
        let body = otlp::export(&names, &self.log, envelopes);
        if body.len() > self.body_bytes {
            return Err(Error::Detail(format!(
                "Export of {records} needs {} bytes; this package sends at most {}",
                body.len(),
                self.body_bytes
            )));
        }
        let mut request = self
            .client
            .post(self.logs.clone())
            .header(CONTENT_TYPE, "application/json")
            .body(body);
        if let Some((name, value)) = &self.header {
            request = request.header(name.clone(), value.clone());
        }
        let failed = |e: reqwest::Error| {
            let cause = if e.is_connect() {
                "cannot connect"
            } else if e.is_timeout() {
                "timed out"
            } else {
                "connection failed"
            };
            Error::Detail(format!("OTLP receiver {}: {cause}", self.logs))
        };
        let mut response = request.send().await.map_err(failed)?;
        let status = response.status();
        let retry = response
            .headers()
            .get(RETRY_AFTER)
            .and_then(|value| value.to_str().ok())
            .filter(|value| value.len() <= 64)
            .map(|value| format!("; receiver asks to retry after {value}"))
            .unwrap_or_default();
        let mut reply = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(failed)? {
            if chunk.len() > self.reply_bytes.saturating_sub(reply.len()) {
                return Err(Error::Detail(format!(
                    "OTLP receiver reply to {records} exceeds {} bytes",
                    self.reply_bytes
                )));
            }
            reply.extend_from_slice(&chunk);
        }
        let said = |text: String| -> String {
            let text: String = text.chars().take(256).collect();
            if text.is_empty() {
                text
            } else {
                format!(": {text}")
            }
        };
        if !status.is_success() {
            let message = said(otlp::status_message(&reply));
            let cause = if matches!(
                status,
                StatusCode::TOO_MANY_REQUESTS
                    | StatusCode::BAD_GATEWAY
                    | StatusCode::SERVICE_UNAVAILABLE
                    | StatusCode::GATEWAY_TIMEOUT
            ) {
                format!(
                    "OTLP receiver is busy (HTTP {}) and did not take {records}{message}{retry}; it will be sent again",
                    status.as_u16()
                )
            } else {
                format!(
                    "OTLP receiver refused {records} with HTTP {}{message}",
                    status.as_u16()
                )
            };
            return Err(Error::destination(cause, &self.secrets));
        }
        let (rejected, message) = otlp::rejected(&reply).map_err(Error::Detail)?;
        if rejected > 0 {
            return Err(Error::destination(
                format!(
                    "OTLP receiver rejected {rejected} of {records}{}",
                    said(message)
                ),
                &self.secrets,
            ));
        }
        Ok(())
    }
    /// Export in envelope order, one request at a time.
    async fn publish(&self, envelopes: &[Envelope]) -> Result<(), Error> {
        for chunk in envelopes.chunks(self.per_request) {
            self.export(chunk).await?;
        }
        Ok(())
    }
}

/// One OTLP receiver per destination; nothing is shared between destinations.
pub struct Native {
    session: Option<Session>,
    peers: Vec<PeerVersion>,
    confirm_within: Duration,
}
impl Default for Native {
    fn default() -> Self {
        Self {
            session: None,
            peers: Vec::new(),
            confirm_within: Duration::from_secs(15),
        }
    }
}
#[async_trait]
impl Backend for Native {
    fn peer_versions(&self) -> Vec<PeerVersion> {
        self.peers.clone()
    }
    async fn validate(&mut self, settings: SetupDraft) -> Result<(), Error> {
        validate_settings(&settings).map(|_| ())
    }
    async fn open(
        &mut self,
        log: LogId,
        settings: SetupDraft,
        _: Vec<MappingRow>,
        credentials: CredentialValues,
    ) -> Result<(), Error> {
        self.session = None;
        self.peers.clear();
        let logs = validate_settings(&settings)?;
        let policy = policy().map_err(Error::Detail)?;
        let delivery = delivery().map_err(Error::Detail)?;
        let header = match credentials.get("header_value") {
            Some(secret) if !value(&settings, "header_value").is_empty() => {
                let mut header = HeaderValue::from_str(secret.expose()).map_err(|_| {
                    Error::Detail(
                        "The header value reference holds characters an HTTP header cannot carry"
                            .into(),
                    )
                })?;
                header.set_sensitive(true);
                Some((header_name(&settings)?, header))
            }
            None if value(&settings, "header_value").is_empty() => None,
            None => {
                return Err(Error::Detail(
                    "The header value reference did not resolve".into(),
                ));
            }
            Some(_) => return Err(Error::Protocol),
        };
        if credentials.len() > usize::from(header.is_some()) {
            return Err(Error::Protocol);
        }
        let ack = Duration::from_millis(delivery.ack_timeout_ms.get());
        let client = Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .tls_version_min(reqwest::tls::Version::TLS_1_2)
            .referer(false)
            .pool_max_idle_per_host(1)
            .connect_timeout(Duration::from_millis(policy.timeout_ms.get()))
            .timeout(ack)
            .build()
            .map_err(|_| Error::Detail("Cannot prepare the HTTP client".into()))?;
        // Half the host's exchange deadline, so the cause reaches the host before it gives up.
        self.confirm_within = Duration::from_millis(delivery.ack_timeout_ms.get().div_ceil(2));
        self.session = Some(Session {
            client,
            logs,
            log,
            service: value(&settings, "service_name").to_owned(),
            scope: policy.scope_name.clone(),
            layout: otlp::layout(value(&settings, kyubi_sink_layout::SETTING))
                .map_err(Error::Detail)?,
            header,
            secrets: credentials,
            per_request: delivery.in_flight.get(),
            body_bytes: policy.body_bytes.get(),
            reply_bytes: policy.reply_bytes.get(),
        });
        // OTLP has no version announcement: report it as not announced, never invented.
        self.peers = compatibility().map_err(Error::Detail)?.unannounced();
        Ok(())
    }
    async fn deliver(&mut self, envelopes: Vec<Envelope>) -> Result<SeqId, Error> {
        let through = envelopes.last().ok_or(Error::Protocol)?.id();
        let session = self.session.as_ref().ok_or(Error::Io)?;
        let deadline = Instant::now() + self.confirm_within;
        match timeout_at(deadline, session.publish(&envelopes)).await {
            Ok(Ok(())) => Ok(through),
            Ok(Err(error)) => Err(error),
            Err(_) => Err(Error::Timeout),
        }
    }
    async fn maintain(&mut self) -> Result<(), Error> {
        Ok(())
    }
    async fn close(&mut self) -> Result<(), Error> {
        self.session = None;
        Ok(())
    }
}

/// Standard private server, or this package's loopback simulator.
pub async fn run(args: &[String]) -> Result<(), String> {
    if args.first().is_some_and(|arg| arg == "--simulate") {
        let listener = TcpListener::bind(args.get(1).ok_or("Missing simulator endpoint")?)
            .await
            .map_err(|e| e.to_string())?;
        let receipts = PathBuf::from(args.get(2).ok_or("Missing receipts path")?);
        println!(
            "READY {}",
            listener.local_addr().map_err(|e| e.to_string())?
        );
        return simulate(listener, receipts, Arc::default()).await;
    }
    if !args.is_empty() {
        return Err("Unexpected package arguments".into());
    }
    kyubi_sink_process::server::serve(
        tokio::io::stdin(),
        tokio::io::stdout(),
        &mut Native::default(),
        delivery()?,
    )
    .await
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests;
