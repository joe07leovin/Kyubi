//! The deploy role: `kyubi deploy plan` writes a site's deploy bundle (compose, Helm values,
//! Ansible, Terraform, firewall rules, certificate requests, the starter stack) from template
//! packs, and `kyubi deploy run` starts it with Compose on this box only. Packs and starters are
//! folders of data (deploy/ beside the program); "kyubi-standard" is shipped and a customer pack
//! replaces it with `--pack`. Secrets appear only as references. Same plan in, same files out.

mod bundle;
mod limits;
mod pack;
mod plan;

use std::path::PathBuf;

use kyubi_role_interface::{Behaviour, Commands, Context, Group, Role};

pub use bundle::{Request, plan_bundle, run_here};
pub use plan::{Endpoint, MachineKind, Plan};

/// The deploy role.
pub struct Deploy(pub std::sync::Arc<dyn kyubi_role_interface::ConnectionExport>);

impl Role for Deploy {
    fn name(&self) -> &str {
        "deploy"
    }
    fn commands(&self) -> Vec<Box<dyn Commands>> {
        let host = self.0.clone();
        vec![Box::new(
            Group::new(move |ctx, args| run(host.as_ref(), ctx, args)).behaviour(|_| Behaviour {
                workspace: false,
                ..Behaviour::default()
            }),
        )]
    }
}

// The commands it adds (a plain comment: clap would make a doc comment the parent's help).
#[derive(Debug, clap::Subcommand)]
enum Command {
    /// Write the site's deploy bundle: compose, Helm values, Ansible, Terraform, firewall rules,
    /// certificate requests, and the chosen starter stack. Secrets appear only as references.
    #[command(subcommand)]
    Deploy(DeployCommand),
}

#[derive(Debug, clap::Subcommand)]
enum DeployCommand {
    /// Render the bundle into a new folder.
    Plan {
        /// The bundle folder to write (it must not exist yet).
        #[arg(long)]
        out: PathBuf,
        /// A saved plan (plan.json from an earlier bundle) instead of this Kyubi's configuration.
        #[arg(long)]
        model: Option<PathBuf>,
        /// A template pack folder; the shipped kyubi-standard when not given.
        #[arg(long)]
        pack: Option<PathBuf>,
        /// A starter to add (a folder name under deploy/starters, or a folder): repeat for more.
        #[arg(long)]
        starter: Vec<String>,
        /// The folder holding packs/ and starters/; deploy/ beside the program when not given.
        #[arg(long)]
        packs: Option<PathBuf>,
    },
    /// Start a bundle's Compose file on this box (docker compose, else podman compose). Only
    /// Compose on one box is run; every other file is for the site's own tools.
    Run {
        /// The bundle folder `deploy plan` wrote.
        #[arg(long)]
        bundle: PathBuf,
    },
}

fn run(
    host: &dyn kyubi_role_interface::ConnectionExport,
    context: &Context,
    command: Command,
) -> anyhow::Result<()> {
    match command {
        Command::Deploy(DeployCommand::Plan {
            out,
            model,
            pack,
            starter,
            packs,
        }) => {
            let plan = match model {
                Some(path) => Plan::read(&path)?,
                None => bundle::plan_from_config(host, &context.config)?,
            };
            let request = Request {
                plan,
                packs: kyubi_collector::deploy_folder::packs_folder(packs)?,
                pack,
                starters: starter,
            };
            let written = plan_bundle(&request, &out)?;
            println!(
                "Deploy bundle written to {} ({} files). Secrets appear only as references.",
                out.display(),
                written
            );
            Ok(())
        }
        Command::Deploy(DeployCommand::Run { bundle }) => run_here(&bundle),
    }
}
