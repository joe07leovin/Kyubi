//! The `adapter_settings` command handlers (refactor R1: commands apart from the engine library).
use anyhow::{Context as _, Result, ensure};
use kyubi_collector::adapter_settings::*;
use kyubi_config::setup::{self, Declaration, DraftDocument};
use std::{num::NonZeroUsize, path::Path};

pub(crate) fn declaration(
    config: &Path,
    source: &crate::cli::AdapterMetadataArgs,
) -> Result<(Declaration, NonZeroUsize)> {
    let limit = kyubi_collector::settings::effective(config)?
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
