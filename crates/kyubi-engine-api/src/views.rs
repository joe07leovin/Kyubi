//! Read-only screen views and the mapping edit a person makes on them. Every text value is
//! engine data (a tag, a pack word, a cause the engine already shows); this boundary holds no
//! vocabulary of its own.
use crate::{Digest, Name, Page};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    num::{NonZeroU64, NonZeroUsize},
};

/// Screen numbers a page uses, from the engine's settings, never from page code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScreenSettings {
    /// How often a page asks again.
    pub refresh_ms: NonZeroU64,
    /// Items a page asks for at once; never above the door's page budget.
    pub page_items: NonZeroUsize,
    /// A source with no reading for this long is shown as stale.
    pub stale_after_ms: NonZeroU64,
}

/// What the engine knows about whether a source is reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceState {
    /// Connected and readings arrive.
    Up,
    /// Connected or unknown, but no reading within the stale time.
    Stale,
    /// Down; the engine tries again at `next_try_ms`.
    Retrying,
    /// Down and not retried.
    Stopped,
    /// The status sample is too old to say anything about this source.
    Unknown,
}

/// One configured source, as `kyubi status` reports it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceView {
    /// Reviewed package and credential-free physical address, when configured.
    pub profile: Option<ConnectionView>,
    /// Configured source identity.
    pub source: String,
    /// Engine-derived state.
    pub state: SourceState,
    /// The engine's fixed cause, when it has one.
    pub cause: Option<String>,
    /// Beginning of the current outage.
    pub down_since_ms: Option<i64>,
    /// Last reading received.
    pub last_received_ms: Option<i64>,
    /// Next retry.
    pub next_try_ms: Option<i64>,
    /// Readings received in this run.
    pub received: u64,
}

/// Sources and the time of the status sample they come from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourcesView {
    /// Site and configured delivery metadata, independent of observed health.
    pub overview: SiteOverview,
    /// Engine clock when the view was made.
    pub at_ms: i64,
    /// When the status sample was taken; None when there is none.
    pub sampled_ms: Option<i64>,
    /// Bounded list.
    pub sources: Vec<SourceView>,
    /// Sources not listed because of the page budget.
    pub not_shown: u64,
}

/// A declared gap: the point has no data since `last_seen_ms`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GapView {
    /// Engine cause word, as `kyubi read` prints it.
    pub cause: String,
    /// Last good data.
    pub last_seen_ms: i64,
}

/// The latest record of one point, as `kyubi read` shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadingView {
    /// Exact source identity; never recovered by splitting display text.
    pub source: Option<String>,
    /// The source's own name for the point.
    pub point: String,
    /// Its meaning from the confirmed mapping; None when not mapped.
    pub meaning: Option<String>,
    /// Shown value; None when the latest record is a gap.
    pub value: Option<String>,
    /// Unit from the mapping.
    pub unit: Option<String>,
    /// Quality word from the quality words table; None when the source gives none.
    pub quality: Option<String>,
    /// Record time.
    pub at_ms: Option<i64>,
    /// Set when the latest record is a declared gap.
    pub gap: Option<GapView>,
}

/// Latest readings page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadingsView {
    /// Points known in all.
    pub total: u64,
    /// Points the engine stopped tracking at its configured limit.
    pub not_tracked: u64,
    /// Bounded page, ordered by point.
    pub page: Page<ReadingView>,
}

/// One node of the plant tree; a leaf is a signal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlantNode {
    /// Number of confirmed bound measures in this subtree.
    pub measures: u64,
    /// Engine-owned node identity, used to open its children.
    pub id: Name,
    /// The level's id from the schema pack; None for a signal.
    pub level: Option<String>,
    /// Shown text.
    pub label: String,
    /// Machine type, when the mapping gives one.
    pub class: Option<String>,
    /// Number of children.
    pub children: u64,
}

/// Tags the plant tree does not hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Unmapped {
    /// Answered No.
    pub declined: u64,
    /// Not sure yet.
    pub not_sure: u64,
    /// Configured but in no mapping row.
    pub not_in_mapping: u64,
}

