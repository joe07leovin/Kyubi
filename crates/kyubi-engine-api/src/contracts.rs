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
    /// The mapped fields the last check could not check against the target itself: Kyubi's
    /// own writer makes them (the target cannot describe itself), or the first write creates
    /// them. Empty: every field was checked against the target, or no check ran yet.
    #[serde(default)]
    pub unchecked: Vec<UncheckedFieldView>,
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

/// A mapped field the contract check could not check against the target itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UncheckedFieldView {
    /// The field, as the edge schema names it.
    pub field: String,
    /// Why it was not checked.
    pub why: UncheckedWhy,
}

/// Why a mapped field was not checked against the target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UncheckedWhy {
    /// The target cannot describe itself; Kyubi's own writer makes this field.
    SelfMade,
    /// The target keeps no schema before data arrives; the first write creates this field.
    Created,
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
    /// The confirmed source languages, in the order naming consults them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub languages: Vec<String>,
    /// The preferred output label language, when selected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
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

/// "What came in" for one source: the newest record of each name it sends, newest first, as
/// received before any mapping (at most the `[source] came_in` setting; the count is whole).
/// Read-only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceCameInView {
    /// The source.
    pub source: String,
    /// The records.
    pub items: Vec<CameInRow>,
    /// Names the source sent a record for; more than shown when the page is full.
    pub total: u64,
    /// Why nothing could be read, in plain words; absent when it was read.
    pub unavailable: Option<String>,
}

/// One inbound record as received.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CameInRow {
    /// The source's own name (address or path), in pieces: each level's value marked with the
    /// source field the contract reads it as (signed, else proposed); unmarked between.
    pub name: Vec<CameInPiece>,
    /// The value as text, as the source sent it.
    pub value: Option<String>,
    /// Its unit, when the source or the mapping says it.
    pub unit: Option<String>,
    /// The quality word.
    pub quality: Option<String>,
    /// When it was read.
    pub at_ms: Option<i64>,
}

/// A piece of a received name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CameInPiece {
    /// The text.
    pub text: String,
    /// The source field that reads it; absent for marks and separators.
    pub field: Option<String>,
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
    /// Evidence from the signed naming pattern, or the proposed pattern before signing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language_sample: Option<SourceLanguageSample>,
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

/// Dictionary matches across a source's nonblank name parts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceLanguageSample {
    /// All parts considered, including those no installed language recognized.
    pub parts: usize,
    /// Installed languages in descending match order. A part may match several languages.
    pub languages: Vec<SourceLanguageHits>,
}

/// How often one language matched the sampled name parts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceLanguageHits {
    /// Language pack tag.
    pub language: String,
    /// Parts recognized by this language.
    pub matched: usize,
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
