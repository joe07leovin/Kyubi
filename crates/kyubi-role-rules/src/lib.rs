//! The rules role: turn a sentence into a checked rule draft (Ask), offline or through a
//! configured drafting process. Built on the base's role port and mapping views, and the shared
//! rules language.

mod book;
mod fencing;
mod rules_ask;
mod runtime;

use kyubi_base::role::{Behaviour, Commands, Context, Group, Role};
use std::sync::Arc;

pub use fencing::{ExclusionProof, ExclusionRequest, SiteVerifier};

/// The rules role.
#[derive(Debug, Default)]
pub struct Rules;

impl Rules {
    /// Compose the rules role with the site's independently implemented exclusion verifier.
    /// Without this capability the ordinary `Rules` role refuses every takeover.
    pub fn with_site_verifier(verifier: Arc<dyn SiteVerifier>) -> ConfiguredRules {
        ConfiguredRules {
            verifier: Some(verifier),
            factory: Arc::new(kyubi_ask_contract::factory::NoProvider),
        }
    }
}

impl Rules {
    /// Supply the provider implementation at the executable's composition root.
    pub fn with_drafter(factory: Arc<dyn kyubi_ask_contract::factory::Factory>) -> ConfiguredRules {
        ConfiguredRules {
            verifier: None,
            factory,
        }
    }
}

/// Independently injected drafting and takeover-verification capabilities for the rules role.
pub struct ConfiguredRules {
    verifier: Option<Arc<dyn SiteVerifier>>,
    factory: Arc<dyn kyubi_ask_contract::factory::Factory>,
}

impl ConfiguredRules {
    /// Supply drafting without replacing a previously supplied site verifier.
    #[must_use]
    pub fn with_drafter(mut self, factory: Arc<dyn kyubi_ask_contract::factory::Factory>) -> Self {
        self.factory = factory;
        self
    }

    /// Supply a site verifier without replacing a previously supplied drafting factory.
    #[must_use]
    pub fn with_site_verifier(mut self, verifier: Arc<dyn SiteVerifier>) -> Self {
        self.verifier = Some(verifier);
        self
    }
}

impl Role for ConfiguredRules {
    fn name(&self) -> &str {
        Rules.name()
    }
    fn commands(&self) -> Vec<Box<dyn Commands>> {
        vec![Box::new(ConfiguredCommands {
            verifier: self.verifier.clone(),
            factory: self.factory.clone(),
        })]
    }
    fn services(&self) -> Vec<Arc<dyn kyubi_base::role::Service>> {
        Rules.services()
    }
    fn rule_book(&self) -> Option<Arc<dyn kyubi_base::role::RuleBook>> {
        Rules.rule_book()
    }
    fn rule_ask(&self) -> Option<Arc<dyn kyubi_base::role::RuleAsk>> {
        Some(Arc::new(Asking(self.factory.clone())))
    }
}

struct ConfiguredCommands {
    verifier: Option<Arc<dyn SiteVerifier>>,
    factory: Arc<dyn kyubi_ask_contract::factory::Factory>,
}

impl Commands for ConfiguredCommands {
    fn augment(&self, parent: clap::Command) -> clap::Command {
        <Command as clap::Subcommand>::augment_subcommands(parent)
    }
    fn behaviour(&self, _name: &str) -> Behaviour {
        Behaviour {
            info_log: true,
            ..Behaviour::default()
        }
    }
    fn run(&self, context: &Context, matches: &clap::ArgMatches) -> anyhow::Result<()> {
        let command = <Command as clap::FromArgMatches>::from_arg_matches(matches)?;
        run_with_drafter(
            context,
            command,
            self.verifier.as_deref(),
            self.factory.as_ref(),
        )
    }
}

