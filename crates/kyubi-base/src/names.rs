//! File and runtime-folder intake share one installed Browse port and the normal
//! mapping review. Evidence is immutable; proposals never activate collection.
use anyhow::{Context as _, Result, ensure};
use kyubi_adapter_contract::{
    adapter::ResourceKind,
    adapter_capabilities::{BrowseFactory, SourceDefinition},
    configuration::ConfigurationPolicy,
};
use kyubi_context::source_names::{Book, Capture, hash};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};
const STATE: &str = "source-names.json";
#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    book: Book,
    review: Option<String>,
    feedback: BTreeMap<String, BTreeMap<String, (usize, usize)>>,
}
fn directory(config: &Path) -> PathBuf {
    crate::state::dir(config).join("source-names")
}
fn read(config: &Path, policy: ConfigurationPolicy) -> Result<Saved> {
    let path = directory(config).join(STATE);
    match kyubi_fs::read_bounded(&path, policy.runtime.runtime_input_max_bytes) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Saved::default()),
        Err(e) => Err(e.into()),
    }
}
fn write(path: &Path, bytes: &[u8], policy: ConfigurationPolicy) -> Result<()> {
    ensure!(
        bytes.len() <= policy.runtime.runtime_input_max_bytes.get(),
        "Names state exceeds runtime_input_max_bytes; existing state retained"
    );
    if let Some(parent) = path.parent() {
        kyubi_fs::create_dir_durable(parent)?;
        kyubi_fs::private_directory(parent)?;
    }
    let root = if path
        .parent()
        .and_then(Path::file_name)
        .is_some_and(|n| n == "evidence")
    {
        path.parent().and_then(Path::parent)
    } else {
        path.parent()
    }
    .context("Names state has no parent")?;
    fn usage(
        dir: &Path,
        files: &mut usize,
        total: &mut u64,
        policy: ConfigurationPolicy,
    ) -> Result<()> {
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            *files = files.checked_add(1).context("Names file count overflow")?;
            ensure!(
                *files <= policy.admission.max_capacity.get(),
                "Names evidence exceeds file admission capacity; retained files are not removed"
            );
            let kind = entry.file_type()?;
            if kind.is_dir() {
                usage(&entry.path(), files, total, policy)?;
            } else {
                ensure!(
                    kind.is_file(),
                    "Names state must contain only regular files and directories"
                );
                *total = total
                    .checked_add(entry.metadata()?.len())
                    .context("Names state byte overflow")?;
            }
        }
        Ok(())
    }
    let mut retained = 0;
    usage(root, &mut 0, &mut retained, policy)?;
    let previous = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let projected = retained
        .saturating_sub(previous)
        .checked_add(bytes.len() as u64)
        .context("Names state byte overflow")?;
    ensure!(
        projected <= policy.runtime.runtime_input_max_bytes.get() as u64,
        "Names evidence and review drafts exceed runtime_input_max_bytes; retained files are not removed"
    );
    crate::mapping_export::write_atomically(path, bytes)
}
fn definition(config: &Path, id: &str, policy: ConfigurationPolicy) -> Result<SourceDefinition> {
    let channels = crate::workspace::load_for_edit(config)?;
    let found = channels
        .installed
        .definitions_for(ResourceKind::Names, policy.security)
        .map_err(anyhow::Error::msg)?
        .into_iter()
        .find(|d| d.connection.id == id)
        .context("Unknown reader connection; install and configure its package first")?;
    ensure!(
        found.connection.resource == ResourceKind::Names,
        "Connection is not a document reader"
    );
    Ok(found)
}
/// Keep the original bytes before interpreting them. Unsupported encodings and
/// malformed layouts therefore leave inspectable evidence, never a fabricated name.
pub(crate) async fn import(
    config: &Path,
    mut reader: SourceDefinition,
    device: &str,
    source: &str,
    file: &Path,
    bytes: Vec<u8>,
    factory: &dyn BrowseFactory,
) -> Result<bool> {
    kyubi_core::DeviceId::new(device)?;
    ensure!(
        !source.is_empty() && !source.chars().any(char::is_control),
        "Invalid source label"
    );
    let policy = crate::settings::effective(config)?;
    let digest = hash(&bytes).to_string();
    let folder = directory(config);
    kyubi_fs::create_dir_durable(&folder)?;
    kyubi_fs::private_directory(&folder)?;
    let evidence = folder.join("evidence").join(&digest);
    {
        let _lock = crate::mapping_export::lock_destination(&folder.join(STATE))?;
        if evidence.try_exists()? {
            ensure!(
                kyubi_fs::read_bounded(&evidence, policy.runtime.runtime_input_max_bytes)? == bytes,
                "Existing names evidence failed its exact hash binding"
            );
        } else {
            write(&evidence, &bytes, policy)?;
        }
        let saved = read(config, policy)?;
        if saved
            .book
            .history
            .iter()
            .rev()
            .find(|p| p.device == device && p.source == source)
            .is_some_and(|p| p.digest == digest)
            && saved
                .review
                .as_ref()
                .is_some_and(|name| folder.join(name).is_file())
        {
            return Ok(false);
        }
    }
    let text =
        std::str::from_utf8(&bytes).context("Names file is not UTF-8; original evidence kept")?;
    ensure!(
        !text.contains('\0'),
        "Names file contains NUL or a non-UTF-8 text encoding; evidence kept"
    );
    let installed_reader = reader.clone();
    reader
        .connection
        .settings
        .values
        .insert("document".into(), serde_json::to_string(text)?);
    let snapshot =
        crate::mapping_export::discovery_snapshot(factory, &reader, policy.admission.max_capacity)
            .await
            .context("Reader refused the supplied document; original evidence kept")?;
    let complete = snapshot.report.limits_reached.is_empty();
    let points = snapshot.raw_names;
    let store = crate::state::store(config);
    let _lock = crate::mapping_export::lock_destination(&folder.join(STATE))?;
    let _revision = crate::mapping_export::lock_destination(&store)?;
    ensure!(
        crate::settings::effective(config)? == policy,
        "Policy changed during names extraction; retry the exact file"
    );
    ensure!(
        definition(config, &installed_reader.connection.id, policy)? == installed_reader,
        "Reader configuration changed during extraction; retry the exact file"
    );
    let mut saved = read(config, policy)?;
    ensure!(
        saved.book.history.len() < policy.admission.max_capacity.get(),
        "Names revision admission capacity reached; evidence retained"
    );
    let changed = saved.book.add(Capture {
        source: source.into(),
        device: device.into(),
        digest: digest.clone(),
        points,
        complete,
    });
    if !changed {
        return Ok(false);
    }
    let channels = crate::workspace::load_for_edit(config)?;
    let schema = channels.context.mapping_schema()?;
    let held = crate::mapping_bundle::current(&store)?;
    let existing = if held.mapping.is_file() {
        kyubi_mapping_csv::read_mapping(
            &schema,
            &kyubi_fs::read_bounded(&held.mapping, policy.runtime.runtime_input_max_bytes)?,
        )?
    } else {
        Vec::new()
    };
    let rows = saved.book.review(
        existing.clone(),
        &schema,
        &crate::ontology::selected(channels.ontology.as_ref()),
    );
    let metadata = kyubi_context::mapping_revision::ExportMetadata {
        base_digest: crate::mapping_commit::head_digest(&store)?,
        captured_at: crate::mapping_export::utc_text(std::time::SystemTime::now()),
    };
    let session = kyubi_context::mapping_review::ReviewSession::new(rows, existing, schema);
    let serialized =
        crate::mapping_review::serialize(&session, Some(&metadata)).map_err(anyhow::Error::msg)?;
    let review = format!("review-{}.csv", hash(&serde_json::to_vec(&saved.book)?));
    // Each captured revision gets its own normal review draft. Older drafts,
    // including unfinished operator edits, are never overwritten.
    if !folder.join(&review).try_exists()? {
        write(&folder.join(&review), &serialized.draft, policy)?;
    }
    // A draft published before a crash belongs to this exact book revision.
    // Reattach it without overwriting any edits made before recovery.
    saved.review = Some(review);
    write(&folder.join(STATE), &serde_json::to_vec(&saved)?, policy)?;
    println!(
        "Names proposed from {} ({digest}); source unchanged; use kyubi names show or kyubi names review",
        file.display()
    );
    for issue in snapshot.report.skipped {
        println!(
            "Not mapped: {} — {}",
            issue.resource.escape_debug(),
            issue.reason.escape_debug()
        );
    }
    Ok(true)
}
/// Existing runtime watcher calls this on its own tick; there is no second timer,
/// service or independently activated connection path.
pub(crate) async fn poll(
    config: &Path,
    channels: &crate::channels::Channels,
    factory: &dyn BrowseFactory,
) -> Result<()> {
    let policy = crate::settings::effective(config)?;
    // The collector already owns an audited snapshot. Reloading its entire
    // catalogue every tick competes with collection even with no names reader,
    // and would poll a desired connection before its activation is accepted.
    for reader in channels
        .installed
        .definitions_for(ResourceKind::Names, policy.security)
        .map_err(anyhow::Error::msg)?
        .into_iter()
        .filter(|d| d.connection.enabled && d.connection.resource == ResourceKind::Names)
    {
        let values = &reader.connection.settings.values;
        let Some(folder) = values.get("directory").filter(|s| !s.is_empty()) else {
            continue;
        };
        let device = values
            .get("device")
            .filter(|s| !s.is_empty())
            .context("Watched names folder needs its target device")?;
        let extension = values
            .get("extension")
            .context("Reader has no declared file extension")?;
        let path = Path::new(folder);
        let path = if path.is_absolute() {
            path.to_owned()
        } else {
            config.parent().unwrap_or_else(|| Path::new(".")).join(path)
        };
        let files = kyubi_context::pack_files::files(
            &path,
            &[extension],
            policy.runtime.runtime_input_max_bytes,
            policy.admission.max_capacity,
            "names source",
        )
        .map_err(anyhow::Error::msg)?;
        ensure!(
            files.len() <= policy.admission.max_capacity.get(),
            "Watched names folder exceeds file admission capacity"
        );
        for (file, bytes) in files {
            let source = format!(
                "{}:{}",
                reader.connection.id,
                std::path::absolute(&file)?.display()
            );
            import(
                config,
                reader.clone(),
                device,
                &source,
                &file,
                bytes,
                factory,
            )
            .await?;
        }
    }
    Ok(())
}

