//! One fixed-origin HTTP client: every request stays under the configured endpoint, carries
//! the connection's authentication, waits for a rate-limit slot and an in-flight slot, and
//! is retried only for transient failures, within settings. Answers are kept byte-exact
//! (no decompression) under their byte budgets.
use crate::{
    Error,
    auth::{Auth, Authorizer, Credential, Mtls},
    paging::{PageFacts, Pager, Paging},
    retry::{RateLimit, Retry, Verdict},
    secret::Secrets,
    settings::{HttpSettings, Limits},
};
use kyubi_retry::Clock;
use reqwest::{
    Url,
    header::{HeaderMap, HeaderName, HeaderValue},
};
use serde::Deserialize;
use std::{net::IpAddr, num::NonZeroUsize, sync::Arc, time::Duration};
use tokio::sync::Semaphore;

/// Request method.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Method {
    /// Read.
    Get,
    /// Read the headers only.
    Head,
    /// Create or act.
    Post,
    /// Replace.
    Put,
    /// Change.
    Patch,
    /// Remove.
    Delete,
}
impl Method {
    fn wire(self) -> reqwest::Method {
        match self {
            Self::Get => reqwest::Method::GET,
            Self::Head => reqwest::Method::HEAD,
            Self::Post => reqwest::Method::POST,
            Self::Put => reqwest::Method::PUT,
            Self::Patch => reqwest::Method::PATCH,
            Self::Delete => reqwest::Method::DELETE,
        }
    }
}

/// A request body and its media type.
#[derive(Clone, PartialEq, Eq)]
pub struct Body {
    /// `Content-Type` sent with it.
    pub content_type: String,
    /// Exact bytes.
    pub bytes: Vec<u8>,
}

/// One request below the endpoint. Path segments and query values are raw text; the client
/// encodes them, so no value can add a segment, a parameter or leave the endpoint.
#[derive(Clone, Default)]
pub struct Request {
    /// Method (GET when not set).
    pub method: Option<Method>,
    /// Raw path segments below the endpoint.
    pub path: Vec<String>,
    /// Raw query pairs, in order.
    pub query: Vec<(String, String)>,
    /// Extra headers (plain values, never secrets).
    pub headers: Vec<(String, String)>,
    /// Body, if any.
    pub body: Option<Body>,
    /// A shorter whole-exchange deadline for this request than `timeout_ms` (never longer).
    pub timeout: Option<Duration>,
    /// A next link the pager checked; replaces path and query.
    pub(crate) link: Option<Url>,
}
impl std::fmt::Debug for Request {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Request({:?}, {} segments, {} query pairs, {} body bytes)",
            self.method.unwrap_or(Method::Get),
            self.path.len(),
            self.query.len(),
            self.body.as_ref().map_or(0, |b| b.bytes.len())
        )
    }
}
impl Request {
    /// A request with a method and path.
    pub fn new(method: Method, path: Vec<String>) -> Self {
        Self {
            method: Some(method),
            path,
            ..Self::default()
        }
    }
    /// Set (replace) one query parameter.
    pub fn set_query(&mut self, name: &str, value: String) {
        self.query.retain(|(n, _)| n != name);
        self.query.push((name.to_owned(), value));
    }
}

/// One answer, byte-exact. `Debug` shows status and sizes only.
pub struct Response {
    /// HTTP status.
    pub status: u16,
    /// Header names (lower case) and exact value bytes.
    pub headers: Vec<(String, Vec<u8>)>,
    /// Body bytes.
    pub body: Vec<u8>,
    pub(crate) url: Url,
}
impl std::fmt::Debug for Response {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Response({}, {} headers, {} body bytes)",
            self.status,
            self.headers.len(),
            self.body.len()
        )
    }
}
impl Response {
    /// Every value of one header (name compared without case).
    pub fn header_values<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a [u8]> + 'a {
        self.headers
            .iter()
            .filter(move |(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_slice())
    }
    /// The first value of one header as text.
    pub fn header<'a>(&'a self, name: &'a str) -> Option<&'a str> {
        self.header_values(name)
            .next()
            .and_then(|v| std::str::from_utf8(v).ok())
    }
    /// Whether the status is 2xx.
    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }
    /// The answer if 2xx, else [`Error::Status`].
    ///
    /// # Errors
    /// A non-success status.
    pub fn success(self) -> Result<Self, Error> {
        if self.is_success() {
            Ok(self)
        } else {
            Err(Error::Status(self.status))
        }
    }
}

