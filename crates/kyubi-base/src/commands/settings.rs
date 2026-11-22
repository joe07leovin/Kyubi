//! The `settings` command handlers (refactor R1: commands apart from the engine library).
use anyhow::Context as _;
use kyubi_collector::settings::*;
use std::path::Path;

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

#[cfg(test)]
#[path = "settings_tests.rs"]
mod tests;
