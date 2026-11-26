//! Ask's setup and uploads, on disk. The setup is the site's `[ask]` table (read by the rules
//! role's Ask): choosing Claude keeps the key in the engine's secret store and writes the shipped
//! Claude provider files naming it by reference; choosing a local CPU model writes the shipped
//! local provider file (the model itself is the owner's to fetch and start); off removes the
//! table. Every other part of `site.toml` is kept as written. Uploads are text files kept by their
//! SHA-256 in one engine-owned folder (`<state>/uploads`), each with its entries (who, when, name,
//! type), for the document store to take over by digest.

use anyhow::{Context as _, anyhow, bail};
use kyubi_engine_api as api;
use sha2::{Digest as _, Sha256};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};

const CLAUDE: &str = include_str!("../../../connectors/ask-claude/provider.toml");
const CLAUDE_SONNET: &str = include_str!("../../../connectors/ask-claude-sonnet/provider.toml");
const LOCAL: &str = include_str!("../../../connectors/ask-local/provider.toml");
const PACK: &[u8] = include_bytes!("../../../rules-packs/default/pack.json");
const SHIPPED: &str = include_str!("../../../config/ask-setup.toml");
/// The shipped Claude files' own credential line, replaced by the store's reference.
const ENV_CREDENTIAL: &str = "credential = \"env:ANTHROPIC_API_KEY\"";

/// Why Ask cannot be asked: no provider.
pub(crate) const NO_PROVIDER: &str = "No Ask provider is set up";
/// Why Ask cannot be asked: Claude without a key.
pub(crate) const NO_KEY: &str = "No Claude key is stored";

/// `ask-setup.toml` beside the configuration, else the shipped one.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Settings {
    folder: String,
    key_name: String,
    key_bytes: NonZeroUsize,
    site_bytes: NonZeroUsize,
    local_step: String,
    limits: toml::Table,
    pub(crate) uploads: UploadSettings,
}

/// Bounds of files attached to a question.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct UploadSettings {
    pub(crate) max_bytes: NonZeroUsize,
    pub(crate) media_types: Vec<String>,
    pub(crate) per_question: NonZeroUsize,
    max_files: NonZeroUsize,
    name_chars: NonZeroUsize,
    entries: NonZeroUsize,
}

impl Settings {
    /// # Errors
    /// The file cannot be read or is not valid.
    pub(crate) fn load(config: &Path) -> anyhow::Result<Self> {
        let path = crate::front_door::beside(config, "ask-setup.toml");
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => SHIPPED.to_owned(),
            Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
        };
        let settings: Self =
            toml::from_str(&text).with_context(|| format!("{} is not valid", path.display()))?;
        let plain = |s: &str| {
            !s.is_empty()
                && s.len() <= 64
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        };
        if !plain(&settings.folder) || !plain(&settings.key_name) || settings.key_name.contains('-')
        {
            bail!(
                "{}: folder and key_name must be plain names",
                path.display()
            );
        }
        Ok(settings)
    }
}

fn unavailable(error: impl std::fmt::Display) -> api::Error {
    tracing::warn!("ask setup: {error}");
    api::Error::Unavailable
}

