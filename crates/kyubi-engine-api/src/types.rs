//! Plain request and reply values shared by every engine client.
use crate::views::*;
use kyubi_adapter_contract::operations::Snapshot;
use kyubi_core::{Alarm, Envelope, Hash32, LogId};
use serde::{Deserialize, Serialize};
use std::num::{NonZeroU64, NonZeroUsize};

/// One independently granted capability group; grants come from deployment data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Group {
    /// Observe existing engine evidence.
    Look,
    /// Control the runtime lifecycle.
    Run,
    /// Review connection, installation and local preparation changes.
    SetUp,
    /// Review names, mapping and model changes.
    Context,
    /// Submit commands through the existing approval and execution gateway.
    Act,
    /// Review bounded exports, imports and verification jobs.
    MoveData,
}
/// Errors are fixed categories, never vendor, credential or engine diagnostic strings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Error {
    /// No accepted identity.
    #[error("Login required or credential not accepted")]
    Unauthorized,
    /// The role lacks the requested group.
    #[error("Your role does not allow this group")]
    Forbidden,
    /// Bounded caller admission exhausted.
    #[error("Too many calls; try later")]
    TryLater,
    /// Operation exceeds its deadline; no automatic retry is implied.
    #[error("The call did not complete within its time limit")]
    Timeout,
    /// Resource or page budget exceeded.
    #[error("The requested data exceeds the configured limit")]
    Budget,
    /// Invalid JSON or request value.
    #[error("The request is not valid")]
    InvalidRequest,
    /// A reviewed digest is missing, belongs to another caller/group, or expired.
    #[error("Review this exact change before applying it")]
    UnknownReview,
    /// The reviewed version is no longer current.
    #[error("The engine state changed; review again")]
    Conflict,
    /// The required gateway approval or policy was not verified.
    #[error("Separate command approval is required")]
    ApprovalRequired,
    /// A command's signed lifetime has ended.
    #[error("The command has expired")]
    Expired,
    /// Unknown job/resource; also used to hide another caller's jobs.
    #[error("The requested resource was not found")]
    NotFound,
    /// Capability deliberately not implemented/installed.
    #[error("This capability is not available")]
    Unsupported,
    /// Engine unavailable; no raw implementation error crosses the boundary.
    #[error("The engine is unavailable")]
    Unavailable,
    /// Audit handoff refused; changes must not proceed.
    #[error("The engine cannot accept the audit record; the result is not confirmed")]
    AuditUnavailable,
    /// A change refused for a stated reason: a stable code and one plain sentence, never an
    /// engine diagnostic.
    #[error("{0}")]
    Refused(Reason),
}

