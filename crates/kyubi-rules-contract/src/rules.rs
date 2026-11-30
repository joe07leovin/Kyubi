//! Frozen rules contracts (design v1.4, sections 4.8 and 8).
//! No clock, evaluator, log writer or delivery is owned by these types.
mod wire;
use kyubi_core::{DecodeError, Decoder, EdgeId, Encoder, Hash32, LogId, Record, RecordRef};
use wire::{Wire, invalid};

/// A rules contract that is not met: the refusal, the action parameters' parser cause, or a
/// value the core refuses.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RulesError {
    /// A frozen rules contract was violated.
    #[error("invalid rules contract: {reason}")]
    Invalid {
        /// Which frozen rule was broken, as a value callers can match on.
        reason: Refusal,
    },
    /// Retains the parser cause for rules action parameters.
    #[error("{0}")]
    Json(#[from] JsonCause),
    /// A value the core refuses (an identifier, a reference).
    #[error("{0}")]
    Value(#[from] kyubi_core::ValueError),
    /// The record could not be sealed as its kind.
    #[error("{0}")]
    Sealed(#[from] DecodeError),
}

/// A rules refusal inside a stored body: the core carries it as its owner's reason, in words.
impl From<RulesError> for DecodeError {
    fn from(error: RulesError) -> Self {
        match error {
            RulesError::Sealed(error) => error,
            other => DecodeError::InvalidValue(kyubi_core::ValueError::RefusedByOwner {
                kind: "rules".into(),
                reason: other.to_string(),
            }),
        }
    }
}

/// Matchable frozen-contract refusal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    /// Evidence must be sealed in its designated log.
    #[error("rules evidence belongs in its own log")]
    LogKind,
    /// f64 must be finite.
    #[error("f64 must be finite")]
    NonFinite,
    /// list count exceeds remaining frame.
    #[error("list count exceeds remaining frame")]
    ListCount,
    /// rules frame exceeds 16 MiB.
    #[error("rules frame exceeds 16 MiB")]
    FrameBudget,
    /// not a rules record type.
    #[error("not a rules record type")]
    RecordType,
    /// result revision must be positive.
    #[error("result revision must be positive")]
    Revision,
    /// invalid input lineage sequence/count.
    #[error("invalid input lineage sequence/count")]
    Lineage,
    /// principal exceeds 128 bytes.
    #[error("principal exceeds 128 bytes")]
    PrincipalBudget,
    /// parameters exceed 1 MiB.
    #[error("parameters exceed 1 MiB")]
    ParametersBudget,
    /// action parameters are not canonical JSON.
    #[error("action parameters are not canonical JSON")]
    CanonicalJson,
    /// definition version must be positive.
    #[error("definition version must be positive")]
    DefinitionVersion,
    /// binding version must be positive.
    #[error("binding version must be positive")]
    BindingVersion,
    /// list keys must be sorted and unique.
    #[error("list keys must be sorted and unique")]
    Ordering,
    /// A bounded identifier is too long.
    #[error("identifier exceeds length limit")]
    IdentifierLength,
    /// Stored digest differs from its encoded payload.
    #[error("stored definition hash or digest does not match its bytes")]
    DigestMismatch,
    /// An asked sentence or a reason is longer than allowed.
    #[error("asked sentence or reason exceeds 4096 bytes")]
    AskedBudget,
}

/// Capability label for rules evidence.
pub const LABEL: &str = "rules-records";
/// Immutable representation version.
pub const VERSION: &str = "1";
/// Frozen maximum sealed frame size, including envelope overhead.
pub const MAX_FRAME_BYTES: usize = 16 * 1024 * 1024;
/// Frozen maximum canonical action parameters size.
pub const MAX_PARAMETERS_BYTES: usize = 1024 * 1024;
/// Frozen actor identifier length.
pub const MAX_PRINCIPAL_BYTES: usize = 128;
/// The longest asked sentence or decision reason kept with a rule version.
pub const MAX_ASKED_BYTES: usize = 4096;

/// Finite IEEE-754 value with a unique positive-zero representation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Finite(u64);
impl Finite {
    /// Normalize negative zero and refuse non-finite numbers.
    /// # Errors
    /// Returns a contract error for NaN or either infinity.
    pub fn new(value: f64) -> Result<Self, RulesError> {
        if !value.is_finite() {
            return Err(invalid(Refusal::NonFinite));
        }
        Ok(Self(if value == 0.0 { 0 } else { value.to_bits() }))
    }
    /// Recover the exact finite number.
    pub fn get(self) -> f64 {
        f64::from_bits(self.0)
    }
}
/// Opaque length-prefixed bytes; not a list of integers.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Bytes(pub Vec<u8>);

macro_rules! identifier {
    ($name:ident, $limit:expr, $doc:literal) => {
        #[doc=$doc]
        #[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(String);
        impl $name {
            /// Maximum encoded ASCII length, frozen by the specification.
            pub const MAX_LEN: usize = $limit;
            /// Validate the EdgeId grammar with this identifier's narrower bound.
            /// # Errors
            /// Refuses empty, overlong or malformed identifiers.
            pub fn new(value: impl Into<String>) -> Result<Self, RulesError> {
                let value = value.into();
                if value.len() > Self::MAX_LEN {
                    return Err(invalid(Refusal::IdentifierLength));
                }
                EdgeId::new(value.clone())?;
                Ok(Self(value))
            }
            /// Stable identifier text.
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }
        impl Wire for $name {
            fn put(&self, enc: &mut Encoder) {
                enc.text(&self.0);
            }
            fn get(dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
                Ok(Self::new(dec.text()?)?)
            }
        }
    };
}
identifier!(
    SiteId,
    32,
    "Commissioned site identity, shared by the site's boxes."
);
identifier!(
    RuleId,
    48,
    "Stable rule identity, independent of its definition version."
);

macro_rules! enumeration {
    ($name:ident { $($variant:ident = $code:literal),+ $(,)? }) => {
        #[doc=concat!(stringify!($name), " codes frozen by section 8.")]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        #[repr(u8)]
        pub enum $name { $(#[doc=stringify!($variant)] $variant = $code),+ }
        impl Wire for $name {
            fn put(&self, enc: &mut Encoder) { enc.u8(*self as u8); }
            fn get(dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
                dec.code(stringify!($name), |code| match code { $($code => Some(Self::$variant),)+ _ => None })
            }
        }
    }
}
enumeration!(Truth { False=1, True=2, Unknown=3 });
enumeration!(ResultTruth { False=1, True=2, Unknown=3, NotFlag=4 });
enumeration!(Quality { Good=1, Uncertain=2 });
enumeration!(TimeSource { Origin=1, Wall=2, BackfillOrigin=3, Mixed=4 });
enumeration!(SkipReason { AfterClose=1, UnitRefused=2, QualityRefused=3, OutsideBinding=4 });
// Additive action outcomes preserve the original four health-state encodings.
enumeration!(HealthState { Ok=1, InputsUnavailable=2, Lagging=3, Refused=4,
    ActionCooldown=5, ActionBudget=6, ActionExpired=7 });
enumeration!(IncidentKind { Enter=1, Exit=2, Confirmed=3, Retracted=4 });
enumeration!(BudgetScope { Rule=1, Target=2, Site=3 });

/// A semantic value; unit aliases are resolved by the pack before construction.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Value {
    /// No known value.
    Unknown,
    /// A truth value; carries no unit, unlike `Quantity` and `Integer`.
    Bool(bool),
    /// Finite number and canonical UCUM code.
    Quantity(Finite, String),
    /// Exact count and canonical UCUM code, including above 2^53.
    Integer(i64, String),
    /// Text with no unit.
    Text(String),
    /// Stable thing identity.
    Thing(String),
}
impl Wire for Value {
    fn put(&self, enc: &mut Encoder) {
        match self {
            Self::Unknown => {
                enc.u8(1);
            }
            Self::Bool(v) => {
                enc.u8(2);
                v.put(enc);
            }
            Self::Quantity(v, u) => {
                enc.u8(3);
                v.put(enc);
                u.put(enc);
            }
            Self::Integer(v, u) => {
                enc.u8(4);
                v.put(enc);
                u.put(enc);
            }
            Self::Text(v) => {
                enc.u8(5);
                v.put(enc);
            }
            Self::Thing(v) => {
                enc.u8(6);
                v.put(enc);
            }
        }
    }
    fn get(dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        Ok(match dec.u8()? {
            1 => Self::Unknown,
            2 => Self::Bool(Wire::get(dec)?),
            3 => Self::Quantity(Wire::get(dec)?, Wire::get(dec)?),
            4 => Self::Integer(Wire::get(dec)?, Wire::get(dec)?),
            5 => Self::Text(Wire::get(dec)?),
            6 => Self::Thing(Wire::get(dec)?),
            code => {
                return Err(DecodeError::UnknownCode {
                    field: "rules Value",
                    code,
                });
            }
        })
    }
}
/// Tagged instance identity: even a thing named `*` cannot mean across.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum InstanceKey {
    /// Stable thing id.
    Thing(String),
    /// One aggregate instance.
    Across,
}
impl Wire for InstanceKey {
    fn put(&self, enc: &mut Encoder) {
        match self {
            Self::Thing(id) => {
                enc.u8(1).text(id);
            }
            Self::Across => {
                enc.u8(2);
            }
        }
    }
    fn get(dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        match dec.u8()? {
            1 => Ok(Self::Thing(dec.text()?.into())),
            2 => Ok(Self::Across),
            code => Err(DecodeError::UnknownCode {
                field: "instance key",
                code,
            }),
        }
    }
}
/// Tagged window identity, including the reserved calendar and batch contracts.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum WindowKey {
    /// Start and end, UTC milliseconds.
    Span(i64, i64),
    /// Exact sealed trigger.
    Trigger(RecordRef),
    /// Neutral business batch identity, with optional step.
    Batch {
        /// Target system.
        system: String,
        /// Entity kind.
        kind: String,
        /// Stable batch id.
        id: String,
        /// Stable optional step.
        step: Option<String>,
    },
    /// Calendar id and stable period id; revision deliberately excluded.
    Calendar(String, String),
}
impl Wire for WindowKey {
    fn put(&self, enc: &mut Encoder) {
        match self {
            Self::Span(a, b) => {
                enc.u8(1).i64(*a).i64(*b);
            }
            Self::Trigger(r) => {
                enc.u8(2);
                r.put(enc);
            }
            Self::Batch {
                system,
                kind,
                id,
                step,
            } => {
                enc.u8(3).text(system).text(kind).text(id);
                step.put(enc);
            }
            Self::Calendar(a, b) => {
                enc.u8(4).text(a).text(b);
            }
        }
    }
    fn get(dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        Ok(match dec.u8()? {
            1 => Self::Span(dec.i64()?, dec.i64()?),
            2 => Self::Trigger(Wire::get(dec)?),
            3 => Self::Batch {
                system: Wire::get(dec)?,
                kind: Wire::get(dec)?,
                id: Wire::get(dec)?,
                step: Wire::get(dec)?,
            },
            4 => Self::Calendar(Wire::get(dec)?, Wire::get(dec)?),
            code => {
                return Err(DecodeError::UnknownCode {
                    field: "window key",
                    code,
                });
            }
        })
    }
}