fn sha(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

/// The site settings as read: their text (empty when there is none) and its digest.
pub(crate) struct Site {
    text: String,
    pub(crate) view: [u8; 32],
}

fn site_path(config: &Path) -> PathBuf {
    crate::front_door::beside(config, "site.toml")
}

/// # Errors
/// `site.toml` cannot be read, or is larger than the settings allow.
pub(crate) fn read_site(config: &Path, settings: &Settings) -> Result<Site, api::Error> {
    let text = match kyubi_fs::read_bounded(&site_path(config), settings.site_bytes) {
        Ok(bytes) => String::from_utf8(bytes).map_err(|_| api::Error::Conflict)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(unavailable(e)),
    };
    Ok(Site {
        view: sha(text.as_bytes()),
        text,
    })
}

fn secrets_dir(config: &Path) -> PathBuf {
    kyubi_collector::state::dir(config).join("secrets")
}

fn key_stored(config: &Path, settings: &Settings) -> bool {
    kyubi_security::secret_store::SecretStore::open_existing(
        &secrets_dir(config),
        settings.key_bytes,
    )
    .is_ok_and(|store| store.holds(&settings.key_name))
}

fn provider_of(ask: Option<&toml::Value>) -> api::AskProvider {
    match ask
        .and_then(|a| a.get("provider"))
        .and_then(toml::Value::as_str)
    {
        None | Some("") => api::AskProvider::Off,
        Some("claude" | "claude-sonnet") => api::AskProvider::Claude,
        Some("local") => api::AskProvider::Local,
        Some(_) => api::AskProvider::Other,
    }
}

/// Ask's setup as the site settings hold it.
///
/// # Errors
/// `site.toml` cannot be read.
pub(crate) fn view(config: &Path, settings: &Settings) -> Result<api::AskSetupView, api::Error> {
    let site = read_site(config, settings)?;
    let table: Option<toml::Table> = toml::from_str(&site.text).ok();
    let key_stored = key_stored(config, settings);
    let (provider, ready, reason, owner_steps) = match &table {
        None => (
            api::AskProvider::Other,
            false,
            Some("The site settings (site.toml) are not valid TOML".to_owned()),
            Vec::new(),
        ),
        Some(table) => match provider_of(table.get("ask")) {
            api::AskProvider::Off => (
                api::AskProvider::Off,
                false,
                Some(NO_PROVIDER.to_owned()),
                Vec::new(),
            ),
            api::AskProvider::Claude => (
                api::AskProvider::Claude,
                key_stored,
                (!key_stored).then(|| NO_KEY.to_owned()),
                Vec::new(),
            ),
            api::AskProvider::Local => (
                api::AskProvider::Local,
                true,
                None,
                vec![settings.local_step.clone()],
            ),
            api::AskProvider::Other => (api::AskProvider::Other, true, None, Vec::new()),
        },
    };
    Ok(api::AskSetupView {
        view: api::Digest(kyubi_core::Hash32::from_bytes(site.view)),
        provider,
        ready,
        reason,
        key_stored,
        owner_steps,
        upload_bytes: settings.uploads.max_bytes.get() as u64,
        upload_types: settings.uploads.media_types.clone(),
        upload_per_question: settings.uploads.per_question.get() as u64,
    })
}

/// A key as typed: not empty, within the bound, one printable word.
fn key_valid(key: &str, settings: &Settings) -> bool {
    !key.is_empty()
        && key.len() <= settings.key_bytes.get()
        && key.chars().all(|c| c.is_ascii_graphic())
}

/// `text` without its `[ask]` and `[ask.*]` tables; every other line as written.
fn without_ask(text: &str) -> String {
    let mut kept = String::with_capacity(text.len());
    let mut in_ask = false;
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if let Some(header) = trimmed.strip_prefix('[') {
            let header = header.trim_start_matches('[');
            let name = header.split(']').next().unwrap_or_default();
            let first = name.split('.').next().unwrap_or_default().trim();
            in_ask = first == "ask" || first == "\"ask\"" || first == "'ask'";
        }
        if !in_ask {
            kept.push_str(line);
        }
    }
    kept
}

/// A provider file a choice writes: its name, its text and the network it declares.
type ProviderFile = (&'static str, String, &'static str);

/// The provider files a choice writes.
fn files(provider: api::AskProvider, settings: &Settings) -> Result<Vec<ProviderFile>, api::Error> {
    let reference = format!(
        "credential = \"{}:{}\"",
        api::SECRET_SCHEME,
        settings.key_name
    );
    let claude = |text: &str| {
        if text.matches(ENV_CREDENTIAL).count() != 1 {
            return Err(unavailable(
                "the shipped Claude provider names no credential",
            ));
        }
        Ok(text.replace(ENV_CREDENTIAL, &reference))
    };
    Ok(match provider {
        api::AskProvider::Claude => vec![
            ("claude-sonnet", claude(CLAUDE_SONNET)?, "external_https"),
            ("claude", claude(CLAUDE)?, "external_https"),
        ],
        api::AskProvider::Local => vec![("local", LOCAL.to_owned(), "loopback")],
        api::AskProvider::Off | api::AskProvider::Other => Vec::new(),
    })
}

