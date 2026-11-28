//! Compact ID-token decoding. Claims do not become a caller until signature and policy pass.
use super::{
    Refused, Time,
    policy::{Limits, Provider, text},
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::Deserialize;
use std::collections::BTreeMap;
use subtle::ConstantTimeEq as _;

#[derive(Deserialize)]
struct Header {
    alg: String,
    kid: String,
    typ: Option<String>,
    // Opaque, non-critical metadata is ignored, including its values. Keep only names
    // to refuse processing extensions and token-supplied keys, even when null.
    #[serde(flatten)]
    extensions: BTreeMap<String, serde::de::IgnoredAny>,
}
#[derive(Deserialize)]
#[serde(untagged)]
enum Audience {
    One(String),
    Many(Vec<String>),
}
impl Audience {
    fn accepts(&self, client: &str, azp: Option<&str>) -> bool {
        match self {
            Self::One(value) => value == client && azp.is_none_or(|v| v == client),
            Self::Many(values) => {
                !values.is_empty()
                    && values.iter().any(|v| v == client)
                    && values
                        .iter()
                        .collect::<std::collections::BTreeSet<_>>()
                        .len()
                        == values.len()
                    && if values.len() > 1 {
                        azp == Some(client)
                    } else {
                        azp.is_none_or(|v| v == client)
                    }
            }
        }
    }
}
// Typed fields reject duplicates of every claim that affects authentication. Extension
// claims (names, email, groups, and provider-specific data) are ignored, never used as grants.
#[derive(Deserialize)]
struct Claims {
    iss: String,
    sub: String,
    aud: Audience,
    azp: Option<String>,
    exp: u64,
    iat: u64,
    nbf: Option<u64>,
    nonce: String,
}
#[derive(Deserialize)]
struct KeySet {
    keys: Vec<Jwk>,
}
#[derive(Deserialize)]
struct Jwk {
    kty: String,
    kid: Option<String>,
    alg: Option<String>,
    #[serde(rename = "use")]
    usage: Option<String>,
    key_ops: Option<Vec<String>>,
    n: Option<String>,
    e: Option<String>,
    // A public key document must not carry private RSA material.
    d: Option<serde_json::Value>,
    p: Option<serde_json::Value>,
    q: Option<serde_json::Value>,
    dp: Option<serde_json::Value>,
    dq: Option<serde_json::Value>,
    qi: Option<serde_json::Value>,
    oth: Option<serde_json::Value>,
}
pub(super) struct Key {
    n: Vec<u8>,
    e: Vec<u8>,
}
fn json<T: serde::de::DeserializeOwned>(bytes: &[u8], limits: &Limits) -> Result<T, Refused> {
    if !kyubi_process::json::within_depth(bytes, limits.json_depth.get()) {
        return Err(Refused::Token);
    }
    serde_json::from_slice(bytes).map_err(|_| Refused::Token)
}
pub(super) fn keys(bytes: &[u8], limits: &Limits) -> Result<BTreeMap<String, Key>, Refused> {
    if bytes.len() > limits.jwks_bytes.get() {
        return Err(Refused::Policy);
    }
    let set: KeySet = json(bytes, limits).map_err(|_| Refused::Policy)?;
    if set.keys.len() > limits.keys.get() {
        return Err(Refused::Policy);
    }
    let mut result = BTreeMap::new();
    for jwk in set.keys {
        if [jwk.d, jwk.p, jwk.q, jwk.dp, jwk.dq, jwk.qi, jwk.oth]
            .iter()
            .any(Option::is_some)
        {
            return Err(Refused::Policy);
        }
        if jwk.kty != "RSA"
            || jwk.alg.as_deref().is_some_and(|v| v != "RS256")
            || jwk.usage.as_deref().is_some_and(|v| v != "sig")
            || jwk
                .key_ops
                .as_ref()
                .is_some_and(|v| v.as_slice() != ["verify"])
        {
            continue;
        }
        let kid = jwk.kid.ok_or(Refused::Policy)?;
        if !text(&kid, limits.text_bytes.get()) {
            return Err(Refused::Policy);
        }
        let n = decode(jwk.n.as_deref().ok_or(Refused::Policy)?).map_err(|_| Refused::Policy)?;
        let e = decode(jwk.e.as_deref().ok_or(Refused::Policy)?).map_err(|_| Refused::Policy)?;
        // These are the cryptographic primitive's RS256 bounds, not deployment defaults.
        if n.len() < 2048 / 8
            || n.len() > limits.key_bytes.get()
            || n.len() > 8192 / 8
            || n.first() == Some(&0)
            || n.len() == 2048 / 8 && n.first().is_some_and(|b| *b < 128)
            || e.is_empty()
            || e.first() == Some(&0)
            || e.len() > n.len()
            || result.insert(kid, Key { n, e }).is_some()
        {
            return Err(Refused::Policy);
        }
    }
    if result.is_empty() {
        return Err(Refused::Policy);
    }
    Ok(result)
}
fn decode(value: &str) -> Result<Vec<u8>, Refused> {
    URL_SAFE_NO_PAD.decode(value).map_err(|_| Refused::Token)
}
pub(super) fn subject(
    raw: &str,
    nonce: &str,
    provider: &Provider,
    keys: &BTreeMap<String, Key>,
    limits: &Limits,
    now: Time,
) -> Result<String, Refused> {
    if raw.len() > limits.token_bytes.get() {
        return Err(Refused::Token);
    }
    let (signed, signature) = raw.rsplit_once('.').ok_or(Refused::Token)?;
    let (header, claims) = signed.split_once('.').ok_or(Refused::Token)?;
    // A compact JWS has exactly three segments; JWE/unencoded payload extensions are refused.
    if claims.contains('.') {
        return Err(Refused::Token);
    }
    let header: Header = json(&decode(header)?, limits)?;
    let (algorithm, verification) = match provider.algorithm {
        super::Algorithm::RS256 => ("RS256", &ring::signature::RSA_PKCS1_2048_8192_SHA256),
    };
    // Immutable JOSE header names, not an operational allow-list. Unsupported
    // processing or key-source extensions cannot change the locally captured trust.
    if ["crit", "b64", "jku", "jwk", "x5u", "x5c"]
        .iter()
        .any(|name| header.extensions.contains_key(*name))
        || header.alg != algorithm
        || header.typ.as_deref().is_some_and(|v| v != "JWT")
        || !text(&header.kid, limits.text_bytes.get())
    {
        return Err(Refused::Token);
    }
    let key = keys.get(&header.kid).ok_or(Refused::Token)?;
    let signature = decode(signature)?;
    ring::signature::RsaPublicKeyComponents {
        n: &key.n,
        e: &key.e,
    }
    .verify(verification, signed.as_bytes(), &signature)
    .map_err(|_| Refused::Token)?;
    let claims: Claims = json(&decode(claims)?, limits)?;
    if claims.iss != provider.issuer
        || !text(&claims.sub, limits.text_bytes.get())
        || !claims
            .aud
            .accepts(&provider.client_id, claims.azp.as_deref())
        || !bool::from(claims.nonce.as_bytes().ct_eq(nonce.as_bytes()))
    {
        return Err(Refused::Token);
    }
    let latest = now
        .unix_s
        .checked_add(limits.clock_skew_s)
        .ok_or(Refused::Token)?;
    let expiry = claims
        .exp
        .checked_add(limits.clock_skew_s)
        .ok_or(Refused::Token)?;
    let oldest = claims
        .iat
        .checked_add(limits.token_age_s.get())
        .and_then(|v| v.checked_add(limits.clock_skew_s))
        .ok_or(Refused::Token)?;
    if claims.exp <= claims.iat
        || now.unix_s >= expiry
        || now.unix_s > oldest
        || claims.iat > latest
        || claims.nbf.is_some_and(|v| v > latest || v >= claims.exp)
    {
        return Err(Refused::Token);
    }
    Ok(claims.sub)
}
