//! CLI presentation over the existing package trust/installation application.
use anyhow::{Context as _, Result};
use kyubi_adapter_contract::adapter::{EntryPoint, InstalledAdapter};
use std::path::Path;

pub(crate) fn command(config: &Path, args: &crate::cli::AdaptersCommand) -> Result<()> {
    // State's legacy fallback is for diagnostic readers, never package selection.
    kyubi_collector::channels::Channels::load(config)?;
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
