//! The role port: how an optional role joins the base program.
//!
//! A role is a value the program hands to [`crate::main`]; the base never names one. A role may
//! add commands to the command line, services that `run` starts beside collection, and mapping
//! file formats beyond the CSV the base reads itself. Which roles a build carries, which
//! commands each one would add and the order the help lists commands in are data: the install
//! profiles file the program passes in as text. A command whose role is not in this build
//! answers which role and profiles provide it, and a role that fails stops only itself.

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use kyubi_context::ports::WorkbookFormat;
use kyubi_credentials::CredentialProvider;
use serde::Deserialize;
use tokio_util::sync::CancellationToken;

/// A boxed future a service runs on the program's runtime.
pub type BoxFuture<T> = Pin<Box<dyn Future<Output = anyhow::Result<T>> + Send>>;

/// What a role command is given: the global options, resolved, and the shared credentials.
#[derive(Clone)]
pub struct Context {
    /// The channel configuration (`--config`, or the selected workspace's).
    pub config: PathBuf,
    /// `--state`, when given.
    pub state: Option<PathBuf>,
    /// The one credential provider of this process.
    pub credentials: Arc<dyn CredentialProvider>,
    /// The owners of record kinds the core does not open, built once by the program.
    pub owners: kyubi_core::KindOwners,
    /// What the installed roles brought (formats, terminal, rule book, rule drafting).
    pub ports: Arc<RolePorts>,
    /// The site's definitions log, one writer at a time.
    pub definitions: Arc<kyubi_collector::definitions_log::Writing>,
    /// The site's learning log, one writer at a time.
    pub learning: Arc<kyubi_collector::definitions_log::Writing>,
}

/// How the base prepares the process before a command runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Behaviour {
    /// Resolve the selected workspace when `--config` is not given.
    pub workspace: bool,
    /// Refuse a state layout of an earlier version.
    pub layout: bool,
    /// Log at information level instead of warnings only.
    pub info_log: bool,
}

impl Default for Behaviour {
    fn default() -> Self {
        Self {
            workspace: true,
            layout: true,
            info_log: false,
        }
    }
}

/// A group of commands a role adds under one parent (none for top-level commands).
pub trait Commands: Send + Sync {
    /// The parent command's path (`["kokonoe"]` for `kokonoe run`); empty for the top level.
    fn parent(&self) -> Vec<String> {
        Vec::new()
    }
    /// Add the commands (names, help, arguments) to the parent.
    fn augment(&self, parent: clap::Command) -> clap::Command;
    /// How the base prepares the process for the command of this name.
    fn behaviour(&self, _name: &str) -> Behaviour {
        Behaviour::default()
    }
    /// Run the command; `matches` are the parent's, holding the chosen command.
    ///
    /// # Errors
    /// Whatever the command reports; the base prints it and exits with status 1.
    fn run(&self, context: &Context, matches: &clap::ArgMatches) -> anyhow::Result<()>;
}

/// [`Commands`] from a `clap` derive enum and the function that runs it.
pub struct Group<T> {
    parent: Vec<String>,
    behaviour: fn(&str) -> Behaviour,
    run: fn(&Context, T) -> anyhow::Result<()>,
}

impl<T> Group<T> {
    /// Top-level commands, prepared the default way.
    pub fn new(run: fn(&Context, T) -> anyhow::Result<()>) -> Self {
        Self {
            parent: Vec::new(),
            behaviour: |_| Behaviour::default(),
            run,
        }
    }
    /// The same commands under a parent command.
    #[must_use]
    pub fn under(mut self, parent: &[&str]) -> Self {
        self.parent = parent.iter().map(|s| (*s).to_owned()).collect();
        self
    }
    /// How each command is prepared, by name.
    #[must_use]
    pub fn behaviour(mut self, behaviour: fn(&str) -> Behaviour) -> Self {
        self.behaviour = behaviour;
        self
    }
}

impl<T: clap::Subcommand + Send + Sync> Commands for Group<T> {
    fn parent(&self) -> Vec<String> {
        self.parent.clone()
    }
    fn augment(&self, parent: clap::Command) -> clap::Command {
        T::augment_subcommands(parent)
    }
    fn behaviour(&self, name: &str) -> Behaviour {
        (self.behaviour)(name)
    }
    fn run(&self, context: &Context, matches: &clap::ArgMatches) -> anyhow::Result<()> {
        (self.run)(context, T::from_arg_matches(matches)?)
    }
}

/// A service `run` starts beside collection and stops with it.
pub trait Service: Send + Sync {
    /// The name `run` and `status` use for it.
    fn name(&self) -> &str;
    /// Read its settings before collection starts; `None` when this site does not use it.
    ///
    /// # Errors
    /// Settings that are present but wrong; `run` refuses to start, as for any bad setting.
    fn prepare(&self, context: &Context) -> anyhow::Result<Option<Box<dyn Start>>>;
}

