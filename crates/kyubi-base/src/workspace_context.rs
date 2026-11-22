//! Explicit user selection of a workspace, shared by all existing commands.
use crate::cli::{Cli, Command, WorkspaceCommand};
use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    version: u8,
    config: PathBuf,
    state: PathBuf,
}
fn configuration_root(
    env: impl Fn(&str) -> Option<std::ffi::OsString>,
    windows: bool,
) -> Option<PathBuf> {
    env("XDG_CONFIG_HOME").map(PathBuf::from).or_else(|| {
        if windows {
            env("APPDATA").map(PathBuf::from).or_else(|| {
                env("USERPROFILE").map(|p| PathBuf::from(p).join("AppData").join("Roaming"))
            })
        } else {
            env("HOME").map(|p| PathBuf::from(p).join(".config"))
        }
    })
}
fn location() -> anyhow::Result<PathBuf> {
    let root = configuration_root(|name| std::env::var_os(name), cfg!(windows))
        .context("cannot find user configuration directory")?;
    if !root.is_absolute() {
        bail!("user configuration directory must be absolute");
    }
    Ok(root.join("kyubi/active-workspace.json"))
}
fn read(path: &Path) -> anyhow::Result<Option<Selection>> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let selection: Selection = serde_json::from_slice(&bytes)
        .context("selected workspace is unreadable; use workspace use DIR or workspace forget")?;
    if selection.version != 1 || !selection.config.is_absolute() || !selection.state.is_absolute() {
        bail!("invalid selected workspace; use workspace use DIR or workspace forget");
    }
    Ok(Some(selection))
}
fn validate_paths(value: &toml::Value) -> anyhow::Result<()> {
    match value {
        toml::Value::Table(table) => {
            for (name, value) in table {
                if (name.ends_with("_file")
                    || name.ends_with("_dir")
                    || matches!(name.as_str(), "cert" | "key"))
                    && name != "state_dir"
                    && let Some(path) = value.as_str()
                    && !Path::new(path).is_absolute()
                {
                    bail!(
                        "selected workspaces require an absolute path for {name}; use explicit --config until the configuration is portable"
                    );
                }
                validate_paths(value)?;
            }
        }
        toml::Value::Array(values) => {
            for value in values {
                validate_paths(value)?;
            }
        }
        _ => {}
    }
    Ok(())
}
fn validate_config(config: &Path) -> anyhow::Result<()> {
    let channels = kyubi_collector::channels::Channels::load(config)?;
    if !channels.log_dir().is_absolute() {
        bail!("selected workspace requires an absolute [edge] log_dir");
    }
    validate_paths(&toml::from_str::<toml::Value>(&std::fs::read_to_string(
        config,
    )?)?)
}
fn select(path: &Path, dir: &Path, state: Option<&Path>) -> anyhow::Result<Selection> {
    let config = std::fs::canonicalize(dir.join("channels.toml"))
        .context("workspace directory must contain channels.toml")?;
    validate_config(&config)?;
    let channels = kyubi_collector::channels::Channels::load(&config)?;
    let state = match state {
        Some(p) => std::path::absolute(p)?,
        None => channels.state_dir(),
    };
    // A remembered workspace must behave identically from every shell directory.
    // Existing explicit --config commands retain their original path semantics.
    if !state.is_absolute() || !channels.log_dir().is_absolute() {
        bail!(
            "workspace selection requires absolute [edge] state_dir and log_dir (or an absolute --state); update the configuration first"
        );
    }
    install_bundled(&state, &std::env::current_exe()?)?;
    let selection = Selection {
        version: 1,
        config,
        state,
    };
    let parent = path.parent().context("invalid workspace registry path")?;
    std::fs::create_dir_all(parent)?;
    let _lock = kyubi_collector::files::lock_destination(path)?;
    kyubi_collector::files::write_atomically(path, &serde_json::to_vec_pretty(&selection)?)?;
    Ok(selection)
}
fn show(selection: &Selection) {
    println!(
        "Workspace: {}\nConfig: {}\nState: {}",
        selection
            .config
            .parent()
            .unwrap_or(Path::new("/"))
            .display(),
        selection.config.display(),
        selection.state.display()
    );
}
/// Handle explicit selection commands without loading a possibly broken old selection.
pub(crate) fn handle(cli: &Cli) -> anyhow::Result<bool> {
    let Some(Command::Workspace(command)) = &cli.command else {
        return Ok(false);
    };
    match command {
        WorkspaceCommand::Use { dir } => show(&select(&location()?, dir, cli.state.as_deref())?),
        WorkspaceCommand::Current => match read(&location()?)? {
            Some(s) => show(&s),
            None => println!("No workspace selected. Use kyubi workspace use DIR."),
        },
        WorkspaceCommand::Forget => {
            let path = location()?;
            if path.exists() {
                let _lock = kyubi_collector::files::lock_destination(&path)?;
                match std::fs::remove_file(&path) {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => return Err(e.into()),
                }
            }
            println!("Workspace selection cleared. Project files unchanged.");
        }
        _ => return Ok(false),
    }
    Ok(true)
}
/// Resolve the selection only when --config was not explicitly supplied.
pub(crate) fn resolve(cli: &mut Cli) -> anyhow::Result<()> {
    if let Some(selection) = read(&location()?)? {
        if !selection.config.is_file() {
            bail!(
                "selected workspace is unavailable: {}; use workspace use DIR or workspace forget",
                selection.config.display()
            );
        }
        validate_config(&selection.config)?;
        cli.config = selection.config;
        if cli.state.is_none() {
            cli.state = Some(selection.state);
        }
        eprintln!(
            "Workspace: {}",
            cli.config.parent().unwrap_or(Path::new("/")).display()
        );
    }
    Ok(())
}

