//! The central role: Nexo, the verified copy of many sites' evidence with its own front door;
//! `sites`, the same answer for this plant; and replicas, imported and published from. Built on
//! the base's role port and log, and the shared Nexo, front door and engine API libraries.

pub mod cross_site;
mod cross_site_replay;
mod nexo;
mod replica;

use std::path::PathBuf;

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
                layout: !matches!(name, "nexo" | "cross-site-replay"),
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