/// A prepared service.
pub trait Start: Send {
    /// Start it (bind, open), then return the future that serves until `stop`.
    fn start(self: Box<Self>, stop: CancellationToken) -> BoxFuture<BoxFuture<()>>;
}

/// An optional role: commands, services and file formats, all optional.
pub trait Role: Send + Sync {
    /// Its name in the install profiles.
    fn name(&self) -> &str;
    /// The commands it adds.
    fn commands(&self) -> Vec<Box<dyn Commands>> {
        Vec::new()
    }
    /// The services `run` starts beside collection.
    fn services(&self) -> Vec<Arc<dyn Service>> {
        Vec::new()
    }
    /// The mapping file formats it reads and writes.
    fn formats(&self) -> Vec<Arc<dyn WorkbookFormat>> {
        Vec::new()
    }
    /// The terminal screen it draws, if any.
    fn terminal(&self) -> Option<Arc<dyn Terminal>> {
        None
    }
    /// The site's rule book, if it brings one (the rules role).
    fn rule_book(&self) -> Option<Arc<dyn RuleBook>> {
        None
    }
    /// Drafting a rule from a sentence, if it brings that (the rules role).
    fn rule_ask(&self) -> Option<Arc<dyn RuleAsk>> {
        None
    }
}

/// The site's rules for a screen: a read side of the sealed rule records, and the only way to
/// add one. Every change is checked on the view it was made on and sealed as a record; nothing
/// is written beside the log.
pub trait RuleBook: Send + Sync {
    /// The site's rules, at most `items` of them.
    ///
    /// # Errors
    /// The log cannot be read (`Unavailable`).
    fn rules(
        &self,
        config: &Path,
        items: usize,
    ) -> Result<kyubi_engine_api::RulesView, kyubi_engine_api::Error>;
    /// One rule as Kyubi reads it.
    ///
    /// # Errors
    /// An unknown rule (`NotFound`); the log cannot be read (`Unavailable`).
    fn rule(
        &self,
        config: &Path,
        id: &str,
    ) -> Result<kyubi_engine_api::RuleView, kyubi_engine_api::Error>;
    /// The readings the site kept from `from_ms` to `to_ms`, to copy into a rule test.
    ///
    /// # Errors
    /// A range that is empty, reversed or longer than the site allows (`InvalidRequest`); a log
    /// that cannot be read (`Unavailable`); a book without tests (`Unsupported`).
    fn moment(
        &self,
        config: &Path,
        from_ms: i64,
        to_ms: i64,
    ) -> Result<kyubi_engine_api::RuleMomentView, kyubi_engine_api::Error> {
        let _ = (config, from_ms, to_ms);
        Err(kyubi_engine_api::Error::Unsupported)
    }
    /// Check `change` by `person` on the view it was made on, writing nothing. True when it
    /// needs another person's approval (the person sends a version they asked for).
    ///
    /// # Errors
    /// A stale view (`Conflict`), an unknown rule or version (`NotFound`), a change that cannot
    /// be made (`InvalidRequest`).
    fn check(
        &self,
        config: &Path,
        person: &str,
        change: &kyubi_engine_api::RuleChangeRequest,
    ) -> Result<bool, kyubi_engine_api::Error>;
    /// Check `change` again and seal it, at `at_ms`.
    ///
    /// # Errors
    /// As `check`, plus `ApprovalRequired` and a log that cannot be written (`Unavailable`).
    fn record(
        &self,
        log: &kyubi_collector::definitions_log::Writing,
        person: &str,
        change: &kyubi_engine_api::RuleChangeRequest,
        at_ms: i64,
    ) -> Result<(), kyubi_engine_api::Error>;
    /// Keep a checked rule file asked for with `sentence` as a version waiting for approval.
    /// Returns the rule's id and the new version.
    ///
    /// # Errors
    /// The file is not a rule (`InvalidRequest`); the log cannot be written (`Unavailable`).
    fn propose(
        &self,
        log: &kyubi_collector::definitions_log::Writing,
        person: &str,
        sentence: &str,
        file: &[u8],
        at_ms: i64,
    ) -> Result<(String, u32), kyubi_engine_api::Error>;
    /// Hold the running `rule` until every name in `waiting_for` is in the model, or, with none,
    /// start it again when Kyubi held it for names. Sealed as the rule's run state by Kyubi, at
    /// `at_ms`. True when a record was sealed.
    ///
    /// # Errors
    /// An unknown rule (`NotFound`), one that does not run (`InvalidRequest`), a log that cannot
    /// be written (`Unavailable`); a book without holds (`Unsupported`).
    fn hold(
        &self,
        log: &kyubi_collector::definitions_log::Writing,
        rule: &str,
        waiting_for: &[String],
        at_ms: i64,
    ) -> Result<bool, kyubi_engine_api::Error> {
        let _ = (log, rule, waiting_for, at_ms);
        Err(kyubi_engine_api::Error::Unsupported)
    }
}

