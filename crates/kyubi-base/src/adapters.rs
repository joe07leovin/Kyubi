//! CLI presentation over the existing package trust/installation application.
use anyhow::{Context as _, Result};
use kyubi_adapter_contract::adapter::{EntryPoint, InstalledAdapter};
use std::path::Path;

pub(crate) fn command(config: &Path, args: &crate::cli::AdaptersCommand) -> Result<()> {
    // State's legacy fallback is for diagnostic readers, never package selection.
    kyubi_collector::channels::Channels::load(config)?;
    if let crate::cli::AdaptersCommand::Bundled { set, json } = args {
        return bundled(config, set.as_deref(), *json);
    }
    let policy = kyubi_collector::settings::effective(config)?;
    let repository = kyubi_config::packages::DirectoryPackages::in_state(
        &kyubi_collector::state::dir(config),
        policy.packages,
    )
    .map_err(anyhow::Error::msg)?;
    let mut manager = kyubi_integration::PackageManager::new(Box::new(repository));
    use crate::cli::AdaptersCommand;
    match args {
        AdaptersCommand::List { json } => {
            let packages = manager.installed().map_err(anyhow::Error::msg)?;
            if *json {
                println!("{}", serde_json::to_string(&packages)?);
            } else if packages.is_empty() {
                println!("No installed packages. Use kyubi adapters review <directory>.");
                println!("Setup metadata becomes available after explicit package installation.");
            } else {
                for package in &packages {
                    describe(package);
                }
                println!("Installed code only; connection activation and collection are separate.");
            }
        }
        AdaptersCommand::Review { directory, json } => {
            let source = directory.to_str().context("Package path must be UTF-8")?;
            let review = manager.review(source).map_err(anyhow::Error::msg)?;
            if *json {
                println!("{}", serde_json::to_string(&review)?);
            } else {
                describe(&review.package);
                println!("Registry revision: {}", review.expected);
                println!("Review digest: {}", review.review);
                println!(
                    "Local executable code; publisher claim is not independently authenticated."
                );
                println!(
                    "To install, repeat the directory with adapters install --confirm <review-digest> --trust-code."
                );
                println!("Nothing installed, executed, connected or activated.");
            }
        }
        // Answered above, before the package manager is made.
        AdaptersCommand::Bundled { .. } => {}
        AdaptersCommand::Install {
            directory,
            confirm,
            trust_code,
            json,
        } => {
            let source = directory.to_str().context("Package path must be UTF-8")?;
            // Recreate the review using today's bytes/base. The application compares
            // the operator's prior digest; storage independently rechecks at commit.
            manager.review(source).map_err(anyhow::Error::msg)?;
            let receipt = manager
                .install(confirm, *trust_code)
                .map_err(anyhow::Error::msg)?;
            if *json {
                println!("{}", serde_json::to_string(&receipt)?);
            } else {
                describe(&receipt);
                println!(
                    "Installed. No code executed; runtime requirements are not yet validated."
                );
                println!("No connection, collection or write authorization was granted.");
            }
        }
    }
    Ok(())
}