/// Why a change was refused: a stable code (its name) and one plain sentence a person can act
/// on. Fixed vocabulary, like `Error`; no submitted value or engine diagnostic is carried.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// A naming pattern the syntax settings refuse.
    #[error("The naming pattern is not valid: check its separator and each position.")]
    PatternInvalid,
    /// A position or cell names a level the schema does not have.
    #[error("A position or a value names a level this site's schema does not have.")]
    LevelNotInSchema,
    /// A place value that is empty, too long or holds control characters.
    #[error("A place value is empty, too long or holds characters a value cannot have.")]
    ValueNotPlain,
    /// A chosen tag that neither fits the pattern nor has a proposed place.
    #[error("A chosen tag fits neither the pattern nor a place Kyubi proposed for it.")]
    NotPlaced,
    /// A level every tag needs is empty.
    #[error(
        "A level every tag needs is empty: name a position as it, or give the site's value in set-up."
    )]
    RequiredLevelEmpty,
    /// Tags of one machine give it different machine types.
    #[error("Tags of one machine give it different machine types: give them one.")]
    MachineTypeConflict,
    /// Two tags would get the same place.
    #[error("Two tags would get the same place: change one of them.")]
    PlaceReused,
    /// A place value that is not a valid name.
    #[error("A place value is not a valid name: use letters, digits and hyphens.")]
    NameInvalid,
    /// A tag that is not a configured point of its source.
    #[error("A tag is not a configured point of its source.")]
    PointNotConfigured,
    /// A unit, number or range that is not valid.
    #[error("A unit, number or range is not valid.")]
    ValueInvalid,
    /// A rule of the schema pack refuses the place.
    #[error("The schema's own rules refuse this place.")]
    SchemaRule,
    /// A way of confirming the site does not accept.
    #[error("This way of confirming is not one this site accepts.")]
    EvidenceUnknown,
    /// A way of confirming too weak for the machine type.
    #[error("This way of confirming is too weak for this machine type: choose a stronger one.")]
    EvidenceTooWeak,
    /// A confirmation that needs a change seen in the readings since the question.
    #[error("This way of confirming needs a change seen in the readings since it was asked.")]
    EvidenceNotSeen,
    /// Kyubi's proposal clashes with another tag.
    #[error("Kyubi's proposal clashes with another tag: correct it instead of confirming.")]
    ProposalClash,
    /// A name already confirmed, or a reason missing.
    #[error("This tag's name cannot change that way: it is confirmed, or a reason is missing.")]
    NameState,
    /// More than the site confirms at once.
    #[error("That is more than this site confirms at once: confirm fewer tags.")]
    TooLarge,
    /// A set-up value that is not valid.
    #[error(
        "A set-up value is not valid: names use letters, digits, hyphens and dots, and no field may be empty or hold control characters."
    )]
    SetupValueInvalid,
    /// A set-up step that is not ready.
    #[error("This set-up step is not ready: finish the steps before it first.")]
    SetupNotReady,
    /// A rule's name that is not valid.
    #[error("The rule's name is not a valid name.")]
    RuleNameInvalid,
    /// A rule not in the state the change needs.
    #[error("The rule is not in a state for this change: look at it again.")]
    RuleState,
    /// A rule version that cannot run on this site.
    #[error("This version of the rule cannot run on this site.")]
    RuleCannotRunHere,
    /// A rule version whose tests do not all pass.
    #[error("Not every test of this version passes.")]
    RuleTestsFail,
    /// A rule text that is not valid.
    #[error("The rule's text is not valid.")]
    RuleTextInvalid,
    /// Sites to offer a rule to that are not valid.
    #[error("Name at least one site, each once, with a valid name.")]
    SitesInvalid,
    /// A box with no site yet.
    #[error("This box has no site yet: set one up first.")]
    NoSite,
    /// Text longer than allowed.
    #[error("The text is longer than allowed.")]
    TooLong,
    /// A rule test case that is not valid.
    #[error(
        "A test case is not valid: each needs its own name, a reason and readings in time order."
    )]
    RuleTestInvalid,
    /// A rule that names machines or measures the site does not have.
    #[error("The rule names a machine or a measure this site does not have.")]
    RuleNamesUnknown,
    /// A time span that is not valid or too long.
    #[error("The time span is not valid or longer than allowed.")]
    SpanInvalid,
    /// A file to keep, on a site without data keys yet: files are kept only encrypted.
    #[error(
        "This site has no data keys yet, and files are kept only encrypted: turn on encryption first."
    )]
    NoDataKeys,
    /// A machine kind the site's packs do not define.
    #[error("That kind is not one the site's packs define: choose one of the kinds they list.")]
    KindUnknown,
    /// A word that already names another meaning of the same kind in that language.
    #[error(
        "That word already names another meaning of the same kind in this language: choose another word."
    )]
    WordTaken,
    /// The site's signed words or label settings cannot be read: nothing that needs them runs
    /// on a partial vocabulary.
    #[error(
        "The site's signed words cannot be read: ask the site's administrator to check the words files."
    )]
    WordsUnreadable,
    /// A step that only a security key's signature can take, sent without one.
    #[error("This step needs your security key: touch it and type its PIN when asked.")]
    SignatureNeeded,
    /// A signature that does not check against the signed approval policy in force.
    #[error(
        "Your security key's signature did not check: sign again with a key registered to you."
    )]
    SignatureRefused,
    /// A person with no security key in the signed approval policy.
    #[error(
        "You have no security key registered here yet: register one under Settings, Security keys."
    )]
    NoSecurityKey,
    /// A new key's answer that is not taken (synced passkey, no PIN, another site).
    #[error(
        "That security key was not taken: use a hardware security key with a PIN, not a passkey kept in a phone or a password manager."
    )]
    KeyNotTaken,
    /// A recovery key that does not open this site.
    #[error("That recovery key does not open this site: type the key you were given at set-up.")]
    RecoveryKeyWrong,
    /// A site with no site name, so keys have nothing to sign for.
    #[error(
        "This site has no site name yet: an admin names it on the Kyubi computer, then open Kyubi by that name."
    )]
    NoSiteName,
    /// A policy change already signed by someone and waiting for more.
    #[error(
        "A change to who may approve already waits for admins' signatures: sign or discard it first."
    )]
    PolicyChangeWaiting,
}
impl Reason {
    /// Every reason, for reply budgets and tests.
    pub const ALL: &'static [Self] = &[
        Self::PatternInvalid,
        Self::LevelNotInSchema,
        Self::ValueNotPlain,
        Self::NotPlaced,
        Self::RequiredLevelEmpty,
        Self::MachineTypeConflict,
        Self::PlaceReused,
        Self::NameInvalid,
        Self::PointNotConfigured,
        Self::ValueInvalid,
        Self::SchemaRule,
        Self::EvidenceUnknown,
        Self::EvidenceTooWeak,
        Self::EvidenceNotSeen,
        Self::ProposalClash,
        Self::NameState,
        Self::TooLarge,
        Self::SetupValueInvalid,
        Self::SetupNotReady,
        Self::RuleNameInvalid,
        Self::RuleState,
        Self::RuleCannotRunHere,
        Self::RuleTestsFail,
        Self::RuleTextInvalid,
        Self::SitesInvalid,
        Self::NoSite,
        Self::TooLong,
        Self::RuleTestInvalid,
        Self::RuleNamesUnknown,
        Self::SpanInvalid,
        Self::NoDataKeys,
        Self::KindUnknown,
        Self::WordTaken,
        Self::WordsUnreadable,
        Self::SignatureNeeded,
        Self::SignatureRefused,
        Self::NoSecurityKey,
        Self::KeyNotTaken,
        Self::RecoveryKeyWrong,
        Self::NoSiteName,
        Self::PolicyChangeWaiting,
    ];
}
impl From<Reason> for Error {
    fn from(reason: Reason) -> Self {
        Self::Refused(reason)
    }
}
impl Error {
    /// Complete fixed error vocabulary, also used to admit transport reply budgets.
    pub const ALL: &'static [Self] = &[
        Self::Unauthorized,
        Self::Forbidden,
        Self::TryLater,
        Self::Timeout,
        Self::Budget,
        Self::InvalidRequest,
        Self::UnknownReview,
        Self::Conflict,
        Self::ApprovalRequired,
        Self::Expired,
        Self::NotFound,
        Self::Unsupported,
        Self::Unavailable,
        Self::AuditUnavailable,
    ];
}
/// Validated neutral identity/resource name; deployment bounds its encoded length.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Name(String);
impl Name {
    /// Printable, unambiguous identifier; not a file path or executable.
    pub fn new(value: impl Into<String>) -> Result<Self, Error> {
        let value = value.into();
        if value.is_empty()
            || value == "."
            || value == ".."
            || !value
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
        {
            return Err(Error::InvalidRequest);
        }
        Ok(Self(value))
    }
    /// Original identifier.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
impl TryFrom<String> for Name {
    type Error = Error;
    fn try_from(v: String) -> Result<Self, Error> {
        Self::new(v)
    }
}
impl From<Name> for String {
    fn from(v: Name) -> Self {
        v.0
    }
}
/// Exact reviewed content digest, not an approval token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Digest(pub Hash32);
impl TryFrom<String> for Digest {
    type Error = Error;
    fn try_from(v: String) -> Result<Self, Error> {
        v.parse().map(Self).map_err(|_| Error::InvalidRequest)
    }
}
impl From<Digest> for String {
    fn from(v: Digest) -> Self {
        v.0.to_string()
    }
}
/// A canonical existing log identity, never a filesystem path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct LogName(pub LogId);
impl TryFrom<String> for LogName {
    type Error = Error;
    fn try_from(v: String) -> Result<Self, Error> {
        v.parse().map(Self).map_err(|_| Error::InvalidRequest)
    }
}
impl From<LogName> for String {
    fn from(v: LogName) -> Self {
        v.0.to_string()
    }
}
/// Every call includes an identity authenticated by the composition boundary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Caller {
    /// None only for explicitly configured local anonymous access/refusal auditing.
    pub person: Option<Name>,
    /// The deployment-selected role, never a client-supplied grant list.
    pub role: Option<Name>,
}
impl Caller {
    /// No authenticated principal. Never invent a person for a forged token.
    pub fn anonymous() -> Self {
        Self {
            person: None,
            role: None,
        }
    }
}
/// A bounded page request, never an unbounded log stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadLog {
    /// Engine-owned continuation; None starts at since.
    pub cursor: Option<Name>,
    /// Exact log scope.
    pub log: LogName,
    /// First sequence requested, inclusive.
    pub since: NonZeroU64,
    /// Maximum records; backend must also enforce the supplied byte budget.
    pub limit: NonZeroUsize,
}
/// Budget passed through to the engine; the caller must not receive a larger reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadBudget {
    /// Maximum items in a page or collection in the reply.
    pub items: NonZeroUsize,
    /// Maximum encoded response bytes.
    pub bytes: NonZeroUsize,
    /// Calls this caller may have in flight at once at the door that asks.
    pub calls: NonZeroUsize,
}
/// Group-one queries are observational only, including job progress.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
pub enum LookQuery {
    /// Bounded plant or central site observations.
    Sites {
        /// Last returned box identity; absent starts the page.
        after: Option<Name>,
        /// Maximum sites.
        limit: NonZeroUsize,
    },
    /// Existing operational snapshot, not an inferred healthy state.
    Status {},
    /// Engine health.
    Health {},
    /// Per-reader/destination lag.
    Lag {},
    /// Bounded alarm page.
    Alarms {
        /// Opaque engine-owned continuation.
        after: Option<Name>,
        /// Maximum alarms.
        limit: NonZeroUsize,
    },
    /// Bounded sealed evidence page.
    ReadLog {
        /// Exact requested scope and page.
        query: ReadLog,
    },
    /// Screen numbers from the engine's settings.
    Screens {},
    /// Installed language packs and coverage by concept type.
    LanguagePacks {},
    /// Every meaning's label in the site's language, for every screen: one bounded page at a
    /// time, by number; nothing at all when `known` is still the current version.
    Words {
        /// The last number of the page before; none for the first page.
        after: Option<std::num::NonZeroU32>,
        /// Maximum meanings in this page.
        limit: NonZeroUsize,
        /// The version the asker holds; none when it holds none.
        known: Option<String>,
    },
    /// Bounded wording review table for one exact language.
    LanguageTerms(crate::LanguageTermsQuery),
    /// Wording and evidence for one permanent concept in an exact language.
    LanguageTerm {
        /// Language tag, as stored.
        language: String,
        /// Permanent concept ID.
        id: std::num::NonZeroU32,
    },
    /// Every output's mapping contract, fit, map and pause.
    OutputContracts {},
    /// Every source's inbound contract, map, proposal and the tags it does not read.
    SourceContracts {},
    /// What came in from one source: its newest records as received, before any mapping.
    SourceCameIn {
        /// The source.
        source: String,
    },
    /// What actually landed at one output's target, newest first, bounded and paged.
    OutputArrived {
        /// The output.
        output: String,
        /// The page token a previous answer gave; absent for the newest page.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<String>,
    },
    /// "Will send": what one output's delivering code renders for the newest readings under
    /// `lines` (the map as shown, signed or not), nothing sent; and the fit of those lines.
    OutputPreview {
        /// The output.
        output: String,
        /// The lines, bounded by the output-mapping settings.
        lines: Vec<crate::PreviewLine>,
    },
    /// Sources and whether each is reading.
    Sources {},
    /// Latest reading or declared gap per point.
    Readings {
        /// Optional exact source identity, with source-scoped pagination.
        #[serde(default)]
        source: Option<String>,
        /// Opaque engine-owned continuation.
        after: Option<Name>,
        /// Maximum points.
        limit: NonZeroUsize,
    },
    /// Children of one plant node; None is the top level.
    Plant {
        /// Engine-owned node identity.
        parent: Option<Name>,
        /// Opaque engine-owned continuation.
        after: Option<Name>,
        /// Maximum nodes.
        limit: NonZeroUsize,
    },
    /// Schema-declared owning machines, with no signal leaves.
    Machines {
        /// Engine-owned page continuation.
        after: Option<Name>,
        /// Maximum owners.
        limit: NonZeroUsize,
    },
    /// Confirmed bindings and latest readings under one selected plant node.
    Measures {
        /// Selected node identity.
        parent: Name,
        /// Opaque page continuation.
        after: Option<Name>,
        /// Maximum bound measures.
        limit: NonZeroUsize,
    },
    /// Tags Kyubi is not sure of.
    Unsure {
        /// Opaque engine-owned continuation.
        after: Option<Name>,
        /// Maximum tags.
        limit: NonZeroUsize,
    },
    /// The site's naming pattern read from its tag names (Site › Tags): each position with its
    /// values, how many tags fit, and a page of tags with where each would be placed.
    TagPattern {
        /// The pattern as the person has it on screen; absent: as Kyubi read it.
        #[serde(default)]
        pattern: Option<crate::views::NamePattern>,
        /// Which tags the page lists.
        show: crate::views::TagShow,
        /// Words a listed tag's name or place holds.
        #[serde(default)]
        search: Option<String>,
        /// Opaque engine-owned continuation.
        after: Option<Name>,
        /// Maximum tags.
        limit: NonZeroUsize,
    },
    /// Every tag still to name, grouped to confirm many at once: Sure, Likely groups, Unknown.
    NameGroups {
        /// Most Likely groups and Unknown tags returned (each list).
        limit: NonZeroUsize,
    },
    /// Words the dictionary does not know.
    UnknownWords {
        /// Opaque engine-owned continuation.
        after: Option<Name>,
        /// Maximum words.
        limit: NonZeroUsize,
    },
    /// The set-up draft of the site being set up.
    SetupDraft {},
    /// Who is asking, as the door identified them, and the roles it knows.
    Viewer {},
    /// What the set-up form can offer: schema packs (and later packages).
    SetupChoices {},
    /// A schema pack's structure and one sample signal as published; `levels` when the person
    /// has renamed, added or removed levels.
    SchemaPreview {
        /// The pack.
        pack: String,
        /// The levels as customised, outermost first.
        #[serde(default)]
        levels: Option<Vec<String>>,
        /// The site's name as the person gave it, shown where the pack names its site.
        #[serde(default)]
        site: Option<String>,
    },
    /// Check a schema pack a person wants to upload, read only: its id when a site can use it,
    /// else why not, in plain words. Nothing is kept.
    SchemaCheck {
        /// The pack file's text.
        text: String,
    },
    /// Which provider Ask uses and why it cannot answer.
    AskSetup {},
    /// The packages that came with the program, and the last install of some of them.
    Packages {},
    /// The site's rules, bounded by the page budget.
    Rules {},
    /// What the learning engine learned: each pack's ranges, curve, versions and decisions.
    Learning {},
    /// One rule as Kyubi reads it.
    Rule {
        /// The rule's identity.
        id: Name,
    },
    /// The readings kept between two times, for a rule test copied from a real moment.
    RuleMoment {
        /// From (inclusive).
        from_ms: i64,
        /// To (inclusive).
        to_ms: i64,
    },
    /// The relations waiting for a person.
    LinkProposals {},
    /// The kinds Kyubi proposes for machines from their evidence.
    MachineKindProposals {
        /// Maximum proposals.
        limit: NonZeroUsize,
    },
    /// Unmatched vocabulary evidence waiting for site review.
    KindProposals {},
    /// A sentence read as a relation between two machines, with the packs' words.
    LinkDraft {
        /// The sentence.
        sentence: String,
    },
    /// One machine's relationships and its kind's rules.
    Relationships {
        /// The machine, by its plant node id.
        machine: Name,
    },
    /// Downsampled history of named signals over a range, from the trend read side.
    Trend {
        /// The signals, by exact source identity and address.
        signals: Vec<crate::views::SignalRef>,
        /// Range start, milliseconds since the epoch, inclusive.
        from_ms: i64,
        /// Range end, exclusive.
        to_ms: i64,
        /// About how many points per signal.
        points: NonZeroUsize,
    },
    /// How each source and output is flowing: rates, reconnects and gaps over 24 h, connected
    /// since, what an output sends; from the flows read side and the outputs' own state.
    Flows {},
    /// The sealed log's own account: records by kind, the head, the chain check.
    Kept {},
    /// The health guard: its watches' levels and what it shed.
    Guard {},
    /// Everything the context hub holds about one subject: each claim's decision and the
    /// evidence behind it.
    Why {
        /// A tag (`device<TAB>address`) or an asset (its path).
        subject: crate::views::WhySubject,
    },
    /// Close calls the context hub leaves to a person.
    EvidenceConflicts {
        /// Opaque engine-owned continuation.
        after: Option<Name>,
        /// Maximum conflicts.
        limit: NonZeroUsize,
    },
    /// Check a text against the grammar of a place: its parts, what is wrong, what may come
    /// next at the cursor.
    SyntaxCheck {
        /// The text as typed (bounded by the syntax settings).
        text: String,
        /// The place it is typed in, which names its grammar.
        context: crate::views::SyntaxContext,
        /// Byte offset of the cursor.
        cursor: usize,
    },
    /// Writable points and their limits, requests waiting for approval, last writes.
    Writes {},
    /// Plant documents read into evidence, and passages found for a search.
    Documents {
        /// Words to search the documents' passages for; absent lists documents only.
        #[serde(default)]
        search: Option<String>,
        /// Maximum documents and passages.
        limit: NonZeroUsize,
    },
    /// One kept document as a file a person reads (a PLC program): the machines it describes and
    /// a page of its findings, copies folded, searched.
    DocumentFile {
        /// The document version (SHA-256 of its bytes).
        version: String,
        /// Words every finding shown must hold; absent shows all.
        #[serde(default)]
        search: Option<String>,
        /// Matching findings already shown (the page's start).
        #[serde(default)]
        after: u64,
        /// Maximum machines and findings.
        limit: NonZeroUsize,
    },
    /// One kept document drawn as a diagram by the drawing engine.
    DocumentDrawing {
        /// The document version (SHA-256 of its bytes).
        version: String,
    },
    /// The register map: register proposals with their evidence and state, and kept packs.
    RegisterMap {
        /// Maximum proposals.
        limit: NonZeroUsize,
    },
    /// The site's schemas.
    Schemas {},
    /// One schema and a page of its names.
    Schema {
        /// The schema's id.
        id: Name,
        /// Last name returned; absent starts the page.
        after: Option<String>,
        /// Maximum names.
        limit: NonZeroUsize,
    },
    /// One signal's name in every schema.
    SignalNames {
        /// The signal.
        signal: crate::views::SignalRef,
    },
}
impl LookQuery {
    /// The page size a query asks for, so a transport can refuse one above its budget.
    pub fn limit(&self) -> Option<NonZeroUsize> {
        match self {
            Self::Sites { limit, .. }
            | Self::Alarms { limit, .. }
            | Self::Readings { limit, .. }
            | Self::Plant { limit, .. }
            | Self::Machines { limit, .. }
            | Self::Measures { limit, .. }
            | Self::Unsure { limit, .. }
            | Self::EvidenceConflicts { limit, .. }
            | Self::TagPattern { limit, .. }
            | Self::NameGroups { limit }
            | Self::UnknownWords { limit, .. }
            | Self::Schema { limit, .. }
            | Self::Documents { limit, .. }
            | Self::DocumentFile { limit, .. }
            | Self::MachineKindProposals { limit }
            | Self::RegisterMap { limit }
            | Self::Words { limit, .. } => Some(*limit),
            Self::LanguageTerms(query) => Some(query.limit),
            Self::ReadLog { query } => Some(query.limit),
            // The trend read side applies its own points and signals limits from its settings.
            Self::Trend { .. }
            | Self::DocumentDrawing { .. }
            | Self::Flows {}
            | Self::Kept {}
            | Self::Guard {}
            | Self::Why { .. }
            | Self::SyntaxCheck { .. }
            | Self::Writes {}
            | Self::Status {}
            | Self::Health {}
            | Self::Lag {}
            | Self::Screens {}
            | Self::LanguagePacks {}
            | Self::LanguageTerm { .. }
            | Self::OutputContracts {}
            | Self::SourceContracts {}
            | Self::SourceCameIn { .. }
            | Self::OutputArrived { .. }
            | Self::OutputPreview { .. }
            | Self::Sources {}
            | Self::SetupDraft {}
            | Self::Viewer {}
            | Self::SetupChoices {}
            | Self::SchemaPreview { .. }
            | Self::SchemaCheck { .. }
            | Self::AskSetup {}
            | Self::Packages {}
            | Self::Schemas {}
            | Self::SignalNames { .. }
            | Self::Rules {}
            | Self::Learning {}
            | Self::Rule { .. }
            | Self::RuleMoment { .. }
            | Self::Relationships { .. }
            | Self::KindProposals {}
            | Self::LinkProposals {}
            | Self::LinkDraft { .. } => None,
        }
    }
}
/// A bounded engine-owned page; continuation cannot expose a local path.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Page<T> {
    /// Ordered page values.
    pub items: Vec<T>,
    /// Engine continuation, if more values exist.
    pub next: Option<Name>,
}
/// Engine-observed readiness, separate from HTTP listener availability.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HealthState {
    /// Ready.
    Healthy,
    /// Work continues with a known problem.
    Degraded,
    /// Engine unavailable.
    Unavailable,
}
/// The health response contains no fabricated measurements.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Health {
    /// Observed engine state.
    pub state: HealthState,
    /// Observation time from the engine's clock.
    pub at_ms: i64,
}
/// Lag belongs to the engine's observed reader/destination.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lag {
    /// Reader/resource identity.
    pub reader: Name,
    /// None when the position cannot be established.
    pub records: Option<u64>,
}
/// Canonical evidence, retained byte-for-byte; the engine verifies its source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LogEntry {
    /// Exact canonical envelope bytes.
    pub envelope: Vec<u8>,
}
impl LogEntry {
    /// Capture already sealed evidence; does not append or acknowledge anything.
    pub fn from_envelope(envelope: &Envelope) -> Self {
        Self {
            envelope: envelope.to_bytes(),
        }
    }
}
/// Reuses the existing operational/alarm shapes rather than defining a second engine status.
#[derive(Debug, Clone, PartialEq)]
pub enum LookReply {
    /// Plant or central site observations in the same shape.
    Sites(Page<crate::sites::Site>),
    /// Existing status snapshot.
    Status(Box<Snapshot>),
    /// Engine health.
    Health(Health),
    /// Bounded lag observations.
    Lag(Vec<Lag>),
    /// Bounded alarm page.
    Alarms(Page<Alarm>),
    /// Bounded canonical log evidence.
    Log(Page<LogEntry>),
    /// Screen numbers.
    Screens(ScreenSettings),
    /// Every output's mapping contract.
    OutputContracts(crate::OutputContractsView),
    /// Wording and evidence for one exact language and concept.
    LanguageTerm(crate::LanguageTermView),
    /// Filtered wording review rows.
    LanguageTerms(crate::LanguageTermsPage),
    /// Installed packs with exact wording coverage.
    LanguagePacks(crate::LanguagePacksView),
    /// Every meaning's label in the site's language.
    Words(crate::WordsView),
    /// Every source's inbound contract.
    SourceContracts(crate::SourceContractsView),
    /// What came in from one source.
    SourceCameIn(crate::SourceCameInView),
    /// What landed at one output.
    OutputArrived(crate::OutputArrivedView),
    /// What one output will send.
    OutputPreview(crate::OutputPreviewView),
    /// Sources.
    Sources(SourcesView),
    /// Latest readings.
    Readings(ReadingsView),
    /// Plant tree level.
    Plant(PlantView),
    /// Declared machine inventory.
    Machines(MachinesView),
    /// Confirmed measures for a selected subtree.
    Measures(MeasuresView),
    /// Unsure tags.
    Unsure(UnsureView),
    /// Tags to name, grouped.
    NameGroups(NameGroupsView),
    /// Unknown words.
    UnknownWords(Page<UnknownWord>),
    /// The set-up draft.
    SetupDraft(SetupDraftView),
    /// Who is asking.
    Viewer(ViewerView),
    /// What the set-up form can offer.
    SetupChoices(SetupChoices),
    /// A schema pack's structure and one sample signal as published.
    SchemaPreview(crate::SchemaPreview),
    /// An uploaded schema pack checked.
    SchemaCheck(crate::SchemaCheck),
    /// Ask's setup.
    AskSetup(crate::AskSetupView),
    /// The packages that came with the program.
    Packages(crate::PackagesView),
    /// The site's rules.
    Rules(RulesView),
    /// What the learning engine learned.
    Learning(crate::views::LearningView),
    /// One rule.
    Rule(Box<RuleView>),
    /// Readings to copy into a rule test.
    RuleMoment(crate::views::RuleMomentView),
    /// One machine's relationships.
    Relationships(Box<crate::views::RelationshipsView>),
    /// The site vocabulary inbox.
    KindProposals(crate::views::KindProposalsView),
    /// The relations waiting for a person.
    LinkProposals(crate::views::LinkProposalsView),
    /// The kinds proposed for machines.
    MachineKindProposals(crate::views::MachineKindProposalsView),
    /// A sentence read as a relation.
    LinkDraft(Box<crate::views::LinkDraftView>),
    /// Downsampled history.
    Trend(crate::views::TrendView),
    /// The site's schemas.
    Schemas(crate::SchemasView),
    /// A schema's names.
    Schema(Box<crate::SchemaNamesView>),
    /// A signal in every schema.
    SignalNames(crate::SignalNamesView),
    /// Sources' and outputs' flow.
    Flows(crate::views::FlowsView),
    /// The sealed log's account.
    Kept(crate::views::KeptView),
    /// What the context hub holds about one subject.
    Why(crate::views::WhyView),
    /// The context hub's close calls.
    EvidenceConflicts(crate::views::ConflictsView),
    /// The health guard.
    Guard(crate::views::GuardView),
    /// The site's naming pattern and its tags.
    TagPattern(crate::views::TagPatternView),
    /// A text checked against its place's grammar.
    Syntax(crate::views::SyntaxView),
    /// Writes.
    Writes(crate::views::WritesView),
    /// Documents.
    Documents(crate::views::DocumentsView),
    /// One document as a file a person reads.
    DocumentFile(crate::views::DocumentFileView),
    /// One document drawn as a diagram.
    DocumentDrawing(crate::views::DocumentDrawingView),
    /// The register map.
    RegisterMap(crate::views::RegisterMapView),
}
impl LookReply {
    /// Whether this reply answers `query`'s kind.
    pub fn answers(&self, query: &LookQuery) -> bool {
        matches!(
            (query, self),
            (LookQuery::Sites { .. }, Self::Sites(_))
                | (LookQuery::Status {}, Self::Status(_))
                | (LookQuery::Health {}, Self::Health(_))
                | (LookQuery::Lag {}, Self::Lag(_))
                | (LookQuery::Alarms { .. }, Self::Alarms(_))
                | (LookQuery::ReadLog { .. }, Self::Log(_))
                | (LookQuery::Screens {}, Self::Screens(_))
                | (LookQuery::LanguagePacks {}, Self::LanguagePacks(_))
                | (LookQuery::LanguageTerms(_), Self::LanguageTerms(_))
                | (LookQuery::Words { .. }, Self::Words(_))
                | (LookQuery::LanguageTerm { .. }, Self::LanguageTerm(_))
                | (LookQuery::OutputContracts {}, Self::OutputContracts(_))
                | (LookQuery::SourceContracts {}, Self::SourceContracts(_))
                | (LookQuery::SourceCameIn { .. }, Self::SourceCameIn(_))
                | (LookQuery::OutputArrived { .. }, Self::OutputArrived(_))
                | (LookQuery::OutputPreview { .. }, Self::OutputPreview(_))
                | (LookQuery::Sources {}, Self::Sources(_))
                | (LookQuery::Readings { .. }, Self::Readings(_))
                | (LookQuery::Plant { .. }, Self::Plant(_))
                | (LookQuery::Machines { .. }, Self::Machines(_))
                | (LookQuery::Measures { .. }, Self::Measures(_))
                | (LookQuery::Unsure { .. }, Self::Unsure(_))
                | (LookQuery::TagPattern { .. }, Self::TagPattern(_))
                | (LookQuery::NameGroups { .. }, Self::NameGroups(_))
                | (LookQuery::UnknownWords { .. }, Self::UnknownWords(_))
                | (LookQuery::SetupDraft {}, Self::SetupDraft(_))
                | (LookQuery::Viewer {}, Self::Viewer(_))
                | (LookQuery::SetupChoices {}, Self::SetupChoices(_))
                | (LookQuery::SchemaPreview { .. }, Self::SchemaPreview(_))
                | (LookQuery::SchemaCheck { .. }, Self::SchemaCheck(_))
                | (LookQuery::AskSetup {}, Self::AskSetup(_))
                | (LookQuery::Packages {}, Self::Packages(_))
                | (LookQuery::Rules {}, Self::Rules(_))
                | (LookQuery::Learning {}, Self::Learning(_))
                | (LookQuery::Rule { .. }, Self::Rule(_))
                | (LookQuery::RuleMoment { .. }, Self::RuleMoment(_))
                | (LookQuery::Relationships { .. }, Self::Relationships(_))
                | (LookQuery::KindProposals {}, Self::KindProposals(_))
                | (LookQuery::LinkProposals {}, Self::LinkProposals(_))
                | (
                    LookQuery::MachineKindProposals { .. },
                    Self::MachineKindProposals(_)
                )
                | (LookQuery::LinkDraft { .. }, Self::LinkDraft(_))
                | (LookQuery::Trend { .. }, Self::Trend(_))
                | (LookQuery::Flows {}, Self::Flows(_))
                | (LookQuery::Schemas {}, Self::Schemas(_))
                | (LookQuery::Schema { .. }, Self::Schema(_))
                | (LookQuery::SignalNames { .. }, Self::SignalNames(_))
                | (LookQuery::Kept {}, Self::Kept(_))
                | (LookQuery::Guard {}, Self::Guard(_))
                | (LookQuery::Why { .. }, Self::Why(_))
                | (
                    LookQuery::EvidenceConflicts { .. },
                    Self::EvidenceConflicts(_)
                )
                | (LookQuery::SyntaxCheck { .. }, Self::Syntax(_))
                | (LookQuery::Writes {}, Self::Writes(_))
                | (LookQuery::Documents { .. }, Self::Documents(_))
                | (LookQuery::DocumentFile { .. }, Self::DocumentFile(_))
                | (LookQuery::DocumentDrawing { .. }, Self::DocumentDrawing(_))
                | (LookQuery::RegisterMap { .. }, Self::RegisterMap(_))
        )
    }
    /// Items in the reply's list or page.
    pub fn items(&self) -> usize {
        match self {
            Self::Status(s) => s.sources.len().max(s.faces.len()),
            Self::Sites(p) => p.items.len(),
            Self::Alarms(p) => p.items.len(),
            Self::Lag(p) => p.len(),
            Self::Log(p) => p.items.len(),
            Self::Sources(v) => v.sources.len().max(v.overview.outputs.len()),
            Self::Readings(v) => v.page.items.len(),
            Self::Plant(v) => v.page.items.len(),
            Self::Machines(v) => v.page.items.len(),
            Self::Measures(v) => v.page.items.len(),
            Self::Unsure(v) => v.page.items.len().max(v.columns.len()),
            Self::NameGroups(v) => v.likely.len().max(v.unknown.len()),
            Self::UnknownWords(p) => p.items.len(),
            Self::Viewer(v) => v.roles.len(),
            Self::SetupChoices(v) => v.schemas.len(),
            Self::SchemaPreview(v) => v.tree.levels.len().max(v.tree.machine_types.len()),
            Self::SchemaCheck(_) => 1,
            Self::Rules(v) => v.items.len(),
            Self::Learning(v) => v.packs.len(),
            Self::Rule(v) => v.versions.len().max(v.sites.len()),
            Self::RuleMoment(v) => v.readings.len(),
            Self::Relationships(v) => v.has_part.len().max(v.rules.len()),
            Self::KindProposals(v) => v.items.len(),
            Self::LinkProposals(v) => v.items.len(),
            Self::MachineKindProposals(v) => v.items.len(),
            Self::LinkDraft(_) => 1,
            Self::Trend(v) => v.series.len(),
            Self::Flows(v) => v.sources.len().max(v.outputs.len()),
            Self::Schemas(v) => v.items.len(),
            Self::Schema(v) => v.page.items.len(),
            Self::SignalNames(v) => v.names.len(),
            Self::Kept(v) => v.kinds.len(),
            Self::Guard(v) => v.watches.len().max(v.actions.len()),
            Self::Why(v) => v.claims.len(),
            Self::EvidenceConflicts(v) => v.page.items.len(),
            Self::Syntax(v) => v.suggestions.len().max(v.diagnostics.len()),
            Self::TagPattern(v) => v.rows.items.len().max(v.positions.len()),
            Self::Writes(v) => v.points.len().max(v.waiting.len()).max(v.last.len()),
            Self::AskSetup(v) => v.owner_steps.len().max(v.upload_types.len()),
            Self::Packages(v) => v.bundled.len().max(v.last.len()),
            Self::Documents(v) => v.documents.len().max(v.passages.len()),
            Self::DocumentFile(v) => v.findings.len().max(v.machines.len()),
            Self::DocumentDrawing(v) => v.nodes.len().max(v.ties.len()),
            Self::LanguagePacks(v) => v.packs.len(),
            Self::Words(v) => v.words.len(),
            Self::LanguageTerms(v) => v.items.len(),
            Self::LanguageTerm(v) => v
                .wording
                .as_ref()
                .map_or(1, |w| 1 + w.synonyms.len() + w.provenance.len()),
            Self::OutputContracts(v) => v.outputs.len(),
            Self::SourceContracts(v) => v.sources.len(),
            Self::SourceCameIn(v) => v.items.len(),
            Self::OutputArrived(v) => v.items.len(),
            Self::OutputPreview(v) => v.items.len(),
            Self::RegisterMap(v) => v.proposals.len(),
            Self::Health(_) | Self::Screens(_) | Self::SetupDraft(_) => 0,
        }
    }
}
/// A reference to engine-owned candidate data; never an arbitrary local file path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Artifact {
    /// Engine-owned resource.
    pub id: Name,
    /// Exact content digest reviewed.
    pub digest: Digest,
}
/// Engine-owned review result, scoped to its caller/group, version and expiry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Review {
    /// Exact proposal digest.
    pub digest: Digest,
    /// Exclusive engine-clock expiry.
    pub expires_at_ms: i64,
    /// Existing sealed approvals still required before applying.
    pub approval_required: bool,
    /// Stable request identity for a reviewed write, available before handing it off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command_id: Option<String>,
    /// What the person signs with their security key to apply this review; none when the
    /// change needs no signature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signing: Option<Box<crate::Signing>>,
}
/// Reviews that need long work return an engine-owned handle too.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", content = "value", rename_all = "snake_case")]
pub enum ReviewResult {
    /// Exact review is ready; this is still not an approval.
    Ready(Review),
    /// Progress and the eventual review result belong to the engine.
    Job(JobHandle),
}
/// An existing approval record, which the engine must resolve and verify itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApprovalRef {
    /// Approval's existing log.
    pub log: LogName,
    /// Existing sequence, never a caller assertion of approval.
    pub sequence: NonZeroU64,
}
/// Apply is distinct from review. Knowledge of a digest never authorizes execution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Apply {
    /// Caller/group/version-bound reviewed digest.
    pub digest: Digest,
    /// References, not signatures/permissions minted by the door.
    pub approvals: Vec<ApprovalRef>,
    /// The person's own security key's answer to the review's signing challenge (the door
    /// mints nothing; the write gateway verifies it against the signed approval policy).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature: Option<crate::KeyAnswer>,
}
/// Runtime changes remain segregated from setup and commands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
pub enum RunChange {
    /// Start an existing reviewed profile.
    Start {
        /// Engine profile.
        profile: Name,
    },
    /// Stop an existing runtime instance.
    Stop {
        /// Engine instance.
        instance: Name,
    },
    /// Reload an existing candidate.
    Reload {
        /// Candidate data.
        candidate: Artifact,
    },
}
/// Setup resource categories; values/configuration remain engine-owned artifacts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SetupResource {
    /// Connections.
    Connections,
    /// Installed packages.
    Adapters,
    /// Deployment settings.
    Settings,
    /// Certificate preparation/trust.
    Certificates,
    /// The set-up draft of the site being set up.
    Draft,
}
/// Setup proposal; no direct connect/install/trust operation is exposed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetupChange {
    /// Resource category.
    pub resource: SetupResource,
    /// Exact engine-owned candidate: for an edit, the draft view it was made on.
    pub candidate: Artifact,
    /// A person's edit on that draft; None for a prepared candidate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edit: Option<crate::SetupEdit>,
}
/// Context resource categories, independent of vocabularies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContextResource {
    /// Names.
    Names,
    /// Mapping.
    Mapping,
    /// Plant model.
    Model,
}
/// Context proposal; no vocabulary or schema is embedded in this boundary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContextChange {
    /// Category.
    pub resource: ContextResource,
    /// Exact candidate: for an edit, the view it was made on, so a stale view is refused.
    pub candidate: Artifact,
    /// A person's edit on that view; None for a prepared candidate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edit: Option<crate::MappingEdit>,
    /// A relation between two machines proposed or decided (resource Model, candidate
    /// `relationships` with the proposals' digest).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relationship: Option<RelationshipChange>,
    /// A changed register (`registers.change.<id>`): its name and point as the person set them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub register: Option<RegisterEdit>,
    /// Wording decision on the selected dictionary revision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<crate::LanguageDecision>,
}
/// A relation between two machines: proposed by a person (it waits as a decision), then
/// approved (sealed as a confirmed relation in the context hub, with who) or turned down.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
pub enum RelationshipChange {
    /// Propose `from` `relation` `to` ("Pump 1 feeds Tank 2"); the relation is one the packs
    /// declare.
    ProposeRelationship {
        /// The first machine.
        from: Name,
        /// The pack's relation id.
        relation: String,
        /// The second machine.
        to: Name,
        /// Why, in the person's words.
        why: String,
    },
    /// Propose removing a confirmed relation; it waits for a person like a proposal.
    RemoveRelationship {
        /// The first machine.
        from: Name,
        /// The pack's relation id.
        relation: String,
        /// The second machine.
        to: Name,
        /// Why, in the person's words.
        why: String,
    },
    /// Approve or turn down a waiting proposal (an addition or a removal).
    DecideRelationship {
        /// The proposal.
        proposal: Name,
        /// Approve it (else turn it down).
        approve: bool,
        /// Why it is turned down: one of the reasons the decision data lists for a link
        /// (`context/decisions/reasons.toml`), and anything the reason does not say.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        because: Option<Because>,
    },
}
/// Why a person answered no.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Because {
    /// The reason's id.
    pub reason: String,
    /// Anything the reason does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}