/// Which certificate authorities are trusted. Verification is never turned off.
#[derive(Clone, Default)]
pub enum Trust {
    /// The platform roots of the TLS backend.
    #[default]
    System,
    /// Only these PEM certificates.
    Pem(Vec<u8>),
}

/// One connection: where, how it authenticates, what it trusts.
#[derive(Clone, Default)]
pub struct ClientConfig {
    /// Endpoint directory (ends with `/`; HTTPS, or HTTP to a numeric loopback address with
    /// `allow_loopback_http`). No user info, query or fragment.
    pub base_url: String,
    /// Consent to plain HTTP toward a simulator on this computer.
    pub allow_loopback_http: bool,
    /// Trusted roots.
    pub trust: Trust,
    /// Authentication.
    pub auth: Auth,
    /// Client certificate.
    pub mtls: Option<Mtls>,
    /// Fixed plain headers of every request.
    pub headers: Vec<(String, String)>,
}

/// Headers neither a profile nor a caller may set: framing and routing belong to the client.
const RESERVED: &[&str] = &[
    "host",
    "content-length",
    "transfer-encoding",
    "connection",
    "proxy-authorization",
    "proxy-connection",
    "accept-encoding",
    "te",
    "trailer",
    "upgrade",
    "expect",
    "cookie",
];

fn check_url(text: &str, allow_loopback_http: bool, directory: bool) -> Result<Url, Error> {
    if text.chars().any(char::is_control)
        || text.contains('\\')
        || text.split('/').any(|p| matches!(p, "." | ".."))
    {
        return Err(Error::Config("the endpoint is not a plain URL"));
    }
    let url = Url::parse(text).map_err(|_| Error::Config("the endpoint is not a URL"))?;
    let loopback = url
        .host_str()
        .and_then(|h| h.trim_matches(['[', ']']).parse::<IpAddr>().ok())
        .is_some_and(|a| a.is_loopback());
    if url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || (directory && !url.path().ends_with('/'))
    {
        return Err(Error::Config(
            "the endpoint holds credentials, a query or a fragment, or does not end in /",
        ));
    }
    match url.scheme() {
        "https" => Ok(url),
        "http" if allow_loopback_http && loopback => Ok(url),
        _ => Err(Error::Config(
            "the endpoint must be HTTPS (plain HTTP only to loopback, with consent)",
        )),
    }
}

fn header(name: &str, value: &str) -> Result<(HeaderName, HeaderValue), Error> {
    let name = HeaderName::from_bytes(name.as_bytes())
        .map_err(|_| Error::Config("a header name is invalid"))?;
    if RESERVED.contains(&name.as_str()) {
        return Err(Error::Config("a header is reserved for the client"));
    }
    if !crate::template::header_value_ok(value) {
        return Err(Error::Template(
            "a header value holds a character it cannot hold",
        ));
    }
    let value =
        HeaderValue::from_str(value).map_err(|_| Error::Config("a header value is invalid"))?;
    Ok((name, value))
}

/// A prepared target. URLs may contain a query credential and must never be logged.
pub struct Prepared {
    /// Exact target, after credential placement.
    pub url: Url,
    /// Validated headers with sensitive values marked.
    pub headers: HeaderMap,
    _permit: tokio::sync::OwnedSemaphorePermit,
}

