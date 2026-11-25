//! The central role: Nexo, the verified copy of many sites' evidence with its own front door;
//! `sites`, the same answer for this plant; and replicas, imported and published from. Built on
//! the base's role port and log, and the shared Nexo, front door and engine API libraries.

mod nexo;
mod replica;

use std::path::PathBuf;

use kyubi_role_interface::{Behaviour, Commands, Context, Group, Role};

/// The central role.
pub struct Central(pub std::sync::Arc<dyn kyubi_role_interface::Launch>);

impl Role for Central {
    fn name(&self) -> &str {
        "central"
    }
    fn commands(&self) -> Vec<Box<dyn Commands>> {
        let host = self.0.clone();
        let publisher = self.0.clone();
        vec![
            Box::new(
                Group::new(move |ctx, args| run(host.as_ref(), ctx, args)).behaviour(|name| {
                    Behaviour {
                        workspace: name == "sites",
                        layout: name != "nexo",
                        ..Behaviour::default()
                    }
                }),
            ),
            Box::new(
                Group::new(move |ctx, args| run_published(publisher.as_ref(), ctx, args))
                    .under(&[kyubi_collector::run_kokonoe::COMMAND]),
            ),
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

fn run(
    host: &dyn kyubi_role_interface::Launch,
    context: &Context,
    command: Command,
) -> anyhow::Result<()> {
    match command {
        Command::Nexo { settings } => nexo::run(
            host,
            &settings,
            context.credentials.clone(),
            &context.owners,
        )
        .map_err(Into::into),
        Command::Sites => nexo::plant_sites(&context.config, &context.owners).map_err(Into::into),
        Command::Replica(ReplicaCommand::Import { from, to }) => {
            replica::import_command(host, &context.config, &from, &to, &context.owners)
        }
    }
}

fn run_published(
    host: &dyn kyubi_role_interface::Launch,
    context: &Context,
    command: Published,
) -> anyhow::Result<()> {
    match command {
        Published::Run { replica } => replica::run_command(
            host,
            &context.config,
            &replica,
            context.credentials.clone(),
            &context.owners,
        ),
    }
}
