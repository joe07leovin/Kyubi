//! File-only adapter preflight over the same descriptor/draft validation as F1.
use anyhow::{Context as _, Result, ensure};
use kyubi_config::setup::{self, Declaration, DraftDocument};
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
fn installed_packages(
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
fn declaration(
    config: &Path,
    source: &crate::cli::AdapterMetadataArgs,
) -> Result<(Declaration, NonZeroUsize)> {
    let limit = crate::settings::effective(config)?
        .runtime
        .runtime_input_max_bytes;
    let declaration = if let Some(file) = &source.declaration {
        setup::declaration(&read(file, limit)?, limit)?
    } else {
        let id = source
            .adapter
            .as_deref()
            .context("Choose an adapter identity or declaration file")?;
        let mut candidates = installed_packages(config)?.into_iter().filter(|package| {
            package.manifest.id == id
                && source
                    .version
                    .as_ref()
                    .is_none_or(|version| &package.manifest.version == version)
        });
        let package = candidates
            .next()
            .context("Adapter package with setup capability is not installed")?;
        ensure!(
            candidates.next().is_none(),
            "Multiple installed versions provide this adapter; choose --version explicitly"
        );
        setup::installed_declaration(package.manifest.setup, limit)?
    };
    Ok((declaration, limit))
}
pub(crate) fn template(
    config: &Path,
    source: &crate::cli::AdapterMetadataArgs,
    file: &Path,
) -> Result<()> {
    let (declaration, limit) = declaration(config, source)?;
    let candidate = DraftDocument::new(&declaration)?;
    let encoded = candidate.encode(limit)?;
    write_new(file, &encoded)?;
    println!(
        "Exported inactive adapter settings template. Fill required fields, then use adapter-settings review. Nothing was installed, stored or activated."
    );
    Ok(())
}
pub(crate) fn review(
    config: &Path,
    source: &crate::cli::AdapterMetadataArgs,
    file: &Path,
) -> Result<()> {
    let (declaration, limit) = declaration(config, source)?;
    let candidate = DraftDocument::parse(&read(file, limit)?, &declaration, limit)?;
    let mut table = crate::style::table(&["Setting", "Value", "Requirement"]);
    for field in &declaration.adapter().fields {
        let value = candidate
            .draft
            .values
            .get(&field.id)
            .map_or("", String::as_str);
        table.add_row([
            field.label.clone(),
            field.display_value(value),
            field.constraints(),
        ]);
    }
    println!(
        "{table}\nAdapter: {}\nDeclaration: {}\nDeclared field checks passed. Adapter protocol and cross-field validation still run during connection testing. No connection was tested, installed or activated.",
        declaration.adapter().id,
        declaration.digest()
    );
    Ok(())
}

pub(crate) fn command(config: &Path, args: &crate::cli::AdapterSettingsCommand) -> Result<()> {
    match args {
        crate::cli::AdapterSettingsCommand::List => {
            let packages = installed_packages(config)?;
            let mut table =
                crate::style::table(&["Implementation", "Version", "Setup declaration"]);
            for package in packages {
                table.add_row([
                    package.manifest.id,
                    package.manifest.version,
                    package.manifest.setup.label,
                ]);
            }
            println!(
                "{table}\nSetup metadata from verified installed packages. No package was executed or connection activated."
            );
            Ok(())
        }
        crate::cli::AdapterSettingsCommand::Template { source, file } => {
            template(config, source, file)
        }
        crate::cli::AdapterSettingsCommand::Review { source, file } => review(config, source, file),
    }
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