/// The client. No `Debug` of its contents: it holds credentials.
pub struct Client {
    http: reqwest::Client,
    base: Url,
    settings: HttpSettings,
    headers: HeaderMap,
    auth: Authorizer,
    capacity: Arc<Semaphore>,
    rate: RateLimit,
    clock: Arc<dyn Clock>,
}
impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Client([REDACTED])")
    }
}

impl Client {
    /// Build the client; resolves the connection's secrets once. Contacts nobody.
    ///
    /// # Errors
    /// Invalid endpoint, headers, trust or settings, or a secret that does not resolve.
    pub fn new(
        config: ClientConfig,
        settings: HttpSettings,
        secrets: &Secrets,
        clock: Arc<dyn Clock>,
    ) -> Result<Self, Error> {
        settings.check()?;
        let allow = config.allow_loopback_http;
        let base = check_url(&config.base_url, allow, true)?;
        if base.path().len() > settings.limits.request_target_bytes.get() {
            return Err(Error::Budget("request target"));
        }
        for reference in config
            .auth
            .references()
            .into_iter()
            .chain(config.mtls.iter().flat_map(|m| [&m.certificate, &m.key]))
        {
            secrets.validate(reference)?;
        }
        let auth = Authorizer::new(&config.auth, secrets, &|url| check_url(url, allow, false))?;
        let mut headers = HeaderMap::new();
        for (name, value) in &config.headers {
            let (name, value) = header(name, value)?;
            if headers.contains_key(&name) || auth.has_header(&name) {
                return Err(Error::Config("a header is given twice"));
            }
            headers.insert(name, value);
        }
        let limits = &settings.limits;
        let max_redirects = limits.max_redirects;
        let home = base.clone();
        let redirect = reqwest::redirect::Policy::custom(move |attempt| {
            let same = attempt.url().origin() == home.origin()
                && attempt.url().path().starts_with(home.path());
            if !same || attempt.previous().len() > max_redirects {
                attempt.error("redirect refused")
            } else {
                attempt.follow()
            }
        });
        let mut builder = reqwest::Client::builder()
            .no_proxy()
            .redirect(if max_redirects == 0 {
                reqwest::redirect::Policy::none()
            } else {
                redirect
            })
            .retry(reqwest::retry::never())
            .tls_version_min(reqwest::tls::Version::TLS_1_2)
            .tls_sslkeylogfile(false)
            .referer(false)
            .no_gzip()
            .no_brotli()
            .no_deflate()
            .no_zstd()
            .pool_max_idle_per_host(limits.max_in_flight.get())
            .connect_timeout(Duration::from_millis(limits.connect_timeout_ms.get()))
            .timeout(Duration::from_millis(limits.timeout_ms.get()));
        if let Trust::Pem(pem) = &config.trust {
            let roots = reqwest::Certificate::from_pem_bundle(pem)
                .map_err(|_| Error::Config("the trusted roots are not PEM certificates"))?;
            if roots.is_empty() {
                return Err(Error::Config("the trusted roots are empty"));
            }
            builder = builder.tls_certs_only(roots);
        }
        if let Some(mtls) = &config.mtls {
            let (certificate, key) = mtls.material(secrets)?;
            let pem = zeroize::Zeroizing::new(
                [certificate.expose(), "\n", key.expose()]
                    .concat()
                    .into_bytes(),
            );
            let identity = reqwest::Identity::from_pem(&pem)
                .map_err(|_| Error::Config("the client certificate or key is not usable"))?;
            builder = builder.identity(identity);
        }
        let http = builder
            .build()
            .map_err(|_| Error::Config("the HTTP client cannot be built"))?;
        Ok(Self {
            http,
            base,
            capacity: Arc::new(Semaphore::new(limits.max_in_flight.get())),
            rate: RateLimit::new(&settings.rate),
            settings,
            headers,
            auth,
            clock,
        })
    }

    /// The endpoint.
    pub fn base(&self) -> &Url {
        &self.base
    }

    /// The settings in force.
    pub fn settings(&self) -> &HttpSettings {
        &self.settings
    }

