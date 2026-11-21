//! File-only adapter preflight over the same descriptor/draft validation as F1.
use anyhow::{Context as _, Result, ensure};
use kyubi_config::setup::{self, DraftDocument};
use std::{io::Write as _, num::NonZeroUsize, path::Path};

pub(crate) fn read(path: &Path, limit: NonZeroUsize) -> Result<Vec<u8>> {
    kyubi_config::input::read_bounded(path, limit).context("Cannot read adapter document")
}
/// Every verified installed package, integrity-checked; no code runs.
pub fn all_installed(
    config: &Path,
) -> Result<Vec<kyubi_adapter_contract::adapter::InstalledAdapter>> {
    use kyubi_adapter_contract::adapter::PackageRepository as _;
    // Refuse invalid configuration instead of falling back to diagnostic state.
    crate::channels::Channels::load(config)?;
    let policy = crate::settings::effective(config)?;
    let repository = kyubi_config::packages::DirectoryPackages::in_state(
        &crate::state::dir(config),
        policy.packages,
    )
    .map_err(anyhow::Error::msg)?;
    repository.installed().map_err(anyhow::Error::msg)
}
/// Only verified installed packages advertising setup enter this metadata list.
/// An arbitrary descriptor file never installs or registers an implementation.
pub(crate) fn installed_packages(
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
/// Registry is derived only from verified package versions and host-owned fields.
pub(crate) fn registered(config: &Path, limit: NonZeroUsize) -> Result<setup::DeclarationRegistry> {
    let adapters = crate::workspace::ui::new_setup_adapters(config)?;
    let declarations = adapters
        .into_iter()
        .map(|adapter| setup::installed_declaration(adapter, limit))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(setup::DeclarationRegistry::new(declarations)?)
}
pub(crate) fn load_registered(
    config: &Path,
    path: &Path,
    registry: &setup::DeclarationRegistry,
    limit: NonZeroUsize,
) -> Result<kyubi_adapter_contract::connection_setup::SetupDraft> {
    let bytes = read(path, limit)?;
    if let Ok(draft) = registry.parse_draft(&bytes, limit) {
        return Ok(draft);
    }
    let mut choices = Vec::new();
    for package in installed_packages(config)? {
        let declaration = setup::installed_declaration(package.manifest.setup.clone(), limit)?;
        if let Ok(candidate) = DraftDocument::parse(&bytes, &declaration, limit) {
            choices.push(crate::workspace::ui::prefill_setup(
                config,
                &package,
                candidate.draft,
            )?);
        }
    }
    ensure!(
        choices.len() == 1,
        "Candidate must bind one installed package declaration; choose the exact version in Add connection when metadata is ambiguous"
    );
    choices
        .pop()
        .context("Installed setup declaration is unavailable")
}

/// Reuse the protected create-new export mechanism for source and component files.
pub(crate) fn write_new(file: &Path, encoded: &str) -> Result<()> {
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
pub(crate) struct RegisteredSettings {
    pub owner: Box<dyn kyubi_adapter_contract::connection_setup::ConfigurationSettingsOwner>,
    pub probe: fn(
        &Path,
        &crate::channels::Channels,
        &dyn kyubi_credentials::CredentialProvider,
    ) -> Result<String>,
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
pub(crate) fn component_settings(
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
pub(crate) fn component_owner(config: &Path, id: &str) -> Result<RegisteredSettings> {
    component_settings(config)?.remove(id).context(
        "Settings owner is unavailable; use a registered owner or restore a supported revision",
    )
}
