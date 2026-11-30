//! Generic HTTP core for business systems that answer JSON (write-v2), on the shared HTTP
//! mechanics (kyubi-http-common): any verb, templates, authentication, paging, bounded
//! retry and a rate limit. A business system is a write profile of data; nothing here names
//! a vendor. Every request still comes from one approved command through the write gateway.
//!
//! An action is one request, an update-or-create by a key the profile names (look the key
//! up; update the one record found, or create one; sending the same command again updates
//! the same record), or steps of those followed by a link between the records they returned.
//!
//! Outcomes:
//! - fields the action does not take, a value outside its field, or a key that matches more
//!   than one record: `NotSent(InvalidValue)`;
//! - no connection (or TLS refused, or no rate-limit slot): `NotSent(NotConnected)`;
//! - a lookup answer that is not what the profile says: `NotSent(UnsupportedTarget)`;
//! - an HTTP error status: `Rejected(status)` (a revision guard's 412 among them);
//! - success with an id where the profile says: `Created(id)`; without an id asked for:
//!   `Accepted(status)`;
//! - no answer in time, success without the id asked for, or any failure after a record was
//!   already written: `Uncertain` (never resent).
pub mod profile;
mod run;

pub use profile::{
    Accept, Action, Call, Escape, FieldKind, Header, JsonEscape, KeyMatch, Link, Lookup, Param,
    Profile, Revision, Shape, Step, Upsert, body, check, created_id,
};

use kyubi_adapter_contract::adapter::{AdapterManifest, PackageFile, ResourceKind};
use kyubi_adapter_contract::adapter_write::{Declaration, DriverOpen, WRITE_CONTRACT};
use kyubi_adapter_contract::connection_setup::{SetupAdapter, SetupDraft};
use kyubi_command_contract::write::{Fencing, NativeWrite, WriteDriver, WriteOutcome};
use kyubi_core::{BoxFuture, PayloadEncoding, SourceChannel};
use kyubi_credentials::{CredentialError, CredentialProvider, SecretValue};
use kyubi_http_common::{
    client::{Client, ClientConfig},
    retry::MonotonicClock,
    secret::Secrets,
    settings::HttpSettings,
};
use serde::Deserialize;
use sha2::{Digest as _, Sha256};
use std::collections::BTreeMap;
use std::num::{NonZeroU64, NonZeroUsize};
use std::sync::Arc;

const SETUP: &str = include_str!("../../../connectors/native-http-json-write/setup.toml");
const POLICY: &str = include_str!("../../../connectors/native-http-json-write/policy.toml");
const HTTP: &str = include_str!("../../../connectors/native-http-json-write/http.toml");
/// The settings document table this package reads.
pub const TABLE: &str = "http_json_write";

/// Package-owned bounds.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    /// Adapter id of the business points written.
    pub adapter: String,
    /// Protocols named in the manifest.
    pub protocols: Vec<String>,
    /// Worker threads.
    pub runtime_threads: NonZeroUsize,
    /// Pipe frame bound.
    pub frame_bytes: NonZeroUsize,
    /// Open wait.
    pub open_ms: NonZeroU64,
    /// Largest write profile.
    pub profile_bytes: NonZeroUsize,
    /// Largest answer read.
    pub answer_bytes: NonZeroUsize,
}

/// The package policy.
///
/// # Errors
/// The shipped policy file is invalid.
pub fn policy() -> Result<Policy, String> {
    toml::from_str(POLICY).map_err(|error| error.to_string())
}

/// The shipped HTTP settings (limits, retry, rate limit), before the point's own timeouts.
///
/// # Errors
/// The shipped settings file is invalid.
pub fn http_settings() -> Result<HttpSettings, String> {
    HttpSettings::from_toml(HTTP).map_err(|e| e.to_string())
}

fn setup() -> Result<SetupAdapter, String> {
    let setup: SetupAdapter = toml::from_str(SETUP).map_err(|error| error.to_string())?;
    setup.validate()?;
    Ok(setup)
}

/// The installation manifest for exact artifact bytes.
///
/// # Errors
/// The shipped declarations are invalid.
pub fn manifest(path: String, sha256: String, bytes: u64) -> Result<AdapterManifest, String> {
    let policy = policy()?;
    let mut manifest = AdapterManifest::native(
        setup()?,
        PackageFile {
            path,
            sha256,
            bytes,
        },
        env!("CARGO_PKG_VERSION"),
        WRITE_CONTRACT,
        ResourceKind::Write,
    )
    .map_err(|error| error.to_string())?;
    manifest.protocols = policy.protocols;
    manifest.command = Some(Declaration {
        adapter: Some(policy.adapter),
        frame_bytes: policy.frame_bytes,
        open_ms: policy.open_ms,
    });
    Ok(manifest)
}

/// One driver for one business point (one action of one system). `Debug` holds no secret.
#[derive(Debug)]
pub struct HttpJsonWriteDriver {
    client: Client,
    action: Action,
    shape: Shape,
    accept: Option<Accept>,
    headers: Vec<(String, String)>,
    content_type: String,
}

/// The references a profile names, resolved once at open into this provider.
struct Resolved(BTreeMap<String, String>);
impl CredentialProvider for Resolved {
    fn resolve(
        &self,
        reference: &str,
        limit: NonZeroUsize,
    ) -> Result<SecretValue, CredentialError> {
        let value = self
            .0
            .get(reference)
            .cloned()
            .ok_or(CredentialError::Unavailable)?;
        SecretValue::new(value, limit)
    }
}