    fn target(&self, request: &Request) -> Result<Url, Error> {
        let budget = self.settings.limits.request_target_bytes.get();
        let target = match &request.link {
            Some(link) => link.clone(),
            None => {
                let mut target = self.base.clone();
                let mut size = target.path().len();
                for segment in &request.path {
                    if segment.is_empty()
                        || matches!(segment.as_str(), "." | "..")
                        || segment.chars().any(char::is_control)
                    {
                        return Err(Error::Target);
                    }
                    size = size.saturating_add(segment.len() + 1);
                    if size > budget {
                        return Err(Error::Budget("request target"));
                    }
                    target
                        .path_segments_mut()
                        .map_err(|_| Error::Target)?
                        .pop_if_empty()
                        .push(segment);
                }
                for (name, value) in &request.query {
                    if name.is_empty()
                        || name.chars().chain(value.chars()).any(char::is_control)
                        || self.auth.query_name() == Some(name.as_str())
                    {
                        return Err(Error::Target);
                    }
                    size = size.saturating_add(name.len() + value.len() + 2);
                    if size > budget {
                        return Err(Error::Budget("request target"));
                    }
                    target.query_pairs_mut().append_pair(name, value);
                }
                target
            }
        };
        let length = target.path().len() + target.query().map_or(0, |q| q.len() + 1);
        if length > budget {
            return Err(Error::Budget("request target"));
        }
        if target.origin() != self.base.origin() || !target.path().starts_with(self.base.path()) {
            return Err(Error::Target);
        }
        Ok(target)
    }

    /// Prepare a fixed-origin request for an external transport. Keep the result alive
    /// until its response or stream ends so it occupies its configured in-flight slot.
    pub async fn prepare(&self, path: Vec<String>) -> Result<Prepared, Error> {
        let url = self.target(&Request::new(Method::Get, path))?;
        self.prepare_target(&url, &HeaderMap::new()).await
    }

    /// Issue one HTTP/1.1 upgrade over this client's authenticated TLS connection.
    /// The concrete protocol constructs and verifies its handshake headers.
    /// Redirects must be disabled, so the handshake always refers to the prepared target.
    pub async fn upgrade(
        &self,
        path: Vec<String>,
        handshake: HeaderMap,
    ) -> Result<reqwest::Response, Error> {
        if self.settings.limits.max_redirects != 0 {
            return Err(Error::Config("upgrades require zero redirects"));
        }
        let prepared = self.prepare(path).await?;
        let mut headers = prepared.headers;
        for name in handshake.keys() {
            if headers.contains_key(name) {
                return Err(Error::Config("duplicate upgrade header"));
            }
        }
        headers.extend(handshake);
        let reply = self
            .http
            .get(prepared.url)
            .version(reqwest::Version::HTTP_11)
            .headers(headers)
            .send()
            .await
            .map_err(classify)?;
        let header_bytes = reply.headers().iter().fold(0usize, |total, (key, value)| {
            total
                .saturating_add(key.as_str().len())
                .saturating_add(value.len())
        });
        if header_bytes > self.settings.limits.response_header_bytes.get() {
            return Err(Error::Budget("response headers"));
        }
        Ok(reply)
    }

