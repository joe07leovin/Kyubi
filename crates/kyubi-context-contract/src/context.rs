//! Neutral resolved context. Schema and vocabulary are supplied through a port.
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

/// An ordered hierarchy component; neither name nor value implies a standard.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Level {
    /// Identifier declared by a schema pack.
    pub id: String,
    /// Validated component value.
    pub segment: String,
}

/// A structured hierarchy, or an exact source address when no schema is selected.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum Path {
    /// Exact source identity, without inferred hierarchy.
    Raw(String),
    /// Ordered pack-defined levels.
    Levels(Vec<Level>),
}
impl Path {
    /// Admit a validated hierarchy without imposing any level or segment vocabulary.
    ///
    /// # Errors
    /// The path is empty, contains an empty level or segment, or repeats a level id.
    pub fn levels(levels: Vec<Level>) -> Result<Self, ContextError> {
        let mut ids = BTreeSet::new();
        if levels.is_empty()
            || levels
                .iter()
                .any(|part| part.id.is_empty() || part.segment.is_empty() || !ids.insert(&part.id))
        {
            return Err(ContextError {
                field: String::new(),
                reason: "empty or repeated hierarchy component".into(),
            });
        }
        Ok(Self::Levels(levels))
    }
    /// Inspect components without selecting one by a built-in level name.
    pub fn components(&self) -> &[Level] {
        match self {
            Self::Raw(_) => &[],
            Self::Levels(parts) => parts,
        }
    }
}
impl fmt::Display for Path {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Raw(address) => f.write_str(address),
            Self::Levels(parts) => {
                for (index, part) in parts.iter().enumerate() {
                    if index != 0 {
                        f.write_str("/")?;
                    }
                    f.write_str(&part.segment)?;
                }
                Ok(())
            }
        }
    }
}

/// Opaque edition identity; promotion and signing belong to a later capability.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ContextEditionId(pub String);

/// Pack-resolved projection, independent of its publication protocol.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResolvedContext {
    /// Ordered hierarchy or raw-address fallback.
    pub path: Path,
    /// Rendered path template without a transport prefix or message suffix.
    pub topic: String,
    /// Pack-selected owning entity, when declared.
    pub owner: Option<String>,
    /// Pack-selected member label, when declared.
    pub name: Option<String>,
    /// Arbitrary declared role, never a built-in enumeration.
    pub role: Option<String>,
    /// Optional immutable context identity.
    pub edition: Option<ContextEditionId>,
}

/// Actionable context validation; no source value is included in diagnostics.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("context field {field}: {reason}")]
pub struct ContextError {
    /// Declared field needing attention.
    pub field: String,
    /// Validation rule or missing capability.
    pub reason: String,
}

/// Schema resolution seam consumed by collectors, publishing, rules and proposals.
pub trait ContextResolver: Send + Sync {
    /// Declared thing/relation attributes and references from selected packs.
    fn shape(&self) -> BTreeMap<String, crate::context_rows::Definition> {
        BTreeMap::new()
    }

    /// Explicit inheritance and containment assertions, with pack evidence.
    fn relationships(&self, _kind: &str) -> Vec<RelationshipRule> {
        Vec::new()
    }

    /// Expectations from the selected dictionary, with their original evidence.
    fn expected(&self, _kind: &str) -> Vec<Expectation> {
        Vec::new()
    }
    /// Expected component kinds, independent of any schema vocabulary.
    fn parts(&self, _kind: &str) -> Vec<String> {
        Vec::new()
    }
    /// Only explicitly confirmed, recognized fields may become sure meanings.
    fn point(
        &self,
        _fields: &BTreeMap<String, String>,
        _confirmed: &BTreeSet<String>,
    ) -> PointMeaning {
        PointMeaning::default()
    }
    /// Resolve captured fields using the injected schema; absence means raw identity.
    ///
    /// # Errors
    /// The captured fields violate the injected schema; absent context can still resolve to the raw address.
    fn resolve(
        &self,
        fields: &BTreeMap<String, String>,
        address: &str,
    ) -> Result<ResolvedContext, ContextError>;
}

/// A semantic assertion's certainty; an unsure assertion exposes no value.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Knowledge<T> {
    /// Explicitly confirmed meaning.
    Sure(T),
    /// Missing, guessed or unrecognized meaning.
    #[default]
    Unsure,
}
impl<T> Knowledge<T> {
    /// A consumer cannot retrieve a value from an unsure assertion.
    pub fn value(&self) -> Option<&T> {
        if let Self::Sure(value) = self {
            Some(value)
        } else {
            None
        }
    }
}
/// Independent meanings: certainty of a measure does not imply certainty of its sort.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PointMeaning {
    /// Pack class of the point's machine; `Sure` only when the bound field is confirmed and names a known class.
    pub kind: Knowledge<String>,
    /// Quantity being described.
    pub measure: Knowledge<String>,
    /// Pack-defined category of the signal.
    pub sort: Knowledge<String>,
}
/// Structural rule effects; their spoken words belong to a dictionary pack.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExpectationEffect {
    /// Necessary member.
    Required,
    /// Common but optional member.
    Usual,
    /// Permitted member.
    Allowed,
    /// Prohibited member.
    Forbidden,
}
/// One acceptable signal, optionally constrained by its pack-defined sort.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExpectedSignal {
    /// Pack-defined quantity identity.
    pub measure: String,
    /// Optional pack-defined signal category.
    pub sort: Option<String>,
}
/// Pack-declared bounds on the number of matching members.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cardinality {
    /// Smallest permitted count.
    pub min: usize,
    /// Largest permitted count; absent means unbounded.
    pub max: Option<usize>,
}
/// Structural relationship; its spoken name is supplied by a pack.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelationshipKind {
    /// A specialization inherits its parent's constraints and attributes.
    Inherits,
    /// A thing contains another thing.
    Contains,
}
/// One declared relationship, retaining its source for explanations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RelationshipRule {
    /// Pack class the rule sentence is about (the subject that inherits or contains).
    pub kind: String,
    /// Pack class `kind` inherits from (`Inherits`) or contains (`Contains`).
    pub target: String,
    /// Structural interpretation.
    pub relationship: RelationshipKind,
    /// Optional bounds on related members.
    pub cardinality: Option<Cardinality>,
    /// Original statement.
    pub sentence: String,
    /// Originating pack.
    pub source: String,
}
/// A dictionary statement, never an inferred fact about equipment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Expectation {
    /// At most one alternative may be present, independently of member counts.
    pub exclusive: bool,
    /// Optional explicit count constraint from the dictionary grammar.
    pub cardinality: Option<Cardinality>,
    /// Declaring machine kind.
    pub kind: String,
    /// Structural expectation strength.
    pub effect: ExpectationEffect,
    /// At least one alternative satisfies a positive expectation.
    pub alternatives: Vec<ExpectedSignal>,
    /// Optional required-present part or quantity.
    pub condition: Option<String>,
    /// Original statement for review.
    pub sentence: String,
    /// Originating pack file.
    pub source: String,
}

impl fmt::Display for ResolvedContext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.path.fmt(f)
    }
}