/// The `[ask]` table for a choice, with each written file's digest.
fn ask_table(settings: &Settings, written: &[(&str, String, &str)]) -> Option<toml::Table> {
    let first = written.first()?;
    let mut ask = toml::Table::new();
    ask.insert("provider".into(), first.0.into());
    if let Some(second) = written.get(1) {
        ask.insert("fallback".into(), second.0.into());
    }
    ask.insert(
        "rules_pack".into(),
        format!("{}/pack.json", settings.folder).into(),
    );
    ask.insert("actions".into(), toml::Value::Array(Vec::new()));
    ask.insert("limits".into(), settings.limits.clone().into());
    let mut providers = toml::Table::new();
    for (name, text, network) in written {
        let mut reviewed = toml::Table::new();
        reviewed.insert(
            "file".into(),
            format!("{}/{name}.toml", settings.folder).into(),
        );
        reviewed.insert(
            "sha256".into(),
            kyubi_fs::hex::encode(&sha(text.as_bytes())).into(),
        );
        reviewed.insert("network".into(), (*network).into());
        providers.insert((*name).into(), reviewed.into());
    }
    ask.insert("providers".into(), providers.into());
    Some(ask)
}

/// The new `site.toml` text for a choice, checked: every table but `[ask]` reads as before.
fn next_site(
    site: &Site,
    provider: api::AskProvider,
    settings: &Settings,
) -> Result<(String, Vec<ProviderFile>), api::Error> {
    let before: toml::Table = toml::from_str(&site.text).map_err(|_| api::Error::Conflict)?;
    let written = files(provider, settings)?;
    let kept = without_ask(&site.text);
    let head = kept.trim_end();
    let table = ask_table(settings, &written);
    let text = match &table {
        Some(ask) => {
            let mut wrapper = toml::Table::new();
            wrapper.insert("ask".into(), ask.clone().into());
            let ask_text = toml::to_string(&wrapper).map_err(unavailable)?;
            if head.is_empty() {
                ask_text
            } else {
                format!("{head}\n\n{ask_text}")
            }
        }
        None if head.is_empty() => String::new(),
        None => format!("{head}\n"),
    };
    let mut after: toml::Table = toml::from_str(&text).map_err(|_| api::Error::Conflict)?;
    let mut others = before;
    others.remove("ask");
    let ask_after = after.remove("ask");
    // An [ask] written another way (dotted keys, inline) is refused rather than half changed.
    if after != others || ask_after.as_ref().and_then(toml::Value::as_table) != table.as_ref() {
        return Err(api::Error::Conflict);
    }
    Ok((text, written))
}

/// Check a choice on the view it was made on; nothing is written.
///
/// # Errors
/// A stale view, an unchangeable `[ask]`, a choice that cannot be made, or a bad key.
pub(crate) fn check(
    config: &Path,
    settings: &Settings,
    change: &api::AskSetupChange,
) -> Result<(), api::Error> {
    let site = read_site(config, settings)?;
    if site.view != *change.view.0.as_bytes() {
        return Err(api::Error::Conflict);
    }
    match (change.provider, &change.key) {
        (api::AskProvider::Other, _) => return Err(api::Error::InvalidRequest),
        (api::AskProvider::Claude, Some(key)) if !key_valid(&key.0, settings) => {
            return Err(api::Error::InvalidRequest);
        }
        (api::AskProvider::Claude, None) if !key_stored(config, settings) => {
            return Err(api::Error::InvalidRequest);
        }
        (api::AskProvider::Off | api::AskProvider::Local, Some(_)) => {
            return Err(api::Error::InvalidRequest);
        }
        _ => {}
    }
    next_site(&site, change.provider, settings).map(|_| ())
}