macro_rules! fields {
    ($name:ident { $($field:ident : $ty:ty),+ $(,)? }) => {
        #[doc=concat!(stringify!($name), ": fields in the frozen section 8 order.")]
        #[derive(Debug, Clone, PartialEq, Eq, Hash)]
        pub struct $name { $(#[doc=concat!("Canonical `",stringify!($field),"` field (section 8).")]
            pub $field: $ty),+ }
        impl Wire for $name {
            fn put(&self, enc: &mut Encoder) { $(self.$field.put(enc);)+ }
            fn get(dec: &mut Decoder<'_>) -> Result<Self, DecodeError> { Ok(Self { $($field: Wire::get(dec)?),+ }) }
        }
    }
}
fields!(Position {
    log: LogId,
    seq: u64
});
fields!(AsOf {
    name: String,
    reference: RecordRef
});
fields!(Decision {
    name: String,
    truth: Truth
});
fields!(InputLineage {
    name: String,
    log: LogId,
    first_seq: u64,
    last_seq: u64,
    count: u64,
    time_source: TimeSource,
    digest: Hash32
});
fields!(Setting {
    name: String,
    value: Value,
    effective_from: i64
});
fields!(Unit { code: String, dimension: String, factor: Finite, offset: Finite, aliases: Vec<String> });
fields!(AttributeUnit {
    kind: String,
    attribute: String,
    unit: String
});
fields!(KindValue {
    kind: String,
    attribute: String,
    value: Value
});
fields!(StateMap {
    kind: String,
    measure: String,
    raw: String,
    state: String
});

fields!(Tick { event_time: i64, positions: Vec<Position> });

fields!(RuleResult { site: SiteId, rule_id: RuleId, rule_def: Hash32, binding_def: Hash32, instance: InstanceKey, window: WindowKey, event_time: i64, result_key: Hash32, revision: u32, final_result: bool, truth: ResultTruth, value: Value, complete: bool, quality: Quality, as_of: Vec<AsOf>, inputs: Vec<InputLineage>, decided: Vec<Decision>, supersedes: Option<Hash32> });

fields!(RuleSkip {
    site: SiteId,
    rule_id: RuleId,
    rule_def: Hash32,
    instance: InstanceKey,
    window: WindowKey,
    reading: RecordRef,
    reason: SkipReason
});

fields!(RuleHealth {
    site: SiteId,
    rule_id: RuleId,
    instance: InstanceKey,
    state: HealthState,
    since: i64,
    detail: String
});

fields!(IncidentEvent {
    incident_key: Hash32,
    site: SiteId,
    rule_id: RuleId,
    instance: InstanceKey,
    event: IncidentKind,
    result_key: Hash32,
    result_revision: u32
});

fields!(ActionRequest { action_id: Hash32, site: SiteId, incident_key: Hash32, action: String, step: u32, of_action: Option<Hash32>, principal: String, policy: Hash32, target_scope: String, target_instance: String, target_entity_kind: String, target_external_id: Option<String>, expected_revision: Option<u64>, operation: String, parameters: Bytes, valid_until_event: i64, valid_until_wall: i64 });

fields!(ActionRetraction {
    action_id: Hash32,
    reason: String,
    result_key: Hash32
});

fields!(BudgetSummary {
    site: SiteId,
    scope: BudgetScope,
    scope_name: String,
    from: i64,
    to: i64,
    suppressed: u64,
    first_action: Hash32,
    last_action: Hash32
});

fields!(RuleCheckpoint { rule_id: RuleId, rule_def: Hash32, binding_def: Hash32, positions: Vec<Position>, as_of: Vec<AsOf>, state_format: u32, state: Bytes, state_digest: Hash32 });

fields!(RuleDefinition { rule_id: RuleId, version: u32, previous: Option<Hash32>, canonical: Bytes, def_hash: Hash32, tests_digest: Hash32, author: String, reason: String });

fields!(BindingDefinition { site: SiteId, rule_id: RuleId, version: u32, previous: Option<Hash32>, canonical: Bytes, def_hash: Hash32, author: String, reason: String });

fields!(SettingsRevision { site: SiteId, previous: Option<Hash32>, entries: Vec<Setting>, digest: Hash32, author: String, reason: String });

fields!(RuleProposal {
    rule_id: RuleId,
    version: u32,
    canonical: Bytes,
    def_hash: Hash32,
    asked: String,
    asked_by: String,
    at_ms: i64
});

fields!(RuleDecision {
    rule_id: RuleId,
    version: u32,
    approved: bool,
    by: String,
    reason: String,
    at_ms: i64
});

fields!(RuleRunState {
    rule_id: RuleId,
    running: u32,
    paused: bool,
    by: String,
    reason: String,
    at_ms: i64
});

fields!(RuleOffer { rule_id: RuleId, version: u32, sites: Vec<SiteId>, by: String, at_ms: i64 });

fields!(RuleTests {
    rule_id: RuleId,
    version: u32,
    canonical: Bytes,
    tests_digest: Hash32,
    by: String,
    at_ms: i64
});

fields!(RulesPackRevision { edition: String, previous: Option<Hash32>, units: Vec<Unit>, attribute_units: Vec<AttributeUnit>, kind_values: Vec<KindValue>, state_maps: Vec<StateMap>, digest: Hash32 });

/// Rules-only record union. Its variants retain their shared RecordType codes.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RulesRecord {
    /// Section 8 Tick.
    Tick(Tick),
    /// Section 8 RuleResult.
    RuleResult(RuleResult),
    /// Section 8 RuleSkip.
    RuleSkip(RuleSkip),
    /// Section 8 RuleHealth.
    RuleHealth(RuleHealth),
    /// Section 8 IncidentEvent.
    IncidentEvent(IncidentEvent),
    /// Section 8 ActionRequest.
    ActionRequest(ActionRequest),
    /// Section 8 ActionRetraction.
    ActionRetraction(ActionRetraction),
    /// Section 8 BudgetSummary.
    BudgetSummary(BudgetSummary),
    /// Section 8 RuleCheckpoint.
    RuleCheckpoint(RuleCheckpoint),
    /// Section 8 RuleDefinition.
    RuleDefinition(RuleDefinition),
    /// Section 8 BindingDefinition.
    BindingDefinition(BindingDefinition),
    /// Section 8 SettingsRevision.
    SettingsRevision(SettingsRevision),
    /// Section 8 RulesPackRevision.
    RulesPackRevision(RulesPackRevision),
    /// A rule version proposed for approval (from Ask or an edit), with what was asked.
    RuleProposal(RuleProposal),
    /// A person's decision on a proposed version: approved, or discarded.
    RuleDecision(RuleDecision),
    /// Which approved version runs, and whether the rule is paused.
    RuleRunState(RuleRunState),
    /// An approved version offered to other sites.
    RuleOffer(RuleOffer),
    /// The tests a rule version must pass: canonical JSON; its digest is the version's
    /// `tests_digest`.
    RuleTests(RuleTests),
}
impl RulesRecord {
    /// The kind this record is sealed as, by its name in the kinds table.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Tick(_) => "Tick",
            Self::RuleResult(_) => "RuleResult",
            Self::RuleSkip(_) => "RuleSkip",
            Self::RuleHealth(_) => "RuleHealth",
            Self::IncidentEvent(_) => "IncidentEvent",
            Self::ActionRequest(_) => "ActionRequest",
            Self::ActionRetraction(_) => "ActionRetraction",
            Self::BudgetSummary(_) => "BudgetSummary",
            Self::RuleCheckpoint(_) => "RuleCheckpoint",
            Self::RuleDefinition(_) => "RuleDefinition",
            Self::BindingDefinition(_) => "BindingDefinition",
            Self::SettingsRevision(_) => "SettingsRevision",
            Self::RulesPackRevision(_) => "RulesPackRevision",
            Self::RuleProposal(_) => "RuleProposal",
            Self::RuleDecision(_) => "RuleDecision",
            Self::RuleRunState(_) => "RuleRunState",
            Self::RuleOffer(_) => "RuleOffer",
            Self::RuleTests(_) => "RuleTests",
        }
    }
    /// The only log kind in which this record belongs.
    ///
    /// # Panics
    /// The kinds table names no log for a rules kind; a build with such a table is refused.
    pub fn log_kind(&self) -> kyubi_core::LogKind {
        // The table is data: rules kinds name exactly one log, checked by the architecture test.
        #[expect(
            clippy::expect_used,
            reason = "the kinds table is checked at build and in tests"
        )]
        kyubi_core::Kind::of(self.kind(), 1)
            .ok()
            .and_then(|kind| {
                kind.logs()
                    .first()
                    .and_then(|log| kyubi_core::LogKind::from_name(log))
            })
            .expect("every rules kind names its log in the kinds table")
    }
    pub(crate) fn encode(&self, enc: &mut Encoder) {
        match self {
            Self::Tick(v) => v.put(enc),
            Self::RuleResult(v) => v.put(enc),
            Self::RuleSkip(v) => v.put(enc),
            Self::RuleHealth(v) => v.put(enc),
            Self::IncidentEvent(v) => v.put(enc),
            Self::ActionRequest(v) => v.put(enc),
            Self::ActionRetraction(v) => v.put(enc),
            Self::BudgetSummary(v) => v.put(enc),
            Self::RuleCheckpoint(v) => v.put(enc),
            Self::RuleDefinition(v) => v.put(enc),
            Self::BindingDefinition(v) => v.put(enc),
            Self::SettingsRevision(v) => v.put(enc),
            Self::RulesPackRevision(v) => v.put(enc),
            Self::RuleProposal(v) => v.put(enc),
            Self::RuleDecision(v) => v.put(enc),
            Self::RuleRunState(v) => v.put(enc),
            Self::RuleOffer(v) => v.put(enc),
            Self::RuleTests(v) => v.put(enc),
        }
    }
    pub(crate) fn decode(kind: &str, dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        if dec.remaining() > MAX_FRAME_BYTES - 41 {
            return Err(invalid(Refusal::FrameBudget).into());
        }
        let value = match kind {
            "Tick" => Self::Tick(Wire::get(dec)?),
            "RuleResult" => Self::RuleResult(Wire::get(dec)?),
            "RuleSkip" => Self::RuleSkip(Wire::get(dec)?),
            "RuleHealth" => Self::RuleHealth(Wire::get(dec)?),
            "IncidentEvent" => Self::IncidentEvent(Wire::get(dec)?),
            "ActionRequest" => Self::ActionRequest(Wire::get(dec)?),
            "ActionRetraction" => Self::ActionRetraction(Wire::get(dec)?),
            "BudgetSummary" => Self::BudgetSummary(Wire::get(dec)?),
            "RuleCheckpoint" => Self::RuleCheckpoint(Wire::get(dec)?),
            "RuleDefinition" => Self::RuleDefinition(Wire::get(dec)?),
            "BindingDefinition" => Self::BindingDefinition(Wire::get(dec)?),
            "SettingsRevision" => Self::SettingsRevision(Wire::get(dec)?),
            "RulesPackRevision" => Self::RulesPackRevision(Wire::get(dec)?),
            "RuleProposal" => Self::RuleProposal(Wire::get(dec)?),
            "RuleDecision" => Self::RuleDecision(Wire::get(dec)?),
            "RuleRunState" => Self::RuleRunState(Wire::get(dec)?),
            "RuleOffer" => Self::RuleOffer(Wire::get(dec)?),
            "RuleTests" => Self::RuleTests(Wire::get(dec)?),
            _ => return Err(invalid(Refusal::RecordType).into()),
        };
        value.validate()?;
        Ok(value)
    }
    /// Validate canonical order, bounds and representation before sealing.
    /// # Errors
    /// Refuses duplicate/unsorted keys, invalid lineage, revisions or oversized frames.
    pub fn validate(&self) -> Result<(), RulesError> {
        match self {
            Self::Tick(v) => positions(&v.positions)?,
            Self::RuleResult(v) => {
                positions_as_of(&v.as_of)?;
                ordered(v.inputs.iter().map(|x| (&x.name, &x.log)))?;
                ordered(v.decided.iter().map(|x| &x.name))?;
                if v.revision == 0 {
                    return Err(invalid(Refusal::Revision));
                }
                for x in &v.inputs {
                    if x.first_seq == 0
                        || x.last_seq < x.first_seq
                        || x.count == 0
                        || x.count > x.last_seq - x.first_seq + 1
                    {
                        return Err(invalid(Refusal::Lineage));
                    }
                }
            }
            Self::IncidentEvent(v) if v.result_revision == 0 => {
                return Err(invalid(Refusal::Revision));
            }
            Self::ActionRequest(v) => {
                if v.principal.len() > MAX_PRINCIPAL_BYTES {
                    return Err(invalid(Refusal::PrincipalBudget));
                }
                if v.parameters.0.len() > MAX_PARAMETERS_BYTES {
                    return Err(invalid(Refusal::ParametersBudget));
                }
                // Reuse the business JSON canonicalizer; never execute parameter contents.
                let parsed: serde_json::Value = serde_json::from_slice(&v.parameters.0)
                    .map_err(|e| RulesError::Json(JsonCause(std::sync::Arc::new(e))))?;
                let canonical = serde_json::to_vec(&parsed)
                    .map_err(|e| RulesError::Json(JsonCause(std::sync::Arc::new(e))))?;
                if canonical != v.parameters.0 {
                    return Err(invalid(Refusal::CanonicalJson));
                }
            }
            Self::RuleCheckpoint(v) => {
                positions(&v.positions)?;
                positions_as_of(&v.as_of)?;
            }
            Self::RuleDefinition(v) => {
                if v.version == 0 {
                    return Err(invalid(Refusal::DefinitionVersion));
                }
                matching(v.def_hash, definition_hash(&v.canonical.0))?;
            }
            Self::BindingDefinition(v) => {
                if v.version == 0 {
                    return Err(invalid(Refusal::BindingVersion));
                }
                matching(v.def_hash, binding_hash(&v.canonical.0))?;
            }
            Self::SettingsRevision(v) => matching(v.digest, settings_digest(&v.entries)?)?,
            Self::RulesPackRevision(v) => {
                ordered(v.units.iter().map(|x| &x.code))?;
                for u in &v.units {
                    ordered(u.aliases.iter())?;
                }
                ordered(v.attribute_units.iter().map(|x| (&x.kind, &x.attribute)))?;
                ordered(v.kind_values.iter().map(|x| (&x.kind, &x.attribute)))?;
                ordered(v.state_maps.iter().map(|x| (&x.kind, &x.measure, &x.raw)))?;
                matching(v.digest, pack_digest(v))?;
            }
            Self::RuleProposal(v) => {
                if v.version == 0 {
                    return Err(invalid(Refusal::DefinitionVersion));
                }
                matching(v.def_hash, definition_hash(&v.canonical.0))?;
                principal(&v.asked_by)?;
                if v.asked.len() > MAX_ASKED_BYTES {
                    return Err(invalid(Refusal::AskedBudget));
                }
            }
            Self::RuleDecision(v) => {
                if v.version == 0 {
                    return Err(invalid(Refusal::DefinitionVersion));
                }
                principal(&v.by)?;
                reason(&v.reason)?;
            }
            Self::RuleRunState(v) => {
                if v.running == 0 {
                    return Err(invalid(Refusal::DefinitionVersion));
                }
                principal(&v.by)?;
                reason(&v.reason)?;
            }
            Self::RuleOffer(v) => {
                if v.version == 0 {
                    return Err(invalid(Refusal::DefinitionVersion));
                }
                principal(&v.by)?;
                ordered(v.sites.iter().map(SiteId::as_str))?;
            }
            Self::RuleTests(v) => {
                if v.version == 0 {
                    return Err(invalid(Refusal::DefinitionVersion));
                }
                principal(&v.by)?;
                matching(v.tests_digest, tests_digest(&v.canonical.0))?;
                // A JSON list in canonical form; its contents are read by the rules role.
                let parsed: serde_json::Value = serde_json::from_slice(&v.canonical.0)
                    .map_err(|e| RulesError::Json(JsonCause(std::sync::Arc::new(e))))?;
                let canonical = serde_json::to_vec(&parsed)
                    .map_err(|e| RulesError::Json(JsonCause(std::sync::Arc::new(e))))?;
                if !parsed.is_array() || canonical != v.canonical.0 {
                    return Err(invalid(Refusal::CanonicalJson));
                }
            }
            _ => {}
        }
        let mut enc = Encoder::default();
        self.encode(&mut enc);
        // 72 envelope bytes plus the shared one-byte record code.
        if enc.into_bytes().len() > MAX_FRAME_BYTES - 73 {
            return Err(invalid(Refusal::FrameBudget));
        }
        Ok(())
    }
    /// Convert checked evidence to the shared sealed-record contract.
    /// # Errors
    /// Returns the exact contract failure from `validate`.
    pub fn into_record(self) -> Result<Record, RulesError> {
        self.to_record()
    }

    /// Encode checked evidence while retaining the typed value for the producer.
    ///
    /// # Errors
    /// Preserves the typed contract refusal or the shared record encoding error.
    pub fn to_record(&self) -> Result<Record, RulesError> {
        match Record::of(self) {
            Ok(record) => Ok(record),
            Err(error) => {
                // Record::of already checked the owner. Recover its typed reason
                // only on failure, keeping successful writes to one validation.
                self.validate()?;
                Err(error.into())
            }
        }
    }
}
fn ordered<T: Ord>(items: impl IntoIterator<Item = T>) -> Result<(), RulesError> {
    let mut previous = None;
    for item in items {
        if previous.as_ref().is_some_and(|p| p >= &item) {
            return Err(invalid(Refusal::Ordering));
        }
        previous = Some(item);
    }
    Ok(())
}
fn principal(by: &str) -> Result<(), RulesError> {
    if by.is_empty() || by.len() > MAX_PRINCIPAL_BYTES {
        return Err(invalid(Refusal::PrincipalBudget));
    }
    Ok(())
}
fn reason(text: &str) -> Result<(), RulesError> {
    if text.len() > MAX_ASKED_BYTES {
        return Err(invalid(Refusal::AskedBudget));
    }
    Ok(())
}
fn positions(values: &[Position]) -> Result<(), RulesError> {
    ordered(values.iter().map(|v| &v.log))
}
fn positions_as_of(values: &[AsOf]) -> Result<(), RulesError> {
    ordered(values.iter().map(|v| &v.name))
}

