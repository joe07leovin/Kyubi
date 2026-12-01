//! The plant model's rows (hole 60): a context set's things as the rows an output that keeps the
//! model in tables writes. The CLR builds them from the sealed set under a row profile's
//! `model_field`s (context/formats): the metadata cells each profile declares (its names, types
//! and bounds), every attribute of the thing as a text cell, the attributes of the things its
//! references reach (resolved here, at the row's effective time), and the row's signature.
//! An output maps the typed cells to its own storage (a SQL table's history, current and identity
//! rows); it never opens the set, never reads a thing's fields from it and builds no JSON from it.
use std::collections::{BTreeMap, HashMap};

use kyubi_context_contract::context_rows::{Definition, Projection, Snapshot};
use sha2::{Digest, Sha256};

use super::{
    Cell, ColumnType, Compiled, Family, FieldRule, Loss, Losses, OutputRecord, Part, Refused, Role,
    RowCell, TextNul, bounded,
};

/// One meaning of one thing or relation over a period: its profile-declared metadata cells and
/// its attributes, as typed cells.
#[derive(Debug, Clone)]
pub struct ModelRow {
    entity: String,
    id: String,
    valid_from: i64,
    valid_to: Option<i64>,
    /// The profile's `model_field`s in order, each with the part it writes.
    cells: Vec<(Part, RowCell)>,
    /// Every attribute of the thing, by name (text; no value for an attribute it has none of).
    attributes: BTreeMap<String, Cell>,
    /// The attributes of the things its references reach, by `reference.attribute` (text; no
    /// value when the thing is not in the set at the row's effective time).
    reached: BTreeMap<String, Cell>,
}

impl ModelRow {
    /// The type of the thing (its entity in the pack's schema).
    pub fn entity(&self) -> &str {
        &self.entity
    }
    /// The thing's stable identity.
    pub fn id(&self) -> &str {
        &self.id
    }
    /// The inclusive start of the meaning.
    pub fn valid_from(&self) -> i64 {
        self.valid_from
    }
    /// The exclusive end of the meaning; none while it holds.
    pub fn valid_to(&self) -> Option<i64> {
        self.valid_to
    }
    /// The cell a role holds: one of the profile's metadata fields (by its name), else an
    /// attribute of the thing (by its name). None for a role the row has neither of.
    pub fn cell(&self, role: &str) -> Option<&Cell> {
        self.cells
            .iter()
            .find(|(_, c)| c.name() == role)
            .map(|(_, c)| c.cell())
            .or_else(|| self.attributes.get(role))
    }
    /// The attribute of the thing a reference reaches (`reference.attribute`): a cell with no
    /// value when it is not in the set; None when the type declares no such reference or the
    /// reached type no such attribute.
    pub fn reached(&self, path: &str) -> Option<&Cell> {
        self.reached.get(path)
    }
    /// The text of an attribute (`name`) or of a reached one (`reference.attribute`); None when
    /// it has no value.
    pub fn text(&self, path: &str) -> Option<&str> {
        let cell = if path.contains('.') {
            self.reached.get(path)
        } else {
            self.attributes.get(path)
        };
        match cell {
            Some(Cell::Text(text)) => Some(text),
            _ => None,
        }
    }
    /// The profile's metadata cells, in its order.
    pub(crate) fn metadata(&self) -> impl Iterator<Item = &RowCell> {
        self.cells.iter().map(|(_, c)| c)
    }
    /// Every attribute of the thing, by name.
    pub(crate) fn attributes(&self) -> &BTreeMap<String, Cell> {
        &self.attributes
    }
    /// The meaning that begins where this one ended, when its thing is gone from the set at
    /// `version`: the same attributes and signature, starting at the end, under the version
    /// that removed it. None for a meaning that has not ended.
    #[must_use]
    pub fn removed(&self, version: &str) -> Option<Self> {
        let end = self.valid_to?;
        let mut gone = self.clone();
        gone.valid_from = end;
        for (part, cell) in &mut gone.cells {
            match part {
                Part::ModelValidFrom => cell.cell = Cell::TimeMs(end),
                Part::ModelVersion => cell.cell = Cell::Text(version.to_owned()),
                _ => {}
            }
        }
        Some(gone)
    }
}

