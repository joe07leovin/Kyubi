//! Confirmed things, relations and attributes; all vocabulary is supplied by packs.

/// Failure while validating context rows.
#[derive(Debug, thiserror::Error)]
pub enum ContextRowsError {
    /// A thing names an undeclared type.
    #[error("Unknown context type {0}")]
    UnknownType(String),
    /// A required reference is missing.
    #[error("Type {entity}: missing reference {field}")]
    MissingReference {
        /// Schema type of the thing whose required reference field is absent or empty.
        entity: String,
        /// Required reference attribute.
        field: String,
    },
    /// A declared relation endpoint is missing.
    #[error("Missing endpoint")]
    MissingEndpoint,

    /// Context revision is not a new chronological meaning.
    #[error("Context revision is not a new chronological meaning")]
    Chronology,
    /// Context removal predates its meaning.
    #[error("Context removal predates its meaning")]
    RemovalTime,
    /// Context version is empty.
    #[error("Context version is empty")]
    Version,
    /// Empty context type or attribute.
    #[error("Empty context type or attribute")]
    Type,
    /// Duplicate or empty thing identity.
    #[error("Duplicate or empty thing identity")]
    Thing,
    /// Effective context differs from its approved set.
    #[error("Effective context differs from its approved set")]
    ApprovedSet,
    /// Invalid current context interval.
    #[error("Invalid current context interval")]
    CurrentInterval,
    /// Invalid closed context interval.
    #[error("Invalid closed context interval")]
    ClosedInterval,
    /// Type {name}: reference {field} has unknown target {target}.
    #[error("Type {name}: reference {field} has unknown target {target}")]
    ReferenceDeclaration {
        /// Schema key of the type declaring the reference.
        name: String,
        /// Declared reference attribute.
        field: String,
        /// Type the reference names; either not a schema key, or `field` is not one of the type's attributes.
        target: String,
    },
    /// Type {name}: a relation needs two declared endpoints.
    #[error("Type {name}: a relation needs two declared endpoints")]
    EndpointDeclaration {
        /// Schema key of the relation type whose endpoints are not two distinct declared references.
        name: String,
    },
    /// Type {name}: acyclic requires endpoints.
    #[error("Type {name}: acyclic requires endpoints")]
    AcyclicEndpoints {
        /// Schema key of the type marked acyclic without exactly two endpoints.
        name: String,
    },
    /// Type {name}: attributes differ from declaration.
    #[error("Type {name}: attributes differ from declaration")]
    AttributeSet {
        /// Schema type of the thing whose field names differ from the type's declared attributes.
        name: String,
    },
    /// Type {name}: reference {field} has missing or wrong-type endpoint.
    #[error("Type {name}: reference {field} has missing or wrong-type endpoint")]
    ReferenceTarget {
        /// Schema type of the thing whose reference names no thing of the declared target type.
        name: String,
        /// Declared reference attribute.
        field: String,
    },
    /// Type {name}: cyclic relation.
    #[error("Type {name}: cyclic relation")]
    Cycle {
        /// Schema key of the acyclic relation type whose things form a cycle.
        name: String,
    },
}

