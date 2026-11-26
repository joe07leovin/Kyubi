//! The rules role: turn a sentence into a checked rule draft (Ask), offline or through a
//! configured drafting process. Built on the base's role port and mapping views, and the shared
//! rules language.

mod book;
mod rules_ask;
mod runtime;

use kyubi_role_interface::{Behaviour, Commands, Context, Group, Role};

/// The rules role.
pub struct Rules(pub std::sync::Arc<dyn kyubi_role_interface::CapturedMapping>);

impl Role for Rules {
    fn name(&self) -> &str {
        "rules"
    }
    fn rule_ask(&self) -> Option<std::sync::Arc<dyn kyubi_role_interface::RuleAsk>> {
        Some(std::sync::Arc::new(Asking(self.0.clone())))
    }
    fn commands(&self) -> Vec<Box<dyn Commands>> {
        let mapping = self.0.clone();
        vec![Box::new(
            Group::new(move |ctx, args| run(mapping.as_ref(), ctx, args)).behaviour(|_| {
                Behaviour {
                    info_log: true,
                    ..Behaviour::default()
                }
            }),
        )]
    }
    fn services(&self) -> Vec<std::sync::Arc<dyn kyubi_role_interface::Service>> {
        vec![std::sync::Arc::new(runtime::Host)]
    }
    fn rule_book(&self) -> Option<std::sync::Arc<dyn kyubi_role_interface::RuleBook>> {
        Some(std::sync::Arc::new(book::Kept))
    }
}

// The commands it adds (a plain comment: clap would make a doc comment the parent's help).
#[derive(Debug, clap::Subcommand)]
enum Command {
    /// Draft and check a rule proposal.
    #[command(subcommand)]
    Rules(RulesCommand),
    /// The warm standby: which box holds the site, and the hand-over.
    #[command(subcommand)]
    Standby(StandbyCommand),
}

/// The warm standby's commands (the copy is kept by `kyubi replica import`).
#[derive(Debug, clap::Subcommand)]
enum StandbyCommand {
    /// Which fencing number holds the site, from the copy of the primary's health log.
    Status {
        /// The copy of the primary's health log.
        #[arg(long, required_unless_present = "gateway", conflicts_with = "gateway")]
        copy: Option<std::path::PathBuf>,
        /// This box's fence file (the write gateway's `fence_file`).
        #[arg(long, required_unless_present = "gateway", conflicts_with = "gateway")]
        fence_file: Option<std::path::PathBuf>,
        /// This box's write gateway configuration, when the site has a witness (`[lease]`).
        #[arg(long)]
        gateway: Option<std::path::PathBuf>,
    },
    /// Hand the site to this box. With a witness (`--gateway`): this box's write gateway is
    /// asked to take the lease, which the witness gives once the old one ran out. Without:
    /// one fencing number above any seen, sealed, then in force.
    TakeOver {
        #[arg(long, required_unless_present = "gateway", conflicts_with = "gateway")]
        copy: Option<std::path::PathBuf>,
        #[arg(long, required_unless_present = "gateway", conflicts_with = "gateway")]
        fence_file: Option<std::path::PathBuf>,
        /// This box's write gateway configuration, when the site has a witness (`[lease]`).
        #[arg(long)]
        gateway: Option<std::path::PathBuf>,
        /// The person handing over.
        #[arg(long)]
        by: String,
    },
}

/// Read-only rule authoring commands.
#[derive(Debug, clap::Subcommand)]
enum RulesCommand {
    /// Verify the recorded rules evidence over the site's replay window.
    Replay {
        /// End of the window in Unix milliseconds (defaults to now).
        #[arg(long)]
        until_ms: Option<i64>,
    },
    /// Turn a sentence into a checked draft.
    Draft { sentence: String },
    /// Write the running rules as signed files into a Git working tree, for review.
    Export {
        /// The working tree (one per environment, or the environment's branch checked out).
        tree: std::path::PathBuf,
    },
    /// What promoting the rules of one environment's tree into the next changes, in plain words.
    /// The running rules against the environment's tree: in step, ahead, behind, or changed.
    Drift {
        /// The environment's tree.
        tree: std::path::PathBuf,
    },
    /// A rule version central offers this site (a signed file): sealed as a waiting version.
    Receive {
        /// The signed definition file.
        file: std::path::PathBuf,
    },
    PromoteCheck {
        /// The tree promoted from.
        from: std::path::PathBuf,
        /// The tree promoted to (its trust list decides which signatures are believed).
        to: std::path::PathBuf,
    },
}

