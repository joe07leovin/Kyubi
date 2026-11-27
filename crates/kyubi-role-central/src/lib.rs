//! The central role: Nexo, the verified copy of many sites' evidence with its own front door;
//! `sites`, the same answer for this plant; and replicas, imported and published from. Built on
//! the base's role port and log, and the shared Nexo, front door and engine API libraries.

pub mod cross_site;
pub mod cross_site_outbox;
mod cross_site_replay;
mod nexo;
mod replica;

use std::path::{Path, PathBuf};

use kyubi_base::role::{Behaviour, Commands, Context, Group, Role};

/// The central role.
#[derive(Debug, Default)]
pub struct Central;

impl Role for Central {
    fn name(&self) -> &str {
        "central"
    }
    fn commands(&self) -> Vec<Box<dyn Commands>> {
        vec![
            Box::new(Group::new(run).behaviour(|name| Behaviour {
                workspace: name == "sites",
                layout: !matches!(
                    name,
                    "nexo" | "cross-site-replay" | "cross-site-evaluate" | "cross-site-pickup"
                ),
                ..Behaviour::default()
            })),
            Box::new(Group::new(run_published).under(&[kyubi_collector::run_kokonoe::COMMAND])),
        ]
    }
}

// The top-level commands it adds (a plain comment: clap would make a doc comment the parent's help).
#[derive(Debug, clap::Subcommand)]
enum Command {
    /// Run the central verified-copy role described by these settings (no sources).
    Nexo {
        /// Central-role settings file, including TLS, identities and budgets.
        #[arg(long)]
        settings: PathBuf,
    },
    /// Rehearse a bound cross-site rule over two acknowledged Hashi copies.
    CrossSiteReplay {
        /// TOML rule and its two site-qualified channel bindings.
        #[arg(long)]
        rule: PathBuf,
        /// Central storage directory containing the verified copies.
        #[arg(long)]
        directory: PathBuf,
        /// Inclusive start and exclusive end in Unix milliseconds.
        #[arg(long)]
        from_ms: i64,
        #[arg(long)]
        to_ms: i64,
    },
    /// Evaluate a signed rule pinned in central deployment settings and seal due requests.
    CrossSiteEvaluate {
        /// Administrator-owned activation file with the approved definition digest.
        #[arg(long)]
        activation: PathBuf,
        /// Evaluate through this exclusive event-time boundary.
        #[arg(long)]
        to_ms: i64,
    },
    /// Collect a sealed central ticket at its supplying site.
    CrossSitePickup {
        /// Site-owned replica, destination and accepted write policy.
        #[arg(long)]
        settings: PathBuf,
        /// Central sequence and seal printed by cross-site-evaluate.
        #[arg(long)]
        sequence: u64,
        #[arg(long)]
        hash: kyubi_core::Hash32,
        /// Current site event-time frontier in Unix milliseconds.
        #[arg(long)]
        event_ms: i64,
    },
    /// Observe this plant using the same sites answer as the central front door.
    Sites,
    /// Import acknowledged sealed evidence into a local replica.
    #[command(subcommand)]
    Replica(ReplicaCommand),
}

#[derive(Debug, clap::Subcommand)]
enum ReplicaCommand {
    /// Verify and import through the source ACKED head. Re-sends are idempotent.
    Import {
        #[arg(long)]
        from: PathBuf,
        #[arg(long)]
        to: PathBuf,
    },
}

// What it adds under `kokonoe` (a plain comment, as above).
#[derive(Debug, clap::Subcommand)]
enum Published {
    /// Run configured publishing faces from a verified, acknowledged local replica.
    Run {
        #[arg(long)]
        replica: PathBuf,
    },
}

fn read_site_input(config: &Path, path: &Path) -> anyhow::Result<Vec<u8>> {
    let limit = replica::policy(config)?.runtime.runtime_input_max_bytes;
    Ok(kyubi_fs::read_bounded(path, limit)?)
}

fn run(context: &Context, command: Command) -> anyhow::Result<()> {
    match command {
        Command::Nexo { settings } => {
            nexo::run(&settings, context.credentials.clone(), &context.owners).map_err(Into::into)
        }
        Command::CrossSiteReplay {
            rule,
            directory,
            from_ms,
            to_ms,
        } => cross_site_replay::run(context, &rule, &directory, from_ms, to_ms),
        Command::CrossSiteEvaluate { activation, to_ms } => {
            cross_site_replay::run_live(context, &activation, to_ms)
        }
        Command::CrossSitePickup {
            settings,
            sequence,
            hash,
            event_ms,
        } => cross_site_outbox::pickup(
            context,
            &settings,
            kyubi_core::ChainHead::new(kyubi_core::SeqId::new(sequence)?, hash),
            event_ms,
        ),
        Command::Sites => nexo::plant_sites(&context.config, &context.owners).map_err(Into::into),
        Command::Replica(ReplicaCommand::Import { from, to }) => {
            replica::import_command(&context.config, &from, &to, &context.owners)
        }
    }
}

fn run_published(context: &Context, command: Published) -> anyhow::Result<()> {
    match command {
        Published::Run { replica } => replica::run_command(
            &context.config,
            &replica,
            context.credentials.clone(),
            &context.owners,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn central_inputs_honor_the_installed_site_limit() -> anyhow::Result<()> {
        let (site, config, _) = kyubi_collector::workspace::catalog::fixture();
        let path = site.path().join("central-input.toml");
        let input = b"key = 123";
        std::fs::write(&path, input)?;
        let current = kyubi_collector::settings::load(&config)?;
        kyubi_collector::settings::update(
            &config,
            current.revision,
            "runtime.runtime_input_max_bytes",
            input.len() as u64,
            Some("test-reviewer"),
        )?;
        assert_eq!(read_site_input(&config, &path)?, input);
        std::fs::write(&path, b"key = 1234")?;
        assert!(
            read_site_input(&config, &path)
                .unwrap_err()
                .to_string()
                .contains("10 bytes > 9 bytes")
        );
        Ok(())
    }
}
