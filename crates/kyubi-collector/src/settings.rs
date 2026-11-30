//! Composition for local desired policy revisions. No implicit DB-error fallback.
use anyhow::Context as _;
use kyubi_adapter_contract::configuration::{
    ConfigurationPolicy, ConfigurationRepository, ConfigurationSnapshot,
};
use std::path::{Path, PathBuf};
pub(crate) const FILE: &str = "settings.db";
/// The settings every install starts from, before any are stored.
pub fn bootstrap() -> ConfigurationPolicy {
    #[allow(
        clippy::expect_used,
        reason = "bundled bootstrap is verified by configuration tests"
    )]
    kyubi_config::bootstrap_policy().expect("valid shipped runtime policy")
}
/// The site settings file beside the state store.
pub fn path(config: &Path) -> PathBuf {
    crate::state::dir(config).join(FILE)
}
/// Loads the site settings. Reading's readiness is checked as a whole; an output's is checked
/// alone by its host, which holds it (`output_checks::output`).
pub fn load(config: &Path) -> anyhow::Result<ConfigurationSnapshot> {
    let (channels, snapshot) = desired(config)?;
    crate::output_checks::reading(&channels.installed)
        .validate_readiness(snapshot.policy.runtime.handover_timeout_ms)
        .map_err(anyhow::Error::msg)?;
    Ok(snapshot)
}
/// Configuration repair must remain available when source readiness admission fails.
/// The policy repository still validates its own schema, ranges and revision.
pub fn desired(
    config: &Path,
) -> anyhow::Result<(crate::channels::Channels, ConfigurationSnapshot)> {
    let channels = crate::channels::Channels::load(config)?;
    let snapshot =
        kyubi_config::Database::open(&path(config), bootstrap(), crate::log_view::now())?
            .snapshot()?;
    Ok((channels, snapshot))
}
/// The stored settings, if any were stored.
pub fn existing(config: &Path) -> anyhow::Result<Option<ConfigurationSnapshot>> {
    existing_at(&crate::state::dir(config))
}
/// Read an explicitly selected state location before changing workspace selection.
pub fn existing_at(state: &Path) -> anyhow::Result<Option<ConfigurationSnapshot>> {
    let path = state.join(FILE);
    match std::fs::metadata(&path) {
        Ok(_) => Ok(Some(kyubi_config::Database::read(&path)?.snapshot()?)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}
/// Takes the workspace mutation lock before replacing policy; database CAS also applies.
pub fn update(
    config: &Path,
    expected: kyubi_core::Hash32,
    name: &str,
    value: u64,
    by: Option<&str>,
) -> anyhow::Result<ConfigurationSnapshot> {
    let (_, current) = desired(config)?;
    anyhow::ensure!(
        current.revision == expected,
        "Configuration changed; reload and review before saving"
    );
    let policy = kyubi_config::with_numeric_value(current.policy, name, value)
        .context("Invalid setting name/value; use settings show and the declared ranges")?;
    replace(config, expected, policy, by)
}

/// Replaces the stored settings with a reviewed document.
pub fn replace(
    config: &Path,
    expected: kyubi_core::Hash32,
    policy: ConfigurationPolicy,
    by: Option<&str>,
) -> anyhow::Result<ConfigurationSnapshot> {
    policy.validate()?;
    let channels = crate::channels::Channels::load(config)?;
    let _lock = crate::files::lock_destination(&crate::state::store(config))?;
    let collection = crate::workspace::capture(config, &crate::state::store(config))?;
    collection
        .installed
        .as_ref()
        .unwrap_or(&channels.installed)
        .validate_readiness(policy.runtime.handover_timeout_ms)
        .map_err(anyhow::Error::msg)?;
    let mut store =
        kyubi_config::Database::open(&path(config), bootstrap(), crate::log_view::now())?;
    let next = store.update(
        expected,
        policy,
        crate::mapping_history::who(by)?,
        crate::log_view::now(),
    )?;
    Ok(next)
}
/// The settings as a reviewable view.
pub fn view(
    snapshot: ConfigurationSnapshot,
) -> anyhow::Result<kyubi_adapter_contract::configuration::SettingsView> {
    let body = serde_json::to_value(snapshot.policy)?;
    let mut fields = Vec::new();
    for (group, members) in body.as_object().context("Invalid settings groups")? {
        for (name, value) in members.as_object().context("Invalid settings fields")? {
            fields.push(kyubi_adapter_contract::configuration::SettingField {
                name: format!("{group}.{name}"),
                value: value.as_u64().context("Invalid numeric setting")?,
                zero_allowed: kyubi_config::with_numeric_value(
                    snapshot.policy,
                    &format!("{group}.{name}"),
                    0,
                )
                .is_ok(),
            });
        }
    }
    Ok(kyubi_adapter_contract::configuration::SettingsView {
        revision: snapshot.revision,
        fields,
    })
}

/// Reads a settings document from `path`.
pub fn read_document(
    path: &Path,
) -> anyhow::Result<(kyubi_config::document::Document, kyubi_core::Hash32)> {
    use std::io::Read as _;
    let file = std::fs::File::open(path).context("Cannot read settings candidate")?;
    anyhow::ensure!(
        file.metadata()?.is_file(),
        "Settings candidate must be a regular file"
    );
    let mut bytes = Vec::new();
    file.take(kyubi_config::document::MAX_DOCUMENT_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    let document = kyubi_config::document::Document::parse(&bytes)?;
    Ok((
        document,
        kyubi_config::document::Document::review_digest(&bytes),
    ))
}

/// Capture read-only presentation settings; an absent legacy store uses owned defaults.
/// An existing invalid store always fails, never falls back.
pub fn presentation(
    config: &Path,
) -> anyhow::Result<kyubi_adapter_contract::configuration::PresentationPolicy> {
    Ok(existing(config)?.map_or_else(Default::default, |v| v.policy.presentation))
}

/// A read-only snapshot boundary, retaining explicit legacy absent-store behavior.
pub fn effective(config: &Path) -> anyhow::Result<ConfigurationPolicy> {
    Ok(existing(config)?.map_or_else(bootstrap, |s| s.policy))
}
