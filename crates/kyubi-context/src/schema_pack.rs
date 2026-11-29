//! Explicit, bounded schema-pack discovery and resolution. No pack is selected implicitly.
use kyubi_context_contract::context::{
    ContextError, ContextResolver, Level, Path, ResolvedContext,
};
use regex::Regex;
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroUsize,
    path::{Path as FsPath, PathBuf},
};

/// Operator-selected context inputs. An empty selection keeps exact source addresses.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Selection {
    /// Directory containing data packs, relative to the configuration file when not absolute.
    pub directory: Option<PathBuf>,
    /// Explicit active packs, composed in this order.
    #[serde(default)]
    pub packs: Vec<String>,
    /// Captured defaults for levels that are not cells in the mapping file.
    #[serde(default)]
    pub defaults: BTreeMap<String, String>,
}

/// One pack-defined hierarchy component.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LevelRule {
    /// Stable level identifier.
    pub id: String,
    /// Mapping column; absence means the identifier itself.
    pub field: Option<String>,
    /// How people name the level where it has no column of its own ("Enterprise").
    #[serde(default)]
    pub label: Option<String>,
    /// A level a plant may not have (no process units: AREA3/DEV1/PV): left empty, it is left
    /// out of the path and of the topic instead of refusing the tag.
    #[serde(default)]
    pub optional: bool,
}
/// One place level of the selected schema, as `Engine::place_levels` reads it from the pack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaceLevel {
    /// Stable level identifier.
    pub id: String,
    /// The field that holds its value (a tag's column, or the site's default).
    pub field: String,
    /// The words people use for it: the level's label, else its column's header.
    pub label: String,
    /// Whether every tag has its own value (a column); otherwise the site has one for all.
    pub per_tag: bool,
    /// Whether a resolved tag needs a value for it.
    pub required: bool,
}
/// Segment validation and normalization, owned by data rather than a named standard.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SegmentRule {
    /// Full-match regular expression.
    pub pattern: String,
    /// Maximum encoded component bytes.
    pub max_bytes: NonZeroUsize,
    /// Normalize human names using the existing slug suggester before checking.
    pub slug: bool,
}
/// An arbitrary role; names and meanings are not an engine enumeration.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Role {
    /// Stored code.
    pub id: String,
    /// Operator label.
    pub label: String,
    /// Plain meaning.
    pub description: String,
    /// This choice means the absence of a role.
    #[serde(default)]
    pub empty: bool,
}
/// Optional, declarative correspondence to another schema.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Alignment {
    /// Referenced pack identifier.
    pub pack: String,
    /// Local level to referenced level.
    pub levels: BTreeMap<String, String>,
}
/// Complete presentation metadata of a mapping column.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Column {
    /// Stable field identifier.
    pub name: String,
    /// Workbook sheet category.
    pub sheet: String,
    /// Column order in that sheet.
    pub position: u16,
    /// Stable order in a flat mapping file.
    #[serde(default)]
    pub order: usize,
    /// Visible form order, independent of file ordering.
    #[serde(default = "last_position")]
    pub view_order: usize,
    /// Width in characters.
    pub width: u16,
    /// Plain validation/help text.
    pub description: String,
    /// Structural cell type.
    pub kind: String,
    /// Declared allowed-value source.
    pub allowed: String,
    /// Presentation group.
    pub group: String,
    /// Visible label.
    pub header: String,
    /// Example cell.
    pub example: String,
    /// Visible without any optional layer.
    pub always_visible: bool,
    /// Layers making this field visible.
    pub enabled_for: Vec<String>,
    /// Required regardless of optional layers.
    pub required_always: bool,
    /// Layers requiring this field.
    pub required_for: Vec<String>,
}
/// One summary column: row cells and neutral computed values share one declarative layout.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SummaryColumn {
    /// Visible heading.
    pub header: String,
    /// Structural source: cell, count, confidence, answer, device or check.
    pub kind: String,
    /// Declared cell name for a cell source.
    pub field: Option<String>,
    /// Width in workbook character units.
    pub width: f64,
}
/// One semantic review column, separate from the fields available in an editor.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewColumn {
    /// Declared cell identity.
    pub field: String,
    /// Compact table heading.
    pub header: String,
    /// Maximum display width in terminal cells.
    pub width: NonZeroUsize,
    /// Show only in the existing wide review layout.
    #[serde(default)]
    pub wide: bool,
}
/// How a schema pack is offered (owner 2026-11-22: packs chosen as cards like the plugin cards).
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PackCard {
    /// Its name as people say it ("ISA-95").
    pub title: String,
    /// One line: what it is for.
    pub line: String,
    /// Line icon as path data on a 16 grid (same form as a package card's).
    #[serde(default)]
    pub icon: Vec<String>,
    /// Offered first and chosen to start with when nothing is in use.
    #[serde(default)]
    pub recommended: bool,
    /// Machine types a site starts with under this pack.
    #[serde(default)]
    pub machine_types: Vec<String>,
    /// What each machine type measures ("Pump" → speed, pressure, flow); data, never code.
    #[serde(default)]
    pub measures: BTreeMap<String, Vec<String>>,
    /// The field the site's own name fills in a preview ("site"); data, never code.
    #[serde(default)]
    pub site_field: String,
    /// One example value per level or column, used to show how a name reads under the pack.
    #[serde(default)]
    pub example: BTreeMap<String, String>,
    /// The catalogue category it is filed under ("Standards"); data, never code.
    #[serde(default)]
    pub category: String,
    /// What the pack is for: empty for a structure a site is built in; `naming` for a pack that
    /// only reads tag names (ISA-5.1), used by the tag names step, never offered as a structure.
    #[serde(default)]
    pub role: String,
}

