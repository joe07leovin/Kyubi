//! The rules role: turn a sentence into a checked rule draft (Ask), offline or through a
//! configured drafting process. Built on the base's role port and mapping views, and the shared
//! rules language.

mod book;
mod rules_ask;
mod runtime;

use kyubi_base::role::{Behaviour, Commands, Context, Group, Role};

/// The rules role.
#[derive(Debug, Default)]
pub struct Rules;

impl Role for Rules {
    fn name(&self) -> &str {
        "rules"
    }
    fn commands(&self) -> Vec<Box<dyn Commands>> {
        vec![Box::new(Group::new(run).behaviour(|_| Behaviour {
            info_log: true,
            ..Behaviour::default()
        }))]
    }
    fn services(&self) -> Vec<std::sync::Arc<dyn kyubi_base::role::Service>> {
        vec![std::sync::Arc::new(runtime::Host)]
    }
    fn rule_book(&self) -> Option<std::sync::Arc<dyn kyubi_base::role::RuleBook>> {
        Some(std::sync::Arc::new(book::Kept))
    }
}

// The commands it adds (a plain comment: clap would make a doc comment the parent's help).
#[derive(Debug, clap::Subcommand)]
enum Command {
    /// Draft and check a rule proposal.
    #[command(subcommand)]
    Rules(RulesCommand),
}

/// Read-only rule authoring commands.
#[derive(Debug, clap::Subcommand)]
enum RulesCommand {
    /// Turn a sentence into a checked draft.
    Draft { sentence: String },
}

fn run(context: &Context, command: Command) -> anyhow::Result<()> {
    match command {
        Command::Rules(RulesCommand::Draft { sentence }) => {
            rules_ask::run(&context.config, &sentence, context.credentials.as_ref())
        }
    }
}
