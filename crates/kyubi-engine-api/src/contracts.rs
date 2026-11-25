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
    /// The target's own objects the fields belong to (tables, cards, a topic, a body), in the
    /// edge schema's order; empty when its schema names none.
    #[serde(default)]
    pub objects: Vec<MapObject>,
    /// The edge schema's name as people say it ("openMAINT / CMDBuild cards").
    #[serde(default)]
    pub schema: Option<String>,
    /// The topic or path template whose `{part}`s are central parts it always carries.
    #[serde(default)]
    pub template: Option<String>,
}

/// One of the target's own objects (a table, a card class, a topic, a message body).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MapObject {
    /// The prefix its fields carry (`reading` for `reading.value`), or a field's whole name.
    pub name: String,
    /// What the target calls it, in words.
    pub title: String,
    /// What one of it is made for: a central part or group (`machine`, `reading`).
    #[serde(default)]
    pub each: Option<String>,
    /// Why nothing on this map fills it, when something else does (a write policy).
    #[serde(default)]
    pub note: Option<String>,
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
    /// Its central type (`text`, `number`, ...): a field of another type does not take it.
    #[serde(default)]
    pub kind: String,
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
    /// The object it belongs to ([`MapObject::name`]); absent when the schema names none.
    #[serde(default)]
    pub object: Option<String>,
    /// Why Kyubi's proposal for it is a guess a person should confirm; absent when it is not.
    #[serde(default)]
    pub guess: Option<String>,
}

/// "Will send" for one output under given lines (signed or not): what its own delivering code
/// renders for the newest readings, nothing sent, and the fit of those lines.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutputPreviewView {
    /// The output.
    pub output: String,
    /// What the fit check finds for these lines.
    pub fit: FitView,
    /// What would be sent, newest first, bounded by the settings; secrets masked.
    pub items: Vec<PreviewItemView>,
    /// Items the readings would make beyond those shown.
    pub more: u64,
    /// When the newest reading rendered was read.
    pub at_ms: Option<u64>,
    /// Why nothing could be rendered, in plain words; absent when it was.
    pub unavailable: Option<String>,
}

/// One request, row, line or message that would be sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreviewItemView {
    /// Where it would go.
    pub place: String,
    /// Its text in order.
    pub pieces: Vec<PreviewPieceView>,
}

/// A piece of an item's text, with the output field that produced it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreviewPieceView {
    /// The text.
    pub text: String,
    /// The output field that produced it; absent for framing.
    pub field: Option<String>,
    /// The field's value alone (the map's example); absent for framing.
    pub value: Option<String>,
}

/// One line of a map not signed yet: a central part to an output field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreviewLine {
    /// The central part.
    pub part: String,
    /// The output field.
    pub field: String,
}

/// One line a person changed: `field` takes `part`, or nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LineChange {
    /// The output field.
    pub field: String,
    /// The central part, or none to send nothing in it.
    #[serde(default)]
    pub part: Option<String>,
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