/// Create a workspace using an operator-prepared WAL directory.
pub(crate) fn bootstrap(ports: &crate::role::RolePorts, cli: &mut Cli) -> anyhow::Result<bool> {
    use std::io::IsTerminal as _;

    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        bail!("no workspace selected; run kyubi open in a terminal or use kyubi workspace use DIR");
    }
    let registry = location()?;
    let terminal = ports.terminal()?;
    let mut chosen = None;
    terminal.setup_workspace(&mut |fields| {
        chosen = Some(
            create_workspace(
                &registry,
                Path::new(&fields[0]),
                Path::new(&fields[1]),
                &fields[2],
            )
            .map_err(|error| format!("{error:#}"))?,
        );
        Ok(())
    })?;
    let Some(selection) = chosen else {
        return Ok(false);
    };
    cli.config = selection.config;
    cli.state = Some(selection.state);
    Ok(true)
}

fn create_workspace(
    registry: &Path,
    workspace: &Path,
    wal: &Path,
    collector: &str,
) -> anyhow::Result<Selection> {
    let collector = kyubi_core::EdgeId::new(collector)
        .map_err(|error| anyhow::anyhow!("Invalid collector ID: {error}"))?;
    if !workspace.is_absolute() || !wal.is_absolute() {
        bail!("Enter absolute paths for the workspace and WAL directories");
    }
    let wal = wal
        .canonicalize()
        .context("WAL directory must already exist on the intended volume")?;
    check_wal_filesystem(&wal)?;
    if std::fs::read_dir(&wal)?.next().transpose()?.is_some() {
        bail!("Choose an empty WAL directory for a new collector");
    }
    let state = workspace.join("state");
    let edge = std::collections::BTreeMap::from([
        ("id", collector.to_string()),
        (
            "log_dir",
            wal.to_str()
                .context("WAL path must be valid UTF-8")?
                .to_owned(),
        ),
        (
            "state_dir",
            state
                .to_str()
                .context("Workspace path must be valid UTF-8")?
                .to_owned(),
        ),
    ]);
    let text = toml::to_string(&std::collections::BTreeMap::from([("edge", edge)]))?;
    kyubi_collector::channels::Channels::parse(&text)?;
    std::fs::create_dir_all(workspace)?;
    let config = workspace.join("channels.toml");
    let _lock = kyubi_collector::files::lock_destination(&config)?;
    if config.try_exists()? {
        bail!("Workspace already has channels.toml; use kyubi workspace use DIR");
    }
    if state.try_exists()? {
        bail!("Workspace already has a state directory; choose a fresh workspace path");
    }
    kyubi_collector::files::write_atomically(&config, text.as_bytes())?;
    select(registry, workspace, None)
}

/// Only packages shipped beside this executable are default-trusted. Missing
/// catalogue means a bare developer binary; malformed supplied data is an error.
pub(crate) fn install_bundled(state: &Path, executable: &Path) -> anyhow::Result<()> {
    let catalog = executable
        .parent()
        .context("Cannot locate installed distribution")?
        .join(kyubi_config::packages::DISTRIBUTION_CATALOG);
    if !catalog.try_exists()? {
        return Ok(());
    }
    let policy = kyubi_collector::settings::existing_at(state)?
        .map_or_else(kyubi_collector::settings::bootstrap, |snapshot| {
            snapshot.policy
        });
    let mut repository =
        kyubi_config::packages::DirectoryPackages::in_state(state, policy.packages)
            .map_err(anyhow::Error::msg)?;
    repository
        .install_bundled(&catalog)
        .map_err(anyhow::Error::msg)?;
    Ok(())
}

