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
pub(crate) fn path(config: &Path) -> PathBuf {
    crate::state::dir(config).join(FILE)
}
pub(crate) fn load(config: &Path) -> anyhow::Result<ConfigurationSnapshot> {
    let (channels, snapshot) = desired(config)?;
    channels
        .installed
        .validate_readiness(snapshot.policy.runtime.handover_timeout_ms)
        .map_err(anyhow::Error::msg)?;
    Ok(snapshot)
}
// Configuration repair must remain available when source readiness admission fails.
// The policy repository still validates its own schema, ranges and revision.
fn desired(config: &Path) -> anyhow::Result<(crate::channels::Channels, ConfigurationSnapshot)> {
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
pub(crate) fn existing_at(state: &Path) -> anyhow::Result<Option<ConfigurationSnapshot>> {
    let path = state.join(FILE);
    match std::fs::metadata(&path) {
        Ok(_) => Ok(Some(kyubi_config::Database::read(&path)?.snapshot()?)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}
pub(crate) fn command(config: &Path, args: &crate::cli::SettingsCommand) -> anyhow::Result<()> {
    let (_, current) = desired(config)?;
    match args {
        crate::cli::SettingsCommand::Export { file } => {
            use std::io::Write as _;
            let text = kyubi_config::document::Document::new(&current).encode()?;
            let mut out = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(file)
                .context(
                    "Cannot export: destination must be a new file in an existing directory",
                )?;
            kyubi_fs::owner_only(file)?;
            out.write_all(text.as_bytes())?;
            out.sync_all()?;
            let parent = file
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            kyubi_fs::sync_dir(parent)?;
            println!(
                "Exported editable settings candidate. Edit the file, then use settings review. No running settings changed."
            );
        }
        crate::cli::SettingsCommand::Review { file } => {
            let (document, digest) = read_document(file)?;
            anyhow::ensure!(
                document.expected()? == current.revision,
                "Configuration changed; export a new candidate before reviewing"
            );
            let before = serde_json::to_value(current.policy)?;
            let after = serde_json::to_value(document.policy)?;
            let mut table = comfy_table::Table::new();
            table.set_header(["Setting", "Before", "After"]);
            let mut changed = false;
            for (group, fields) in after.as_object().context("Invalid groups")? {
                for (name, value) in fields.as_object().context("Invalid fields")? {
                    if before[group][name] != *value {
                        changed = true;
                        table.add_row([
                            format!("{group}.{name}"),
                            before[group][name].to_string(),
                            value.to_string(),
                        ]);
                    }
                }
            }
            if !changed {
                table.add_row(["No changes", "", ""]);
            }
            println!(
                "{table}\nReview digest: {digest}\nNothing stored. Runtime changes require collector restart; UI changes require reopening."
            );
        }
        crate::cli::SettingsCommand::Import { file, review, by } => {
            let (document, digest) = read_document(file)?;
            let reviewed: kyubi_core::Hash32 = review.parse()?;
            anyhow::ensure!(
                digest == reviewed,
                "Settings file changed since review; review its exact contents again"
            );
            let next = replace(config, document.expected()?, document.policy, by.as_deref())?;
            println!(
                "Stored desired settings revision: {}\nRuntime changes require collector restart; UI changes require reopening. The imported file is not a live configuration authority.",
                next.revision
            );
        }
        crate::cli::SettingsCommand::Show => {
            let mut table = comfy_table::Table::new();
            table.set_header(["Setting", "Value"]);
            let value = serde_json::to_value(current.policy)?;
            for (group, fields) in value.as_object().context("invalid configuration groups")? {
                for (name, value) in fields.as_object().context("invalid configuration fields")? {
                    table.add_row([format!("{group}.{name}"), value.to_string()]);
                }
            }
            println!(
                "Desired settings revision: {}\n{table}\nRuntime changes require collector restart; terminal changes require reopening Kyubi.",
                current.revision
            );
        }
        crate::cli::SettingsCommand::Set {
            name,
            value,
            expect,
            by,
        } => {
            let expected: kyubi_core::Hash32 = expect.parse()?;
            let next = update(config, expected, name, *value, by.as_deref())?;
            println!(
                "Stored desired settings revision: {}\nRuntime changes require collector restart; terminal changes require reopening Kyubi. Runtime activation is recorded separately in the WAL.",
                next.revision
            );
        }
        crate::cli::SettingsCommand::History { limit } => {
            let store = kyubi_config::Database::read(&path(config))?;
            let mut table = comfy_table::Table::new();
            table.set_header(["Revision", "Parent", "Actor", "Time ms"]);
            for item in store.history(current.revision, *limit)? {
                table.add_row([
                    item.revision.to_string(),
                    item.parent.map_or_else(|| "—".into(), |v| v.to_string()),
                    item.by.to_string(),
                    item.at.get().to_string(),
                ]);
            }
            println!("{table}");
        }
    }
    Ok(())
}

/// Takes the workspace mutation lock before replacing policy; database CAS also applies.
pub(crate) fn update(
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

fn replace(
    config: &Path,
    expected: kyubi_core::Hash32,
    policy: ConfigurationPolicy,
    by: Option<&str>,
) -> anyhow::Result<ConfigurationSnapshot> {
    policy.validate()?;
    let channels = crate::channels::Channels::load(config)?;
    let _lock = crate::mapping_export::lock_destination(&crate::state::store(config))?;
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
pub(crate) fn view(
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

fn read_document(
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

#[cfg(test)]
#[path = "../tests/support/settings.rs"]
mod tests;

/// Capture read-only presentation settings; an absent legacy store uses owned defaults.
/// An existing invalid store always fails, never falls back.
pub(crate) fn presentation(
    config: &Path,
) -> anyhow::Result<kyubi_adapter_contract::configuration::PresentationPolicy> {
    Ok(existing(config)?.map_or_else(Default::default, |v| v.policy.presentation))
}

/// A read-only snapshot boundary, retaining explicit legacy absent-store behavior.
pub fn effective(config: &Path) -> anyhow::Result<ConfigurationPolicy> {
    Ok(existing(config)?.map_or_else(bootstrap, |s| s.policy))
}