/// Children of one node (or the top level).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlantView {
    /// Mapping view digest this tree comes from.
    pub view: Digest,
    /// Unmapped summary.
    pub unmapped: Unmapped,
    /// Bounded children.
    pub page: Page<PlantNode>,
}

/// A tag in the mapping, by the source's identity.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TagRef {
    /// Source.
    pub device: String,
    /// The source's address.
    pub address: String,
}

/// One cell of a mapping row, by its schema column.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CellView {
    /// Schema column name.
    pub column: String,
    /// Value.
    pub value: String,
}

/// An editable column, named by the schema pack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ColumnView {
    /// Schema column name.
    pub column: String,
    /// Header shown to people, from the pack.
    pub header: String,
}

/// A tag Kyubi is not sure of, with what the pre-fill guessed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UnsureTag {
    /// Representative of the engine-owned look-alike group on this mapping view.
    /// Opaque to clients; confirmation still uses review/apply, never this identity alone.
    pub cohort: TagRef,
    /// Identity.
    pub tag: TagRef,
    /// The source's own name.
    pub name: String,
    /// Guessed cells.
    pub guess: Vec<CellView>,
    /// Confidence word from the mapping row.
    pub confidence: String,
    /// The pre-fill's plain reason.
    pub reason: String,
    /// Other unsure tags of the same shape (confirmable together).
    pub look_alikes: u64,
    /// What the mapping check says a Yes would still need; empty when it can be confirmed as is.
    pub problems: Vec<String>,
}

/// Unsure tags page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UnsureView {
    /// Mapping view digest; a change names it so a stale view is refused.
    pub view: Digest,
    /// Columns a correction may set.
    pub columns: Vec<ColumnView>,
    /// Unsure tags in all.
    pub total: u64,
    /// Bounded page.
    pub page: Page<UnsureTag>,
}

/// A word in the mapping that the dictionary does not know.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UnknownWord {
    /// Column header the word is in, from the pack.
    pub column: String,
    /// The word.
    pub word: String,
}

/// One mapping edit, exactly what a person does in the workbook.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "edit", rename_all = "snake_case", deny_unknown_fields)]
pub enum MappingEdit {
    /// Answer Yes to the guess as it stands.
    Confirm {
        /// The tag.
        tag: TagRef,
    },
    /// Set cells, then answer Yes.
    Correct {
        /// The tag.
        tag: TagRef,
        /// Schema column to value.
        cells: BTreeMap<String, String>,
    },
    /// Answer Yes for this tag and every unsure tag of the same shape.
    ConfirmLookAlikes {
        /// The example tag.
        tag: TagRef,
    },
}

