use std::{num::NonZeroUsize, path::Path};

use anyhow::{Context as _, bail};
use kyubi_core::SeqId;

pub(crate) fn export(
    log: &Path,
    from: SeqId,
    batch_rows: NonZeroUsize,
    destination: &Path,
) -> anyhow::Result<()> {
    let reader = crate::log_view::open(log)?;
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
    let (temporary, mut output) = crate::mapping_export::create_temporary(destination)
        .with_context(|| format!("cannot stage {}", destination.display()))?;
    let result = (|| {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        runtime.block_on(kyubi_parquet::write_range(
            &reader,
            range,
            batch_rows,
            &mut output,
        ))?;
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
    Ok(())
}
