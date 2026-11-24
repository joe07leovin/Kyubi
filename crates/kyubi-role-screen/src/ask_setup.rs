//! Ask's setup and uploads, on disk. The setup is the site's `[ask]` table (read by the rules
//! role's Ask): choosing Claude keeps the key in the engine's secret store and writes the shipped
//! Claude provider files naming it by reference; choosing a local CPU model writes the shipped
//! local provider file (the model itself is the owner's to fetch and start); off removes the
//! table. Every other part of `site.toml` is kept as written. Uploads are text files kept by their
//! SHA-256 in one engine-owned folder (`<state>/uploads`), each with its entries (who, when, name,
//! type), for the document store to take over by digest.

use anyhow::{Context as _, bail};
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
    pub(crate) metadata_bytes: NonZeroUsize,
    #[serde(rename = "metadata_entry_overhead_bytes")]
    _legacy_metadata_entry_overhead_bytes: NonZeroUsize,
    directory_entries: NonZeroUsize,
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
        let mut table: toml::Table = toml::from_str(&text)?;
        let shipped: toml::Table = toml::from_str(SHIPPED)?;
        if let Some(uploads) = table.get_mut("uploads").and_then(toml::Value::as_table_mut) {
            for name in ["metadata_entry_overhead_bytes", "directory_entries"] {
                if !uploads.contains_key(name) {
                    let value = shipped
                        .get("uploads")
                        .and_then(|uploads| uploads.get(name))
                        .cloned()
                        .ok_or_else(|| anyhow::anyhow!("shipped upload policy {name} missing"))?;
                    uploads.insert(name.into(), value);
                }
            }
            if !uploads.contains_key("metadata_bytes") {
                let positive = |table: &toml::Table, name: &str| -> anyhow::Result<usize> {
                    table
                        .get(name)
                        .and_then(toml::Value::as_integer)
                        .and_then(|value| usize::try_from(value).ok())
                        .filter(|value| *value > 0)
                        .ok_or_else(|| anyhow::anyhow!("invalid uploads.{name}"))
                };
                let old = positive(uploads, "entries")?
                    .checked_mul(
                        positive(uploads, "name_chars")?
                            .checked_mul(char::MAX.len_utf8())
                            .and_then(|size| {
                                size.checked_add(
                                    positive(uploads, "metadata_entry_overhead_bytes").ok()?,
                                )
                            })
                            .ok_or_else(|| anyhow::anyhow!("metadata accounting overflow"))?,
                    )
                    .ok_or_else(|| anyhow::anyhow!("metadata accounting overflow"))?;
                let shipped_total = shipped
                    .get("uploads")
                    .and_then(|value| value.get("metadata_bytes"))
                    .and_then(toml::Value::as_integer)
                    .and_then(|value| usize::try_from(value).ok())
                    .ok_or_else(|| anyhow::anyhow!("shipped metadata budget missing"))?;
                uploads.insert(
                    "metadata_bytes".into(),
                    toml::Value::Integer(i64::try_from(old.max(shipped_total))?),
                );
            }
        }
        let settings: Self = toml::Value::Table(table)
            .try_into()
            .with_context(|| format!("{} is not valid", path.display()))?;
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

