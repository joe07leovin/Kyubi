//! How a request proves who sends it. Every secret is a [`SecretRef`]; resolved values live
//! only in redacted, zeroized holders and in sensitive header values.
use crate::{
    Error,
    secret::{SecretRef, Secrets},
    settings::Limits,
};
use kyubi_credentials::SecretValue;
use kyubi_retry::Clock;
use reqwest::header::{HeaderName, HeaderValue};
use serde::Deserialize;
use std::time::Duration;

/// Where an API key goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyPlace {
    /// A request header.
    Header,
    /// A query parameter.
    Query,
}

/// The authentication of one connection (settings data).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Auth {
    /// No authentication.
    #[default]
    None,
    /// HTTP Basic (RFC 7617).
    Basic {
        /// User name reference.
        user: SecretRef,
        /// Password reference.
        password: SecretRef,
    },
    /// Bearer token (RFC 6750).
    Bearer {
        /// Token reference.
        token: SecretRef,
    },
    /// An API key in a named header or query parameter.
    ApiKey {
        /// Header or parameter name.
        name: String,
        /// Header or query.
        place: KeyPlace,
        /// Optional word before the key in a header (for example `Token`).
        #[serde(default)]
        prefix: Option<String>,
        /// Key reference.
        value: SecretRef,
    },
    /// OAuth2 client credentials grant (RFC 6749 4.4); the token is cached until shortly
    /// before it expires and fetched again once after a 401.
    #[serde(rename = "oauth2_client_credentials")]
    OAuth2ClientCredentials {
        /// Token endpoint (HTTPS, or loopback HTTP with the connection's consent).
        token_url: String,
        /// Client id reference.
        client_id: SecretRef,
        /// Client secret reference.
        client_secret: SecretRef,
        /// Requested scope.
        #[serde(default)]
        scope: Option<String>,
    },
}

/// A client certificate and its private key (PEM), both by reference.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mtls {
    /// Certificate chain reference (PEM).
    pub certificate: SecretRef,
    /// Private key reference (PEM, PKCS#8 or RSA).
    pub key: SecretRef,
}

impl Mtls {
    /// Resolve the certificate and private key for a protocol-specific TLS stack.
    pub fn material(&self, secrets: &Secrets) -> Result<(SecretValue, SecretValue), Error> {
        Ok((
            secrets.resolve(&self.certificate)?,
            secrets.resolve(&self.key)?,
        ))
    }
}

impl Auth {
    /// Every reference this authentication uses.
    pub fn references(&self) -> Vec<&SecretRef> {
        match self {
            Self::None => vec![],
            Self::Basic { user, password } => vec![user, password],
            Self::Bearer { token } => vec![token],
            Self::ApiKey { value, .. } => vec![value],
            Self::OAuth2ClientCredentials {
                client_id,
                client_secret,
                ..
            } => vec![client_id, client_secret],
        }
    }
}

/// What a request gets.
pub(crate) enum Credential {
    Header(HeaderName, HeaderValue),
    Query(String, SecretValue),
}

pub(crate) struct Token {
    value: HeaderValue,
    renew_at: Duration,
}

/// Prepared authentication of one client.
pub(crate) enum Authorizer {
    Fixed(Option<Credential>),
    OAuth2 {
        token_url: reqwest::Url,
        client: HeaderValue,
        scope: Option<String>,
        cache: tokio::sync::Mutex<Option<Token>>,
    },
}

fn sensitive(text: &str) -> Result<HeaderValue, Error> {
    let mut value =
        HeaderValue::from_str(text).map_err(|_| Error::Auth("a credential cannot be a header"))?;
    value.set_sensitive(true);
    Ok(value)
}

impl Authorizer {
    pub(crate) fn new(
        auth: &Auth,
        secrets: &Secrets,
        check_url: &dyn Fn(&str) -> Result<reqwest::Url, Error>,
    ) -> Result<Self, Error> {
        let authorization = reqwest::header::AUTHORIZATION;
        Ok(match auth {
            Auth::None => Self::Fixed(None),
            Auth::Basic { user, password } => {
                let header = kyubi_http_authorization::basic(
                    secrets.resolve(user)?.expose(),
                    secrets.resolve(password)?.expose(),
                )
                .map_err(|_| Error::Auth("the Basic credential is not usable"))?;
                Self::Fixed(Some(Credential::Header(authorization, sensitive(&header)?)))
            }
            Auth::Bearer { token } => {
                let header = kyubi_http_authorization::bearer(secrets.resolve(token)?.expose())
                    .map_err(|_| Error::Auth("the bearer token is not usable"))?;
                Self::Fixed(Some(Credential::Header(authorization, sensitive(&header)?)))
            }
            Auth::ApiKey {
                name,
                place,
                prefix,
                value,
            } => {
                let key = secrets.resolve(value)?;
                if name.is_empty() {
                    return Err(Error::Config("an API key needs a name"));
                }
                match place {
                    KeyPlace::Header => {
                        let name = HeaderName::from_bytes(name.as_bytes())
                            .map_err(|_| Error::Config("the API key header name is invalid"))?;
                        let text = match prefix {
                            Some(word) => format!("{word} {}", key.expose()),
                            None => key.expose().to_owned(),
                        };
                        if !crate::template::header_value_ok(&text) {
                            return Err(Error::Auth("the API key cannot be a header"));
                        }
                        Self::Fixed(Some(Credential::Header(name, sensitive(&text)?)))
                    }
                    KeyPlace::Query if prefix.is_none() => {
                        if key.expose().chars().any(char::is_control) {
                            return Err(Error::Auth("the API key holds a control character"));
                        }
                        Self::Fixed(Some(Credential::Query(name.clone(), key)))
                    }
                    KeyPlace::Query => {
                        return Err(Error::Config("a query API key takes no prefix"));
                    }
                }
            }
            Auth::OAuth2ClientCredentials {
                token_url,
                client_id,
                client_secret,
                scope,
            } => {
                let header = kyubi_http_authorization::basic(
                    secrets.resolve(client_id)?.expose(),
                    secrets.resolve(client_secret)?.expose(),
                )
                .map_err(|_| Error::Auth("the client credential is not usable"))?;
                if scope
                    .as_ref()
                    .is_some_and(|s| s.chars().any(char::is_control))
                {
                    return Err(Error::Config("the OAuth2 scope holds a control character"));
                }
                Self::OAuth2 {
                    token_url: check_url(token_url)?,
                    client: sensitive(&header)?,
                    scope: scope.clone(),
                    cache: tokio::sync::Mutex::new(None),
                }
            }
        })
    }