    async fn prepare_target(&self, target: &Url, headers: &HeaderMap) -> Result<Prepared, Error> {
        self.rate.acquire(self.clock.as_ref()).await?;
        let permit = self
            .capacity
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| Error::Config("the client is closed"))?;
        let mut url = target.clone();
        let mut request_headers = self.headers.clone();
        request_headers.extend(headers.clone());
        match self
            .auth
            .credential(&self.http, &self.settings.limits, self.clock.as_ref())
            .await?
        {
            Some(Credential::Header(name, value)) => {
                request_headers.insert(name, value);
            }
            Some(Credential::Query(name, value)) => {
                url.query_pairs_mut().append_pair(&name, value.expose());
            }
            None => {}
        }
        Ok(Prepared {
            url,
            headers: request_headers,
            _permit: permit,
        })
    }

    async fn attempt(
        &self,
        method: Method,
        target: &Url,
        headers: &HeaderMap,
        body: Option<&Body>,
        timeout: Option<Duration>,
    ) -> Result<Response, Error> {
        let prepared = self.prepare_target(target, headers).await?;
        let Prepared {
            url,
            headers: request_headers,
            _permit,
        } = prepared;
        let mut request = self
            .http
            .request(method.wire(), url)
            .headers(request_headers);
        if let Some(body) = body {
            request = request
                .header(reqwest::header::CONTENT_TYPE, body.content_type.as_str())
                .body(body.bytes.clone());
        }
        let limits = &self.settings.limits;
        let deadline =
            Duration::from_millis(limits.timeout_ms.get()).min(timeout.unwrap_or(Duration::MAX));
        let request = request.timeout(deadline);
        let (status, headers, body) =
            exchange(request, limits, limits.response_bytes, deadline).await?;
        Ok(Response {
            status,
            headers,
            body,
            url: target.clone(),
        })
    }

    /// Send one request; answers of any status are returned (see [`Response::success`]).
    /// Retried only after a connection that never opened, or a 429/503 with `Retry-After`
    /// within settings; an OAuth2 token refused with 401 is fetched again once.
    ///
    /// # Errors
    /// Target, budget, transport, TLS, timeout, rate-limit or authentication failures.
    pub async fn send(&self, request: &Request) -> Result<Response, Error> {
        self.dispatch(request, true).await
    }

    /// Submit exactly once, including on a rejected OAuth token or Retry-After.
    /// Configure zero redirects for a write connection to prevent redirect replay.
    pub async fn send_once(&self, request: &Request) -> Result<Response, Error> {
        if self.settings.limits.max_redirects != 0 {
            return Err(Error::Config(
                "single-attempt writes require zero redirects",
            ));
        }
        self.dispatch(request, false).await
    }

    async fn dispatch(&self, request: &Request, replay: bool) -> Result<Response, Error> {
        let method = request.method.unwrap_or(Method::Get);
        let target = self.target(request)?;
        let mut headers = HeaderMap::new();
        for (name, value) in &request.headers {
            let (name, value) = header(name, value)?;
            if self.auth.has_header(&name) || name == reqwest::header::CONTENT_TYPE {
                return Err(Error::Config("a header is set by the client"));
            }
            headers.append(name, value);
        }
        if let Some(body) = &request.body {
            if body.bytes.len() > self.settings.limits.request_body_bytes.get() {
                return Err(Error::Budget("request body"));
            }
            if !crate::template::header_value_ok(&body.content_type) {
                return Err(Error::Config("the content type is invalid"));
            }
        }
        if !replay {
            return self
                .attempt(
                    method,
                    &target,
                    &headers,
                    request.body.as_ref(),
                    request.timeout,
                )
                .await;
        }
        let mut retry = Retry::new(&self.settings.retry);
        let mut renewed = false;
        loop {
            let verdict = match self
                .attempt(
                    method,
                    &target,
                    &headers,
                    request.body.as_ref(),
                    request.timeout,
                )
                .await
            {
                Err(error) => match retry.after_error(&error) {
                    Verdict::Done => return Err(error),
                    verdict => verdict,
                },
                Ok(response) if response.status == 401 && !renewed && self.auth.refused().await => {
                    renewed = true;
                    Verdict::After(Duration::ZERO)
                }
                Ok(response) => {
                    let wait = response.header("retry-after").and_then(|v| {
                        crate::retry::retry_after(v.as_bytes(), std::time::SystemTime::now())
                    });
                    match retry.after_status(response.status, wait) {
                        Verdict::Done => return Ok(response),
                        verdict => verdict,
                    }
                }
            };
            if let Verdict::After(wait) = verdict {
                tokio::time::sleep(wait).await;
            }
        }
    }

    /// Walk pages from `first`: `facts` reads each answer's item count and cursor (the
    /// format is the caller's). Bounded by `max_pages`; a repeated position or a next link
    /// off the endpoint is refused.
    pub fn pages<'a>(
        &'a self,
        first: Request,
        paging: &Paging,
        facts: impl Fn(&Response) -> Result<PageFacts, Error> + Send + Sync + 'a,
    ) -> Pages<'a> {
        Pages {
            client: self,
            pager: Pager::new(paging.clone(), first, self.settings.limits.max_pages),
            next: None,
            started: false,
            facts: Box::new(facts),
        }
    }
}

