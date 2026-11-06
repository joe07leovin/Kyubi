//! File-only adapter preflight over the same descriptor/draft validation as F1.
use anyhow::{Context as _, Result, ensure};
use kyubi_config::setup::{self, Declaration, DraftDocument};
use std::{
    io::{Read as _, Write as _},
    num::NonZeroUsize,
    path::Path,
};

fn read(path: &Path, limit: NonZeroUsize) -> Result<Vec<u8>> {
    let file = std::fs::File::open(path).context("Cannot open adapter document")?;
    let metadata = file.metadata()?;
    ensure!(
        metadata.is_file() && metadata.len() <= limit.get() as u64,
        "Adapter document must be a bounded regular file"
    );
    let mut bytes = Vec::new();
    file.take(limit.get() as u64 + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() <= limit.get(),
        "Adapter document grew beyond its byte budget"
    );
    Ok(bytes)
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
    let mut out = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(file)
        .context("Template destination must be a new file in an existing directory")?;
    kyubi_fs::owner_only(file)?;
    out.write_all(encoded.as_bytes())?;
    out.sync_all()?;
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