/// A relation a person may propose between two machines: the relation shape its rows are kept
/// as, and the words for it read both ways.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LinkKind {
    /// Document readers and their finding kinds that can suggest this relation for review.
    #[serde(default)]
    pub document_findings: BTreeMap<String, Vec<String>>,
    /// The declared relation shape (two endpoints, both machines).
    pub shape: String,
    /// The words from the first machine: "feeds".
    pub forward: String,
    /// The words from the second: "fed by".
    pub back: String,
}

/// Schema pack as stored. Parent composition is resolved before any consumer sees it.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SchemaPack {
    /// Naming policy for dictionary-derived links and single-member references.
    pub relationships: Option<crate::shape_rules::Policy>,
    /// Declared thing and relation types.
    #[serde(default)]
    pub shape: BTreeMap<String, kyubi_context_contract::context_rows::Definition>,
    /// Projection selections from confirmed mapping inputs.
    #[serde(default)]
    pub projection: BTreeMap<String, crate::shape::ProjectionRule>,
    /// Relations a person may propose between two machines ("feeds"), each kept as a row of
    /// a declared relation shape. Data, never a list in code.
    #[serde(default)]
    pub links: BTreeMap<String, LinkKind>,
    /// Optional site-owned evidence choices, inherited with this pack.
    pub evidence: Option<crate::mapping_evidence::EvidencePolicy>,
    /// Typed record slot to physical mapping column name.
    #[serde(default)]
    pub slots: BTreeMap<String, String>,
    /// Stable identifier, independent of its filename.
    pub id: String,
    /// Abstract metadata packs cannot be selected on their own.
    #[serde(default, rename = "abstract")]
    pub abstract_pack: bool,
    /// Ordered parent identifiers.
    #[serde(default)]
    pub extends: Vec<String>,
    /// Ordered level definitions.
    pub levels: Option<Vec<LevelRule>>,
    /// Optional file-format path projection; active hierarchies use their declared fields.
    pub mapping_path_fields: Option<Vec<String>>,
    /// Segment rules.
    pub segment: Option<SegmentRule>,
    /// How the pack is offered where a person chooses one: its card (title, one line, icon,
    /// whether recommended, machine types it starts with, and an example name). Data, never code.
    #[serde(default)]
    pub card: Option<PackCard>,
    /// Rendered publication path.
    pub topic_template: Option<String>,
    /// Owning entity level used for grouping.
    pub owner_level: Option<String>,
    /// Label template of a member on that entity.
    pub member_template: Option<String>,
    /// Field holding a declared role, when roles apply.
    pub role_field: Option<String>,
    /// Level at which role uniqueness is checked.
    pub batch_at: Option<String>,
    /// Role declarations.
    #[serde(default)]
    pub roles: Vec<Role>,
    /// Explicit correspondence, never inferred from a pack name.
    pub aligns: Option<Alignment>,
    /// Row fields identifying an entity, ordered from outermost to owning field.
    #[serde(default)]
    pub entity_fields: Vec<String>,
    /// Fields safely shared across selected rows, in presentation order.
    #[serde(default)]
    pub shared_fields: Vec<String>,
    /// Editable semantic fields, in presentation order.
    #[serde(default)]
    pub edit_fields: Vec<String>,
    /// Naming-result keys to declared mapping columns. Empty disables suggestions.
    #[serde(default)]
    pub naming: BTreeMap<String, String>,
    /// Pack-owned presentation copy and legacy interchange labels.
    #[serde(default)]
    pub presentation: BTreeMap<String, String>,
    /// Summary presentation and grouping, independent of hierarchy depth.
    #[serde(default)]
    pub summary: Vec<SummaryColumn>,
    /// Row cells identifying one summary group within its source connection.
    #[serde(default)]
    pub summary_keys: Vec<String>,
    /// Responsive semantic review columns, in display order.
    #[serde(default)]
    pub review_columns: Vec<ReviewColumn>,
    /// File and workbook columns.
    #[serde(default)]
    pub columns: Vec<Column>,
}
fn last_position() -> usize {
    usize::MAX
}
fn invalid(field: impl Into<String>, reason: impl Into<String>) -> ContextError {
    ContextError {
        field: field.into(),
        reason: reason.into(),
    }
}
/// The texts of the packs a person uploaded, kept in `directory`; none when it does not exist.
///
/// # Errors
/// The folder cannot be read.
pub fn company_texts(directory: &FsPath, limit: NonZeroUsize) -> Result<Vec<String>, ContextError> {
    if !directory.is_dir() {
        return Ok(Vec::new());
    }
    Ok(
        crate::pack_files::documents(directory, limit, "company schema")
            .map_err(|reason| invalid("company packs", reason))?
            .into_iter()
            .map(|(_, text)| text)
            .collect(),
    )
}