/// Identity shared by versions of a binding and by boxes of one site.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BindingId {
    /// Commissioned site identity.
    pub site: SiteId,
    /// Stable rule identity.
    pub rule: RuleId,
}
/// Definition-independent identity of the instance/window opening an episode.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Episode {
    /// Site and rule.
    pub binding: BindingId,
    /// Thing or across.
    pub instance: InstanceKey,
    /// Opening window.
    pub window: WindowKey,
}
impl Episode {
    fn put(&self, enc: &mut Encoder) {
        self.binding.site.put(enc);
        self.binding.rule.put(enc);
        self.instance.put(enc);
        self.window.put(enc);
    }
    /// Stable incident identity, deliberately independent of definition edits.
    pub fn incident_key(&self) -> Hash32 {
        let mut enc = Encoder::new(b"kyubi.rules.incident/1");
        self.put(&mut enc);
        enc.finish()
    }
    /// Result identity includes both exact definitions; revisions reuse this key.
    pub fn result_key(&self, rule_def: &Hash32, binding_def: &Hash32) -> Hash32 {
        let mut enc = Encoder::new(b"kyubi.rules.result/1");
        self.binding.site.put(&mut enc);
        self.binding.rule.put(&mut enc);
        enc.hash(rule_def).hash(binding_def);
        self.instance.put(&mut enc);
        self.window.put(&mut enc);
        enc.finish()
    }
}
/// Stable action id; its hex Display is suitable for CommandId.
pub fn action_id(incident: &Hash32, action: &str, step: u32) -> Hash32 {
    let mut enc = Encoder::new(b"kyubi.rules.action/1");
    enc.hash(incident).text(action).u32(step);
    enc.finish()
}
/// Definition hash of canonical rule bytes, never of comments or default keys.
pub fn definition_hash(canonical: &[u8]) -> Hash32 {
    bytes_hash(b"kyubi.rules.def/1", canonical)
}
/// Definition hash of canonical binding bytes.
pub fn binding_hash(canonical: &[u8]) -> Hash32 {
    bytes_hash(b"kyubi.rules.binding/1", canonical)
}
/// Digest of the canonical test file.
pub fn tests_digest(canonical: &[u8]) -> Hash32 {
    bytes_hash(b"kyubi.rules.tests/1", canonical)
}
fn bytes_hash(domain: &[u8], bytes: &[u8]) -> Hash32 {
    let mut enc = Encoder::new(domain);
    enc.bytes(bytes);
    enc.finish()
}
/// Digest of the canonical list of record hashes in deterministic merged order.
pub fn lineage_digest(hashes: &[Hash32]) -> Hash32 {
    let mut enc = Encoder::new(b"kyubi.rules.lineage/1");
    enc.u64(hashes.len() as u64);
    for hash in hashes {
        enc.hash(hash);
    }
    enc.finish()
}
/// Digest of sorted, effective-dated settings entries.
/// # Errors
/// Refuses duplicate or unsorted entry names.
pub fn settings_digest(entries: &[Setting]) -> Result<Hash32, RulesError> {
    ordered(entries.iter().map(|v| &v.name))?;
    let mut enc = Encoder::new(b"kyubi.rules.settings/1");
    enc.u64(entries.len() as u64);
    for entry in entries {
        entry.put(&mut enc);
    }
    Ok(enc.finish())
}