/// Make the choice if the site settings are still the ones it was reviewed on: the key into the
/// secret store first, then the provider files and the rules pack, then `site.toml` whole. A key
/// is removed from the store when Claude is no longer chosen.
///
/// # Errors
/// A stale view, or the store or a file cannot be written.
pub(crate) fn apply(
    config: &Path,
    settings: &Settings,
    view: [u8; 32],
    provider: api::AskProvider,
    key: Option<&api::SecretText>,
) -> Result<(), api::Error> {
    let site = read_site(config, settings)?;
    if site.view != view {
        return Err(api::Error::Conflict);
    }
    let (text, written) = next_site(&site, provider, settings)?;
    let store = || {
        kyubi_security::secret_store::SecretStore::open(&secrets_dir(config), settings.key_bytes)
            .map_err(unavailable)
    };
    match (provider, key) {
        (api::AskProvider::Claude, Some(key)) => {
            store()?
                .put(&settings.key_name, &key.0)
                .map_err(unavailable)?;
        }
        (api::AskProvider::Claude, None) => {}
        _ => {
            if key_stored(config, settings) {
                store()?.remove(&settings.key_name).map_err(unavailable)?;
            }
        }
    }
    if !written.is_empty() {
        let folder = crate::front_door::beside(config, &settings.folder);
        kyubi_fs::create_dir_durable(&folder).map_err(unavailable)?;
        kyubi_fs::save(&folder.join("pack.json"), PACK).map_err(unavailable)?;
        for (name, text, _) in &written {
            kyubi_fs::save(&folder.join(format!("{name}.toml")), text.as_bytes())
                .map_err(unavailable)?;
        }
    }
    kyubi_fs::save(&site_path(config), text.as_bytes()).map_err(unavailable)
}

/// The engine-owned uploads folder.
pub(crate) fn uploads_dir(config: &Path) -> PathBuf {
    kyubi_collector::state::dir(config).join("uploads")
}

fn plain_name(name: &str, settings: &UploadSettings) -> bool {
    !name.trim().is_empty()
        && name.chars().count() <= settings.name_chars.get()
        && !name
            .chars()
            .any(|c| c.is_control() || c == '/' || c == '\\')
}

/// Check an upload against the settings; nothing is written.
///
/// # Errors
/// A bad name or type, or a file larger than the settings allow.
pub(crate) fn check_upload(
    upload: &api::Upload,
    settings: &UploadSettings,
) -> Result<(), api::Error> {
    if !plain_name(&upload.name, settings)
        || !settings.media_types.contains(&upload.media_type)
        || upload.text.contains('\0')
    {
        return Err(api::Error::InvalidRequest);
    }
    if upload.text.is_empty() || upload.text.len() > settings.max_bytes.get() {
        return Err(api::Error::Budget);
    }
    Ok(())
}

fn digest_name(name: &str) -> bool {
    name.len() == 64 && name.bytes().all(|b| b.is_ascii_hexdigit())
}