/// An immutable catalog captured at configuration load.
#[derive(Clone, Debug)]
pub struct Catalog {
    packs: BTreeMap<String, SchemaPack>,
    limit: NonZeroUsize,
    /// Packs a person uploaded for this site (the company's own), beside the shipped ones.
    company: BTreeSet<String>,
}
impl Catalog {
    /// Discover every regular TOML file under a total byte budget, without executing code.
    pub fn load(directory: &FsPath, limit: NonZeroUsize) -> Result<Self, ContextError> {
        let mut packs = BTreeMap::new();
        for pack in crate::pack_files::load::<SchemaPack>(directory, limit, "schema")
            .map_err(|reason| invalid("pack", reason))?
        {
            if pack.id.is_empty() || packs.insert(pack.id.clone(), pack).is_some() {
                return Err(invalid("pack", "empty or repeated pack identifier"));
            }
        }
        Ok(Self {
            packs,
            limit,
            company: BTreeSet::new(),
        })
    }
    /// The shipped packs in `directory`, then each of `company` (the texts of packs a person
    /// uploaded for this site). A company pack never replaces a shipped one.
    ///
    /// # Errors
    /// As [`Catalog::load`], or a company pack does not read or repeats an identifier.
    pub fn load_with(
        directory: &FsPath,
        company: &[String],
        limit: NonZeroUsize,
    ) -> Result<Self, ContextError> {
        let mut catalog = Self::load(directory, limit)?;
        for text in company {
            catalog
                .insert_company(text)
                .map_err(|reason| invalid("company pack", reason))?;
        }
        Ok(catalog)
    }

    /// Whether `id` is a pack a person uploaded for this site.
    pub fn is_company(&self, id: &str) -> bool {
        self.company.contains(id)
    }

    /// Check an uploaded pack's text as the catalog would use it: it reads as a schema pack,
    /// its identifier is new, it can be chosen, and it composes with the packs it extends. The
    /// reason is said in plain words; nothing is kept.
    ///
    /// # Errors
    /// Why the text is not a pack a site can use.
    pub fn check_upload(&self, text: &str) -> Result<String, String> {
        let mut next = self.clone();
        let id = next.insert_company(text)?;
        if next.packs[&id].abstract_pack {
            return Err(format!(
                "\"{id}\" is marked abstract: a site cannot use it on its own"
            ));
        }
        next.select(&Selection {
            directory: None,
            packs: vec![id.clone()],
            defaults: BTreeMap::new(),
        })
        .map_err(|e| format!("\"{id}\" does not fit together: {}", e.reason))?;
        Ok(id)
    }

    fn insert_company(&mut self, text: &str) -> Result<String, String> {
        if text.len() > self.limit.get() {
            return Err("The file is too large for a schema pack".into());
        }
        let pack: SchemaPack = toml::from_str(text).map_err(|e| {
            if e.message().contains("missing field `id`") {
                return "The pack has no id: add id = \"your-schema\" at the top".to_owned();
            }
            let first = e.message().lines().next().unwrap_or("").trim().to_owned();
            match e.span() {
                Some(span) => {
                    let line = text[..span.start.min(text.len())].lines().count().max(1);
                    format!("The file is not a schema pack: line {line}: {first}")
                }
                None => format!("The file is not a schema pack: {first}"),
            }
        })?;
        if pack.id.trim().is_empty() {
            return Err("The pack has no id: add id = \"your-schema\" at the top".into());
        }
        if self.packs.contains_key(&pack.id) {
            return Err(format!(
                "A pack called \"{}\" is already here: give yours another id",
                pack.id
            ));
        }
        let id = pack.id.clone();
        self.packs.insert(id.clone(), pack);
        self.company.insert(id.clone());
        Ok(id)
    }

