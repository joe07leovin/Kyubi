//! Composition for local desired policy revisions. No implicit DB-error fallback.
use anyhow::Context as _;
use kyubi_core::configuration::{
    ConfigurationPolicy, ConfigurationRepository, ConfigurationSnapshot,
};
use std::path::{Path, PathBuf};
pub(crate) const FILE: &str = "settings.db";
pub(crate) fn bootstrap() -> ConfigurationPolicy {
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
    crate::channels::Channels::load(config)?;
    Ok(
        kyubi_config::Database::open(&path(config), bootstrap(), crate::log_view::now())?
            .snapshot()?,
    )
}
pub(crate) fn existing(config: &Path) -> anyhow::Result<Option<ConfigurationSnapshot>> {
    let path = path(config);
    match std::fs::metadata(&path) {
        Ok(_) => Ok(Some(kyubi_config::Database::read(&path)?.snapshot()?)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}
pub(crate) fn command(config: &Path, args: &crate::cli::SettingsCommand) -> anyhow::Result<()> {
    let current = load(config)?;
    match args {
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
            let _lock = crate::mapping_export::lock_destination(&crate::state::store(config))?;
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

/// Caller holds the existing workspace mutation lock; database CAS is independent.
pub(crate) fn update(
    config: &Path,
    expected: kyubi_core::Hash32,
    name: &str,
    value: u64,
    by: Option<&str>,
) -> anyhow::Result<ConfigurationSnapshot> {
    let current = load(config)?;
    anyhow::ensure!(
        current.revision == expected,
        "Configuration changed; reload and review before saving"
    );
    let (group, field) = name
        .split_once('.')
        .context("Use a listed group.setting name")?;
    let mut body = serde_json::to_value(current.policy)?;
    let slot = body
        .get_mut(group)
        .and_then(|g| g.get_mut(field))
        .context("Unknown configuration setting; run kyubi settings show")?;
    *slot = serde_json::json!(value);
    let policy: ConfigurationPolicy = serde_json::from_value(body)
        .context("Setting must be a nonzero integer within its declared range")?;
    policy.validate()?;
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
) -> anyhow::Result<kyubi_core::configuration::SettingsView> {
    let body = serde_json::to_value(snapshot.policy)?;
    let mut fields = Vec::new();
    for (group, members) in body.as_object().context("Invalid settings groups")? {
        for (name, value) in members.as_object().context("Invalid settings fields")? {
            fields.push(kyubi_core::configuration::SettingField {
                name: format!("{group}.{name}"),
                value: value.as_u64().context("Invalid numeric setting")?,
            });
        }
    }
    Ok(kyubi_core::configuration::SettingsView {
        revision: snapshot.revision,
        fields,
    })
}