fn read_settings(draft: &SetupDraft) -> Result<HttpSettings, String> {
    let mut settings = http_settings()?;
    let millis = |id: &str| {
        draft.values[id]
            .parse::<u64>()
            .ok()
            .and_then(NonZeroU64::new)
            .ok_or_else(|| format!("{id} is not a number"))
    };
    let (connect, timeout) = (millis("connect_timeout_ms")?, millis("timeout_ms")?);
    if connect >= timeout {
        return Err("connect_timeout_ms must be below timeout_ms".into());
    }
    settings.limits.connect_timeout_ms = connect;
    settings.limits.timeout_ms = timeout;
    settings.limits.response_bytes = policy()?.answer_bytes;
    settings.check().map_err(|e| e.to_string())?;
    Ok(settings)
}

/// Build the driver for `channel` from the open frame; returns it and its canonical settings
/// (the profile's digest bound into them, so a changed profile changes the policy).
///
/// # Errors
/// An endpoint that is not allowed, a profile that cannot be read, an action the profile does
/// not offer, a missing credential, or invalid settings.
pub fn open(
    channel: &SourceChannel,
    open: &DriverOpen,
    resolve: &mut dyn FnMut(&str) -> Result<String, String>,
) -> Result<(HttpJsonWriteDriver, String), String> {
    if channel.encoding != PayloadEncoding::Json {
        return Err("a business point carries JSON parameters".into());
    }
    let policy = policy()?;
    let document: toml::Table = toml::from_str(open.document.as_deref().unwrap_or_default())
        .map_err(|_| "settings document is not TOML")?;
    let empty = toml::Table::new();
    let table = document
        .get(TABLE)
        .and_then(toml::Value::as_table)
        .unwrap_or(&empty);
    let setup = setup()?;
    if let Some(unknown) = table
        .keys()
        .find(|k| !setup.fields.iter().any(|f| &f.id == *k))
    {
        return Err(format!("unknown setting {}", profile::shown(unknown)));
    }
    let mut values = BTreeMap::new();
    for field in &setup.fields {
        let value = match table.get(&field.id) {
            Some(toml::Value::String(s)) => s.clone(),
            Some(other) => other.to_string(),
            None => field.default.clone().unwrap_or_default(),
        };
        values.insert(field.id.clone(), value);
    }
    let draft = SetupDraft {
        adapter: setup.id.clone(),
        values,
    };
    setup
        .validate_draft_details(&draft)
        .map_err(|e| e.to_string())?;
    let bytes = kyubi_fs::read_bounded(
        std::path::Path::new(&draft.values["profile"]),
        policy.profile_bytes,
    )
    .map_err(|e| format!("cannot read the write profile: {e}"))?;
    let profile = if draft.values["profile"].ends_with(".toml") {
        Profile::parse_toml(
            std::str::from_utf8(&bytes).map_err(|_| "the write profile is not UTF-8 text")?,
        )?
    } else {
        Profile::parse(&bytes)?
    };
    if let Some(suffix) = &profile.endpoint_suffix
        && !open.endpoint.ends_with(suffix.as_str())
    {
        return Err(format!("endpoint must end in {suffix} for this profile"));
    }
    let action = profile
        .actions
        .get(channel.address.as_str())
        .ok_or_else(|| {
            format!(
                "{} does not offer {}",
                profile.profile,
                profile::shown(channel.address.as_str())
            )
        })?
        .clone();
    let shape = action.shape()?;
    // Secrets: every reference the profile names, resolved once through the gateway.
    let mut resolved = BTreeMap::new();
    let mut fetch = |reference: &str| -> Result<String, String> {
        let value = resolve(reference)
            .map_err(|_| format!("missing credential {reference}; nothing was sent"))?;
        resolved.insert(reference.to_owned(), value.clone());
        Ok(value)
    };
    for reference in profile.auth.references() {
        fetch(reference.reference())?;
    }
    let mut headers = Vec::new();
    let mut content_type = "application/json".to_owned();
    for h in &profile.headers {
        let value = match (&h.value, &h.reference) {
            (Some(value), None) => value.clone(),
            (None, Some(reference)) => fetch(reference)?,
            _ => return Err(format!("header {}: a value or a reference", h.name)),
        };
        if value.chars().any(char::is_control) {
            return Err(format!("header {} holds a control character", h.name));
        }
        if h.name.eq_ignore_ascii_case("content-type") {
            content_type = value;
        } else {
            headers.push((h.name.clone(), value));
        }
    }
    let settings = read_settings(&draft)?;
    let secrets = Secrets::new(Arc::new(Resolved(resolved)), settings.limits.secret_bytes);
    let mut base_url = open.endpoint.clone();
    if !base_url.ends_with('/') {
        base_url.push('/');
    }
    let client = Client::new(
        ClientConfig {
            base_url,
            allow_loopback_http: open.acknowledge_insecure,
            auth: profile.auth.clone(),
            ..ClientConfig::default()
        },
        settings,
        &secrets,
        Arc::new(MonotonicClock::default()),
    )
    .map_err(|e| e.to_string())?;
    let digest = kyubi_fs::hex::encode(&Sha256::digest(&bytes));
    let mut canonical = draft.values.clone();
    canonical.insert("profile_sha256".into(), digest);
    let canonical = serde_json::to_string(&canonical).map_err(|e| e.to_string())?;
    Ok((
        HttpJsonWriteDriver {
            client,
            accept: profile.accept,
            action,
            shape,
            headers,
            content_type,
        },
        canonical,
    ))
}

impl WriteDriver for HttpJsonWriteDriver {
    fn write<'a>(&'a mut self, command: &'a NativeWrite) -> BoxFuture<'a, WriteOutcome> {
        Box::pin(self.send(command))
    }
    fn fencing(&self) -> Fencing {
        Fencing::Unfenced {
            reason: "an HTTP request to a business system carries no fence form".into(),
        }
    }
}
