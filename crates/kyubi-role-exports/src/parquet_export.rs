use std::{num::NonZeroUsize, path::Path};

use anyhow::{Context as _, bail};
use kyubi_core::SeqId;

/// The purpose label of an export at rest.
pub(crate) const EXPORT: &str = "export";

pub(crate) fn export(
    config: &Path,
    log: &Path,
    from: SeqId,
    batch_rows: NonZeroUsize,
    destination: &Path,
    owners: &kyubi_core::KindOwners,
) -> anyhow::Result<()> {
    let mut layout = kyubi_presentation::arrow::Layout::default();
    if config.try_exists()? {
        let policy = kyubi_collector::settings::effective(config)?;
        let channels = kyubi_collector::workspace::load(config)?;
        let document = |key: &str| {
            kyubi_config::installed_sources::selected_document(
                &kyubi_collector::state::dir(config),
                &channels.installed,
                policy.packages,
                key,
            )
            .map_err(anyhow::Error::msg)
        };
        if let Some(text) = document("parquet-columns.toml")? {
            layout = kyubi_presentation::arrow::Layout::from_document(&text)
                .map_err(anyhow::Error::msg)?;
        }
        if let Some(text) = document("quality-words.toml")? {
            layout.quality = toml::from_str(&text)?;
        }
    }
    layout.validate().map_err(anyhow::Error::msg)?;
    let reader = kyubi_collector::log_view::open(log, owners)?;
    let Some(range) = reader
        .sealed_ranges()?
        .into_iter()
        .find(|range| range.start == from)
    else {
        bail!("record {from} is not the start of an acknowledged sealed segment");
    };
    if destination.try_exists()? {
        bail!(
            "Parquet destination already exists: {}",
            destination.display()
        );
    }
    let (temporary, mut output) = kyubi_collector::files::create_temporary(destination)
        .with_context(|| format!("cannot stage {}", destination.display()))?;
    let encrypted = kyubi_collector::at_rest::encrypts();
    let result = (|| {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        // An export at rest: encrypted in chunks as it is written when the site encrypts
        // (`kyubi keys open-file` gives a person a readable copy); nothing plain touches disk.
        if encrypted {
            let mut sealing = kyubi_collector::at_rest::SealingWriter::new(EXPORT, &mut output)?;
            runtime.block_on(kyubi_parquet::write_range_with_layout(
                &reader,
                range,
                batch_rows,
                &mut sealing,
                &layout,
            ))?;
            sealing.finish()?;
        } else {
            runtime.block_on(kyubi_parquet::write_range_with_layout(
                &reader,
                range,
                batch_rows,
                &mut output,
                &layout,
            ))?;
        }
        output.sync_all()?;
        drop(output);
        // A hard link publishes the complete file without replacing a destination
        // created concurrently. Staging is always in the destination directory.
        std::fs::hard_link(&temporary, destination)
            .with_context(|| format!("cannot publish {}", destination.display()))?;
        Ok::<_, anyhow::Error>(())
    })();
    let cleanup = std::fs::remove_file(&temporary);
    result?;
    cleanup?;
    let parent = destination
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    kyubi_fs::sync_dir(parent)?;
    if encrypted {
        println!(
            "Wrote a Kyubi encrypted envelope to {}. Use the site keys to create a readable Parquet copy:",
            destination.display()
        );
        println!(
            "With the same site configuration and state directory, run: kyubi keys open-file ENVELOPE NEW.parquet --purpose export"
        );
    }
    Ok(())
}