/// A person's change to a proposed register.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegisterEdit {
    /// The point's name.
    pub name: String,
    /// The point: `table/register/type[/order]`, then `scale n`, `unit u`, `k=meaning`.
    pub point: String,
}
/// What a register-map change asks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegisterDecision {
    /// Confirm, change or decline one proposal (document version, line, action).
    Decide {
        /// The document version.
        version: String,
        /// The proposal's line.
        line: u32,
        /// `confirm`, `change` or `decline`.
        action: &'static str,
    },
    /// Keep the confirmed registers as a device-profile pack of this name.
    KeepPack {
        /// The pack's name.
        name: String,
    },
}
impl ContextChange {
    /// Distinguish a language change from other signed model changes and reject mixed payloads.
    pub fn language_decision(&self) -> Result<Option<&crate::LanguageDecision>, Error> {
        let is_dictionary = self.candidate.id.as_str() == "languages";
        match (&self.language, is_dictionary) {
            (None, false) => Ok(None),
            (Some(decision), true)
                if self.resource == ContextResource::Model
                    && self.edit.is_none()
                    && self.register.is_none()
                    && self.relationship.is_none() =>
            {
                Ok(Some(decision))
            }
            _ => Err(Error::InvalidRequest),
        }
    }

    /// A register-map change: a prepared Model candidate named `registers.confirm.<id>`,
    /// `registers.change.<id>`, `registers.decline.<id>` (`<id>` is `<version>.<line>`) or
    /// `registers.keep-pack.<name>`.
    pub fn register_decision(&self) -> Option<RegisterDecision> {
        if self.resource != ContextResource::Model {
            return None;
        }
        let id = self.candidate.id.as_str().strip_prefix("registers.")?;
        if let Some(name) = id.strip_prefix("keep-pack.") {
            return (!name.trim().is_empty()).then(|| RegisterDecision::KeepPack {
                name: name.to_owned(),
            });
        }
        let (action, rest) = id.split_once('.')?;
        let action = match action {
            "confirm" => "confirm",
            "change" => "change",
            "decline" => "decline",
            _ => return None,
        };
        let (version, line) = rest.split_once('.')?;
        (version.len() == 64 && version.bytes().all(|b| b.is_ascii_hexdigit())).then_some(())?;
        Some(RegisterDecision::Decide {
            version: version.to_owned(),
            line: line.parse().ok()?,
            action,
        })
    }
    /// A confirm or decline of a document version's findings: a prepared Model candidate named
    /// `documents.confirm.<version>` or `documents.decline.<version>`; the version and whether
    /// it confirms.
    pub fn document_decision(&self) -> Option<(String, bool)> {
        if self.resource != ContextResource::Model {
            return None;
        }
        let id = self.candidate.id.as_str();
        let (confirmed, version) = if let Some(v) = id.strip_prefix("documents.confirm.") {
            (true, v)
        } else {
            (false, id.strip_prefix("documents.decline.")?)
        };
        (version.len() == 64 && version.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| (version.to_owned(), confirmed))
    }

