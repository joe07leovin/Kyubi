//! Registration and runtime interfaces for optional program roles.
use kyubi_context::ports::WorkbookFormat;
use kyubi_credentials::CredentialProvider;
use std::{
    collections::BTreeMap,
    future::Future,
    path::{Path, PathBuf},
    pin::Pin,
    sync::Arc,
};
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
    pub definitions: Arc<kyubi_site_log::Writing>,
    /// The site's learning log, one writer at a time.
    pub learning: Arc<kyubi_site_log::Writing>,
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

type CommandRunner<T> = dyn Fn(&Context, T) -> anyhow::Result<()> + Send + Sync;

/// [`Commands`] from a `clap` derive enum and the function that runs it.
pub struct Group<T> {
    parent: Vec<String>,
    behaviour: fn(&str) -> Behaviour,
    run: Box<CommandRunner<T>>,
}

impl<T> Group<T> {
    /// Top-level commands, prepared the default way.
    pub fn new(run: impl Fn(&Context, T) -> anyhow::Result<()> + Send + Sync + 'static) -> Self {
        Self {
            parent: Vec::new(),
            behaviour: |_| Behaviour::default(),
            run: Box::new(run),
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
        log: &kyubi_site_log::Writing,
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
        log: &kyubi_site_log::Writing,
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
        log: &kyubi_site_log::Writing,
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
    /// Ports with only these workbook formats (tests, and a program with no roles).
    pub fn with_formats(formats: Vec<Arc<dyn WorkbookFormat>>) -> Self {
        Self {
            formats,
            ..Self::default()
        }
    }

    /// Assemble capabilities and missing-role messages from the registry.
    pub fn new(
        formats: Vec<Arc<dyn WorkbookFormat>>,
        terminal: Option<Arc<dyn Terminal>>,
        rule_book: Option<Arc<dyn RuleBook>>,
        rule_ask: Option<Arc<dyn RuleAsk>>,
        hints: BTreeMap<String, String>,
    ) -> Self {
        Self {
            formats,
            terminal,
            rule_book,
            rule_ask,
            hints,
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

/// Host operations for starting services on this machine.
pub trait Launch: Send + Sync {
    /// Validate the filesystem before opening the WAL.
    fn check_filesystem(&self, path: &Path) -> anyhow::Result<String>;
    /// Cancel when the process receives its shutdown signal.
    fn stop_on_signal(&self, stop: CancellationToken) -> Pin<Box<dyn Future<Output = ()> + Send>>;
}

/// Read a site's installed source configuration.
pub trait ConnectionExport: Send + Sync {
    /// Return the candidate used by the connections export command.
    fn exported(
        &self,
        config: &Path,
    ) -> anyhow::Result<kyubi_adapter_contract::installed_sources::SourceCandidate>;
}

/// Read the mapping snapshot already captured by the caller.
pub trait CapturedMapping: Send + Sync {
    /// Decode the captured rows under the site's input limit.
    fn captured_rows(
        &self,
        path: &Path,
        schema: &kyubi_context::mapping_schema::MappingSchema,
        limit: std::num::NonZeroUsize,
    ) -> anyhow::Result<Vec<kyubi_context::mapping_rules::RawMappingRow>>;
}

/// One level of the plant tree.
#[derive(Default, serde::Serialize)]
pub struct Node {
    /// The level's id from the schema pack and its segment; not part of `model show --json`.
    #[serde(skip)]
    pub level: (String, String),
    /// Exact bound tags in this subtree; shared by the screen projection.
    #[serde(skip)]
    pub bindings: Vec<(String, String)>,
    /// Exact bound tags of this level's own details.
    #[serde(skip)]
    pub detail_bindings: Vec<(String, String)>,
    /// The machine type, when the level is equipment.
    pub class: Option<String>,
    /// The signals at this level, as `model show` prints them.
    pub details: Vec<String>,
    /// The levels below, by segment.
    pub children: BTreeMap<String, Node>,
}

use kyubi_adapter_contract::{
    adapter_capabilities::DiscoveredChannel, installed_sources::SourceCandidate,
};
use kyubi_context::{
    mapping_rules::RawMappingRow, mapping_schema::MappingSchema, mapping_workbook::RuleLine,
    schema_pack::Engine,
};
use kyubi_core::{KindOwners, SourceChannel, TimestampMs};

/// Operations used by the screen for mapping.
pub trait Mapping: Send + Sync {
    /// Browse the built-in demo plant for its mapping catalog.
    fn demo_channels(&self) -> anyhow::Result<Vec<SourceChannel>>;
    /// Read the captured site naming rules.
    fn stored_rules(&self, schema: &MappingSchema, path: &Path) -> anyhow::Result<Vec<RuleLine>>;
    /// Build the model tree from the captured mapping.
    fn model(
        &self,
        rows: Vec<RawMappingRow>,
        configured: &[SourceChannel],
        engine: &Engine,
    ) -> anyhow::Result<Model>;
    /// Check a proposed mapping and write diagnostics.
    fn check(
        &self,
        ports: &RolePorts,
        config: &Path,
        file: &Path,
        demo: bool,
        problems: &mut dyn std::io::Write,
    ) -> anyhow::Result<()>;
    /// Commit an approved mapping with the supplied identity and clock.
    fn apply_mapping(
        &self,
        ports: &RolePorts,
        config: &Path,
        file: &Path,
        demo: bool,
        by: Option<String>,
        now: fn() -> TimestampMs,
    ) -> anyhow::Result<()>;
}

/// Limits and selection for probing one configured connection.
pub struct Probe<'a> {
    /// Connection selected from the reviewed candidate.
    pub id: &'a str,
    /// Request channel discovery when supported by the adapter.
    pub browse: bool,
    /// Maximum number of preview readings kept.
    pub keep: usize,
}

/// Operations used by the screen for setup.
pub trait Setup: ConnectionExport {
    /// Add the installed package to a draft.
    fn add_connection(
        &self,
        config: &Path,
        candidate: &mut SourceCandidate,
        adapter: &str,
        version: &str,
        id: &str,
    ) -> anyhow::Result<()>;
    /// Review, test and apply the signed draft.
    fn apply_candidate(
        &self,
        config: &Path,
        candidate: SourceCandidate,
        text: String,
        owners: &KindOwners,
        by: &str,
    ) -> anyhow::Result<String>;
    /// Test or browse one installed connection and return its newest readings.
    fn probe(
        &self,
        config: &Path,
        candidate: SourceCandidate,
        text: String,
        owners: &KindOwners,
        request: Probe<'_>,
        on_found: &mut (dyn FnMut(&DiscoveredChannel) -> bool + Send),
    ) -> anyhow::Result<Vec<kyubi_engine_api::SeenReading>>;
    /// Verify that a retained connection draft has already been applied.
    fn retained_guard(&self, config: &Path, store: &Path) -> anyhow::Result<Option<String>>;
    /// Check that the site's secret store opens before accepting a draft edit.
    fn check_secrets(&self, config: &Path) -> anyhow::Result<()>;
    /// Store or remove one named secret.
    fn change_secret(&self, config: &Path, name: &str, value: Option<&str>) -> anyhow::Result<()>;
}

/// Services required by the screen, provided by the program.
pub trait ScreenHost: Mapping + Setup {
    /// Build the program command tree for help.
    fn command(&self) -> clap::Command;
}

/// The plant tree of the current mapping and the tags left out of it.
#[derive(Default, serde::Serialize)]
pub struct Model {
    /// The top levels, by segment.
    pub nodes: BTreeMap<String, Node>,
    /// Tags answered No.
    pub declined: usize,
    /// Tags answered Not sure.
    pub not_sure: usize,
    /// Tags the mapping does not name.
    pub not_in_mapping: usize,
}

impl Model {
    /// Total channels outside the mapped model.
    pub fn unmapped(&self) -> usize {
        self.declined + self.not_sure + self.not_in_mapping
    }
}
