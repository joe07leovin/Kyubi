//! File-only adapter preflight over the same descriptor/draft validation as F1.
use anyhow::{Context as _, Result, ensure};
use std::{io::Write as _, num::NonZeroUsize, path::Path};

/// Reads a settings file of at most `limit` bytes.
pub fn read(path: &Path, limit: NonZeroUsize) -> Result<Vec<u8>> {
    kyubi_config::input::read_bounded(path, limit).context("Cannot read adapter document")
}
/// Every verified installed package, integrity-checked; no code runs.
pub fn all_installed(
    config: &Path,
) -> Result<Vec<kyubi_adapter_contract::adapter::InstalledAdapter>> {
    use kyubi_adapter_contract::adapter::PackageRepository as _;
    repository(config)?.installed().map_err(anyhow::Error::msg)
}

/// The installed packages a person chooses from and sees, each once: without the pins an upgrade
/// keeps so that connections naming replaced bytes still run.
///
/// # Errors
/// The configuration or the package registry cannot be read.
pub fn chosen(config: &Path) -> Result<Vec<kyubi_adapter_contract::adapter::InstalledAdapter>> {
    repository(config)?.chosen().map_err(anyhow::Error::msg)
}

/// The one store of installed packages for `config`: `adapter-packages` in the state folder the
/// configuration names (`[edge] state_dir`, the data folder of a service install). The first
/// run, Settings and the set-up all install into and read from this one.
///
/// # Errors
/// The configuration cannot be read (never a fallback folder), or the store cannot be opened.
pub fn repository(config: &Path) -> Result<kyubi_config::packages::DirectoryPackages> {
    // Refuse invalid configuration instead of falling back to diagnostic state.
    crate::channels::Channels::load(config)?;
    let policy = crate::settings::effective(config)?;
    kyubi_config::packages::DirectoryPackages::in_state(&crate::state::dir(config), policy.packages)
        .map_err(anyhow::Error::msg)
}
/// Only verified installed packages advertising setup enter this metadata list.
/// An arbitrary descriptor file never installs or registers an implementation.
pub fn installed_packages(
    config: &Path,
) -> Result<Vec<kyubi_adapter_contract::adapter::InstalledAdapter>> {
    use kyubi_adapter_contract::adapter::ReadCapability;
    Ok(all_installed(config)?
        .into_iter()
        .filter(|package| {
            package
                .manifest
                .capabilities
                .contains(&ReadCapability::Setup)
        })
        .collect())
}
/// Reuse the protected create-new export mechanism for source and component files.
pub fn write_new(file: &Path, encoded: &str) -> Result<()> {
    let mut out = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(file)
        .context("Template destination must be a new file in an existing directory")?;
    kyubi_fs::owner_only(file)?;
    out.write_all(encoded.as_bytes())?;
    out.sync_all()?;
    Ok(())
}

/// Composition only: owner implementation and existing runtime probe are paired here.
pub struct RegisteredSettings {
    /// The component that owns the settings.
    pub owner: Box<dyn kyubi_adapter_contract::connection_setup::ConfigurationSettingsOwner>,
    /// Tests the settings against the running source.
    pub probe: fn(
        &Path,
        &crate::channels::Channels,
        &dyn kyubi_credentials::CredentialProvider,
    ) -> Result<String>,
    /// The settings file the component keeps, if any.
    pub file: Option<&'static str>,
}
/// Configuration owners are separate from ingress setup/package registrations.
pub(crate) fn collection_settings() -> Result<std::collections::BTreeMap<String, RegisteredSettings>>
{
    let registrations = [
        RegisteredSettings {
            file: None,
            owner: Box::new(kyubi_ingest_json::server_settings::JsonIngressSettingsOwner),
            probe: crate::run_business::probe_settings,
        },
        RegisteredSettings {
            file: None,
            owner: Box::new(crate::schema_settings::SchemaOwner),
            probe: |_config, channels, _provider| {
                channels.context.mapping_schema()?;
                Ok("Schema packs loaded; the screens use them once stored.".into())
            },
        },
        RegisteredSettings {
            file: None,
            owner: Box::new(crate::site_settings::SiteOwner),
            probe: |_config, _channels, _provider| {
                Ok("Site validated; no collector or network change until restart.".into())
            },
        },
    ];
    let mut owners = std::collections::BTreeMap::new();
    for registration in registrations {
        let declaration = registration
            .owner
            .declaration()
            .map_err(anyhow::Error::msg)?;
        declaration.validate().map_err(anyhow::Error::msg)?;
        ensure!(
            !owners.contains_key(&declaration.id),
            "Duplicate component settings owner; registration refused"
        );
        owners.insert(declaration.id, registration);
    }
    Ok(owners)
}
/// Register file-owned presentation separately from collector-owned revisions.
pub fn component_settings(
    config: &Path,
) -> Result<std::collections::BTreeMap<String, RegisteredSettings>> {
    let mut registrations = collection_settings()?;
    let owner = kyubi_config::appearance::AppearanceOwner {
        input_limit: crate::settings::effective(config)?
            .runtime
            .runtime_input_max_bytes,
    };
    let declaration =
        kyubi_adapter_contract::connection_setup::ConfigurationSettingsOwner::declaration(&owner)
            .map_err(anyhow::Error::msg)?;
    declaration.validate().map_err(anyhow::Error::msg)?;
    ensure!(
        !registrations.contains_key(&declaration.id),
        "Duplicate file settings owner"
    );
    registrations.insert(
        declaration.id,
        RegisteredSettings {
            file: Some("tui.toml"),
            owner: Box::new(owner),
            probe: |_config, _channels, _provider| {
                Ok("Appearance validated; no collector/network change.".into())
            },
        },
    );
    Ok(registrations)
}
/// Resolve an implementation identity without protocol-name switches.
pub fn component_owner(config: &Path, id: &str) -> Result<RegisteredSettings> {
    component_settings(config)?.remove(id).context(
        "Settings owner is unavailable; use a registered owner or restore a supported revision",
    )
}

#[cfg(test)]
mod repository_tests {
    use super::repository;

    #[test]
    fn the_installed_packages_live_in_the_configured_data_folder_and_nowhere_else() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("ProgramData").join("Kyubi").join("data");
        let config = dir.path().join("kyubi.toml");
        std::fs::write(
            &config,
            format!(
                "[edge]\nid='edge-test'\nstate_dir={:?}\nlog_dir={:?}\n",
                data.display().to_string(),
                data.join("raw").display().to_string()
            ),
        )
        .unwrap();
        let store = repository(&config).unwrap();
        // Absolute, in the service's data folder: never a working-folder or profile path.
        assert!(store.root().is_absolute());
        assert_eq!(
            store.root(),
            data.join(kyubi_config::packages::DIRECTORY).as_path()
        );
        // A configuration that cannot be read is refused, never a fallback folder.
        assert!(repository(&dir.path().join("missing.toml")).is_err());
    }
}