/// Operator-provided site identity; independent of any particular hierarchy vocabulary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SiteView {
    /// Stable configured site ID.
    pub id: String,
    /// Operator-facing site name.
    pub label: String,
    /// Optional area or purpose description.
    #[serde(default)]
    pub purpose: String,
}
/// Reviewed package metadata. No settings map, credentials or secret references cross here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConnectionView {
    /// Installed package ID.
    pub adapter: String,
    /// Exact installed version.
    pub version: String,
    /// Package-owned protocol or representation label.
    pub protocol: String,
    /// Canonical credential-free physical address, if declared.
    pub address: Option<String>,
    /// Configured selected channels.
    pub tags: u64,
    /// Reviewed collection intent, not observed health.
    pub enabled: bool,
}
/// Configured output with independently observed delivery state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DestinationView {
    /// Stable connection identity.
    pub id: String,
    /// Reviewed package metadata.
    pub profile: ConnectionView,
    /// Last observed state; absent until measured.
    pub state: Option<String>,
    /// Credential-redacted host diagnostic.
    pub cause: Option<String>,
    /// Last observed acknowledgement time.
    pub at_ms: Option<i64>,
    /// Pending records, if measured.
    pub backlog: Option<u64>,
}
/// Bounded site overview, with unknown measurements preserved as unknown.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SiteOverview {
    /// Existing command help; no execution capability.
    pub command_help: BTreeMap<String, String>,
    /// Explicit site metadata from screen settings; none means not configured.
    pub site: Option<SiteView>,
    /// Collector identity.
    pub collector: String,
    /// Observed source workers with an epoch and an up session link.
    pub runtimes: u64,
    /// Confirmed mapped tags.
    pub named: u64,
    /// Naming proposals requiring review (separate from missing readings).
    pub needs_naming: u64,
    /// Distinct source-qualified named assets.
    pub assets: u64,
    /// Points missing a value or a name, without double-counting their overlap.
    pub missing: u64,
    /// Measured WAL segment bytes.
    pub log_bytes: Option<u64>,
    /// Filesystem capacity at the WAL location, not a fabricated WAL quota.
    pub capacity_bytes: Option<u64>,
    /// Storage observation time, independent of the status sample.
    pub storage_at_ms: Option<i64>,
    /// Configured outputs (including disabled ones), bounded by the door page budget.
    pub outputs: Vec<DestinationView>,
    /// Configured outputs outside this bounded response.
    pub outputs_not_shown: u64,
}
/// One confirmed mapping binding and its latest sealed reading, joined by identity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MeasureView {
    /// Exact bound source tag.
    pub tag: TagRef,
    /// Mapping-provided measure name (raw address if unnamed).
    pub measure: String,
    /// Dictionary-provided signal category; no built-in category vocabulary.
    pub kind: Option<String>,
    /// Confirmed mapping unit.
    pub unit: Option<String>,
    /// Latest sealed reading or declared gap, absent until observed.
    pub reading: Option<ReadingView>,
}
/// Selected subtree's confirmed measures, with the ancestor relation supplied by the engine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MeasuresView {
    /// Owning machine metadata, absent for legacy non-owner tree selections.
    #[serde(default)]
    pub machine: Option<Box<MachineView>>,
    /// Same mapping revision as the plant tree.
    pub view: Digest,
    /// Selected node.
    pub node: PlantNode,
    /// Immediate containing node, when present.
    pub parent: Option<PlantNode>,
    /// Total bound measures in this subtree.
    pub total: u64,
    /// Bounded page.
    pub page: Page<MeasureView>,
}

/// A schema-declared owning machine, with dictionary evidence, never a guessed tree level.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MachineView {
    /// Stable model owner identity and measure count.
    pub node: PlantNode,
    /// Containing model node's label, empty when the owner has no parent.
    pub place: String,
    /// Selected schema identity.
    pub schema: String,
    /// Confirmed machine type when present.
    pub kind: Option<String>,
    /// Original required statements from the selected dictionary.
    pub requirements: Vec<String>,
}
/// Bounded owner inventory, grouped by its supplied place labels in the UI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MachinesView {
    /// Current mapping revision.
    pub view: Digest,
    /// Total mapped owners.
    pub total: u64,
    /// Distinct declared places.
    pub places: u64,
    /// Bounded inventory page.
    pub page: Page<MachineView>,
}

/// Who is asking, as the door identified them from their login, and the roles the door knows.
/// A person's role comes with their login; another role needs another login.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ViewerView {
    /// The person; None for configured local anonymous access.
    pub person: Option<String>,
    /// Their role from the door's settings.
    pub role: Option<String>,
    /// Every role the door's settings name, in name order.
    pub roles: Vec<String>,
}

/// What a person has chosen so far for the site being set up, held by the engine. Nothing in it
/// runs until the reviewed draft is signed. It never holds a secret value.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetupDraft {
    /// The site's name as people say it; None until someone types it.
    #[serde(default)]
    pub site_name: Option<String>,
    /// The schema pack chosen to hold the site's context; None until chosen.
    #[serde(default)]
    pub schema: Option<String>,
    /// Who changed the draft last, and when by the engine's clock; None for an untouched draft.
    #[serde(default)]
    pub changed: Option<DraftChange>,
}

/// One change to a draft: who and when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DraftChange {
    /// The person who made it.
    pub by: String,
    /// Engine clock, milliseconds.
    pub at_ms: i64,
}

/// The set-up draft as the screen sees it, with the digest an edit must be made on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetupDraftView {
    /// Digest of the stored draft; an edit made on another one is refused as stale.
    pub view: Digest,
    /// The draft.
    pub draft: SetupDraft,
}

