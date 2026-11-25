//! Each output's mapping contract as the screens show it (docs/designs/output-mapping.md): the
//! two sides of the map, its lines, its fit, a proposal when the model grew, and whether its
//! host holds deliveries because the contract broke.
use serde::{Deserialize, Serialize};

/// Every configured output's contract.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutputContractsView {
    /// One per output, in the order they are configured.
    pub outputs: Vec<OutputContractView>,
}

/// One output's contract, fit and map.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutputContractView {
    /// The output's name.
    pub output: String,
    /// The signed contract; none until a set-up with this output is signed, or for an output
    /// whose card says nothing about what it carries.
    pub contract: Option<ContractView>,
    /// What the fit check finds now.
    pub fit: FitView,
    /// A contract change Kyubi proposes because the model grew; never applied by itself.
    pub proposal: Option<ContractView>,
    /// Why the host holds this output's deliveries ("contract broken: ..."), when it does.
    pub paused: Option<String>,
    /// The left side of the map: Kyubi's central parts.
    pub parts: Vec<MapPart>,
    /// The right side of the map: the output's own fields.
    pub fields: Vec<MapField>,
}

/// A signed (or proposed) contract.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContractView {
    /// `output@version`, carried by every delivery batch.
    pub cite: String,
    /// The edge schema it maps to, `id@version`.
    pub base: String,
    /// The SHA-256 that is sealed and compared.
    pub digest: String,
    /// Model groups the signer accepted losing.
    pub losses: Vec<String>,
    /// Its lines.
    pub lines: Vec<ContractLine>,
}

/// One line of the map: a central part to an output field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContractLine {
    /// The central part.
    pub part: String,
    /// The output field.
    pub field: String,
    /// `proposed`, or the person who set it.
    pub by: String,
}

/// What the fit check found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
pub enum FitView {
    /// Every group the model holds reaches the output.
    TakesEverything {},
    /// These model groups don't reach it; signing records the loss.
    Loses {
        /// The groups lost.
        parts: Vec<String>,
    },
    /// The output can't take the model: signing is refused.
    CantTake {
        /// Why, in plain words.
        why: String,
    },
    /// The output's card says nothing about what it carries.
    Unknown {},
}

/// A central part on the left of the map.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MapPart {
    /// Its name.
    pub name: String,
    /// Its group.
    pub group: String,
}

/// An output field on the right of the map.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MapField {
    /// Its name.
    pub name: String,
    /// Its central type.
    pub kind: String,
    /// Whether the output can't do without it.
    pub required: bool,
}

/// What actually landed at one output's target ("What arrived"), newest first: bounded by the
/// screens' setting (50 by default, a hard upper bound) and paged. Read-only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutputArrivedView {
    /// The output.
    pub output: String,
    /// Rows or payloads as the target holds them.
    pub items: Vec<ArrivedRow>,
    /// The token for the next older page; absent at the end.
    pub next: Option<String>,
    /// Why nothing could be read back, in plain words; absent when it was read.
    pub unavailable: Option<String>,
}

/// One row or payload that landed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArrivedRow {
    /// Where it is (a table, a path, a bucket).
    pub place: String,
    /// The row or payload as text.
    pub text: String,
}

/// Every source's inbound contract: its names mapped into Kyubi's central schema by the same
/// contract an output uses, read the other way (docs/designs/output-mapping.md, section 2c).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceContractsView {
    /// One per source that sent names, in the order they are configured.
    pub sources: Vec<SourceContractView>,
}

/// One source's contract, map, and the tags its contract does not read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceContractView {
    /// The source's name.
    pub source: String,
    /// The one line at the top: not signed yet, places every tag, or some tags wait.
    pub verdict: SourceVerdict,
    /// The map as rows, one per central part, grouped by the object it belongs to (`group`,
    /// in the central schema's order): which source field fills it, an example value from a
    /// real tag, and whether a person has decided it.
    pub rows: Vec<SourceMapRow>,
    /// The signed contract; none until a person signs Kyubi's proposal.
    pub contract: Option<ContractView>,
    /// The contract Kyubi proposes (from the naming pattern, the source's own edge schema, the
    /// places already confirmed and its guesses); never applied by itself.
    pub proposal: Option<ContractView>,
    /// The left side of the map: the source's own fields (the levels of its names).
    pub fields: Vec<MapField>,
    /// The right side of the map: Kyubi's central parts.
    pub parts: Vec<MapPart>,
    /// Tags the signed contract places.
    pub placed: u64,
    /// Tags placed before the contract that it does not reproduce; kept as they were.
    pub kept: u64,
    /// Tags the signed contract does not read ("contract broken: ..."): they wait unplaced.
    /// At most the screens' bound; `broken_total` is the whole count.
    pub broken: Vec<BrokenTag>,
    /// How many tags wait because the contract does not read them.
    pub broken_total: u64,
}

/// One tag the source's contract does not read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BrokenTag {
    /// The source's own name for it.
    pub name: String,
    /// Why it waits: `contract broken: ...` or `refused: ...`.
    pub why: String,
}

/// What a source's contract does now, in one line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
pub enum SourceVerdict {
    /// No contract signed yet; Kyubi's proposal waits for a person.
    NotSigned {},
    /// The contract places every tag the source sent.
    PlacesEverything {},
    /// Some tags wait unplaced because the contract does not read them.
    SomeWait {
        /// How many wait.
        waiting: u64,
    },
}

/// One row of a source's map: a central part and the source field that fills it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceMapRow {
    /// The object it belongs to (the central group, `tree`, `reading`).
    pub group: String,
    /// The central part.
    pub part: String,
    /// The source field that fills it (signed, else proposed); none when nothing does.
    pub field: Option<String>,
    /// A value it takes from a real tag, as an example; none when no tag gives one.
    pub example: Option<String>,
    /// Names a person confirmed for this part (pins), counted.
    pub names: u64,
    /// Whether a person decided it: a signed line; false for a proposed or an empty row.
    pub decided: bool,
}