#[cfg(test)]
mod tests;

/// Retained canonical-JSON parser cause, cloneable with the core validation error.
#[derive(Debug, Clone, thiserror::Error)]
#[error("action parameters: {0}")]
pub struct JsonCause(#[source] std::sync::Arc<serde_json::Error>);
impl PartialEq for JsonCause {
    fn eq(&self, other: &Self) -> bool {
        self.0.line() == other.0.line()
            && self.0.column() == other.0.column()
            && self.0.classify() == other.0.classify()
            && self.0.to_string() == other.0.to_string()
    }
}
impl Eq for JsonCause {}

fn matching(stored: Hash32, computed: Hash32) -> Result<(), RulesError> {
    if stored != computed {
        return Err(invalid(Refusal::DigestMismatch));
    }
    Ok(())
}
/// Digest of the four counted payload lists, excluding edition, previous and digest.
/// Validation of ordering is performed by `RulesRecord::validate`.
pub fn pack_digest(pack: &RulesPackRevision) -> Hash32 {
    let mut enc = Encoder::new(b"kyubi.rules.pack/1");
    pack.units.put(&mut enc);
    pack.attribute_units.put(&mut enc);
    pack.kind_values.put(&mut enc);
    pack.state_maps.put(&mut enc);
    enc.finish()
}

impl kyubi_core::RecordKind for RulesRecord {
    const NAMES: &'static [&'static str] = &[
        "Tick",
        "RuleResult",
        "RuleSkip",
        "RuleHealth",
        "IncidentEvent",
        "ActionRequest",
        "ActionRetraction",
        "BudgetSummary",
        "RuleCheckpoint",
        "RuleDefinition",
        "BindingDefinition",
        "SettingsRevision",
        "RulesPackRevision",
        "RuleProposal",
        "RuleDecision",
        "RuleRunState",
        "RuleOffer",
        "RuleTests",
    ];
    /// A sink takes rules records only when it declares the rules capability and speaks this
    /// version; otherwise the delivery is refused (and a rules log is not opened).
    const GATE: Option<kyubi_core::DeliveryGate> = Some(kyubi_core::DeliveryGate {
        capability: "rules",
        label: LABEL,
        version: VERSION,
        undeclared: kyubi_core::Undeclared::Refuse,
        revisioned: false,
    });
    fn name(&self) -> &'static str {
        self.kind()
    }
    fn encode_body(&self, enc: &mut Encoder) {
        self.encode(enc);
    }
    fn decode_body(name: &str, _: u32, dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        Self::decode(name, dec)
    }
    fn check(&self) -> Result<(), String> {
        self.validate().map_err(|e| e.to_string())
    }
}