/// One edit a person makes to the set-up draft.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "edit", rename_all = "snake_case", deny_unknown_fields)]
pub enum SetupEdit {
    /// Name the site.
    SiteName {
        /// The name as typed; surrounding spaces are dropped.
        name: String,
    },
    /// Choose the schema pack that holds the site's context, by its identifier.
    Schema {
        /// One of the engine's offered packs; the engine checks it is offered.
        pack: String,
    },
}

/// What the set-up form can offer, from the engine's own packs and packages.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetupChoices {
    /// Schema packs in the configured schema folder that can be chosen.
    pub schemas: Vec<SchemaChoice>,
}

/// One schema pack a site can keep its context in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SchemaChoice {
    /// Pack identifier.
    pub id: String,
    /// Its levels in order, by the pack's own column headers.
    pub levels: Vec<String>,
    /// How a value is named under it, from the pack's template and column examples.
    pub example: String,
    /// Whether this engine's configuration uses it now.
    pub in_use: bool,
}

impl SetupDraft {
    /// The draft after `edit` by `by` at `at_ms`. A value longer than `max_bytes`, empty, or
    /// holding a control character is refused and the draft is unchanged.
    pub fn edited(
        &self,
        edit: &SetupEdit,
        by: &Name,
        at_ms: i64,
        max_bytes: NonZeroUsize,
    ) -> Result<Self, crate::Error> {
        let mut next = self.clone();
        match edit {
            SetupEdit::SiteName { name } => {
                let name = name.trim();
                if name.is_empty()
                    || name.len() > max_bytes.get()
                    || name.chars().any(char::is_control)
                {
                    return Err(crate::Error::InvalidRequest);
                }
                next.site_name = Some(name.to_owned());
            }
            SetupEdit::Schema { pack } => {
                if pack.is_empty()
                    || pack.len() > max_bytes.get()
                    || !pack
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
                {
                    return Err(crate::Error::InvalidRequest);
                }
                next.schema = Some(pack.clone());
            }
        }
        next.changed = Some(DraftChange {
            by: by.as_str().to_owned(),
            at_ms,
        });
        Ok(next)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod setup_tests {
    use super::*;

    fn by() -> Name {
        Name::new("engineer").unwrap()
    }
    const MAX: NonZeroUsize = NonZeroUsize::new(16).unwrap();

    #[test]
    fn a_name_is_trimmed_and_records_who_and_when() {
        let edit = SetupEdit::SiteName {
            name: "  Cork packaging ".into(),
        };
        let next = SetupDraft::default().edited(&edit, &by(), 7, MAX);
        assert_eq!(
            next,
            Ok(SetupDraft {
                site_name: Some("Cork packaging".into()),
                schema: None,
                changed: Some(DraftChange {
                    by: "engineer".into(),
                    at_ms: 7
                }),
            })
        );
    }

    #[test]
    fn hostile_or_empty_names_are_refused() {
        for name in ["", "   ", "Cork\npackaging", "a\u{0}b", "seventeen bytes!!"] {
            let edit = SetupEdit::SiteName { name: name.into() };
            assert_eq!(
                SetupDraft::default().edited(&edit, &by(), 1, MAX),
                Err(crate::Error::InvalidRequest),
                "{name:?}"
            );
        }
        // Text aimed at a query language or a path is only a name: kept as typed, never run.
        for name in ["x'; DROP t;--", "../../etc"] {
            let edit = SetupEdit::SiteName { name: name.into() };
            let next = SetupDraft::default().edited(&edit, &by(), 1, MAX);
            assert_eq!(next.map(|d| d.site_name), Ok(Some(name.into())));
        }
    }

    #[test]
    fn a_schema_is_kept_by_its_identifier_and_anything_else_is_refused() {
        let pick = |pack: &str| {
            SetupDraft::default().edited(&SetupEdit::Schema { pack: pack.into() }, &by(), 1, MAX)
        };
        assert_eq!(pick("isa95").map(|d| d.schema), Ok(Some("isa95".into())));
        for hostile in [
            "",
            "../isa95",
            "isa95.toml;rm",
            "a b",
            "x".repeat(17).as_str(),
        ] {
            assert_eq!(
                pick(hostile),
                Err(crate::Error::InvalidRequest),
                "{hostile:?}"
            );
        }
    }
}