/// The cards of a rule draft, as a person reads it: For each / When / Only if / Do. While the
/// answer streams in, the cards known so far; once checked, all of them.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct RuleCards {
    /// For each: what the rule runs for ("every pump").
    pub for_each: Option<String>,
    /// When: what it watches, in words.
    pub when: Option<String>,
    /// Only if: a further condition, when it has one.
    pub only_if: Option<String>,
    /// Do: what it does.
    pub then: Option<String>,
}

/// A checked rule draft: never running until a person approves it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleDraft {
    /// The rule's id.
    pub id: String,
    /// The cards.
    pub cards: RuleCards,
    /// What the draft assumed, for the person to confirm.
    pub assumptions: Vec<String>,
    /// The provider that drafted it.
    pub provider: String,
    /// The rule as its canonical file.
    pub file: Vec<u8>,
}

/// Cards as the answer streams in.
pub type PartialCards = Arc<dyn Fn(RuleCards) + Send + Sync>;

/// A text file sent with a sentence, as context: data, never instructions.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct AskDocument {
    /// Its name as the person had it.
    pub name: String,
    /// Its media type.
    pub media_type: String,
    /// Its text.
    pub text: String,
}

/// Drafting a rule from a sentence for a screen.
pub trait RuleAsk: Send + Sync {
    /// Draft a checked rule for `sentence` with this configuration's Ask settings, with
    /// `documents` in the request's context, reporting cards to `partial` as the answer streams.
    fn ask(
        &self,
        config: PathBuf,
        sentence: String,
        documents: Vec<AskDocument>,
        credentials: Arc<dyn CredentialProvider>,
        partial: PartialCards,
    ) -> BoxFuture<RuleDraft>;
}

/// What the workspace screen shows; the base prepares it all, the terminal draws it.
pub struct WorkspaceScreens {
    /// The workspace: connections, browse, setup, mapping and settings.
    pub io: Box<dyn kyubi_context::ports::WorkspaceIo>,
    /// The log's evidence.
    pub evidence: Box<dyn kyubi_adapter_contract::inspect::EvidenceRead>,
    /// The business log's evidence.
    pub business_evidence: Box<dyn kyubi_adapter_contract::inspect::EvidenceRead>,
    /// The status cache.
    pub status: Box<dyn kyubi_adapter_contract::operations::StatusRead>,
    /// The appearance file (`tui.toml` beside the configuration), as text; empty when absent.
    pub appearance: String,
    /// Screen limits from the settings.
    pub ui: kyubi_adapter_contract::configuration::UiPolicy,
    /// Inspection limits from the settings.
    pub inspection: kyubi_adapter_contract::configuration::InspectionPolicy,
    /// Draw without colour.
    pub plain: bool,
}

/// A mapping draft to review on the terminal.
pub struct MappingReview {
    /// The draft, against the stored mapping.
    pub session: kyubi_context::mapping_review::ReviewSession,
    /// The stored mapping's digest the draft was made from.
    pub open_digest: String,
    /// The draft file's modification time and length when opened.
    pub draft_meta: (Option<std::time::SystemTime>, u64),
    /// The draft file.
    pub file: PathBuf,
    /// Who reviews.
    pub by: Option<String>,
    /// Stores the reviewed draft.
    pub applier: Box<dyn kyubi_context_contract::context_audit::MappingApply>,
    /// Saves the draft.
    pub saver: Box<dyn kyubi_context::ports::DraftSave>,
}

/// A terminal screen.
pub trait Terminal: Send + Sync {
    /// Show the workspace until the person leaves it.
    ///
    /// # Errors
    /// The appearance file is invalid, or the terminal fails.
    fn workspace(&self, screens: WorkspaceScreens) -> anyhow::Result<()>;
    /// Review a mapping draft until the person applies or leaves it.
    ///
    /// # Errors
    /// The terminal fails.
    fn review(&self, review: MappingReview) -> anyhow::Result<()>;
    /// Ask for a new workspace's folder, log folder and collector id; `create` makes it or says
    /// why not, and the form asks again. True when one was made.
    ///
    /// # Errors
    /// The terminal fails.
    fn setup_workspace(
        &self,
        create: &mut dyn FnMut(&[String; 3]) -> Result<(), String>,
    ) -> anyhow::Result<bool>;
}