/// The bundled packages: listed, or made exactly `set` (installed or unregistered, each with
/// its own line: `installed`, `removed`, `kept` or `failed`, and why).
fn bundled(config: &Path, set: Option<&str>, json: bool) -> Result<()> {
    use kyubi_adapter_contract::adapter::PackageRepository as _;
    use kyubi_config::packages::Entitlement as _;
    let catalog = std::env::current_exe()?
        .parent()
        .context("Cannot locate the program folder")?
        .join(kyubi_config::packages::DISTRIBUTION_CATALOG);
    if !catalog.try_exists()? {
        anyhow::bail!(
            "No adapters came with this program ({} is missing)",
            catalog.display()
        );
    }
    // The site's package limits when this account can read the settings; otherwise (the
    // installer's Modify as an administrator, the settings owned by the service) the shipped
    // limits. Packages are files and their registry: no settings, keys or log are needed.
    let mut repository = packages(config, |why| {
        eprintln!("Package limits as shipped: the site settings cannot be read here ({why})");
    })
    .map_err(anyhow::Error::msg)?;
    let offered: std::collections::BTreeSet<String> = repository
        .bundled(&catalog)
        .map_err(anyhow::Error::msg)?
        .into_iter()
        .map(|b| b.package.manifest.id)
        .collect();
    let installed: std::collections::BTreeSet<String> = repository
        .installed()
        .map_err(|e| anyhow::anyhow!("{e}"))?
        .into_iter()
        .map(|p| p.manifest.id)
        .collect();
    let Some(set) = set else {
        if json {
            let rows: Vec<_> = offered
                .iter()
                .map(|id| serde_json::json!({"id": id, "installed": installed.contains(id)}))
                .collect();
            println!("{}", serde_json::to_string(&rows)?);
        } else {
            for id in &offered {
                let state = if installed.contains(id) {
                    "installed"
                } else {
                    "available"
                };
                println!("{id} {state}");
            }
        }
        return Ok(());
    };
    let wanted: std::collections::BTreeSet<String> = set
        .split(',')
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
        .collect();
    // A name that is no package of this program is reported, with the ids that are; the
    // others are still installed (one wrong name never refuses the rest).
    let unknown: Vec<_> = wanted.difference(&offered).cloned().collect();
    let mut failed = unknown.len();
    if !unknown.is_empty() {
        println!(
            "failed {}: not adapters that came with this program; these are: {}",
            unknown.join(", "),
            offered.iter().cloned().collect::<Vec<_>>().join(", ")
        );
    }
    let wanted: std::collections::BTreeSet<String> =
        wanted.intersection(&offered).cloned().collect();
    let entitlement = kyubi_config::packages::AllFree;
    let mut to_install = Vec::new();
    for id in wanted.difference(&installed) {
        match entitlement.allows(id) {
            Ok(()) => to_install.push(id.clone()),
            Err(why) => {
                failed += 1;
                println!("failed {id}: {why}");
            }
        }
    }
    repository
        .install_bundled_each(&catalog, &to_install, &mut |id, result| match result {
            Ok(_) => println!("installed {id}"),
            Err(why) => {
                failed += 1;
                println!("failed {id}: {why}");
            }
        })
        .map_err(anyhow::Error::msg)?;
    // Installed already, with other bytes than this program brings (the program was replaced):
    // the bundled bytes are installed, the same version's old ones leave the registry, and the
    // connections pinned to the old ones run the new ones (no collection change: an install
    // cannot open a site's encrypted logs).
    let kept: Vec<String> = wanted.intersection(&installed).cloned().collect();
    repository
        .replace_bundled_each(&catalog, &kept, &mut |id, result| match result {
            Ok((old, new)) => {
                let was: Vec<_> = old
                    .iter()
                    .map(|p| format!("{} {}", p.manifest.version, short(&p.digest)))
                    .collect();
                println!(
                    "replaced {id}: {} with the bundled {} {}; connections pinned to it run the bundled bytes",
                    was.join(", "),
                    new.manifest.version,
                    short(&new.digest)
                );
            }
            Err(why) => {
                failed += 1;
                println!("failed {id}: the bundled bytes differ from the installed ones and cannot replace them: {why}");
            }
        })
        .map_err(anyhow::Error::msg)?;
    // A package a connection or the settings name stays: removing it would stop that source.
    let used = in_use(config);
    for id in offered
        .intersection(&installed)
        .filter(|id| !wanted.contains(*id))
    {
        match &used {
            Some(names) if !names.contains(id) => match repository.unregister(id) {
                Ok(()) => println!("removed {id}"),
                Err(why) => {
                    failed += 1;
                    println!("failed {id}: {why}");
                }
            },
            Some(_) => println!("kept {id}: a connection or the settings use it"),
            None => println!("kept {id}: the settings could not be read to check it is unused"),
        }
    }
    if failed > 0 {
        anyhow::bail!("{failed} adapter(s) could not be changed; see the lines above");
    }
    Ok(())
}