/// Refuse a log folder on a filesystem that cannot keep a sealed log safe; says which it is.
pub fn check_wal_filesystem(wal: &Path) -> anyhow::Result<String> {
    let metadata = std::fs::metadata(wal)
        .with_context(|| format!("Cannot access WAL directory {}", wal.display()))?;
    if !metadata.is_dir() {
        bail!("WAL path is not a directory: {}", wal.display());
    }
    let filesystem = kyubi_wal::fs_kind::probe(wal).context("Cannot identify WAL filesystem")?;
    if !kyubi_wal::fs_kind::is_trusted(&filesystem) {
        bail!("Unsupported WAL filesystem: {filesystem}");
    }
    Ok(filesystem)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bootstrap_requires_existing_empty_storage_and_preserves_existing_config() {
        let temp = tempfile::tempdir().unwrap();
        let workspace = temp.path().join("workspace");
        let wal = temp.path().join("wal");
        let registry = temp.path().join("active-workspace.json");
        assert!(create_workspace(&registry, &workspace, &wal, "test-edge").is_err());
        assert!(!workspace.exists());
        assert!(!registry.exists());

        std::fs::create_dir(&wal).unwrap();
        let selection = create_workspace(&registry, &workspace, &wal, "test-edge").unwrap();
        let original = std::fs::read(&selection.config).unwrap();
        assert_eq!(
            kyubi_collector::channels::Channels::load(&selection.config)
                .unwrap()
                .log_dir(),
            wal.canonicalize().unwrap()
        );
        assert_eq!(read(&registry).unwrap().unwrap().config, selection.config);
        assert!(create_workspace(&registry, &workspace, &wal, "another-edge").is_err());
        assert_eq!(std::fs::read(&selection.config).unwrap(), original);

        std::fs::write(wal.join("existing"), b"evidence").unwrap();
        assert!(check_wal_filesystem(&wal.join("existing")).is_err());
        let other = temp.path().join("other");
        assert!(create_workspace(&registry, &other, &wal, "another-edge").is_err());
        assert!(!other.exists());
    }
    #[test]
    fn selection_is_absolute_atomic_and_does_not_modify_the_project() {
        let dir = tempfile::tempdir().unwrap();
        let workspace = dir.path().join("demo");
        std::fs::create_dir(&workspace).unwrap();
        let config = format!(
            "[edge]\nid = \"edge\"\nstate_dir = {:?}\nlog_dir = {:?}\n",
            workspace.join("state"),
            workspace.join("raw")
        );
        std::fs::write(workspace.join("channels.toml"), &config).unwrap();
        let registry = dir.path().join("settings/active.json");
        assert!(read(&registry).unwrap().is_none());
        let selected = select(&registry, &workspace, None).unwrap();
        assert!(selected.config.is_absolute());
        assert_eq!(
            read(&registry).unwrap().unwrap().state,
            workspace.join("state")
        );
        assert_eq!(
            std::fs::read_to_string(workspace.join("channels.toml")).unwrap(),
            config
        );
        assert!(!workspace.join("state").exists());
        assert!(
            validate_paths(
                &toml::from_str::<toml::Value>("[tls]\nca_file = \"relative.pem\"\n").unwrap()
            )
            .is_err()
        );
        assert!(
            validate_paths(
                &toml::from_str::<toml::Value>("[identity]\ncert = \"relative.der\"\n").unwrap()
            )
            .is_err()
        );
        std::fs::write(&registry, "bad json").unwrap();
        assert!(read(&registry).is_err());
    }
    #[test]
    fn relative_runtime_paths_are_refused_instead_of_reading_another_directory() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("channels.toml"),
            "[edge]\nid = \"edge\"\nstate_dir = \"data\"\nlog_dir = \"data/raw\"\n",
        )
        .unwrap();
        let error = select(&dir.path().join("active.json"), dir.path(), None).unwrap_err();
        assert!(error.to_string().contains("absolute"));
        assert!(!dir.path().join("active.json").exists());
    }
}

#[cfg(test)]
mod platform_configuration_tests {
    use super::configuration_root;
    use std::ffi::OsString;
    use std::path::PathBuf;

    #[test]
    fn windows_uses_appdata_without_a_unix_home() {
        let env = |name: &str| match name {
            "APPDATA" => Some(OsString::from("roaming")),
            "USERPROFILE" => Some(OsString::from("profile")),
            _ => None,
        };
        assert_eq!(
            configuration_root(env, true),
            Some(PathBuf::from("roaming"))
        );
        assert_eq!(
            configuration_root(
                |n| (n == "USERPROFILE").then(|| OsString::from("profile")),
                true
            ),
            Some(PathBuf::from("profile").join("AppData").join("Roaming"))
        );
    }
    #[test]
    fn xdg_override_and_unix_home_keep_existing_semantics() {
        let env = |name: &str| match name {
            "XDG_CONFIG_HOME" => Some(OsString::from("override")),
            _ => Some(OsString::from("other")),
        };
        for windows in [true, false] {
            assert_eq!(
                configuration_root(env, windows),
                Some(PathBuf::from("override"))
            );
        }
        assert_eq!(
            configuration_root(|n| (n == "HOME").then(|| OsString::from("home")), false),
            Some(PathBuf::from("home").join(".config"))
        );
        assert!(configuration_root(|_| None, true).is_none());
    }
}