/// A context set as the plant model's rows: what is current, what this set closed, and the
/// declared types they belong to.
#[derive(Debug, Clone)]
pub struct ModelSet {
    version: String,
    schema: BTreeMap<String, Definition>,
    current: Vec<ModelRow>,
    closed: Vec<ModelRow>,
    losses: Vec<Loss>,
}

impl ModelSet {
    /// The set's approved revision.
    pub fn version(&self) -> &str {
        &self.version
    }
    /// The declared types the set carries, by entity.
    pub fn schema(&self) -> &BTreeMap<String, Definition> {
        &self.schema
    }
    /// The meanings in force, in declared type and identity order.
    pub fn current(&self) -> &[ModelRow] {
        &self.current
    }
    /// The meanings this set closed.
    pub fn closed(&self) -> &[ModelRow] {
        &self.closed
    }
    /// What of the set was written as no value, and why.
    pub fn losses(&self) -> &[Loss] {
        &self.losses
    }
}

/// The digest an entity's declaration is named by: SHA-256 of its canonical JSON, in hex.
/// A destination takes as many leading characters as its reviewed policy keeps.
///
/// # Errors
/// The declaration does not serialise.
pub fn shape_digest(definition: &Definition) -> Result<String, Refused> {
    let bytes = serde_json::to_vec(definition)
        .map_err(|_| Refused::Wire("a type declaration that does not serialise"))?;
    Ok(kyubi_fs::hex::encode(&Sha256::digest(bytes)))
}

/// The plant model's rows of `record`'s context set under a row or JSON profile's `model_field`s:
/// none when the record carries no context set or the profile writes no model rows.
///
/// # Errors
/// The profile is a metrics profile, the set does not validate, or the rows are over their
/// bound.
pub fn encode_model(
    record: &OutputRecord,
    profile: &Compiled,
) -> Result<Option<ModelSet>, Refused> {
    if profile.profile.family == Family::Metrics {
        return Err(Refused::Family(profile.profile.family));
    }
    let fields = &profile.profile.model_fields;
    let Some(snapshot) = &record.context else {
        return Ok(None);
    };
    if fields.is_empty() {
        return Ok(None);
    }
    snapshot
        .validate()
        .map_err(|_| Refused::Wire("a context set that does not validate"))?;
    let current = snapshot.rows();
    let index = Index::of(&current, &snapshot.closed);
    let mut losses = Vec::new();
    let mut size = 0usize;
    let mut build = |members: &[Projection]| -> Result<Vec<ModelRow>, Refused> {
        members
            .iter()
            .map(|member| {
                let row = row_of(record, profile, snapshot, &index, member, &mut losses)?;
                size += row.size();
                Ok(row)
            })
            .collect()
    };
    let (current_rows, closed_rows) = (build(&current)?, build(&snapshot.closed)?);
    bounded(size, profile)?;
    Ok(Some(ModelSet {
        version: snapshot.version.clone(),
        schema: snapshot.schema.clone(),
        current: current_rows,
        closed: closed_rows,
        losses,
    }))
}

impl ModelRow {
    fn size(&self) -> usize {
        let cells = self.cells.iter().map(|(_, c)| c.name.len() + c.cell.size());
        let attributes = self.attributes.iter().map(|(n, c)| n.len() + c.size());
        let reached = self.reached.iter().map(|(n, c)| n.len() + c.size());
        cells.chain(attributes).chain(reached).sum()
    }
}

/// The meanings of the set by (entity, id), so a reference finds what it names.
struct Index<'a>(HashMap<(&'a str, &'a str), Vec<&'a Projection>>);

impl<'a> Index<'a> {
    fn of(current: &'a [Projection], closed: &'a [Projection]) -> Self {
        let mut all: HashMap<(&str, &str), Vec<&Projection>> = HashMap::new();
        for row in current.iter().chain(closed) {
            all.entry((row.entity.as_str(), row.id.as_str()))
                .or_default()
                .push(row);
        }
        Self(all)
    }
}