    pub(crate) fn has_header(&self, name: &HeaderName) -> bool {
        match self {
            Self::Fixed(Some(Credential::Header(own, _))) => own == name,
            Self::OAuth2 { .. } => name == reqwest::header::AUTHORIZATION,
            _ => false,
        }
    }

    pub(crate) fn query_name(&self) -> Option<&str> {
        match self {
            Self::Fixed(Some(Credential::Query(name, _))) => Some(name),
            _ => None,
        }
    }

    /// The credential for the next request; an OAuth2 token is fetched when none is cached
    /// or the cached one is due for renewal.
    pub(crate) async fn credential(
        &self,
        http: &reqwest::Client,
        limits: &Limits,
        clock: &dyn Clock,
    ) -> Result<Option<Credential>, Error> {
        match self {
            Self::Fixed(None) => Ok(None),
            Self::Fixed(Some(Credential::Header(name, value))) => {
                Ok(Some(Credential::Header(name.clone(), value.clone())))
            }
            Self::Fixed(Some(Credential::Query(name, value))) => {
                Ok(Some(Credential::Query(name.clone(), value.clone())))
            }
            Self::OAuth2 {
                token_url,
                client,
                scope,
                cache,
            } => {
                let mut cache = cache.lock().await;
                if let Some(token) = cache.as_ref()
                    && clock.now() < token.renew_at
                {
                    return Ok(Some(Credential::Header(
                        reqwest::header::AUTHORIZATION,
                        token.value.clone(),
                    )));
                }
                *cache = None;
                let token = fetch(http, token_url, client, scope.as_deref(), limits, clock).await?;
                let value = token.value.clone();
                *cache = Some(token);
                Ok(Some(Credential::Header(
                    reqwest::header::AUTHORIZATION,
                    value,
                )))
            }
        }
    }

    /// Forget a cached token the far side refused; true when there was one to forget.
    pub(crate) async fn refused(&self) -> bool {
        match self {
            Self::OAuth2 { cache, .. } => cache.lock().await.take().is_some(),
            Self::Fixed(_) => false,
        }
    }
}

#[derive(Deserialize)]
struct TokenAnswer {
    access_token: String,
    token_type: String,
    #[serde(default)]
    expires_in: Option<u64>,
}

async fn fetch(
    http: &reqwest::Client,
    url: &reqwest::Url,
    client: &HeaderValue,
    scope: Option<&str>,
    limits: &Limits,
    clock: &dyn Clock,
) -> Result<Token, Error> {
    let form = {
        let mut form = url::form_urlencoded::Serializer::new(String::new());
        form.append_pair("grant_type", "client_credentials");
        if let Some(scope) = scope {
            form.append_pair("scope", scope);
        }
        form.finish()
    };
    let request = http
        .post(url.clone())
        .header(reqwest::header::AUTHORIZATION, client.clone())
        .header(
            reqwest::header::CONTENT_TYPE,
            "application/x-www-form-urlencoded",
        )
        .header(reqwest::header::ACCEPT, "application/json")
        .body(form);
    let started = clock.now();
    let (status, _, body) = crate::client::exchange(
        request,
        limits,
        limits.token_bytes,
        Duration::from_millis(limits.timeout_ms.get()),
    )
    .await
    .map_err(|e| match e {
        Error::Budget(_) => Error::Auth("the token answer is over its byte budget"),
        Error::Tls => Error::Tls,
        _ => Error::Auth("the token endpoint could not be reached"),
    })?;
    if !(200..300).contains(&status) {
        return Err(Error::Auth("the token endpoint refused the client"));
    }
    let body = zeroize::Zeroizing::new(body);
    let answer: TokenAnswer = serde_json::from_slice(&body)
        .map_err(|_| Error::Auth("the token answer is not a token"))?;
    let token = zeroize::Zeroizing::new(answer.access_token);
    if !answer.token_type.eq_ignore_ascii_case("bearer") {
        return Err(Error::Auth("the token is not a bearer token"));
    }
    let header = kyubi_http_authorization::bearer(&token)
        .map_err(|_| Error::Auth("the token answer is not a token"))?;
    let lifetime = answer
        .expires_in
        .map(Duration::from_secs)
        .unwrap_or(Duration::from_millis(limits.token_lifetime_ms.get()));
    let renew_at = started
        .saturating_add(lifetime)
        .saturating_sub(Duration::from_millis(limits.token_refresh_before_ms));
    Ok(Token {
        value: sensitive(&header)?,
        renew_at,
    })
}