    /// Identifiers of the packs a person can choose, in name order; abstract packs are left out.
    pub fn selectable(&self) -> Vec<String> {
        self.packs
            .values()
            .filter(|p| !p.abstract_pack)
            .map(|p| p.id.clone())
            .collect()
    }
    /// Resolve explicit selections. No selection does not consult any shipped fallback.
    pub fn select(&self, selection: &Selection) -> Result<Engine, ContextError> {
        if selection.packs.is_empty() {
            return Ok(Engine::empty(self.limit));
        }
        let mut merged = SchemaPack::default();
        let mut visited = BTreeSet::new();
        let mut visiting = BTreeSet::new();
        for selected in &selection.packs {
            if self
                .packs
                .get(selected)
                .ok_or_else(|| invalid(selected, "unknown schema pack"))?
                .abstract_pack
            {
                return Err(invalid(selected, "abstract schema cannot be selected"));
            }
            let mut stack = vec![(selected.as_str(), false)];
            while let Some((id, leave)) = stack.pop() {
                if leave {
                    visiting.remove(id);
                    visited.insert(id.to_owned());
                    let next = &self.packs[id];
                    merged.id = next.id.clone();
                    if let Some(levels) = &next.levels {
                        merged.levels = Some(levels.clone());
                    }
                    if next.mapping_path_fields.is_some() {
                        merged
                            .mapping_path_fields
                            .clone_from(&next.mapping_path_fields);
                    }
                    if next.segment.is_some() {
                        merged.segment.clone_from(&next.segment);
                    }
                    if next.card.is_some() {
                        merged.card.clone_from(&next.card);
                    }
                    if next.topic_template.is_some() {
                        merged.topic_template.clone_from(&next.topic_template);
                    }
                    if next.owner_level.is_some() {
                        merged.owner_level.clone_from(&next.owner_level);
                    }
                    if next.member_template.is_some() {
                        merged.member_template.clone_from(&next.member_template);
                    }
                    if next.role_field.is_some() {
                        merged.role_field.clone_from(&next.role_field);
                    }
                    if next.batch_at.is_some() {
                        merged.batch_at.clone_from(&next.batch_at);
                    }
                    if next.aligns.is_some() {
                        merged.aligns.clone_from(&next.aligns);
                    }
                    for (target, source) in [
                        (&mut merged.entity_fields, &next.entity_fields),
                        (&mut merged.shared_fields, &next.shared_fields),
                        (&mut merged.edit_fields, &next.edit_fields),
                    ] {
                        if !source.is_empty() {
                            target.clone_from(source);
                        }
                    }
                    if !next.summary.is_empty() {
                        merged.summary.clone_from(&next.summary);
                    }
                    for column in &next.review_columns {
                        if let Some(existing) = merged
                            .review_columns
                            .iter_mut()
                            .find(|entry| entry.field == column.field)
                        {
                            *existing = column.clone();
                        } else {
                            merged.review_columns.push(column.clone());
                        }
                    }
                    if !next.summary_keys.is_empty() {
                        merged.summary_keys.clone_from(&next.summary_keys);
                    }
                    if next.relationships.is_some() {
                        merged.relationships = next.relationships.clone();
                    }
                    for (name, definition) in &next.shape {
                        if let Some(old) = merged.shape.get_mut(name) {
                            for (attribute, kind) in &definition.attributes {
                                if old
                                    .attributes
                                    .get(attribute)
                                    .is_some_and(|prior| prior != kind)
                                {
                                    return Err(invalid(name, "child contradicts attribute type"));
                                }
                            }
                            for (field, target) in &definition.references {
                                if old
                                    .references
                                    .get(field)
                                    .is_some_and(|prior| prior != target)
                                {
                                    return Err(invalid(
                                        name,
                                        "child contradicts reference target",
                                    ));
                                }
                            }
                            if !old.endpoints.is_empty()
                                && !definition.endpoints.is_empty()
                                && old.endpoints != definition.endpoints
                            {
                                return Err(invalid(name, "child contradicts relation endpoints"));
                            }
                            old.attributes.extend(definition.attributes.clone());
                            old.references.extend(definition.references.clone());
                            if !definition.endpoints.is_empty() {
                                old.endpoints = definition.endpoints.clone();
                            }
                            old.acyclic |= definition.acyclic;
                        } else {
                            merged.shape.insert(name.clone(), definition.clone());
                        }
                    }
                    for (name, projection) in &next.projection {
                        if let Some(old) = merged.projection.get_mut(name) {
                            old.fields.extend(projection.fields.clone());
                        } else {
                            merged.projection.insert(name.clone(), projection.clone());
                        }
                    }
                    merged.slots.extend(next.slots.clone());
                    merged.links.extend(next.links.clone());
                    if next.evidence.is_some() {
                        merged.evidence = next.evidence.clone();
                    }
                    merged.naming.extend(next.naming.clone());
                    merged.presentation.extend(next.presentation.clone());
                    for column in &next.columns {
                        if let Some(old) = merged
                            .columns
                            .iter_mut()
                            .find(|c| c.name == column.name && c.sheet == column.sheet)
                        {
                            *old = column.clone();
                        } else {
                            merged.columns.push(column.clone());
                        }
                    }
                    for role in &next.roles {
                        if let Some(old) = merged.roles.iter_mut().find(|r| r.id == role.id) {
                            *old = role.clone();
                        } else {
                            merged.roles.push(role.clone());
                        }
                    }
                    continue;
                }
                if visited.contains(id) {
                    continue;
                }
                if !visiting.insert(id) {
                    return Err(invalid(id, "schema inheritance cycle"));
                }
                let pack = self
                    .packs
                    .get(id)
                    .ok_or_else(|| invalid(id, "unknown parent schema"))?;
                stack.push((id, true));
                stack.extend(
                    pack.extends
                        .iter()
                        .rev()
                        .map(|parent| (parent.as_str(), false)),
                );
            }
        }
        merged.columns.sort_by_key(|column| column.order);
        if let Some(aligns) = &merged.aligns {
            let mut projected = self.clone();
            for pack in projected.packs.values_mut() {
                pack.aligns = None;
            }
            let target = projected.select(&Selection {
                packs: vec![aligns.pack.clone()],
                ..Default::default()
            })?;
            let source_levels = merged.levels.as_deref().unwrap_or_default();
            let target_levels = target.pack.levels.as_deref().unwrap_or_default();
            if aligns.levels.iter().any(|(from, to)| {
                !source_levels.iter().any(|l| &l.id == from)
                    || !target_levels.iter().any(|l| &l.id == to)
            }) {
                return Err(invalid("aligns", "unknown aligned level"));
            }
        }
        Engine::new(merged, selection.defaults.clone(), visited, self.limit)
    }
}
/// One captured schema; immutable and safe to share between readers.
#[derive(Clone, Debug)]
pub struct Engine {
    pub(crate) dictionary: crate::dictionary_pack::Dictionary,
    naming: crate::naming_pack::Naming,
    /// Resolved metadata, including columns and declared roles.
    pub pack: SchemaPack,
    /// Complete active parent closure, for column applicability.
    pub active: BTreeSet<String>,
    defaults: BTreeMap<String, String>,
    matcher: Option<Regex>,
    limit: NonZeroUsize,
}
impl Engine {
    /// Construct the explicit no-pack state without reading any catalog.
    #[allow(
        clippy::expect_used,
        reason = "neutral file metadata is checked by pack tests"
    )]
    pub fn empty(limit: NonZeroUsize) -> Self {
        Self {
            dictionary: Default::default(),
            naming: Default::default(),
            pack: toml::from_str(include_str!("../../../context/schema/common.toml"))
                .expect("valid neutral file metadata"),
            active: BTreeSet::new(),
            defaults: BTreeMap::new(),
            matcher: None,
            limit,
        }
    }
    fn new(
        pack: SchemaPack,
        defaults: BTreeMap<String, String>,
        active: BTreeSet<String>,
        limit: NonZeroUsize,
    ) -> Result<Self, ContextError> {
        crate::shape::validate(&pack.shape, &pack.projection).map_err(|e| invalid("shape", e))?;
        let mut kind_numbers = BTreeMap::new();
        for (id, link) in &pack.links {
            let number = kyubi_context_contract::model_edition::kind_number(id);
            if let Some(previous) = kind_numbers.insert(number, id) {
                return Err(invalid(
                    "links",
                    format!("link kinds {previous} and {id} share number {number}"),
                ));
            }
            let ok = pack.shape.get(&link.shape).is_some_and(|d| {
                let [a, b] = d.endpoints.as_slice() else {
                    return false;
                };
                let (ta, tb) = (d.references.get(a), d.references.get(b));
                ta.is_some() && ta == tb
            });
            if !ok
                || [id, &link.forward, &link.back]
                    .iter()
                    .any(|w| w.trim().is_empty())
            {
                return Err(invalid(
                    id,
                    "a link names a relation shape with two endpoints of one kind, and its words",
                ));
            }
        }
        if let Some(policy) = &pack.evidence {
            policy.validate().map_err(|e| invalid("evidence", &e))?;
        }
        let mut slots = BTreeSet::new();
        for (role, name) in &pack.slots {
            if crate::mapping_schema::col::default_slot(role).is_none()
                || name.is_empty()
                || !slots.insert(name.to_ascii_lowercase())
            {
                return Err(invalid(
                    "slots",
                    "unknown role or repeated/empty mapping column",
                ));
            }
        }
        let levels = pack.levels.as_deref().unwrap_or_default();
        let mut ids = BTreeSet::new();
        if levels
            .iter()
            .any(|level| level.id.is_empty() || !ids.insert(&level.id))
        {
            return Err(invalid("levels", "empty or repeated level identifier"));
        }
        for reference in [pack.owner_level.as_ref(), pack.batch_at.as_ref()]
            .into_iter()
            .flatten()
        {
            if !ids.contains(reference) {
                return Err(invalid(reference, "unknown grouping level"));
            }
        }
        let fields: BTreeSet<_> = pack
            .columns
            .iter()
            .map(|column| column.name.as_str())
            .collect();
        for name in pack
            .entity_fields
            .iter()
            .chain(&pack.shared_fields)
            .chain(&pack.edit_fields)
            .chain(pack.naming.values())
            .chain(&pack.summary_keys)
        {
            if !fields.contains(name.as_str()) {
                return Err(invalid(name, "presentation references an undeclared field"));
            }
        }
        let semantic = |name: &str| {
            let slot = pack
                .slots
                .iter()
                .find(|(_, physical)| physical.eq_ignore_ascii_case(name))
                .and_then(|(role, _)| crate::mapping_schema::col::default_slot(role));
            crate::mapping_schema::semantic_field(slot.unwrap_or(name))
        };
        if pack.role_field.as_ref().is_some_and(|name| !semantic(name)) {
            return Err(invalid(
                "role_field",
                "source identity and review evidence cannot hold a context role",
            ));
        }
        for name in pack
            .shared_fields
            .iter()
            .chain(&pack.edit_fields)
            .chain(pack.naming.values())
        {
            if !semantic(name) {
                return Err(invalid(
                    name,
                    "source identity and review evidence are not editable context",
                ));
            }
        }
        let mut review_fields = BTreeSet::new();
        for column in &pack.review_columns {
            if !fields.contains(column.field.as_str())
                || column.header.trim().is_empty()
                || !review_fields.insert(&column.field)
            {
                return Err(invalid(
                    "review_columns",
                    "invalid review column descriptor",
                ));
            }
        }
        for column in &pack.summary {
            if !column.width.is_finite()
                || column.width <= 0.0
                || column.header.is_empty()
                || !["cell", "count", "confidence", "answer", "device", "check"]
                    .contains(&column.kind.as_str())
            {
                return Err(invalid("summary", "invalid summary column descriptor"));
            }
            if column.kind == "cell"
                && column
                    .field
                    .as_ref()
                    .is_none_or(|name| !fields.contains(name.as_str()))
            {
                return Err(invalid(
                    "summary",
                    "cell source references an undeclared field",
                ));
            }
        }
        if !pack.summary.is_empty()
            && pack
                .summary
                .iter()
                .filter(|column| column.kind == "answer")
                .count()
                != 1
        {
            return Err(invalid("summary", "exactly one answer column is required"));
        }
        let matcher = if levels.is_empty() {
            None
        } else {
            let rule = pack
                .segment
                .as_ref()
                .ok_or_else(|| invalid("segment", "segment rule required"))?;
            Some(
                regex::RegexBuilder::new(&format!("^(?:{})$", rule.pattern))
                    .size_limit(limit.get())
                    .build()
                    .map_err(|_| invalid("segment", "invalid or excessive segment expression"))?,
            )
        };
        if !levels.is_empty() && pack.topic_template.is_none() {
            return Err(invalid("topic_template", "publication template required"));
        }
        let engine = Self {
            dictionary: Default::default(),
            naming: Default::default(),
            pack,
            active,
            defaults,
            matcher,
            limit,
        };
        engine.mapping_schema()?;
        Ok(engine)
    }
    /// One level's segment as the pack writes it: `raw` through the pack's segment rule.
    fn segment(&self, key: &str, raw: &str) -> Result<String, ContextError> {
        let rule = self
            .pack
            .segment
            .as_ref()
            .ok_or_else(|| invalid("segment", "segment rule unavailable"))?;
        let matcher = self
            .matcher
            .as_ref()
            .ok_or_else(|| invalid("segment", "segment matcher unavailable"))?;
        let segment = if rule.slug {
            self.naming
                .normalize_field(key, raw, rule.max_bytes.get())
                .ok_or_else(|| invalid(key, "cannot normalize component"))?
        } else {
            raw.to_owned()
        };
        if segment.len() > rule.max_bytes.get() || !matcher.is_match(&segment) {
            return Err(invalid(key, "invalid hierarchy component"));
        }
        Ok(segment)
    }
    /// Where a thing the model holds without a tag sits when nothing says: the path to a
    /// machine named `item`, written by this pack as a mapping row's would be. A level takes
    /// the value the site was set up with (its default). A level with none, from the top down
    /// to the site (the level whose field the pack's card names as the site's), takes what
    /// `shared` gives it: what the plant's mapped machines agree on. Any other level that
    /// must be filled takes `group`; one that may be empty stays empty; the machine level (the
    /// pack's owner) takes `item`.
    ///
    /// # Errors
    /// The pack has no machine level, or its segment rule refuses one of the names.
    pub fn declared_place(
        &self,
        shared: &BTreeMap<String, String>,
        group: &str,
        item: &str,
    ) -> Result<Vec<Level>, ContextError> {
        let owner = self
            .pack
            .owner_level
            .as_deref()
            .ok_or_else(|| invalid("owner_level", "the schema names no machine level"))?;
        let levels = self.pack.levels.as_deref().unwrap_or_default();
        let field = |level: &'_ LevelRule| level.field.clone().unwrap_or_else(|| level.id.clone());
        let site = self.pack.card.as_ref().map(|card| card.site_field.as_str());
        // How many levels from the top belong to the site: up to the one the card names.
        let kept = levels
            .iter()
            .position(|level| Some(field(level).as_str()) == site)
            .map_or(0, |at| at + 1);
        let mut path = Vec::new();
        for (at, level) in levels.iter().enumerate() {
            let key = field(level);
            let plain = |value: &&String| !value.trim().is_empty();
            let given = self.defaults.get(&key).filter(plain).or_else(|| {
                (at < kept)
                    .then(|| shared.get(&level.id))
                    .flatten()
                    .filter(plain)
            });
            let raw = if level.id == owner {
                item
            } else if let Some(given) = given {
                given
            } else if level.optional {
                continue;
            } else {
                group
            };
            path.push(Level {
                id: level.id.clone(),
                segment: self.segment(&key, raw)?,
            });
            if level.id == owner {
                return Ok(path);
            }
        }
        Err(invalid("owner_level", "the schema names no machine level"))
    }
    /// The selected pack's place levels, top first, as its data declares them: each level's
    /// field, the words people use for it, whether a resolved tag needs it, and whether every
    /// tag has its own value (a column) or the site has one value for all (asked in set-up).
    pub fn place_levels(&self) -> Vec<PlaceLevel> {
        self.pack
            .levels
            .iter()
            .flatten()
            .map(|level| {
                let field = level.field.clone().unwrap_or_else(|| level.id.clone());
                let column = self.columns().find(|c| c.name == field);
                let column_required = column.is_some_and(|c| {
                    c.required_always || c.required_for.iter().any(|id| self.active.contains(id))
                });
                PlaceLevel {
                    id: level.id.clone(),
                    label: level
                        .label
                        .clone()
                        .or_else(|| column.map(|c| c.header.clone()))
                        .unwrap_or_else(|| field.clone()),
                    per_tag: column.is_some(),
                    required: !level.optional || column_required,
                    field,
                }
            })
            .collect()
    }
    /// Applicable columns, ordered for stable mapping files.
    pub fn columns(&self) -> impl Iterator<Item = &Column> {
        self.pack
            .columns
            .iter()
            .filter(|c| c.always_visible || c.enabled_for.iter().any(|id| self.active.contains(id)))
    }
    /// Compile the selected columns for import/export adapters.
    pub fn mapping_schema(&self) -> Result<crate::mapping_schema::MappingSchema, ContextError> {
        let columns: Vec<_> = self.columns().cloned().collect();
        crate::mapping_schema::MappingSchema::from_columns(
            &columns,
            &self.pack.roles,
            Some(&self.active),
        )
        .map(|schema| {
            schema
                .bind(&self.pack)
                .with_defaults(&self.defaults)
                .with_naming(self.naming.clone())
        })
    }
    /// Attach naming data selected independently by composition.
    #[must_use]
    pub fn with_naming(mut self, naming: crate::naming_pack::Naming) -> Self {
        self.naming = naming;
        self
    }
    /// Attach explicitly selected dictionary data.
    pub fn with_dictionary(
        mut self,
        dictionary: crate::dictionary_pack::Dictionary,
    ) -> Result<Self, String> {
        crate::shape_rules::apply(
            &mut self.pack.shape,
            &dictionary.ontology,
            self.pack.relationships.as_ref(),
        )?;
        for (entity, rule) in &mut self.pack.projection {
            if let Some(definition) = self.pack.shape.get(entity) {
                for attribute in definition.attributes.keys() {
                    rule.fields
                        .entry(attribute.clone())
                        .or_insert_with(|| attribute.clone());
                }
            }
        }
        crate::shape::validate(&self.pack.shape, &self.pack.projection)?;
        self.dictionary = dictionary;
        Ok(self)
    }
    /// The relations a person may propose between machines; none without an active pack.
    pub fn links(&self) -> BTreeMap<String, LinkKind> {
        if self.active.is_empty() {
            BTreeMap::new()
        } else {
            self.pack.links.clone()
        }
    }
    /// Captured defaults; no level has privileged treatment.
    pub fn defaults(&self) -> &BTreeMap<String, String> {
        &self.defaults
    }
    /// The site's name: the default of the field the pack's card names for it (`site_field`),
    /// which the signed set-up fills with the name a person gave; None when not named.
    pub fn site_name(&self) -> Option<&str> {
        let field = self.pack.card.as_ref().map(|c| c.site_field.as_str())?;
        self.defaults
            .get(field)
            .map(|name| name.trim())
            .filter(|name| !field.is_empty() && !name.is_empty())
    }
    fn render(
        &self,
        template: &str,
        fields: &BTreeMap<String, String>,
    ) -> Result<String, ContextError> {
        render_template(template, fields, self.limit)
    }
}
/// Render a bounded data-owned template using captured confirmed fields.
/// # Errors
/// A slot is absent, the template is malformed or the output exceeds its budget.
pub fn render_template(
    template: &str,
    fields: &BTreeMap<String, String>,
    limit: NonZeroUsize,
) -> Result<String, ContextError> {
    let mut out = String::new();
    let mut remaining = template;
    while let Some((literal, tail)) = remaining.split_once('{') {
        if literal.contains('}') {
            return Err(invalid("template", "unexpected closing delimiter"));
        }
        let (key, rest) = tail
            .split_once('}')
            .ok_or_else(|| invalid("template", "unclosed placeholder"))?;
        let value = fields
            .get(key)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| invalid(key, "missing template value"))?;
        if out
            .len()
            .checked_add(literal.len())
            .and_then(|n| n.checked_add(value.len()))
            .is_none_or(|n| n > limit.get())
        {
            return Err(invalid("template", "rendered context exceeds budget"));
        }
        out.push_str(literal);
        out.push_str(value);
        remaining = rest;
    }
    if remaining.contains('}') || out.len().saturating_add(remaining.len()) > limit.get() {
        return Err(invalid("template", "invalid or excessive rendered context"));
    }
    out.push_str(remaining);
    Ok(out)
}
impl ContextResolver for Engine {
    fn shape(&self) -> BTreeMap<String, kyubi_context_contract::context_rows::Definition> {
        if self.active.is_empty() {
            BTreeMap::new()
        } else {
            self.pack.shape.clone()
        }
    }

