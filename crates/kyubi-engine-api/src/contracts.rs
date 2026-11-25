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
    /// Its tables' names (SQL outputs); empty keeps the names the output always used.
    #[serde(default)]
    pub tables: Vec<ContractTable>,
}

/// One table's name in a contract: what it holds, its name in the database, who set it, and why
/// it carries a suffix when another contract in the same database holds the plain name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContractTable {
    /// `<entity>.current`, `<entity>.history` or `<entity>.ids`.
    pub role: String,
    /// The table's name in the database.
    pub name: String,
    /// `proposed`, or the person who set it.
    pub by: String,
    /// Why the name carries a suffix; absent when it does not.
    #[serde(default)]
    pub why: Option<String>,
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