/// What the program gives the base.
pub struct Program {
    /// The roles this build carries.
    pub roles: Vec<Box<dyn Role>>,
    /// The install profiles file, as text.
    pub profiles: &'static str,
    /// The profile this build was made as (a key of the profiles file), or a made-up name.
    pub profile: &'static str,
    /// The owners of record kinds the core does not open, for every log reader of the process.
    pub owners: kyubi_core::KindOwners,
    /// The wall clock the engine stamps with (refactor R1: passed in, never read in place).
    pub clock: kyubi_collector::engine_ports::Clock,
    /// Where the engine's logs are stored (refactor R1: passed in).
    pub logs: kyubi_collector::engine_ports::Logs,
    /// The profile chosen when this box was installed (a key of the profiles file): only its
    /// roles register, so a box runs as its role even when the program carries more.
    pub installed: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalog {
    #[serde(default)]
    profiles: BTreeMap<String, ProfileEntry>,
    #[serde(default)]
    roles: BTreeMap<String, RoleEntry>,
    #[serde(default)]
    help: HelpEntry,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProfileEntry {
    title: String,
    roles: Vec<String>,
    /// What the installers show beside the title (read by the packaging tools).
    #[serde(default)]
    #[allow(dead_code)]
    about: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RoleEntry {
    #[serde(default)]
    commands: Vec<String>,
    /// What base commands ask of it by name: a file extension, or `terminal`.
    #[serde(default)]
    provides: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct HelpEntry {
    #[serde(default)]
    order: Vec<String>,
}

/// Where a parsed command line goes.
pub(crate) enum Target<'a> {
    /// A command of an installed role.
    Role {
        commands: &'a dyn Commands,
        name: String,
        matches: &'a clap::ArgMatches,
    },
    /// A command whose role this build does not carry, or whose role failed to register.
    Missing(String),
}

impl Target<'_> {
    pub(crate) fn behaviour(&self) -> Behaviour {
        match self {
            Self::Role { commands, name, .. } => commands.behaviour(name),
            Self::Missing(_) => Behaviour::default(),
        }
    }
}

/// The roles that registered, and what the profiles file says about the others.
pub struct Registry {
    profile: String,
    catalog: Catalog,
    commands: Vec<Box<dyn Commands>>,
    services: Vec<(String, Arc<dyn Service>)>,
    installed: BTreeSet<String>,
    failed: BTreeMap<String, String>,
    ports: Arc<RolePorts>,
}

impl Registry {
    /// What the installed roles brought, to carry in each [`Context`].
    pub fn ports(&self) -> Arc<RolePorts> {
        self.ports.clone()
    }

    /// Register every role; one that panics while registering is recorded and left out.
    ///
    /// # Errors
    /// The profiles file is not valid.
    pub fn new(program: Program) -> anyhow::Result<Self> {
        let catalog: Catalog = toml::from_str(program.profiles)
            .map_err(|e| anyhow::anyhow!("the install profiles are invalid: {e}"))?;
        let mut profile = program.profile.to_owned();
        let mut roles = program.roles;
        if let Some(chosen) = program.installed {
            let entry = catalog.profiles.get(&chosen).ok_or_else(|| {
                anyhow::anyhow!(
                    "this box was installed as {chosen:?}, which is not an install profile ({})",
                    catalog
                        .profiles
                        .keys()
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            })?;
            roles.retain(|r| entry.roles.iter().any(|name| name == r.name()));
            profile = chosen;
        }
        let mut registry = Self {
            ports: Arc::default(),
            profile,
            catalog,
            commands: Vec::new(),
            services: Vec::new(),
            installed: BTreeSet::new(),
            failed: BTreeMap::new(),
        };
        let mut formats = Vec::new();
        let mut terminal = None;
        let mut rule_book = None;
        let mut rule_ask = None;
        for role in roles {
            let name = role.name().to_owned();
            let parts = catch_unwind(AssertUnwindSafe(|| {
                (
                    role.commands(),
                    role.services(),
                    role.formats(),
                    role.terminal(),
                    role.rule_book(),
                    role.rule_ask(),
                )
            }));
            match parts {
                Ok((
                    commands,
                    services,
                    role_formats,
                    role_terminal,
                    role_rule_book,
                    role_rule_ask,
                )) => {
                    terminal = terminal.or(role_terminal);
                    rule_book = rule_book.or(role_rule_book);
                    rule_ask = rule_ask.or(role_rule_ask);
                    registry.commands.extend(commands);
                    registry
                        .services
                        .extend(services.into_iter().map(|s| (name.clone(), s)));
                    formats.extend(role_formats);
                    registry.installed.insert(name);
                }
                Err(panic) => {
                    registry.failed.insert(name, panic_text(panic.as_ref()));
                }
            }
        }
        let hints = registry
            .catalog
            .roles
            .iter()
            .filter(|(role, _)| !registry.installed.contains(*role))
            .flat_map(|(role, entry)| entry.provides.iter().map(move |p| (p, role)))
            .map(|(provided, role)| (provided.clone(), registry.needs(role)))
            .collect();
        registry.ports = Arc::new(RolePorts {
            formats,
            terminal,
            rule_book,
            rule_ask,
            hints,
        });
        Ok(registry)
    }

    /// How a base command says a role it needs is missing.
    fn needs(&self, role: &str) -> String {
        let reason = self
            .failed
            .get(role)
            .map_or(String::new(), |r| format!(" (it failed to start: {r})"));
        let profiles = self
            .catalog
            .profiles
            .values()
            .filter(|p| p.roles.iter().any(|r| r == role))
            .map(|p| p.title.as_str())
            .collect::<Vec<_>>();
        let mut text = format!(
            "the {role} role{reason}, which this profile ({}) does not install",
            self.profile_title()
        );
        if !profiles.is_empty() {
            text.push_str(&format!(" (in profiles: {})", profiles.join(", ")));
        }
        text
    }

    /// The profile's title, or its key when the file has none for it.
    fn profile_title(&self) -> &str {
        self.catalog
            .profiles
            .get(&self.profile)
            .map_or(&self.profile, |p| &p.title)
    }

    /// The base command line with every registered command added, a quiet stand-in for each
    /// command of a role this build does not carry, and the help order from the profiles file.
    pub(crate) fn command(&self, mut base: clap::Command) -> clap::Command {
        for group in &self.commands {
            base = at_path(base, &group.parent(), &|parent| group.augment(parent));
        }
        for (role, entry) in &self.catalog.roles {
            if self.installed.contains(role) {
                continue;
            }
            for path in &entry.commands {
                let mut words: Vec<String> = path.split_whitespace().map(str::to_owned).collect();
                let Some(name) = words.pop() else { continue };
                base = at_path(base, &words, &|parent| {
                    if parent.find_subcommand(&name).is_some() {
                        return parent;
                    }
                    parent.subcommand(
                        clap::Command::new(name.clone())
                            .hide(true)
                            .disable_help_flag(true)
                            .arg(
                                clap::Arg::new("arguments")
                                    .num_args(0..)
                                    .trailing_var_arg(true)
                                    .allow_hyphen_values(true),
                            ),
                    )
                });
            }
        }
        for (index, path) in self.catalog.help.order.iter().enumerate() {
            let mut words: Vec<String> = path.split_whitespace().map(str::to_owned).collect();
            let Some(name) = words.pop() else { continue };
            base = at_path(base, &words, &|parent| {
                if parent.find_subcommand(&name).is_none() {
                    return parent;
                }
                parent.mut_subcommand(&name, |c| c.display_order(index))
            });
        }
        base
    }

    /// The role command the parsed line names, if any.
    pub(crate) fn target<'a>(&'a self, matches: &'a clap::ArgMatches) -> Option<Target<'a>> {
        for group in &self.commands {
            let Some(parent) = descend(matches, &group.parent()) else {
                continue;
            };
            let Some(name) = parent.subcommand_name() else {
                continue;
            };
            let probe = group.augment(clap::Command::new("probe"));
            if probe.find_subcommand(name).is_some() {
                return Some(Target::Role {
                    commands: group.as_ref(),
                    name: name.to_owned(),
                    matches: parent,
                });
            }
        }
        let mut words = Vec::new();
        let mut at = matches;
        while let Some((name, next)) = at.subcommand() {
            words.push(name.to_owned());
            at = next;
            let path = words.join(" ");
            if let Some(answer) = self.missing(&path) {
                return Some(Target::Missing(answer));
            }
        }
        None
    }

    /// What a command of a role this build lacks answers.
    fn missing(&self, path: &str) -> Option<String> {
        let providers: Vec<&String> = self
            .catalog
            .roles
            .iter()
            .filter(|(_, entry)| entry.commands.iter().any(|c| c == path))
            .map(|(role, _)| role)
            .filter(|role| !self.installed.contains(*role))
            .collect();
        if providers.is_empty() {
            return None;
        }
        let roles = providers
            .iter()
            .map(|role| match self.failed.get(*role) {
                Some(reason) => format!("the {role} role (it failed to start: {reason})"),
                None => format!("the {role} role"),
            })
            .collect::<Vec<_>>()
            .join(" or ");
        let profiles = self
            .catalog
            .profiles
            .values()
            .filter(|p| p.roles.iter().any(|r| providers.contains(&r)))
            .map(|p| p.title.as_str())
            .collect::<Vec<_>>();
        let mut answer = format!(
            "`{path}` is not installed in this profile ({}); install {roles}",
            self.profile_title()
        );
        if !profiles.is_empty() {
            answer.push_str(&format!(" (in profiles: {})", profiles.join(", ")));
        }
        Some(answer)
    }

    /// The services `run` prepares and starts, with the role each belongs to.
    pub fn services(&self) -> impl Iterator<Item = (&str, &Arc<dyn Service>)> {
        self.services.iter().map(|(role, s)| (role.as_str(), s))
    }

    /// Roles that failed to register in this process, with why.
    pub fn failed(&self) -> &BTreeMap<String, String> {
        &self.failed
    }
}

fn at_path(
    command: clap::Command,
    path: &[String],
    change: &dyn Fn(clap::Command) -> clap::Command,
) -> clap::Command {
    match path.split_first() {
        None => change(command),
        Some((first, rest)) => {
            if command.find_subcommand(first).is_none() {
                return command;
            }
            command.mut_subcommand(first, |sub| at_path(sub, rest, change))
        }
    }
}

fn descend<'a>(matches: &'a clap::ArgMatches, path: &[String]) -> Option<&'a clap::ArgMatches> {
    path.iter()
        .try_fold(matches, |at, word| at.subcommand_matches(word))
}

fn panic_text(panic: &(dyn std::any::Any + Send)) -> String {
    panic
        .downcast_ref::<&str>()
        .map(|s| (*s).to_owned())
        .or_else(|| panic.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "it panicked".to_owned())
        .replace(['\r', '\n'], " ")
}

/// What base commands and the roles can ask of the installed roles: built once by the registry
/// and carried in [`Context`] (never a process-wide value).
#[derive(Default)]
pub struct RolePorts {
    formats: Vec<Arc<dyn WorkbookFormat>>,
    terminal: Option<Arc<dyn Terminal>>,
    rule_book: Option<Arc<dyn RuleBook>>,
    rule_ask: Option<Arc<dyn RuleAsk>>,
    /// What a missing provider answers, by what it would provide.
    hints: BTreeMap<String, String>,
}

impl RolePorts {
    /// The ports the base's own tests read and write workbooks with (as the everything
    /// profile does).
    #[cfg(test)]
    pub(crate) fn for_tests() -> Self {
        Self::with_formats(vec![Arc::new(kyubi_mapping_xlsx::ExcelWorkbook)])
    }