    /// A site rule proposed from confirmed kinds, confirmed or declined
    /// (`kinds.rule.confirm.<code>` / `kinds.rule.decline.<code>`, resource Model).
    pub fn kind_rule_decision(&self) -> Option<(String, bool)> {
        if self.resource != ContextResource::Model {
            return None;
        }
        let id = self.candidate.id.as_str();
        let (confirmed, code) = if let Some(c) = id.strip_prefix("kinds.rule.confirm.") {
            (true, c)
        } else {
            (false, id.strip_prefix("kinds.rule.decline.")?)
        };
        (!code.is_empty() && code.chars().all(|c| c.is_ascii_alphabetic()))
            .then(|| (code.to_ascii_uppercase(), confirmed))
    }

    /// The machine whose proposed kind a person declines (`kinds.decline.<machine>`, resource
    /// Model, on the proposals' digest).
    pub fn kind_decline(&self) -> Option<Name> {
        if self.resource != ContextResource::Model {
            return None;
        }
        Name::new(self.candidate.id.as_str().strip_prefix("kinds.decline.")?).ok()
    }
}
/// Data movement uses reviewed engine-owned artifacts and existing log identities.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
pub enum MoveChange {
    /// Export a bounded range to an existing destination.
    Export {
        /// Existing evidence scope.
        query: ReadLog,
        /// Engine-owned destination.
        destination: Name,
    },
    /// Import already supplied evidence.
    Import {
        /// Exact candidate.
        candidate: Artifact,
    },
    /// Verify an existing log through an engine-owned job.
    Verify {
        /// Existing log.
        log: LogName,
    },
}
/// Handle for engine-owned work. Dropping the caller never cancels it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JobHandle {
    /// Engine-owned identity, scoped to the requesting caller.
    pub id: Name,
}
/// Bounded progress, never a door-owned task or progress history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
pub enum Progress {
    /// Queued by engine.
    Queued,
    /// Units completed; total may not be known.
    Running {
        /// Completed units.
        completed: u64,
        /// Known total, if any.
        total: Option<u64>,
    },
    /// Engine completed the job.
    Complete {
        /// Optional engine-owned result artifact.
        result: Option<Artifact>,
    },
    /// Typed failure; no raw diagnostics.
    Failed {
        /// Fixed cause.
        error: Error,
    },
}
/// Audit phase, without submitted documents, tokens or credential references.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// Review proposal.
    Review,
    /// Apply exact review.
    Apply,
    /// Read/progress query.
    Read,
    /// Boundary rejected input before a caller could be identified.
    Transport,
}
/// Audit decisions handed to the engine; the door keeps no audit log/buffer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case", deny_unknown_fields)]
pub enum AuditDecision {
    /// An authenticated change request is about to be submitted.
    ChangeRequested,
    /// A fixed refusal, including parser/admission failures.
    Refused {
        /// Fixed reason only.
        error: Error,
    },
}
/// Every change attempt and refusal is qualified by the known identity, never raw submitted data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Audit {
    /// Authenticated identity, or explicit unknown principal.
    pub caller: Caller,
    /// None if no route/group was established.
    pub group: Option<Group>,
    /// Read/review/apply/transport phase.
    pub phase: Phase,
    /// Decision without submitted bytes.
    pub decision: AuditDecision,
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod register_decision_tests {
    use super::*;

    fn change(id: &str) -> ContextChange {
        ContextChange {
            resource: ContextResource::Model,
            candidate: Artifact {
                id: Name::new(id).unwrap(),
                digest: serde_json::from_value(serde_json::json!("ab".repeat(32))).unwrap(),
            },
            edit: None,
            relationship: None,
            language: None,
            register: None,
        }
    }

    #[test]
    fn register_changes_name_their_proposal_or_pack() {
        let v = "cd".repeat(32);
        assert_eq!(
            change(&format!("registers.confirm.{v}.7")).register_decision(),
            Some(RegisterDecision::Decide {
                version: v.clone(),
                line: 7,
                action: "confirm"
            })
        );
        assert_eq!(
            change("registers.keep-pack.EXAMPLE-EM3").register_decision(),
            Some(RegisterDecision::KeepPack {
                name: "EXAMPLE-EM3".into()
            })
        );
        for bad in [
            format!("registers.erase.{v}.7"),
            "registers.confirm.abc.7".to_owned(),
            format!("registers.confirm.{v}.x"),
            "documents.confirm.x".to_owned(),
        ] {
            assert_eq!(change(&bad).register_decision(), None, "{bad}");
        }
        let mut mapping = change(&format!("registers.confirm.{v}.7"));
        mapping.resource = ContextResource::Mapping;
        assert_eq!(mapping.register_decision(), None);
    }
}