fn entries_of(path: &Path, settings: &UploadSettings) -> Vec<api::UploadView> {
    // An entry is its name (up to four bytes a character) and a few short fields.
    let limit = settings
        .entries
        .saturating_mul(
            settings
                .name_chars
                .saturating_mul(NonZeroUsize::MIN.saturating_add(3)),
        )
        .saturating_add(settings.entries.get().saturating_mul(512));
    kyubi_fs::read_bounded(path, limit)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// Where uploads' bytes are kept: encrypted in the document store under the site's data keys
/// (audit N03), never in plaintext. Without keys nothing is kept.
fn sealed_store(
    config: &Path,
) -> Result<
    (
        kyubi_documents::store::Store,
        kyubi_security::keyring::KeyRing,
    ),
    api::Error,
> {
    let ring = crate::front_door_documents::ring(config)
        .ok_or(api::Error::Refused(api::Reason::NoDataKeys))?;
    let policy = kyubi_documents::Settings::for_config(config).map_err(unavailable)?;
    let store = kyubi_documents::store::Store::with_settings(
        &kyubi_collector::state::dir(config).join("documents"),
        &policy,
    )
    .map_err(unavailable)?;
    Ok((store, ring))
}

/// Keep a checked upload: its bytes encrypted in the document store under their SHA-256 (once),
/// and its entry (who, when, name, type) in the uploads folder. The caller holds the uploads
/// lock.
///
/// # Errors
/// The folder is full, or a file cannot be written.
pub(crate) fn keep_upload(
    config: &Path,
    settings: &UploadSettings,
    upload: &api::Upload,
    by: &str,
    at_ms: i64,
) -> Result<api::UploadView, api::Error> {
    check_upload(upload, settings)?;
    let (store, ring) = sealed_store(config)?;
    let dir = uploads_dir(config);
    kyubi_fs::create_dir_durable(&dir).map_err(unavailable)?;
    let digest = sha(upload.text.as_bytes());
    let name = kyubi_fs::hex::encode(&digest);
    let entries_path = dir.join(format!("{name}.json"));
    if !entries_path.is_file() {
        let held = std::fs::read_dir(&dir)
            .map_err(unavailable)?
            .filter_map(Result::ok)
            .filter(|e| {
                e.file_name()
                    .to_str()
                    .and_then(|n| n.strip_suffix(".json"))
                    .is_some_and(digest_name)
            })
            .count();
        if held >= settings.max_files.get() {
            return Err(api::Error::Budget);
        }
    }
    store
        .put(&ring, upload.text.as_bytes())
        .map_err(|error| match error {
            kyubi_documents::store::StoreError::Budget => api::Error::Budget,
            error => unavailable(error),
        })?;
    let view = api::UploadView {
        digest: api::Digest(kyubi_core::Hash32::from_bytes(digest)),
        name: upload.name.trim().to_owned(),
        media_type: upload.media_type.clone(),
        bytes: upload.text.len() as u64,
        by: by.to_owned(),
        at_ms,
    };
    let mut entries = entries_of(&entries_path, settings);
    entries.push(view.clone());
    let excess = entries.len().saturating_sub(settings.entries.get());
    entries.drain(..excess);
    let bytes = serde_json::to_vec(&entries).map_err(unavailable)?;
    kyubi_fs::save(&entries_path, &bytes).map_err(unavailable)?;
    Ok(view)
}

/// An upload's text for a question, its bytes checked against its digest.
///
/// # Errors
/// No such upload, or its bytes no longer match their digest.
pub(crate) fn read_upload(
    config: &Path,
    settings: &UploadSettings,
    digest: &api::Digest,
) -> Result<kyubi_base::role::AskDocument, api::Error> {
    let dir = uploads_dir(config);
    let name = digest.0.to_string();
    let (store, ring) = sealed_store(config)?;
    if !store.has(&name) {
        return Err(api::Error::NotFound);
    }
    // Decrypted and checked against its digest by the store.
    let bytes = store.get(&ring, &name).map_err(unavailable)?;
    if bytes.len() > settings.max_bytes.get() || sha(&bytes) != *digest.0.as_bytes() {
        return Err(unavailable(anyhow!(
            "upload {name} does not match its digest"
        )));
    }
    let entry = entries_of(&dir.join(format!("{name}.json")), settings)
        .pop()
        .ok_or(api::Error::NotFound)?;
    Ok(kyubi_base::role::AskDocument {
        name: entry.name,
        media_type: entry.media_type,
        text: String::from_utf8(bytes.to_vec()).map_err(|_| api::Error::Unavailable)?,
    })
}

/// A site's data keys for a test: the recovery key and the key ring, as the wizard makes them.
#[cfg(test)]
pub(crate) fn data_keys(config: &Path) {
    let keys = kyubi_collector::at_rest::keys(config);
    kyubi_security::keys::KeyProvider::issue_recovery(&keys).unwrap_or_else(|e| panic!("{e}"));
    kyubi_security::keyring::KeyRing::open_or_create(
        &kyubi_collector::at_rest::ring_file(config),
        &keys,
        NonZeroUsize::new(1 << 20).unwrap_or(NonZeroUsize::MIN),
        1,
    )
    .unwrap_or_else(|e| panic!("{e}"));
}
