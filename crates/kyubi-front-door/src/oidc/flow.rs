//! One-use authorization-code + PKCE coordinator. Transport and clocks are injected.
use super::{Challenge, Refused, Time, Verifier, policy::text};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use kyubi_engine_api::{Caller, Name};
use serde::Deserialize;
use sha2::{Digest as _, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    future::Future,
    num::{NonZeroU64, NonZeroUsize},
    pin::Pin,
    sync::{Arc, Mutex},
};
use subtle::ConstantTimeEq as _;
use tokio::sync::Semaphore;
use url::Url;
use zeroize::Zeroizing;

/// Time source supplied by composition. UTC and monotonic time have distinct purposes.
pub trait WorkClock: Send + Sync {
    /// Current trusted times, never taken from callback input.
    fn now(&self) -> Time;
}
/// Bounded token-endpoint call. Implementations must enforce the supplied body budget while
/// reading, use verified TLS, refuse redirects and proxies, and never retry this one-use code.
/// Owned asynchronous transport result, cancelled with its login attempt.
pub type ExchangeResult<'a> =
    Pin<Box<dyn Future<Output = Result<Zeroizing<Vec<u8>>, Refused>> + Send + 'a>>;
/// Token-endpoint port. The injected adapter owns TLS/authentication and bounded reads;
/// it may not retry an authorization code or follow a redirect.
pub trait Exchange: Send + Sync {
    /// Exchange the code once. Raw errors/tokens must not enter logs or diagnostics.
    fn exchange<'a>(&'a self, request: TokenRequest<'a>) -> ExchangeResult<'a>;
}
/// A captured token request. No Debug/Serialize implementation can reveal the one-use code.
pub struct TokenRequest<'a> {
    /// Exact reviewed HTTPS endpoint, never a callback-supplied URL.
    pub endpoint: &'a str,
    /// Form-encoded code, verifier, client and exact callback URI.
    pub form: &'a str,
    /// Maximum body bytes accepted before decoding JSON.
    pub response_bytes: NonZeroUsize,
}
/// Settings for a bounded browser handoff, owned independently of provider data.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FlowLimits {
    /// Largest callback authorization code before form encoding.
    pub code_bytes: NonZeroUsize,
    /// Largest complete encoded token request body.
    pub request_bytes: NonZeroUsize,
    /// Largest token endpoint JSON body.
    pub response_bytes: NonZeroUsize,
    /// Largest configured endpoint or generated authorization URL.
    pub url_bytes: NonZeroUsize,
    /// Maximum scope entries per provider.
    pub scopes: NonZeroUsize,
    /// Complete exchange deadline, including waiting for all response bytes.
    pub exchange_ms: NonZeroU64,
    /// Simultaneous token exchanges; no queue is retained.
    pub exchanges: NonZeroUsize,
}
/// OIDC endpoints are reviewed data. Discovery must validate them before constructing this.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FlowProvider {
    /// Matches one captured verifier provider.
    pub id: Name,
    /// Exact authorization endpoint; no existing query/userinfo/fragment.
    pub authorization_endpoint: String,
    /// Exact token endpoint; no existing query/userinfo/fragment.
    pub token_endpoint: String,
    /// This application's registered callback URI; never chosen by a browser request.
    pub redirect_uri: String,
    /// Explicit scopes, including the OIDC `openid` scope. No implicit permission mapping.
    pub scopes: Vec<String>,
}
/// Inactive shipped seed until composition supplies verifier providers and transports.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FlowPolicy {
    /// Captured byte, time and concurrency limits.
    pub limits: FlowLimits,
    /// Same configured providers as the verifier, not a separate identity registry.
    pub providers: Vec<FlowProvider>,
}
impl FlowPolicy {
    /// Decode owned settings; an empty provider set enables no sign-in flow.
    pub fn bundled() -> Result<Self, Refused> {
        toml::from_str(include_str!("../../../../config/identity-flow.toml"))
            .map_err(|_| Refused::Policy)
    }
}
struct Captured {
    provider: FlowProvider,
    authorization: Url,
    exchange: Arc<dyn Exchange>,
}
struct Attempt {
    verifier: Arc<Verifier>,
    challenge: Challenge,
    provider: Name,
    cookie_hash: [u8; 32],
    pkce: Zeroizing<String>,
    from_ms: u64,
    until_ms: u64,
}
impl Drop for Attempt {
    fn drop(&mut self) {
        // Cancellation/expiry cannot leave an available nonce behind. Poisoned verification
        // state already refuses new authentication; no background cleanup or retry is started.
        self.verifier.cancel(&self.challenge);
    }
}
/// Browser redirect and its separate secret browser binding. Both are transient, not logs.
pub struct Started {
    location: String,
    cookie: Zeroizing<String>,
}
impl Started {
    /// Authorization URL. The callback must never redirect to a request-supplied destination.
    pub fn location(&self) -> &str {
        &self.location
    }
    /// Opaque binding to put in the same browser's Secure, HttpOnly, SameSite cookie.
    /// It must not be included in the authorization URL or callback query.
    pub fn browser_cookie(&self) -> &str {
        &self.cookie
    }
}
/// Bounded code-flow state. This returns an identity; the HTTP adapter separately audits
/// authentication and issues its own local session. ID/access tokens never become API tokens.
pub struct CodeFlow {
    verifier: Arc<Verifier>,
    providers: BTreeMap<Name, Captured>,
    limits: FlowLimits,
    pending: Mutex<BTreeMap<[u8; 32], Attempt>>,
    exchanges: Arc<Semaphore>,
    clock: Arc<dyn WorkClock>,
}
fn endpoint(value: &str, most: usize) -> Result<Url, Refused> {
    if !super::policy::issuer(value, most) || value.contains('\\') {
        return Err(Refused::Policy);
    }
    let url = Url::parse(value).map_err(|_| Refused::Policy)?;
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.as_str() != value
    {
        return Err(Refused::Policy);
    }
    Ok(url)
}
fn random() -> Result<Zeroizing<String>, Refused> {
    // 256-bit entropy; S256 PKCE's resulting verifier has the protocol-required length.
    let mut value = [0_u8; 32];
    getrandom::fill(&mut value).map_err(|_| Refused::Unavailable)?;
    Ok(Zeroizing::new(URL_SAFE_NO_PAD.encode(value)))
}
fn hash(value: &str) -> [u8; 32] {
    Sha256::digest(value.as_bytes()).into()
}
impl CodeFlow {
    /// Bind endpoint data and one-use exchange ports to the existing verifier. No socket opens.
    pub fn capture(
        policy: FlowPolicy,
        verifier: Arc<Verifier>,
        exchanges: BTreeMap<Name, Arc<dyn Exchange>>,
        clock: Arc<dyn WorkClock>,
    ) -> Result<Self, Refused> {
        let limits = policy.limits;
        if policy.providers.len() != verifier.providers.len()
            || exchanges.len() != policy.providers.len()
            || limits.exchanges.get() > Semaphore::MAX_PERMITS
        {
            return Err(Refused::Policy);
        }
        let mut providers = BTreeMap::new();
        for provider in policy.providers {
            if !verifier.providers.contains_key(&provider.id)
                || providers.contains_key(&provider.id)
                || provider.scopes.len() > limits.scopes.get()
                || !provider.scopes.iter().any(|s| s == "openid")
                || provider.scopes.iter().collect::<BTreeSet<_>>().len() != provider.scopes.len()
                || provider.scopes.iter().any(|s| {
                    !text(s, verifier.limits.text_bytes.get())
                        || s.bytes()
                            .any(|c| !matches!(c, 0x21 | 0x23..=0x5b | 0x5d..=0x7e))
                })
            {
                return Err(Refused::Policy);
            }
            let authorization = endpoint(&provider.authorization_endpoint, limits.url_bytes.get())?;
            endpoint(&provider.token_endpoint, limits.url_bytes.get())?;
            endpoint(&provider.redirect_uri, limits.url_bytes.get())?;
            let exchange = exchanges
                .get(&provider.id)
                .cloned()
                .ok_or(Refused::Policy)?;
            providers.insert(
                provider.id.clone(),
                Captured {
                    provider,
                    authorization,
                    exchange,
                },
            );
        }
        Ok(Self {
            verifier,
            providers,
            exchanges: Arc::new(Semaphore::new(limits.exchanges.get())),
            limits,
            pending: Mutex::new(BTreeMap::new()),
            clock,
        })
    }
    /// Create one browser-bound attempt. Capacity refuses new work rather than evicting it.
    pub fn begin(&self, provider: &Name) -> Result<Started, Refused> {
        let captured = self.providers.get(provider).ok_or(Refused::Policy)?;
        let now = self.clock.now();
        let mut pending = self.pending.lock().map_err(|_| Refused::Unavailable)?;
        pending.retain(|_, p| p.until_ms > now.monotonic_ms);
        if pending.len() >= self.verifier.limits.challenges.get() {
            return Err(Refused::Busy);
        }
        let state = random()?;
        let cookie = random()?;
        let pkce = random()?;
        let challenge = self.verifier.begin(provider, now.monotonic_ms)?;
        let attempt = Attempt {
            verifier: self.verifier.clone(),
            challenge,
            provider: provider.clone(),
            cookie_hash: hash(&cookie),
            pkce,
            from_ms: now.monotonic_ms,
            until_ms: now
                .monotonic_ms
                .checked_add(self.verifier.limits.challenge_ms.get())
                .ok_or(Refused::Challenge)?,
        };
        let mut url = captured.authorization.clone();
        let verifier_provider = &self
            .verifier
            .providers
            .get(provider)
            .ok_or(Refused::Policy)?
            .provider;
        url.query_pairs_mut().extend_pairs([
            ("response_type", "code"),
            ("client_id", verifier_provider.client_id.as_str()),
            ("redirect_uri", captured.provider.redirect_uri.as_str()),
            ("scope", captured.provider.scopes.join(" ").as_str()),
            ("state", state.as_str()),
            ("nonce", attempt.challenge.nonce()),
            (
                "code_challenge",
                URL_SAFE_NO_PAD
                    .encode(Sha256::digest(attempt.pkce.as_bytes()))
                    .as_str(),
            ),
            ("code_challenge_method", "S256"),
        ]);
        if url.as_str().len() > self.limits.url_bytes.get() {
            return Err(Refused::Policy);
        }
        if pending.contains_key(&hash(&state)) {
            return Err(Refused::Unavailable);
        }
        pending.insert(hash(&state), attempt);
        Ok(Started {
            location: url.into(),
            cookie,
        })
    }
    /// Admit and consume a callback once, exchange exactly one code, verify identity at the
    /// time the answer arrives. A cancellation, timeout or bad cookie never leaves a replay.
    pub async fn complete(
        &self,
        provider: &Name,
        state: &str,
        browser_cookie: &str,
        code: &str,
    ) -> Result<Caller, Refused> {
        let _permit = self
            .exchanges
            .clone()
            .try_acquire_owned()
            .map_err(|_| Refused::Busy)?;
        // Three 32-byte base64url values are protocol-derived, not operating limits.
        if state.len() != URL_SAFE_NO_PAD.encode([0_u8; 32]).len()
            || browser_cookie.len() != state.len()
        {
            return Err(Refused::Challenge);
        }
        let attempt = self
            .pending
            .lock()
            .map_err(|_| Refused::Unavailable)?
            .remove(&hash(state))
            .ok_or(Refused::Challenge)?;
        let now = self.clock.now();
        if &attempt.provider != provider
            || now.monotonic_ms < attempt.from_ms
            || now.monotonic_ms >= attempt.until_ms
            || !bool::from(attempt.cookie_hash.ct_eq(&hash(browser_cookie)))
        {
            return Err(Refused::Challenge);
        }
        self.verifier.fresh(now.monotonic_ms)?;
        if !text(code, self.limits.code_bytes.get()) {
            return Err(Refused::Token);
        }
        let captured = self.providers.get(provider).ok_or(Refused::Policy)?;
        let client_id = &self
            .verifier
            .providers
            .get(provider)
            .ok_or(Refused::Policy)?
            .provider
            .client_id;
        let form = Zeroizing::new(
            url::form_urlencoded::Serializer::new(String::new())
                .extend_pairs([
                    ("grant_type", "authorization_code"),
                    ("client_id", client_id.as_str()),
                    ("redirect_uri", captured.provider.redirect_uri.as_str()),
                    ("code", code),
                    ("code_verifier", attempt.pkce.as_str()),
                ])
                .finish(),
        );
        if form.len() > self.limits.request_bytes.get() {
            return Err(Refused::Token);
        }
        let response = crate::deadline::limit(
            self.limits.exchange_ms,
            captured.exchange.exchange(TokenRequest {
                endpoint: &captured.provider.token_endpoint,
                form: &form,
                response_bytes: self.limits.response_bytes,
            }),
        )
        .await
        .map_err(|_| Refused::Exchange)??;
        if response.len() > self.limits.response_bytes.get()
            || !kyubi_process::json::within_depth(&response, self.verifier.limits.json_depth.get())
        {
            return Err(Refused::Token);
        }
        #[derive(Deserialize)]
        struct Answer {
            id_token: String,
        }
        let answer: Answer = serde_json::from_slice(&response).map_err(|_| Refused::Token)?;
        let token = Zeroizing::new(answer.id_token);
        self.verifier.verify(
            provider,
            attempt.challenge.nonce(),
            &token,
            self.clock.now(),
        )
    }
}
#[cfg(test)]
mod tests;