fn entries_of(path: &Path, settings: &UploadSettings) -> Result<Vec<api::UploadView>, api::Error> {
    entries_with_budget(path, settings, settings.metadata_bytes.get()).map(|(entries, _)| entries)
}
fn entries_with_budget(
    path: &Path,
    settings: &UploadSettings,
    available: usize,
) -> Result<(Vec<api::UploadView>, usize), api::Error> {
    let limit = NonZeroUsize::new(available.min(settings.metadata_bytes.get()))
        .ok_or(api::Error::Budget)?;
    match kyubi_fs::read_bounded(path, limit) {
        Ok(bytes) => {
            let entries: Vec<api::UploadView> =
                serde_json::from_slice(&bytes).map_err(unavailable)?;
            if entries.len() > settings.entries.get() {
                return Err(api::Error::Budget);
            }
            Ok((entries, bytes.len()))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok((Vec::new(), 0)),
        Err(error) => Err(unavailable(error)),
    }
}

/// Latest attachment name and actual bytes consumed, within the caller's aggregate budget.
pub(crate) fn upload_name_bounded(
    folder: &Path,
    settings: &UploadSettings,
    digest: &str,
    available: usize,
) -> Result<(Option<String>, usize), api::Error> {
    if !digest_name(digest) {
        return Err(api::Error::InvalidRequest);
    }
    let (mut entries, read) =
        entries_with_budget(&folder.join(format!("{digest}.json")), settings, available)?;
    let name = entries
        .pop()
        .filter(|entry| entry.digest.0.to_string() == digest)
        .map(|entry| entry.name);
    Ok((name, read))
}

/// Bounded distinct attachment identities, including pre-encryption owned files.
pub(crate) fn attachment_digests(
    folder: &Path,
    settings: &UploadSettings,
) -> Result<Vec<String>, api::Error> {
    let mut versions = std::collections::BTreeSet::new();
    for (position, entry) in std::fs::read_dir(folder).map_err(unavailable)?.enumerate() {
        if position >= settings.directory_entries.get() {
            return Err(api::Error::Budget);
        }
        let entry = entry.map_err(unavailable)?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let digest = name.strip_suffix(".json").unwrap_or(name);
        if digest_name(digest) {
            versions.insert(digest.to_ascii_lowercase());
            if versions.len() > settings.max_files.get() {
                return Err(api::Error::Budget);
            }
        }
    }
    Ok(versions.into_iter().collect())
}

/// Keep a checked upload: its bytes under their SHA-256 (once), and its entry (who, when, name,
/// type) beside them. The caller holds the uploads lock.
///
/// # Errors
/// The folder is full, or a file cannot be written.
pub(crate) fn keep_upload(
    config: &Path,
    settings: &UploadSettings,
    upload: &api::Upload,
    by: &str,
    at_ms: i64,
    storage: kyubi_documents::store::StorageBudget,
) -> Result<api::UploadView, api::Error> {
    check_upload(upload, settings)?;
    let ring = crate::front_door_documents::ring(config).ok_or(api::Error::Unavailable)?;
    let dir = uploads_dir(config);
    kyubi_fs::create_dir_durable(&dir).map_err(unavailable)?;
    kyubi_fs::private_directory(&dir).map_err(unavailable)?;
    let digest = sha(upload.text.as_bytes());
    let name = kyubi_fs::hex::encode(&digest);
    let content = dir.join(&name);
    let store =
        kyubi_documents::store::Store::open(&crate::front_door_documents::store_dir(config))
            .map_err(unavailable)?;
    let held = attachment_digests(&dir, settings)?;
    if !held.contains(&name) && held.len() >= settings.max_files.get() {
        return Err(api::Error::Budget);
    }
    let view = api::UploadView {
        digest: api::Digest(kyubi_core::Hash32::from_bytes(digest)),
        name: upload.name.trim().to_owned(),
        media_type: upload.media_type.clone(),
        bytes: upload.text.len() as u64,
        by: by.to_owned(),
        at_ms,
    };
    let entries_path = dir.join(format!("{name}.json"));
    let mut entries = entries_of(&entries_path, settings)?;
    entries.push(view.clone());
    let excess = entries.len().saturating_sub(settings.entries.get());
    entries.drain(..excess);
    let bytes = serde_json::to_vec(&entries).map_err(unavailable)?;
    if bytes.len() > settings.metadata_bytes.get() {
        return Err(api::Error::Budget);
    }
    // Reuse the document cipher/store, never a plaintext staging file.
    store
        .put_with_budget(&ring, upload.text.as_bytes(), storage)
        .map_err(crate::front_door_documents::store_error)?;
    kyubi_fs::save_private(&entries_path, &bytes).map_err(unavailable)?;
    // Older copies used this digest-named plaintext file. Remove only a verified,
    // owned duplicate after the encrypted content and metadata have been published.
    retire_plaintext(&content, settings.max_bytes, &name)?;
    Ok(view)
}

/// Retire only a verified application-owned plaintext duplicate after durable encrypted
/// publication. Callers must never pass an operator's watched original.
pub(crate) fn retire_plaintext(
    path: &Path,
    limit: NonZeroUsize,
    digest: &str,
) -> Result<(), api::Error> {
    match kyubi_fs::read_bounded(path, limit) {
        Ok(bytes) if kyubi_documents::version(&bytes) == digest => {
            match std::fs::remove_file(path) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
                Err(error) => return Err(unavailable(error)),
            }
            kyubi_fs::sync_dir(path.parent().ok_or(api::Error::Unavailable)?).map_err(unavailable)
        }
        Ok(_) => Err(api::Error::Unavailable),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(unavailable(error)),
    }
}

/// An upload's text for a question, its bytes checked against its digest.
///
/// # Errors
/// No such upload, or its bytes no longer match their digest.
pub(crate) fn read_upload(
    config: &Path,
    settings: &UploadSettings,
    digest: &api::Digest,
    storage: kyubi_documents::store::StorageBudget,
) -> Result<kyubi_base::role::AskDocument, api::Error> {
    let dir = uploads_dir(config);
    let name = digest.0.to_string();
    if !dir.is_dir() {
        return Err(api::Error::NotFound);
    }
    let ring = crate::front_door_documents::ring(config).ok_or(api::Error::Unavailable)?;
    let store =
        kyubi_documents::store::Store::open(&crate::front_door_documents::store_dir(config))
            .map_err(unavailable)?;
    if !store.has(&name) {
        let legacy = match kyubi_fs::read_bounded(&dir.join(&name), settings.max_bytes) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err(api::Error::NotFound);
            }
            Err(error) => return Err(unavailable(error)),
        };
        if sha(&legacy) != *digest.0.as_bytes() {
            return Err(api::Error::Unavailable);
        }
        store
            .put_with_budget(&ring, &legacy, storage)
            .map_err(crate::front_door_documents::store_error)?;
    }
    let mut bytes = store
        .get_bounded(&ring, &name, settings.max_bytes)
        .map_err(unavailable)?;
    let entry = entries_of(&dir.join(format!("{name}.json")), settings)?
        .pop()
        .filter(|entry| entry.digest == *digest)
        .ok_or(api::Error::NotFound)?;
    retire_plaintext(&dir.join(&name), settings.max_bytes, &name)?;
    Ok(kyubi_base::role::AskDocument {
        name: entry.name,
        media_type: entry.media_type,
        text: String::from_utf8(std::mem::take(&mut *bytes))
            .map_err(|_| api::Error::Unavailable)?,
    })
}