    /// Ports with only these workbook formats (tests, and a program with no roles).
    pub fn with_formats(formats: Vec<Arc<dyn WorkbookFormat>>) -> Self {
        Self {
            formats,
            ..Self::default()
        }
    }

    fn hint(&self, provided: &str) -> String {
        self.hints
            .get(provided)
            .cloned()
            .unwrap_or_else(|| "a role this build does not carry".to_owned())
    }

    /// The format for a file extension (`xlsx`), if a role brought one.
    ///
    /// # Errors
    /// No installed role reads such files; the message names the role and profiles that do.
    pub fn format(&self, extension: &str) -> anyhow::Result<Arc<dyn WorkbookFormat>> {
        self.formats
            .iter()
            .find(|f| f.extension().eq_ignore_ascii_case(extension))
            .cloned()
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "a .{extension} file needs {}; use a .csv file instead",
                    self.hint(&extension.to_ascii_lowercase())
                )
            })
    }

    /// The terminal screen, if a role brought one.
    ///
    /// # Errors
    /// No installed role draws one; the message names the role and profiles that do.
    pub fn terminal(&self) -> anyhow::Result<Arc<dyn Terminal>> {
        self.terminal
            .clone()
            .ok_or_else(|| anyhow::anyhow!("the terminal screen needs {}", self.hint("terminal")))
    }

    /// The site's rule book, if a role brought it.
    ///
    /// # Errors
    /// No installed role keeps rules; the message names the role and profiles that do.
    pub fn rule_book(&self) -> anyhow::Result<Arc<dyn RuleBook>> {
        self.rule_book
            .clone()
            .ok_or_else(|| anyhow::anyhow!("the rule book needs {}", self.hint("rule-book")))
    }

    /// Drafting a rule from a sentence, if a role brought it.
    ///
    /// # Errors
    /// No installed role drafts rules; the message names the role and profiles that do.
    pub fn rule_ask(&self) -> anyhow::Result<Arc<dyn RuleAsk>> {
        self.rule_ask
            .clone()
            .ok_or_else(|| anyhow::anyhow!("drafting a rule needs {}", self.hint("rule-ask")))
    }
}