/// The warnings for the bundled adapters installed here with other bytes than this program
/// brings (the program was replaced, the adapters were not): one line each, saying what to run.
/// None when every installed bundled adapter is this program's, or nothing came with it.
pub fn stale_bundled_warnings(config: &Path) -> Vec<String> {
    let Some(catalog) = std::env::current_exe().ok().and_then(|exe| {
        Some(
            exe.parent()?
                .join(kyubi_config::packages::DISTRIBUTION_CATALOG),
        )
    }) else {
        return Vec::new();
    };
    if !catalog.is_file() {
        return Vec::new();
    }
    let stale = packages(config, |_| {}).and_then(|repository| repository.stale_bundled(&catalog));
    match stale {
        Ok(stale) => stale
            .iter()
            .map(|(installed, bundled)| {
                let was: Vec<_> = installed
                    .iter()
                    .map(|p| format!("{} {}", p.manifest.version, short(&p.digest)))
                    .collect();
                format!(
                    "installed {id} ({}) differs from the bundled {id} ({} {}); run `kyubi adapters bundled --set` with the adapters to keep, {id} among them",
                    was.join(", "),
                    bundled.manifest.version,
                    short(&bundled.digest),
                    id = bundled.manifest.id,
                )
            })
            .collect(),
        Err(why) => vec![format!(
            "the installed adapters could not be compared with the bundled ones: {why}"
        )],
    }
}

/// The site's installed packages, with the site's package limits when this account can read the
/// settings; otherwise (the installer's Modify as an administrator, the settings owned by the
/// service) the shipped limits, `unread` told why. Packages are files and their registry: no
/// settings, keys or log are needed.
fn packages(
    config: &Path,
    unread: impl FnOnce(&anyhow::Error),
) -> Result<kyubi_config::packages::DirectoryPackages, String> {
    use kyubi_collector::{settings, state};
    let limits = match settings::effective(config) {
        Ok(policy) => policy.packages,
        Err(why) => {
            unread(&why);
            settings::bootstrap().packages
        }
    };
    kyubi_config::packages::DirectoryPackages::in_state(&state::dir(config), limits)
}

/// The first 12 characters of a digest, as these lines show it.
fn short(digest: &str) -> &str {
    digest.get(..12).unwrap_or(digest)
}

/// The package ids the connections use or the settings file names; `None` when they cannot be
/// read (then nothing is removed).
fn in_use(config: &Path) -> Option<std::collections::BTreeSet<String>> {
    let text = std::fs::read_to_string(config).ok()?;
    let connections = crate::connections::exported(config).ok()?;
    let mut names: std::collections::BTreeSet<String> = connections
        .connections
        .iter()
        .map(|c| c.adapter.clone())
        .collect();
    names.extend(
        text.split(['"', '\'', ' ', ',', '[', ']', '='])
            .filter(|w| !w.is_empty())
            .map(str::to_owned),
    );
    Some(names)
}

fn describe(package: &InstalledAdapter) {
    let manifest = &package.manifest;
    println!("Adapter: {} / {}", manifest.id, manifest.version);
    println!("Publisher (unverified): {}", manifest.publisher);
    println!("Package digest: {}", package.digest);
    println!("Stored bytes: {}", package.bytes);
    println!("Contract: {} / {:?}", manifest.contract, manifest.resources);
    println!("Protocols: {}", manifest.protocols.join(", "));
    println!("Capabilities: {:?}", manifest.capabilities);
    for (key, path) in &package.manifest.data {
        println!("Runtime document: {key} -> {path} (inventory-pinned)");
    }
    match &manifest.entry {
        EntryPoint::Native { .. } => println!("Runtime: native executable"),
        EntryPoint::Runtime { runtime, .. } => println!("Required runtime profile: {runtime}"),
    }
}