fn run(
    mapping: &dyn kyubi_role_interface::CapturedMapping,
    context: &Context,
    command: Command,
) -> anyhow::Result<()> {
    match command {
        Command::Rules(RulesCommand::Replay { until_ms }) => {
            let until = until_ms.unwrap_or_else(|| kyubi_collector::log_view::now().get());
            let count = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(runtime::replay::verify(
                    &context.config,
                    &context.owners,
                    until,
                ))?;
            println!(
                "Verified {} recorded ticks and {} rule results",
                count.ticks, count.results
            );
            Ok(())
        }
        Command::Rules(RulesCommand::Draft { sentence }) => rules_ask::run(
            mapping,
            &context.config,
            &sentence,
            context.credentials.as_ref(),
        ),
        Command::Rules(RulesCommand::Export { tree }) => book::export(&context.config, &tree),
        Command::Rules(RulesCommand::Drift { tree }) => book::drift(&context.config, &tree),
        Command::Rules(RulesCommand::Receive { file }) => {
            let at_ms = i64::try_from(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis())
                    .unwrap_or(0),
            )
            .unwrap_or(i64::MAX);
            match book::receive(&context.config, &file, at_ms)? {
                book::Received::Waiting(id, version) => println!(
                    "{id} version {version} waits for a decision here; this site's binding is unchanged"
                ),
                book::Received::Already(id, version) => {
                    println!("{id}: the same offer is already here as version {version}");
                }
            }
            Ok(())
        }
        Command::Rules(RulesCommand::PromoteCheck { from, to }) => {
            book::promote_check(&context.config, &from, &to)
        }
        Command::Standby(StandbyCommand::Status {
            copy,
            fence_file,
            gateway,
        }) => match (gateway, copy, fence_file) {
            (Some(gateway), _, _) => {
                runtime::standby::witness_status(&gateway, context.credentials.as_ref())
            }
            (None, Some(copy), Some(fence_file)) => {
                runtime::standby::status(&context.config, &copy, &fence_file, &context.owners)
            }
            _ => Err(anyhow::anyhow!(
                "give --gateway, or --copy and --fence-file"
            )),
        },
        Command::Standby(StandbyCommand::TakeOver {
            copy,
            fence_file,
            gateway,
            by,
        }) => match (gateway, copy, fence_file) {
            (Some(gateway), _, _) => runtime::standby::take_over_at_witness(
                &context.config,
                &gateway,
                &by,
                &context.owners,
                context.credentials.as_ref(),
            ),
            (None, Some(copy), Some(fence_file)) => runtime::standby::take_over_command(
                &context.config,
                &copy,
                &fence_file,
                &by,
                &context.owners,
            ),
            _ => Err(anyhow::anyhow!(
                "give --gateway, or --copy and --fence-file"
            )),
        },
    }
}

/// Drafting a rule from a sentence for the screens: the same path as `kyubi rules draft`.
struct Asking(std::sync::Arc<dyn kyubi_role_interface::CapturedMapping>);

impl kyubi_role_interface::RuleAsk for Asking {
    fn ask(
        &self,
        config: std::path::PathBuf,
        sentence: String,
        documents: Vec<kyubi_role_interface::AskDocument>,
        credentials: std::sync::Arc<dyn kyubi_credentials::CredentialProvider>,
        partial: kyubi_role_interface::PartialCards,
    ) -> kyubi_role_interface::BoxFuture<kyubi_role_interface::RuleDraft> {
        let mapping = self.0.clone();
        Box::pin(async move {
            let (prepared, sentence) = tokio::task::spawn_blocking(move || {
                rules_ask::prepare(mapping.as_ref(), &config, &sentence, credentials.as_ref())
                    .map(|p| (p.with_documents(documents), sentence))
            })
            .await??;
            let report = move |text: &str| partial(rules_ask::partial_cards(text));
            let asked = rules_ask::ask(&prepared, &sentence, &report).await?;
            let rule = asked.value.rule;
            Ok(kyubi_role_interface::RuleDraft {
                id: rule.value()["id"].as_str().unwrap_or_default().to_owned(),
                cards: rules_ask::cards(rule.value(), prepared.pack(), prepared.depth()),
                assumptions: asked.value.assumptions,
                provider: asked.provider,
                file: rule.canonical_yaml()?,
            })
        })
    }
}
