//! File-only adapter preflight over the same descriptor/draft validation as F1.
use anyhow::{Context as _, Result, ensure};
use kyubi_config::setup::{self, Declaration, DraftDocument};
use std::{io::Write as _, num::NonZeroUsize, path::Path};

pub(crate) fn read(path: &Path, limit: NonZeroUsize) -> Result<Vec<u8>> {
    kyubi_config::input::read_bounded(path, limit).context("Cannot read adapter document")
}
/// Composition registers only implementations whose setup execution already works.
/// An arbitrary descriptor file never enters this registry.
pub(crate) fn registered(
    limit: NonZeroUsize,
) -> Result<setup::DeclarationRegistry, setup::SetupDocumentError> {
    setup::DeclarationRegistry::new([setup::declaration_toml(
        kyubi_connectors::opcua::SETUP_DECLARATION.as_bytes(),
        limit,
    )?])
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
        registered(limit)?
            .get(
                source
                    .adapter
                    .as_deref()
                    .context("Choose an adapter identity or declaration file")?,
            )
            .cloned()
            .context("Adapter implementation is not registered")?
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
            let registry = registered(
                crate::settings::effective(config)?
                    .runtime
                    .runtime_input_max_bytes,
            )?;
            let mut table = crate::style::table(&["Implementation", "Setup registration"]);
            for adapter in registry.adapters() {
                table.add_row([adapter.id, adapter.label]);
            }
            println!(
                "{table}\nOnly existing setup registrations are listed. No package was installed or connection activated."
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
    path: &Path,
    registry: &setup::DeclarationRegistry,
    limit: NonZeroUsize,
) -> Result<kyubi_core::connection_setup::SetupDraft> {
    Ok(registry.parse_draft(&read(path, limit)?, limit)?)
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
    pub owner: Box<dyn kyubi_core::connection_setup::ConfigurationSettingsOwner>,
    pub probe: fn(&Path, &crate::channels::Channels) -> Result<String>,
    pub file: Option<&'static str>,
}
/// Configuration owners are separate from ingress setup/package registrations.
pub(crate) fn collection_settings() -> Result<std::collections::BTreeMap<String, RegisteredSettings>>
{
    let registrations = [
        RegisteredSettings {
            file: None,
            owner: Box::new(kyubi_opcua_common::write_settings::WriteSettingsOwner),
            probe: |_config, _channels| {
                Ok(kyubi_opcua_common::write_settings::VALIDATION_NOTICE.into())
            },
        },
        RegisteredSettings {
            file: None,
            owner: Box::new(kyubi_mqtt::MqttSettingsOwner),
            probe: crate::run_kokonoe::probe_settings,
        },
        RegisteredSettings {
            file: None,
            owner: Box::new(kyubi_ingest_json::server_settings::JsonIngressSettingsOwner),
            probe: crate::run_business::probe_settings,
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
    let declaration = kyubi_core::connection_setup::ConfigurationSettingsOwner::declaration(&owner)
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
            probe: |_config, _channels| {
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