impl Role for Rules {
    fn name(&self) -> &str {
        "rules"
    }
    fn rule_ask(&self) -> Option<std::sync::Arc<dyn kyubi_base::role::RuleAsk>> {
        Some(std::sync::Arc::new(Asking(Arc::new(
            kyubi_ask_contract::factory::NoProvider,
        ))))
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
    /// The warm standby: which box holds the site, and the hand-over.
    #[command(subcommand)]
    Standby(StandbyCommand),
}

/// The warm standby's commands (the copy is kept by `kyubi replica import`).
#[derive(Debug, clap::Subcommand)]
enum StandbyCommand {
    /// Last recorded ownership claim in the primary's health-log copy, not current exclusion.
    Status {
        /// The copy of the primary's health log.
        #[arg(long)]
        copy: std::path::PathBuf,
        /// This box's fence file (the write gateway's `fence_file`).
        #[arg(long)]
        fence_file: std::path::PathBuf,
    },
    /// Hand over only after a configured site verifier proves all former writers excluded.
    TakeOver {
        #[arg(long)]
        copy: std::path::PathBuf,
        #[arg(long)]
        fence_file: std::path::PathBuf,
        /// The person handing over.
        #[arg(long)]
        by: String,
    },
}

/// Read-only rule authoring commands.
#[derive(Debug, clap::Subcommand)]
enum RulesCommand {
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

fn run(context: &Context, command: Command) -> anyhow::Result<()> {
    run_with_verifier(context, command, None)
}

fn run_with_verifier(
    context: &Context,
    command: Command,
    verifier: Option<&dyn SiteVerifier>,
) -> anyhow::Result<()> {
    run_with_drafter(
        context,
        command,
        verifier,
        &kyubi_ask_contract::factory::NoProvider,
    )
}

fn run_with_drafter(
    context: &Context,
    command: Command,
    verifier: Option<&dyn SiteVerifier>,
    factory: &dyn kyubi_ask_contract::factory::Factory,
) -> anyhow::Result<()> {
    match command {
        Command::Rules(RulesCommand::Draft { sentence }) => rules_ask::run(
            &context.config,
            &sentence,
            context.credentials.as_ref(),
            factory,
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
        Command::Standby(StandbyCommand::Status { copy, fence_file }) => {
            runtime::standby::status(&context.config, &copy, &fence_file, &context.owners)
        }
        Command::Standby(StandbyCommand::TakeOver {
            copy,
            fence_file,
            by,
        }) => runtime::standby::take_over_command(
            &context.config,
            &copy,
            &fence_file,
            &by,
            &context.owners,
            verifier,
        ),
    }
}

/// Drafting a rule from a sentence for the screens: the same path as `kyubi rules draft`.
struct Asking(Arc<dyn kyubi_ask_contract::factory::Factory>);

impl kyubi_base::role::RuleAsk for Asking {
    fn ask(
        &self,
        config: std::path::PathBuf,
        sentence: String,
        documents: Vec<kyubi_base::role::AskDocument>,
        credentials: std::sync::Arc<dyn kyubi_credentials::CredentialProvider>,
        partial: kyubi_base::role::PartialCards,
    ) -> kyubi_base::role::BoxFuture<kyubi_base::role::RuleDraft> {
        let factory = self.0.clone();
        Box::pin(async move {
            let (prepared, sentence) = tokio::task::spawn_blocking(move || {
                rules_ask::prepare(&config, &sentence, credentials.as_ref(), factory.as_ref())
                    .map(|p| (p.with_documents(documents), sentence))
            })
            .await??;
            let report = move |text: &str| partial(rules_ask::partial_cards(text));
            let asked = rules_ask::ask(&prepared, &sentence, &report).await?;
            let rule = asked.value.rule;
            Ok(kyubi_base::role::RuleDraft {
                id: rule.value()["id"].as_str().unwrap_or_default().to_owned(),
                cards: rules_ask::cards(rule.value(), prepared.pack(), prepared.depth()),
                assumptions: asked.value.assumptions,
                provider: asked.provider,
                file: rule.canonical_yaml()?,
            })
        })
    }
}