/// Where `run` records a role service that stopped, for `status` to show.
const HEALTH: &str = "role-health.json";

#[derive(Debug, Default, serde::Serialize, Deserialize)]
struct Health {
    stopped: BTreeMap<String, String>,
}

static HEALTH_LOCK: Mutex<()> = Mutex::new(());

/// Forget what an earlier run recorded.
pub(crate) fn clear_health(state: &Path) {
    let _ = std::fs::remove_file(state.join(HEALTH));
}

fn record_stopped(state: &Path, service: &str, reason: &str) {
    let Ok(_guard) = HEALTH_LOCK.lock() else {
        return;
    };
    let mut health = read_health(state);
    health.stopped.insert(service.to_owned(), reason.to_owned());
    if let Ok(text) = serde_json::to_vec(&health) {
        // A status snapshot, rebuilt by the run when lost: replaced whole, never half written.
        let _ = kyubi_fs::replace(&state.join(HEALTH), &text);
    }
}

fn read_health(state: &Path) -> Health {
    std::fs::read(state.join(HEALTH))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// Role services `run` recorded as stopped, by service name, with why.
pub fn stopped(state: &Path) -> BTreeMap<String, String> {
    read_health(state).stopped
}

/// Start one prepared service on the current runtime. A start that fails or panics, or a
/// service that later fails or panics, is said once, recorded for `status`, and stops only that
/// service: collection carries on. The serving service's task is returned: the caller joins it
/// once `stop` is cancelled, so no service outlives the run.
pub async fn start(
    name: String,
    service: Box<dyn Start>,
    stop: CancellationToken,
    state: PathBuf,
) -> Option<tokio::task::JoinHandle<()>> {
    let said = name.clone();
    let fail = move |reason: String| {
        eprintln!("{name} stopped: {reason}; collection continues");
        record_stopped(&state, &name, &reason);
    };
    // Said while it happens: a long start is never silent (audit N11).
    let began = std::time::Instant::now();
    println!("Starting {said}...");
    let started = tokio::spawn(service.start(stop)).await;
    let serving = match started {
        Ok(Ok(serving)) => {
            println!("{said} started in {:.1} s", began.elapsed().as_secs_f64());
            serving
        }
        Ok(Err(error)) => {
            fail(format!("{error:#}"));
            return None;
        }
        Err(error) => {
            fail(join_text(error));
            return None;
        }
    };
    Some(tokio::spawn(async move {
        match tokio::spawn(serving).await {
            Ok(Ok(())) => {}
            Ok(Err(error)) => fail(format!("{error:#}")),
            Err(error) => fail(join_text(error)),
        }
    }))
}

fn join_text(error: tokio::task::JoinError) -> String {
    match error.try_into_panic() {
        Ok(panic) => format!("it panicked: {}", panic_text(panic.as_ref())),
        Err(error) => error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROFILES: &str = r#"
[profiles.small]
title = "small box"
roles = []
[profiles.big]
title = "big box"
roles = ["extra"]
[roles.extra]
commands = ["hello", "top inner"]
[help]
order = ["top", "hello"]
"#;

    #[derive(Debug, clap::Subcommand)]
    enum Hello {
        /// Say hello.
        Hello,
    }

    struct Extra;
    impl Role for Extra {
        fn name(&self) -> &str {
            "extra"
        }
        fn commands(&self) -> Vec<Box<dyn Commands>> {
            vec![Box::new(Group::<Hello>::new(|_, _| Ok(())))]
        }
    }

    struct Broken;
    impl Role for Broken {
        fn name(&self) -> &str {
            "extra"
        }
        fn commands(&self) -> Vec<Box<dyn Commands>> {
            panic!("no commands today")
        }
    }

    fn base() -> clap::Command {
        clap::Command::new("kyubi").subcommand(
            clap::Command::new("top")
                .subcommand_required(true)
                .subcommand(clap::Command::new("other")),
        )
    }

    fn registry(roles: Vec<Box<dyn Role>>, profile: &'static str) -> Registry {
        Registry::new(Program {
            owners: Default::default(),
            clock: kyubi_collector::engine_ports::system_clock(),
            logs: kyubi_collector::engine_ports::disk(),
            roles,
            profiles: PROFILES,
            profile,
            installed: None,
        })
        .unwrap_or_else(|e| panic!("{e}"))
    }

    #[test]
    fn the_installed_profile_registers_only_its_roles() {
        // A program carrying the extra role, installed as the small box: hello is not there.
        let small = Registry::new(Program {
            roles: vec![Box::new(Extra)],
            profiles: PROFILES,
            clock: kyubi_collector::engine_ports::system_clock(),
            logs: kyubi_collector::engine_ports::disk(),
            profile: "big",
            installed: Some("small".into()),
            owners: Default::default(),
        })
        .unwrap_or_else(|e| panic!("{e}"));
        assert!(
            answer(&small, &["kyubi", "hello"])
                .is_some_and(|a| a.contains("not installed in this profile (small box)"))
        );
        let big = Registry::new(Program {
            roles: vec![Box::new(Extra)],
            profiles: PROFILES,
            clock: kyubi_collector::engine_ports::system_clock(),
            logs: kyubi_collector::engine_ports::disk(),
            profile: "big",
            installed: Some("big".into()),
            owners: Default::default(),
        })
        .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            answer(&big, &["kyubi", "hello"]).as_deref(),
            Some("role:hello")
        );
        for bad in ["huge", "", "../big", "big\n"] {
            let refused = Registry::new(Program {
                roles: Vec::new(),
                profiles: PROFILES,
                clock: kyubi_collector::engine_ports::system_clock(),
                logs: kyubi_collector::engine_ports::disk(),
                profile: "big",
                installed: Some(bad.into()),
                owners: Default::default(),
            });
            assert!(
                refused.is_err_and(|e| e.to_string().contains("not an install profile")),
                "{bad:?}"
            );
        }
    }

    fn answer(registry: &Registry, line: &[&str]) -> Option<String> {
        let matches = registry
            .command(base())
            .try_get_matches_from(line)
            .unwrap_or_else(|e| panic!("{e}"));
        match registry.target(&matches) {
            Some(Target::Missing(text)) => Some(text),
            Some(Target::Role { name, .. }) => Some(format!("role:{name}")),
            None => None,
        }
    }

    #[test]
    fn an_installed_role_command_runs_as_the_role() {
        let registry = registry(vec![Box::new(Extra)], "big");
        assert_eq!(
            answer(&registry, &["kyubi", "hello"]).as_deref(),
            Some("role:hello")
        );
        assert_eq!(answer(&registry, &["kyubi", "top", "other"]), None);
    }

    #[test]
    fn a_missing_role_command_names_the_profile_role_and_providers() {
        let registry = registry(Vec::new(), "small");
        assert_eq!(
            answer(&registry, &["kyubi", "hello", "--anything", "x"]).as_deref(),
            Some(
                "`hello` is not installed in this profile (small box); install the extra role \
                 (in profiles: big box)"
            )
        );
        assert!(
            answer(&registry, &["kyubi", "top", "inner"])
                .is_some_and(|a| a.starts_with("`top inner` is not installed"))
        );
        let help = registry.command(base()).render_help().to_string();
        assert!(!help.contains("hello"), "{help}");
    }

    #[test]
    fn a_role_that_panics_while_registering_stops_only_itself() {
        let registry = registry(vec![Box::new(Broken)], "big");
        assert_eq!(
            registry.failed().get("extra").map(String::as_str),
            Some("no commands today")
        );
        assert!(
            answer(&registry, &["kyubi", "hello"])
                .is_some_and(|a| a.contains("it failed to start: no commands today"))
        );
        assert_eq!(answer(&registry, &["kyubi", "top", "other"]), None);
    }

    #[test]
    fn the_help_order_comes_from_the_profiles_file() {
        let registry = registry(vec![Box::new(Extra)], "big");
        let help = registry.command(base()).render_help().to_string();
        let top = help.find("top").unwrap_or(usize::MAX);
        let hello = help.find("hello").unwrap_or(0);
        assert!(top < hello, "{help}");
    }

    #[test]
    fn an_empty_profiles_file_works() {
        let registry = Registry::new(Program {
            owners: Default::default(),
            clock: kyubi_collector::engine_ports::system_clock(),
            logs: kyubi_collector::engine_ports::disk(),
            roles: Vec::new(),
            profiles: "",
            profile: "custom",
            installed: None,
        })
        .unwrap_or_else(|e| panic!("{e}"));
        assert!(registry.failed().is_empty());
        let matches = registry
            .command(base())
            .try_get_matches_from(["kyubi", "top", "other"])
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(registry.target(&matches).is_none());
    }

    #[test]
    fn hostile_profiles_text_is_refused_not_run() {
        for text in ["[profiles.x]\ntitle = 1", "roles = \"; rm -rf /\"", "\u{0}"] {
            assert!(
                Registry::new(Program {
                    owners: Default::default(),
                    clock: kyubi_collector::engine_ports::system_clock(),
                    logs: kyubi_collector::engine_ports::disk(),
                    roles: Vec::new(),
                    profiles: text,
                    profile: "x",
                    installed: None,
                })
                .is_err(),
                "{text:?}"
            );
        }
    }

    struct Panics;
    impl Start for Panics {
        fn start(self: Box<Self>, _stop: CancellationToken) -> BoxFuture<BoxFuture<()>> {
            Box::pin(async { panic!("bind exploded") })
        }
    }

    struct FailsLater;
    impl Start for FailsLater {
        fn start(self: Box<Self>, _stop: CancellationToken) -> BoxFuture<BoxFuture<()>> {
            Box::pin(async {
                Ok(Box::pin(async { anyhow::bail!("lost the socket") }) as BoxFuture<()>)
            })
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_service_that_panics_or_fails_is_recorded_and_the_rest_carries_on() {
        let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let stop = CancellationToken::new();
        start(
            "panics".into(),
            Box::new(Panics),
            stop.clone(),
            dir.path().into(),
        )
        .await;
        start(
            "later".into(),
            Box::new(FailsLater),
            stop.clone(),
            dir.path().into(),
        )
        .await;
        for _ in 0..200 {
            if stopped(dir.path()).len() == 2 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        let stopped = stopped(dir.path());
        assert_eq!(
            stopped.get("panics").map(String::as_str),
            Some("it panicked: bind exploded")
        );
        assert_eq!(
            stopped.get("later").map(String::as_str),
            Some("lost the socket")
        );
        clear_health(dir.path());
        assert!(super::stopped(dir.path()).is_empty());
    }
}