use crate::context::ContextEditionId;
use kyubi_core::{DecodeError, Decoder, Encoder, ValueError};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
/// Immutable capability label.
pub const LABEL: &str = "context-rows";
/// Self-describing context representation.
pub const VERSION: &str = "2";
/// A declared row type, shared by every destination.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Definition {
    /// Attribute name to logical storage type.
    #[serde(default)]
    pub attributes: BTreeMap<String, String>,
    /// Reference attribute to the target thing type.
    #[serde(default)]
    pub references: BTreeMap<String, String>,
    /// A relation declares exactly two reference attributes as endpoints.
    #[serde(default)]
    pub endpoints: Vec<String>,
    /// Whether this relation must form a directed acyclic graph.
    #[serde(default)]
    pub acyclic: bool,
}
/// One confirmed thing or relation of a declared type.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Thing {
    /// Pack-defined type identity.
    pub entity: String,
    /// Stable identity, independent of destination naming.
    pub id: String,
    /// Confirmed attributes; uncertain values are absent.
    pub fields: BTreeMap<String, Option<String>>,
}
/// Complete approved set and its temporal transition.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    /// Approved revision.
    pub version: String,
    /// Immutable edition slot.
    pub edition: Option<ContextEditionId>,
    /// Effective time in milliseconds.
    pub valid_from: i64,
    /// Captured pack declarations; historical records remain self describing.
    pub schema: BTreeMap<String, Definition>,
    /// Complete confirmed set.
    pub things: Vec<Thing>,
    /// Effective rows; unchanged members retain their first revision/time.
    pub current: Vec<Projection>,
    /// Previous meanings closed at this transition.
    pub closed: Vec<Projection>,
}
/// Stable framed identity; callers supply only declared identity components.
pub fn identity(parts: impl IntoIterator<Item = impl AsRef<str>>) -> String {
    let mut encoder = Encoder::new(b"kyubi.context.identity.v1");
    for part in parts {
        encoder.text(part.as_ref());
    }
    encoder.finish().to_string()
}
/// A temporal row supplied to destination selections.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Projection {
    /// Pack-defined type identity.
    pub entity: String,
    /// Stable identity.
    pub id: String,
    /// Revision that introduced this meaning.
    pub version: String,
    /// Immutable edition slot.
    pub edition: Option<ContextEditionId>,
    /// Inclusive effective start.
    pub valid_from: i64,
    /// Exclusive effective end.
    pub valid_to: Option<i64>,
    /// Confirmed attributes.
    pub fields: BTreeMap<String, Option<String>>,
}
impl Snapshot {
    /// Empty packs and an empty confirmed set are valid.
    pub fn new(version: String, valid_from: i64) -> Self {
        Self {
            version,
            valid_from,
            edition: None,
            schema: BTreeMap::new(),
            things: vec![],
            current: vec![],
            closed: vec![],
        }
    }
    /// The set restricted to the things `ids` names and their declared upstream reference
    /// closure (what an output whose selection admits those things may publish of it).
    /// Relations use their declared directed endpoints; unrelated members stay out.
    #[must_use]
    pub fn admitted(&self, ids: &BTreeSet<String>) -> Self {
        let mut ids = ids.clone();
        let rows = self.rows();
        loop {
            let before = ids.len();
            for row in rows.iter().chain(&self.closed) {
                let Some(definition) = self.schema.get(&row.entity) else {
                    continue;
                };
                if definition.endpoints.last().is_some_and(|target| {
                    row.fields
                        .get(target)
                        .and_then(Option::as_ref)
                        .is_some_and(|id| ids.contains(id))
                }) {
                    ids.insert(row.id.clone());
                }
                if ids.contains(&row.id) {
                    for reference in definition.references.keys() {
                        if let Some(Some(id)) = row.fields.get(reference) {
                            ids.insert(id.clone());
                        }
                    }
                }
            }
            if ids.len() == before {
                break;
            }
        }
        let mut selected = self.clone();
        selected.things.retain(|thing| ids.contains(&thing.id));
        selected.current = rows
            .into_iter()
            .filter(|row| ids.contains(&row.id))
            .collect();
        selected.closed.retain(|row| ids.contains(&row.id));
        selected
    }
    /// The set restricted to the thing `id` and the rows that refer to it (a declared reference
    /// attribute naming it), current and closed: one thing's own document (an asset with its
    /// points and parts).
    #[must_use]
    pub fn of_thing(&self, id: &str) -> Self {
        let belongs = |entity: &str, row_id: &str, fields: &BTreeMap<String, Option<String>>| {
            row_id == id
                || self.schema.get(entity).is_some_and(|definition| {
                    definition
                        .references
                        .keys()
                        .any(|r| fields.get(r).and_then(Option::as_deref) == Some(id))
                })
        };
        let mut selected = self.clone();
        selected
            .things
            .retain(|t| belongs(&t.entity, &t.id, &t.fields));
        selected.current = self
            .rows()
            .into_iter()
            .filter(|r| belongs(&r.entity, &r.id, &r.fields))
            .collect();
        selected
            .closed
            .retain(|r| belongs(&r.entity, &r.id, &r.fields));
        selected
    }
    /// Canonical rows in declared type/identity order.
    pub fn rows(&self) -> Vec<Projection> {
        if !self.current.is_empty() {
            return self.current.clone();
        }
        self.things
            .iter()
            .map(|thing| Projection {
                entity: thing.entity.clone(),
                id: thing.id.clone(),
                version: self.version.clone(),
                edition: self.edition.clone(),
                valid_from: self.valid_from,
                valid_to: None,
                fields: thing.fields.clone(),
            })
            .collect()
    }
    /// Close only changed/removed meanings. Exact replay is idempotent.
    ///
    /// # Errors
    /// A replacement is not a new chronological meaning or a removal predates the existing meaning.
    pub fn transition(&mut self, previous: Option<&Self>) -> Result<(), ContextRowsError> {
        let fresh = self.rows();
        let mut old: BTreeMap<_, _> = previous
            .map(Self::rows)
            .unwrap_or_default()
            .into_iter()
            .map(|r| ((r.entity.clone(), r.id.clone()), r))
            .collect();
        self.current.clear();
        self.closed.clear();
        for row in fresh {
            match old.remove(&(row.entity.clone(), row.id.clone())) {
                Some(before) if before.fields == row.fields => self.current.push(before),
                Some(mut before) => {
                    if before.version == row.version || before.valid_from > row.valid_from {
                        return Err(ContextRowsError::Chronology);
                    }
                    before.valid_to = Some(row.valid_from);
                    self.closed.push(before);
                    self.current.push(row);
                }
                None => self.current.push(row),
            }
        }
        for mut before in old.into_values() {
            if before.valid_from > self.valid_from {
                return Err(ContextRowsError::RemovalTime);
            }
            before.valid_to = Some(self.valid_from);
            self.closed.push(before);
        }
        self.validate()
    }
    /// Validate declarations, references, unique identities, and temporal consistency.
    ///
    /// # Errors
    /// A type, thing, relationship, approved set or temporal interval is invalid or inconsistent.
    pub fn validate(&self) -> Result<(), ContextRowsError> {
        if self.version.is_empty() {
            return Err(ContextRowsError::Version);
        }
        for (name, definition) in &self.schema {
            if name.is_empty() || definition.attributes.keys().any(String::is_empty) {
                return Err(ContextRowsError::Type);
            }
            for (field, target) in &definition.references {
                if !definition.attributes.contains_key(field) || !self.schema.contains_key(target) {
                    return Err(ContextRowsError::ReferenceDeclaration {
                        name: name.clone(),
                        field: field.clone(),
                        target: target.clone(),
                    });
                }
            }
            if !definition.endpoints.is_empty()
                && (definition.endpoints.len() != 2
                    || definition.endpoints[0] == definition.endpoints[1]
                    || definition
                        .endpoints
                        .iter()
                        .any(|f| !definition.references.contains_key(f)))
            {
                return Err(ContextRowsError::EndpointDeclaration { name: name.clone() });
            }
            if definition.acyclic && definition.endpoints.len() != 2 {
                return Err(ContextRowsError::AcyclicEndpoints { name: name.clone() });
            }
        }
        let mut identities = BTreeMap::new();
        for thing in &self.things {
            if thing.id.is_empty() || identities.insert(&thing.id, &thing.entity).is_some() {
                return Err(ContextRowsError::Thing);
            }
            let definition = self
                .schema
                .get(&thing.entity)
                .ok_or_else(|| ContextRowsError::UnknownType(thing.entity.clone()))?;
            if thing.fields.keys().ne(definition.attributes.keys()) {
                return Err(ContextRowsError::AttributeSet {
                    name: thing.entity.clone(),
                });
            }
        }
        for thing in &self.things {
            let definition = &self.schema[&thing.entity];
            for (field, target) in &definition.references {
                let value = thing
                    .fields
                    .get(field)
                    .and_then(Option::as_ref)
                    .ok_or_else(|| ContextRowsError::MissingReference {
                        entity: thing.entity.clone(),
                        field: field.clone(),
                    })?;
                if identities.get(value) != Some(&target) {
                    return Err(ContextRowsError::ReferenceTarget {
                        name: thing.entity.clone(),
                        field: field.clone(),
                    });
                }
            }
        }
        for (name, definition) in self.schema.iter().filter(|(_, d)| d.acyclic) {
            let mut degrees = BTreeMap::<&str, usize>::new();
            let mut edges = BTreeMap::<&str, Vec<&str>>::new();
            for thing in self.things.iter().filter(|t| &t.entity == name) {
                let from = thing.fields[&definition.endpoints[0]]
                    .as_deref()
                    .ok_or(ContextRowsError::MissingEndpoint)?;
                let to = thing.fields[&definition.endpoints[1]]
                    .as_deref()
                    .ok_or(ContextRowsError::MissingEndpoint)?;
                degrees.entry(from).or_default();
                *degrees.entry(to).or_default() += 1;
                edges.entry(from).or_default().push(to);
            }
            let mut ready: Vec<_> = degrees
                .iter()
                .filter(|(_, n)| **n == 0)
                .map(|(id, _)| *id)
                .collect();
            let mut count = 0;
            while let Some(id) = ready.pop() {
                count += 1;
                for child in edges.get(id).into_iter().flatten() {
                    let n = degrees
                        .get_mut(child)
                        .ok_or(ContextRowsError::MissingEndpoint)?;
                    *n -= 1;
                    if *n == 0 {
                        ready.push(child);
                    }
                }
            }
            if count != degrees.len() {
                return Err(ContextRowsError::Cycle { name: name.clone() });
            }
        }
        if !self.current.is_empty() {
            let expected: BTreeMap<_, _> = self
                .things
                .iter()
                .map(|t| ((&t.entity, &t.id), &t.fields))
                .collect();
            let actual: BTreeMap<_, _> = self
                .current
                .iter()
                .map(|t| ((&t.entity, &t.id), &t.fields))
                .collect();
            if actual != expected || actual.len() != self.current.len() {
                return Err(ContextRowsError::ApprovedSet);
            }
        }
        for row in &self.current {
            if row.valid_to.is_some() || row.version.is_empty() || row.valid_from > self.valid_from
            {
                return Err(ContextRowsError::CurrentInterval);
            }
        }
        let mut closed = BTreeSet::new();
        for row in &self.closed {
            if row.version.is_empty()
                || row.valid_to != Some(self.valid_from)
                || row.valid_from > self.valid_from
                || !closed.insert((&row.entity, &row.id, &row.version))
            {
                return Err(ContextRowsError::ClosedInterval);
            }
        }
        Ok(())
    }
    pub(crate) fn encode(&self, e: &mut Encoder) {
        e.text(&self.version);
        opt(e, &self.edition.as_ref().map(|v| v.0.clone()));
        e.i64(self.valid_from);
        e.u64(self.schema.len() as u64);
        for (name, d) in &self.schema {
            e.text(name);
            pairs(e, &d.attributes);
            pairs(e, &d.references);
            e.u64(d.endpoints.len() as u64);
            for field in &d.endpoints {
                e.text(field);
            }
            e.option_tag(d.acyclic);
        }
        e.u64(self.things.len() as u64);
        for t in &self.things {
            e.text(&t.entity).text(&t.id);
            fields(e, &t.fields);
        }
        for rows in [&self.current, &self.closed] {
            e.u64(rows.len() as u64);
            for r in rows {
                e.text(&r.entity).text(&r.id).text(&r.version);
                opt(e, &r.edition.as_ref().map(|v| v.0.clone()));
                e.i64(r.valid_from).opt_i64(r.valid_to);
                fields(e, &r.fields);
            }
        }
    }
    pub(crate) fn decode(d: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        let version = d.text()?.into();
        let edition = read_opt(d)?.map(ContextEditionId);
        let valid_from = d.i64()?;
        let mut schema = BTreeMap::new();
        for _ in 0..d.u64()? {
            let name = d.text()?.into();
            let attributes = read_pairs(d)?;
            let references = read_pairs(d)?;
            let mut endpoints = vec![];
            for _ in 0..d.u64()? {
                endpoints.push(d.text()?.into());
            }
            let acyclic = d.option_tag()?;
            if schema
                .insert(
                    name,
                    Definition {
                        attributes,
                        references,
                        endpoints,
                        acyclic,
                    },
                )
                .is_some()
            {
                return Err(ValueError::InvalidContextSnapshot.into());
            }
        }
        let mut things = vec![];
        for _ in 0..d.u64()? {
            things.push(Thing {
                entity: d.text()?.into(),
                id: d.text()?.into(),
                fields: read_fields(d)?,
            });
        }
        let mut lists = vec![];
        for _ in 0..2 {
            let mut rows = vec![];
            for _ in 0..d.u64()? {
                rows.push(Projection {
                    entity: d.text()?.into(),
                    id: d.text()?.into(),
                    version: d.text()?.into(),
                    edition: read_opt(d)?.map(ContextEditionId),
                    valid_from: d.i64()?,
                    valid_to: d.opt_i64()?,
                    fields: read_fields(d)?,
                });
            }
            lists.push(rows);
        }
        let closed = lists.pop().ok_or(ValueError::InvalidContextSnapshot)?;
        let current = lists.pop().ok_or(ValueError::InvalidContextSnapshot)?;
        let value = Self {
            version,
            edition,
            valid_from,
            schema,
            things,
            current,
            closed,
        };
        value
            .validate()
            .map_err(|_| ValueError::InvalidContextSnapshot)?;
        Ok(value)
    }
}
fn opt(e: &mut Encoder, v: &Option<String>) {
    e.option_tag(v.is_some());
    if let Some(v) = v {
        e.text(v);
    }
}
fn read_opt(d: &mut Decoder<'_>) -> Result<Option<String>, DecodeError> {
    if d.option_tag()? {
        Ok(Some(d.text()?.into()))
    } else {
        Ok(None)
    }
}
fn pairs(e: &mut Encoder, values: &BTreeMap<String, String>) {
    e.u64(values.len() as u64);
    for (k, v) in values {
        e.text(k).text(v);
    }
}
fn read_pairs(d: &mut Decoder<'_>) -> Result<BTreeMap<String, String>, DecodeError> {
    let mut out = BTreeMap::new();
    for _ in 0..d.u64()? {
        if out.insert(d.text()?.into(), d.text()?.into()).is_some() {
            return Err(ValueError::InvalidContextSnapshot.into());
        }
    }
    Ok(out)
}
fn fields(e: &mut Encoder, values: &BTreeMap<String, Option<String>>) {
    e.u64(values.len() as u64);
    for (k, v) in values {
        e.text(k);
        opt(e, v);
    }
}
fn read_fields(d: &mut Decoder<'_>) -> Result<BTreeMap<String, Option<String>>, DecodeError> {
    let mut out = BTreeMap::new();
    for _ in 0..d.u64()? {
        if out.insert(d.text()?.into(), read_opt(d)?).is_some() {
            return Err(ValueError::InvalidContextSnapshot.into());
        }
    }
    Ok(out)
}

impl kyubi_core::RecordKind for Snapshot {
    const NAMES: &'static [&'static str] = &["ContextSnapshot"];
    /// A sink takes context snapshots only when it declares the context capability and speaks
    /// this version; a legacy sink never sees them (they are withheld, the rest is delivered).
    /// Its rendering depends on the package's data and settings, so the host keeps a revision.
    const GATE: Option<kyubi_core::DeliveryGate> = Some(kyubi_core::DeliveryGate {
        capability: "context",
        label: LABEL,
        version: VERSION,
        undeclared: kyubi_core::Undeclared::Withhold,
        revisioned: true,
    });
    /// The newest snapshot is the context in force for every reading after it, until the next.
    const IN_FORCE: bool = true;
    fn encode_body(&self, enc: &mut Encoder) {
        self.encode(enc);
    }
    fn decode_body(_: &str, _: u32, dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        Self::decode(dec)
    }
    /// A snapshot that would not read back is never sealed.
    fn check(&self) -> Result<(), String> {
        self.validate().map_err(|e| e.to_string())
    }
}