    fn relationships(&self, kind: &str) -> Vec<kyubi_context_contract::context::RelationshipRule> {
        self.dictionary.ontology.relationships(kind)
    }

    fn expected(&self, kind: &str) -> Vec<kyubi_context_contract::context::Expectation> {
        self.dictionary.ontology.expected(kind)
    }
    fn parts(&self, kind: &str) -> Vec<String> {
        self.dictionary.ontology.parts(kind)
    }
    fn point(
        &self,
        fields: &BTreeMap<String, String>,
        confirmed: &BTreeSet<String>,
    ) -> kyubi_context_contract::context::PointMeaning {
        self.dictionary.ontology.point(fields, confirmed)
    }

    fn resolve(
        &self,
        fields: &BTreeMap<String, String>,
        address: &str,
    ) -> Result<ResolvedContext, ContextError> {
        let levels = self.pack.levels.as_deref().unwrap_or_default();
        if levels.is_empty() {
            return Ok(ResolvedContext {
                path: Path::Raw(address.into()),
                topic: address.into(),
                owner: fields.get("device").cloned(),
                name: Some(address.into()),
                role: None,
                edition: None,
            });
        }
        let mut values = self.defaults.clone();
        values.extend(fields.clone());
        values.insert("address".into(), address.into());
        let mut path = Vec::new();
        let mut normalized = BTreeMap::new();
        let mut topic = self
            .pack
            .topic_template
            .clone()
            .ok_or_else(|| invalid("template", "publication template unavailable"))?;
        for level in levels {
            let key = level.field.as_ref().unwrap_or(&level.id);
            let Some(raw) = values.get(key).filter(|s| !s.is_empty()) else {
                if !level.optional {
                    return Err(invalid(key, "required hierarchy component"));
                }
                // Left out with its separator, wherever it stands in the topic.
                for (from, to) in [
                    (format!("{{{}}}/", level.id), ""),
                    (format!("/{{{}}}", level.id), ""),
                ] {
                    topic = topic.replace(&from, to);
                }
                continue;
            };
            let segment = self.segment(key, raw)?;
            normalized.insert(level.id.clone(), segment.clone());
            path.push(Level {
                id: level.id.clone(),
                segment,
            });
        }
        let owner = self.pack.owner_level.as_ref().map(|owner| {
            path.iter()
                .take_while(|p| &p.id != owner)
                .chain(path.iter().find(|p| &p.id == owner))
                .map(|p| p.segment.as_str())
                .collect::<Vec<_>>()
                .join("/")
        });
        let role = if let Some(field) = &self.pack.role_field {
            match values.get(field).filter(|s| !s.is_empty()) {
                None => None,
                Some(value) => {
                    let role = self
                        .pack
                        .roles
                        .iter()
                        .find(|r| &r.id == value)
                        .ok_or_else(|| invalid(field, "unknown declared role"))?;
                    (!role.empty).then(|| role.id.clone())
                }
            }
        } else {
            None
        };
        // Resolve every source field and role before overlaying the canonical template names.
        values.extend(normalized);
        Ok(ResolvedContext {
            topic: self.render(&topic, &values)?,
            owner,
            name: self
                .pack
                .member_template
                .as_deref()
                .map(|s| self.render(s, &values))
                .transpose()?,
            path: Path::levels(path)?,
            role,
            edition: None,
        })
    }
}