type Facts<'a> = Box<dyn Fn(&Response) -> Result<PageFacts, Error> + Send + Sync + 'a>;

/// A bounded walk over pages; see [`Client::pages`].
pub struct Pages<'a> {
    client: &'a Client,
    pager: Pager,
    next: Option<Request>,
    started: bool,
    facts: Facts<'a>,
}
impl Pages<'_> {
    /// The next successful page, or `None` at the end.
    ///
    /// # Errors
    /// Any send failure, a non-success status, or a paging refusal; the walk then ends.
    pub async fn next(&mut self) -> Result<Option<Response>, Error> {
        if !self.started {
            self.started = true;
            self.next = Some(self.pager.first()?);
        }
        let Some(request) = self.next.take() else {
            return Ok(None);
        };
        let response = self.client.send(&request).await?.success()?;
        let facts = (self.facts)(&response)?;
        self.next = self.pager.advance(&self.client.base, &response, &facts)?;
        Ok(Some(response))
    }
}

/// One exchange with header and body budgets; no decompression.
pub(crate) async fn exchange(
    request: reqwest::RequestBuilder,
    limits: &Limits,
    body_budget: NonZeroUsize,
    deadline: Duration,
) -> Result<(u16, Vec<(String, Vec<u8>)>, Vec<u8>), Error> {
    let read = async {
        let mut response = request.send().await.map_err(classify)?;
        if response
            .headers()
            .get_all(reqwest::header::CONTENT_ENCODING)
            .iter()
            .any(|v| !v.as_bytes().eq_ignore_ascii_case(b"identity"))
        {
            return Err(Error::Encoding);
        }
        let mut size = 0_usize;
        let mut headers = Vec::new();
        for (name, value) in response.headers() {
            size = size.saturating_add(name.as_str().len() + value.as_bytes().len());
            if size > limits.response_header_bytes.get() {
                return Err(Error::Budget("response headers"));
            }
            headers.push((name.as_str().to_owned(), value.as_bytes().to_vec()));
        }
        let budget = body_budget.get();
        if response.content_length().is_some_and(|n| n > budget as u64) {
            return Err(Error::Budget("response body"));
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(classify)? {
            if chunk.len() > budget.saturating_sub(body.len()) {
                return Err(Error::Budget("response body"));
            }
            body.extend_from_slice(&chunk);
        }
        Ok((response.status().as_u16(), headers, body))
    };
    tokio::time::timeout(deadline, read)
        .await
        .map_err(|_| Error::Timeout)?
}

fn tls_cause(error: &reqwest::Error) -> bool {
    // An io::Error hides its inner error from `source()`, so step into it explicitly.
    let mut cause: Option<&(dyn std::error::Error + 'static)> = Some(error);
    while let Some(e) = cause {
        if e.is::<rustls::Error>() {
            return true;
        }
        cause = match e
            .downcast_ref::<std::io::Error>()
            .and_then(|io| io.get_ref())
        {
            Some(inner) => Some(inner as &(dyn std::error::Error + 'static)),
            None => e.source(),
        };
    }
    false
}

fn classify(error: reqwest::Error) -> Error {
    if error.is_redirect() {
        Error::Redirect
    } else if tls_cause(&error) {
        Error::Tls
    } else if error.is_connect() {
        Error::Connect
    } else if error.is_timeout() {
        Error::Timeout
    } else {
        Error::Transport
    }
}