/// `member` as a model row.
fn row_of(
    record: &OutputRecord,
    profile: &Compiled,
    snapshot: &Snapshot,
    index: &Index<'_>,
    member: &Projection,
    losses: &mut Vec<Loss>,
) -> Result<ModelRow, Refused> {
    let mut cells = Vec::with_capacity(profile.profile.model_fields.len());
    for field in &profile.profile.model_fields {
        cells.push((field.part, cell_of(record, profile, field, member, losses)?));
    }
    let text = |name: &str, value: Option<&String>, losses: &mut Vec<Loss>| {
        let mut l = Losses {
            field: name,
            out: losses,
        };
        text_cell(profile, value, &mut l)
    };
    let attributes = member
        .fields
        .iter()
        .map(|(name, value)| (name.clone(), text(name, value.as_ref(), losses)))
        .collect();
    let definition = snapshot.schema.get(&member.entity);
    let effective = effective(snapshot, member);
    let mut reached = BTreeMap::new();
    for (reference, target) in definition.iter().flat_map(|d| &d.references) {
        let id = member.fields.get(reference).and_then(Option::as_deref);
        let related = id.and_then(|id| {
            index
                .0
                .get(&(target.as_str(), id))?
                .iter()
                .find(|r| r.valid_from <= effective && r.valid_to.is_none_or(|end| effective < end))
                .copied()
        });
        for attribute in snapshot
            .schema
            .get(target)
            .iter()
            .flat_map(|d| d.attributes.keys())
        {
            let path = format!("{reference}.{attribute}");
            let value = related
                .and_then(|r| r.fields.get(attribute))
                .and_then(Option::as_ref);
            let cell = text(&path, value, losses);
            reached.insert(path, cell);
        }
    }
    Ok(ModelRow {
        entity: member.entity.clone(),
        id: member.id.clone(),
        valid_from: member.valid_from,
        valid_to: member.valid_to,
        cells,
        attributes,
        reached,
    })
}

/// The time a meaning reaches the things it refers to: its start, or, for one that began and
/// ended at the same time, the start of the meaning of the same thing that ended then.
fn effective(snapshot: &Snapshot, member: &Projection) -> i64 {
    if member.valid_to == Some(member.valid_from) {
        snapshot
            .closed
            .iter()
            .find(|row| {
                row.entity == member.entity
                    && row.id == member.id
                    && row.valid_to == member.valid_to
            })
            .map_or(member.valid_from, |row| row.valid_from)
    } else {
        member.valid_from
    }
}

/// A text value as a cell: no value when it has none, or holds what the target's text cannot.
fn text_cell(profile: &Compiled, value: Option<&String>, losses: &mut Losses<'_>) -> Cell {
    match value {
        None => Cell::Null(ColumnType::Text),
        Some(s) if profile.profile.values.text_nul == TextNul::NoValue && s.contains('\0') => {
            losses.add("the text holds NUL, which the target's text cannot");
            Cell::Null(ColumnType::Text)
        }
        Some(s) => Cell::Text(s.clone()),
    }
}

/// One metadata field of `member`, as the cell of its declared type.
fn cell_of(
    record: &OutputRecord,
    profile: &Compiled,
    field: &FieldRule,
    member: &Projection,
    losses: &mut Vec<Loss>,
) -> Result<RowCell, Refused> {
    let declared = field.column_type.ok_or(Refused::Family(Family::Row))?;
    let mut l = Losses {
        field: &field.name,
        out: losses,
    };
    let natural = match field.part {
        Part::ModelLog => Cell::Text(record.log.clone()),
        Part::ModelId => Cell::Text(member.id.clone()),
        Part::ModelVersion => Cell::Text(member.version.clone()),
        Part::ModelEdition => text_cell(profile, member.edition.as_ref().map(|e| &e.0), &mut l),
        Part::ModelValidFrom => Cell::TimeMs(member.valid_from),
        Part::ModelValidTo => member
            .valid_to
            .map_or(Cell::Null(ColumnType::TimeMs), Cell::TimeMs),
        Part::ModelSignature => {
            let json = serde_json::to_vec(&member.fields)
                .map_err(|_| Refused::Wire("a thing's fields that do not serialise"))?;
            Cell::Text(kyubi_fs::hex::encode(&Sha256::digest(json)))
        }
        _ => return Err(Refused::Kind("model")),
    };
    let cell = match (natural, declared) {
        // Over the target's own cell limit: no value and a recorded loss, never cut.
        (c @ Cell::Text(_), t) if field.max_bytes.is_some_and(|max| c.size() > max) => {
            l.add("the value is over the target's cell limit");
            Cell::Null(t)
        }
        (c, t) => c.widen(t).ok_or(Refused::Kind("model"))?,
    };
    Ok(RowCell {
        name: field.name.clone(),
        column_type: declared,
        role: field.role.unwrap_or(Role::Field),
        cell,
    })
}