pub(crate) fn command(
    config: &Path,
    args: &crate::cli::NamesCommand,
    owners: &kyubi_core::KindOwners,
    build: impl FnOnce(kyubi_core::EdgeId, ConfigurationPolicy) -> Result<Arc<dyn BrowseFactory>>,
) -> Result<()> {
    use crate::cli::NamesCommand;
    if let NamesCommand::Behaviour { key } = args {
        return crate::behaviour::report(
            config,
            key.as_deref(),
            &mut std::io::stdout().lock(),
            owners,
        );
    }
    let channels = crate::workspace::load_for_edit(config)?;
    let policy = crate::settings::effective(config)?;
    match args {
        NamesCommand::Behaviour { .. } => {}
        NamesCommand::Import {
            reader,
            device,
            source,
            file,
        } => {
            let definition = definition(config, reader, policy)?;
            let source = source
                .clone()
                .unwrap_or(std::path::absolute(file)?.to_string_lossy().into());
            let bytes = kyubi_fs::read_bounded(file, policy.runtime.runtime_input_max_bytes)?;
            let factory = build(channels.edge_id(None)?, policy)?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            if !runtime.block_on(import(
                config,
                definition,
                device,
                &source,
                file,
                bytes,
                factory.as_ref(),
            ))? {
                println!("Already captured; proposals and existing review edits unchanged");
            }
        }
        NamesCommand::Show => {
            println!(
                "Device | Address | Source | Name | Comment | Type | Unit | Scaling | Sort | Origin | State | Evidence SHA-256"
            );
            for p in read(config, policy)?.book.proposals() {
                let state = if p.vanished {
                    "Vanished; kept"
                } else if p.changed {
                    "Changed; proposal"
                } else {
                    "Proposal"
                };
                let metadata = kyubi_context::source_names::metadata(p.point);
                println!(
                    "{} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {state} | {}",
                    p.capture.device.escape_debug(),
                    p.point.channel.address.escape_debug(),
                    p.capture.source.escape_debug(),
                    p.point.name.escape_debug(),
                    metadata.comment.as_deref().unwrap_or("").escape_debug(),
                    metadata.data_type.as_deref().unwrap_or("").escape_debug(),
                    metadata.unit.as_deref().unwrap_or("").escape_debug(),
                    metadata.scaling.as_deref().unwrap_or("").escape_debug(),
                    metadata.sort.as_deref().unwrap_or("").escape_debug(),
                    metadata.origin.as_deref().unwrap_or("").escape_debug(),
                    p.capture.digest
                );
            }
        }
        NamesCommand::Candidates => {
            for (source, name, comment) in read(config, policy)?.book.candidates() {
                println!(
                    "{} | {} | {} | candidate only",
                    source.escape_debug(),
                    name.escape_debug(),
                    comment.escape_debug()
                );
            }
        }
        NamesCommand::Review { by } => {
            let saved = read(config, policy)?;
            let file = directory(config).join(
                saved
                    .review
                    .context("No names review draft; import a file first")?,
            );
            crate::mapping_review::run(
                config,
                &crate::cli::MappingReviewArgs {
                    allow_unprotected: false,
                    file,
                    into: None,
                    by: by.clone(),
                    demo_plant: false,
                    edge: None,
                },
            )?;
        }
        NamesCommand::Feedback => {
            if !directory(config).is_dir() {
                println!("No captured names to count; import a file first");
                return Ok(());
            }
            let _lock = crate::mapping_export::lock_destination(&directory(config).join(STATE))?;
            let mut saved = read(config, policy)?;
            let store = crate::state::store(config);
            let _mapping = crate::mapping_export::lock_destination(&store)?;
            let head = crate::mapping_commit::head_digest(&store)?;
            let held = crate::mapping_bundle::current(&store)?;
            let rows = if held.mapping.is_file() {
                kyubi_mapping_csv::read_mapping(
                    &channels.context.mapping_schema()?,
                    &kyubi_fs::read_bounded(&held.mapping, policy.runtime.runtime_input_max_bytes)?,
                )?
            } else {
                vec![]
            };
            let counts = saved.book.feedback(&rows);
            for (source, (confirmed, corrected)) in &counts {
                println!(
                    "{} | confirmed {confirmed} | corrected {corrected}",
                    source.escape_debug()
                );
            }
            if let std::collections::btree_map::Entry::Vacant(entry) = saved.feedback.entry(head) {
                entry.insert(counts);
                write(
                    &directory(config).join(STATE),
                    &serde_json::to_vec(&saved)?,
                    policy,
                )?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod polling_tests {
    use super::*;

    struct NoBrowse;
    #[async_trait::async_trait]
    impl BrowseFactory for NoBrowse {
        async fn browse(
            &self,
            _: &SourceDefinition,
        ) -> Result<
            Box<dyn kyubi_adapter_contract::adapter_capabilities::Browse>,
            kyubi_core::SourceError,
        > {
            panic!("an empty active names selection must not open a package")
        }
    }

    #[tokio::test]
    async fn names_poll_uses_active_snapshot_while_desired_bundle_is_unreadable() {
        let directory = tempfile::tempdir().unwrap();
        let config = directory.path().join("channels.toml");
        let state = directory.path().join("state");
        std::fs::create_dir(&state).unwrap();
        std::fs::write(
            &config,
            format!(
                "[edge]\nid='fixture'\nstate_dir={}\n",
                serde_json::to_string(&state).unwrap()
            ),
        )
        .unwrap();
        let active = crate::channels::Channels::load(&config).unwrap();
        let marker = crate::mapping_bundle::marker_path(&state.join("mapping.csv"));
        std::fs::create_dir_all(marker.parent().unwrap()).unwrap();
        std::fs::write(marker, b"unreadable pending candidate").unwrap();
        std::fs::write(
            crate::mapping_bundle::marker_path(&state.join("mapping.csv"))
                .with_file_name("current"),
            b"unreadable-bundle",
        )
        .unwrap();
        assert!(crate::workspace::load(&config).is_err());
        poll(&config, &active, &NoBrowse).await.unwrap();
    }
}
