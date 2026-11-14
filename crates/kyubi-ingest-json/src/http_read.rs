//! Native read transport for generic endpoint and vendor-plugin read plans:
//! GET, or a body-carrying read (a query in the body) the profile declares.
//! No vendor schema, mutation, checkpoint or WAL writer belongs here.
use crate::plugin::read::{ReadMethod, ReadPlan};
use reqwest::{
    Client, Url,
    header::{HeaderMap, HeaderName, HeaderValue},
};
use std::{
    net::IpAddr,
    num::{NonZeroU64, NonZeroUsize},
    time::Duration,
};
use tokio::sync::Semaphore;

/// Explicit certificate trust selection. Verification is never disabled.
pub enum TrustRoots {
    /// Platform trust as provided by the pinned TLS backend.
    System,
    /// Only these PEM certificates, with no fallback to platform roots.
    Only(Vec<Vec<u8>>),
    /// A reviewed PEM trust file pinned to its exact approved bytes.
    ReviewedFile {
        /// Host-owned file, never supplied by a plugin.
        path: std::path::PathBuf,
        /// Approved exact-file SHA-256.
        sha256: String,
        /// Explicit file read budget.
        byte_limit: NonZeroUsize,
    },
}
/// Trusted deployment configuration, never constructed from a plugin result.
/// Header values may contain credentials; this deliberately implements no Debug.
pub struct HttpReadConfig {
    /// Configured API directory, ending with a slash, without query/userinfo.
    pub base_url: String,
    /// Fixed host-owned headers. Routing/framing headers are forbidden.
    pub headers: Vec<(String, String)>,
    /// Explicit local fixture exception; only numeric loopback addresses.
    pub allow_loopback_http: bool,
    /// Certificate roots selected independently of the vendor plugin.
    pub trust: TrustRoots,
    /// The body-carrying read the profile declares, if any. Without it every
    /// plan that states another method or carries a body is refused.
    pub read_body: Option<DeclaredBody>,
}
/// A body-carrying read declared by the profile (data), never by a plan.
pub struct DeclaredBody {
    /// The one read-safe method besides GET the plans may state.
    pub method: ReadMethod,
    /// Content type sent with the body, for example `application/json`.
    pub content_type: String,
}
/// Per-instance limits supplied by deployment settings.
#[derive(Clone, Copy, serde::Deserialize)]
pub struct HttpReadLimits {
    /// Whole request including connection and body acquisition.
    pub timeout_ms: NonZeroU64,
    /// Maximum response entity bytes retained.
    pub response_bytes: NonZeroUsize,
    /// Maximum retained response header name/value bytes in aggregate.
    pub response_header_bytes: NonZeroUsize,
    /// Maximum encoded path and query bytes.
    pub request_target_bytes: NonZeroUsize,
    /// Maximum active requests and maximum idle pooled connections.
    pub max_in_flight: NonZeroUsize,
    /// Maximum body bytes of a body-carrying read; absent allows none.
    #[serde(default)]
    pub request_body_bytes: Option<NonZeroUsize>,
}
/// Redacted errors never include URLs, headers or source response bodies.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum HttpReadError {
    /// Invalid deployment URL, trust, headers or limits.
    #[error("invalid HTTP read configuration")]
    Configuration,
    /// Read plan attempts to leave its configured path/origin.
    #[error("invalid HTTP read target")]
    Target,
    /// Instance request capacity is occupied.
    #[error("HTTP read capacity reached")]
    Busy,
    /// Plan states a method or body the profile did not declare.
    #[error("HTTP read method or body not declared by the profile")]
    Undeclared,
    /// Request target, request body or response body exceeded its budget.
    #[error("HTTP read byte budget exceeded")]
    Budget,
    /// Request or body read timed out.
    #[error("HTTP read timed out")]
    Timeout,
    /// Connection, TLS or body framing failed.
    #[error("HTTP read transport failed")]
    Transport,
    /// Non-success status; redirects are never followed.
    #[error("HTTP read returned status {0}")]
    Status(u16),
    /// Server used a content encoding this raw-byte transport does not accept.
    #[error("HTTP read content encoding is unsupported")]
    Encoding,
}
/// Native response metadata, including cursor/retry headers for host policy.
/// No Debug implementation: headers/body can contain sensitive vendor data.
pub struct ReadResponse {
    /// Native HTTP status; no redirect/retry is performed for any status.
    pub status: u16,
    /// Normalized header names and exact field-value bytes.
    pub headers: Vec<(String, Vec<u8>)>,
    /// Response entity bytes, without text conversion or JSON reserialization.
    pub body: Vec<u8>,
}
impl ReadResponse {
    /// Shared success check; retry/auth policy may inspect metadata beforehand.
    pub fn ensure_success(&self) -> Result<(), HttpReadError> {
        if reqwest::StatusCode::from_u16(self.status).is_ok_and(|status| status.is_success()) {
            Ok(())
        } else {
            Err(HttpReadError::Status(self.status))
        }
    }
}
/// Fixed-origin read transport with no automatic retry, redirect or proxy use.
/// It returns response entity bytes unchanged; interpretation stays in plugins.
pub struct HttpReadTransport {
    client: Client,
    base: Url,
    headers: HeaderMap,
    read_body: Option<(ReadMethod, HeaderValue)>,
    limits: HttpReadLimits,
    capacity: Semaphore,
}
impl HttpReadTransport {
    /// Builds one isolated client/pool. Construction does not contact a source.
    pub fn new(config: HttpReadConfig, limits: HttpReadLimits) -> Result<Self, HttpReadError> {
        let bad = || HttpReadError::Configuration;
        if limits.max_in_flight.get() > Semaphore::MAX_PERMITS
            || tokio::time::Instant::now()
                .checked_add(Duration::from_millis(limits.timeout_ms.get()))
                .is_none()
            || config.base_url.chars().any(char::is_control)
            || config.base_url.contains(['\\', '%'])
        {
            return Err(bad());
        }
        let base = Url::parse(&config.base_url).map_err(|_| bad())?;
        let loopback = base
            .host_str()
            .and_then(|host| host.trim_matches(['[', ']']).parse::<IpAddr>().ok())
            .is_some_and(|address| address.is_loopback());
        if base.host_str().is_none()
            || !base.username().is_empty()
            || base.password().is_some()
            || base.query().is_some()
            || base.fragment().is_some()
            || !base.path().ends_with('/')
            || !(base.scheme() == "https"
                || (base.scheme() == "http" && config.allow_loopback_http && loopback))
        {
            return Err(bad());
        }
        // Reject normalization of dot components rather than silently changing
        // the configured directory before credentials are bound to it.
        if config
            .base_url
            .split('/')
            .any(|part| matches!(part, "." | ".."))
        {
            return Err(bad());
        }
        let mut headers = HeaderMap::new();
        for (name, value) in config.headers {
            let name = HeaderName::from_bytes(name.as_bytes()).map_err(|_| bad())?;
            if matches!(
                name.as_str(),
                "host"
                    | "content-length"
                    | "transfer-encoding"
                    | "connection"
                    | "proxy-authorization"
                    | "proxy-connection"
                    | "accept-encoding"
                    | "te"
                    | "trailer"
                    | "upgrade"
                    | "expect"
            ) || headers.contains_key(&name)
            {
                return Err(bad());
            }
            let mut value = HeaderValue::from_str(&value).map_err(|_| bad())?;
            value.set_sensitive(true);
            headers.insert(name, value);
        }
        let mut builder = Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .tls_version_min(reqwest::tls::Version::TLS_1_2)
            .tls_sslkeylogfile(false)
            .referer(false)
            .no_gzip()
            .no_brotli()
            .no_deflate()
            .no_zstd()
            .pool_max_idle_per_host(limits.max_in_flight.get())
            .pool_idle_timeout(None)
            .timeout(Duration::from_millis(limits.timeout_ms.get()));
        let roots = match config.trust {
            TrustRoots::System => None,
            TrustRoots::Only(roots) => Some(roots),
            TrustRoots::ReviewedFile {
                path,
                sha256,
                byte_limit,
            } => Some(vec![
                kyubi_security::Material::read_pinned(&path, &sha256, byte_limit)
                    .map_err(|_| bad())?
                    .bytes()
                    .to_vec(),
            ]),
        };
        if let Some(roots) = roots {
            if roots.is_empty() {
                return Err(bad());
            }
            let mut certificates = Vec::new();
            for pem in roots {
                let parsed = reqwest::Certificate::from_pem_bundle(&pem).map_err(|_| bad())?;
                if parsed.is_empty() {
                    return Err(bad());
                }
                certificates.extend(parsed);
            }
            builder = builder.tls_certs_only(certificates);
        }
        let read_body = match config.read_body {
            None => None,
            // GET carries no body; a declared body needs a policy budget and
            // its own content type, not a fixed header that could disagree.
            Some(declared)
                if declared.method == ReadMethod::Get
                    || limits.request_body_bytes.is_none()
                    || headers.contains_key(reqwest::header::CONTENT_TYPE) =>
            {
                return Err(bad());
            }
            Some(declared) => Some((
                declared.method,
                HeaderValue::from_str(&declared.content_type).map_err(|_| bad())?,
            )),
        };
        let client = builder.build().map_err(|_| bad())?;
        Ok(Self {
            client,
            base,
            headers,
            read_body,
            limits,
            capacity: Semaphore::new(limits.max_in_flight.get()),
        })
    }
    /// Available instance request slots, without a hidden waiting queue.
    pub fn available_capacity(&self) -> usize {
        self.capacity.available_permits()
    }
    /// Resolves separate path/query components beneath the configured directory.
    /// Public plan fields are rechecked even if constructed without the decoder.
    fn target(&self, plan: &ReadPlan) -> Result<Url, HttpReadError> {
        if plan.path.is_empty()
            || plan.path.iter().any(|part| {
                matches!(part.as_str(), "." | "..")
                    || part.as_str().contains(['/', '\\', '%', '?', '#', ':'])
            })
        {
            return Err(HttpReadError::Target);
        }
        let budget = self.limits.request_target_bytes.get();
        if self.base.path().len() > budget {
            return Err(HttpReadError::Budget);
        }
        let mut target = self.base.clone();
        for part in &plan.path {
            let separator = usize::from(!target.path().ends_with('/'));
            if target
                .path()
                .len()
                .checked_add(separator)
                .and_then(|size| size.checked_add(part.as_str().len()))
                .is_none_or(|size| size > budget)
            {
                return Err(HttpReadError::Budget);
            }
            target
                .path_segments_mut()
                .map_err(|_| HttpReadError::Target)?
                .pop_if_empty()
                .push(part.as_str());
            if target.path().len() > budget {
                return Err(HttpReadError::Budget);
            }
        }
        let mut names = std::collections::BTreeSet::new();
        for (name, value) in &plan.query {
            if !names.insert(name.as_str()) || value.chars().any(char::is_control) {
                return Err(HttpReadError::Target);
            }
            // Encoded components never shrink. Refuse an oversized raw value
            // before the URI builder allocates its escaped representation.
            if target_length(&target)?
                .checked_add(name.as_str().len())
                .and_then(|size| size.checked_add(value.len()))
                .and_then(|size| size.checked_add(2))
                .is_none_or(|size| size > budget)
            {
                return Err(HttpReadError::Budget);
            }
            target.query_pairs_mut().append_pair(name.as_str(), value);
            if target_length(&target)? > budget {
                return Err(HttpReadError::Budget);
            }
        }
        if target.origin() != self.base.origin() || !target.path().starts_with(self.base.path()) {
            return Err(HttpReadError::Target);
        }
        Ok(target)
    }
    /// Makes one read: a GET, or the body-carrying read the profile declared,
    /// sending exactly the plan's body. Preserves entity bytes and releases
    /// admission on cancel. Read allowlists/activation and session
    /// provisioning belong to composition.
    pub async fn read(&self, plan: &ReadPlan) -> Result<ReadResponse, HttpReadError> {
        let _permit = self
            .capacity
            .try_acquire()
            .map_err(|_| HttpReadError::Busy)?;
        let request = match (plan.method, &plan.body, &self.read_body) {
            (ReadMethod::Get, None, _) => self.client.get(self.target(plan)?),
            (method, Some(body), Some((declared, content_type)))
                if method == *declared && method != ReadMethod::Get =>
            {
                if self
                    .limits
                    .request_body_bytes
                    .is_none_or(|budget| body.len() > budget.get())
                {
                    return Err(HttpReadError::Budget);
                }
                let method = match method {
                    ReadMethod::Post => reqwest::Method::POST,
                    ReadMethod::Get => return Err(HttpReadError::Undeclared),
                };
                self.client
                    .request(method, self.target(plan)?)
                    .header(reqwest::header::CONTENT_TYPE, content_type.clone())
                    .body(body.clone())
            }
            _ => return Err(HttpReadError::Undeclared),
        };
        self.execute(request).await
    }
    /// Host-only durable-ingress POST, separate from body-carrying reads: its
    /// plan is host-built and its receipt semantics belong to delivery.
    pub(crate) async fn post_submission(
        &self,
        plan: &ReadPlan,
        body: &[u8],
    ) -> Result<ReadResponse, HttpReadError> {
        let _permit = self
            .capacity
            .try_acquire()
            .map_err(|_| HttpReadError::Busy)?;
        if body.len() > crate::MAX_BODY_BYTES {
            return Err(HttpReadError::Budget);
        }
        let target = self.target(plan)?;
        self.execute(self.client.post(target).body(body.to_vec()))
            .await
    }
    async fn execute(
        &self,
        request: reqwest::RequestBuilder,
    ) -> Result<ReadResponse, HttpReadError> {
        let read = async {
            let mut response = request
                .headers(self.headers.clone())
                .send()
                .await
                .map_err(transport_error)?;
            if response
                .headers()
                .get_all(reqwest::header::CONTENT_ENCODING)
                .iter()
                .any(|value| !value.as_bytes().eq_ignore_ascii_case(b"identity"))
            {
                return Err(HttpReadError::Encoding);
            }
            let mut header_bytes = 0_usize;
            let mut headers = Vec::new();
            for (name, value) in response.headers() {
                header_bytes = header_bytes
                    .checked_add(name.as_str().len())
                    .and_then(|bytes| bytes.checked_add(value.as_bytes().len()))
                    .ok_or(HttpReadError::Budget)?;
                if header_bytes > self.limits.response_header_bytes.get() {
                    return Err(HttpReadError::Budget);
                }
                headers.push((name.as_str().to_owned(), value.as_bytes().to_vec()));
            }
            let budget = self.limits.response_bytes.get();
            if response
                .content_length()
                .is_some_and(|length| length > budget as u64)
            {
                return Err(HttpReadError::Budget);
            }
            let mut body = Vec::new();
            while let Some(chunk) = response.chunk().await.map_err(transport_error)? {
                if chunk.len() > budget.saturating_sub(body.len()) {
                    return Err(HttpReadError::Budget);
                }
                body.extend_from_slice(&chunk);
            }
            Ok(ReadResponse {
                status: response.status().as_u16(),
                headers,
                body,
            })
        };
        tokio::time::timeout(Duration::from_millis(self.limits.timeout_ms.get()), read)
            .await
            .map_err(|_| HttpReadError::Timeout)?
    }
}
fn transport_error(error: reqwest::Error) -> HttpReadError {
    if error.is_timeout() {
        HttpReadError::Timeout
    } else {
        HttpReadError::Transport
    }
}

fn target_length(target: &Url) -> Result<usize, HttpReadError> {
    target
        .path()
        .len()
        .checked_add(target.query().map_or(0, |query| query.len() + 1))
        .ok_or(HttpReadError::Budget)
}
