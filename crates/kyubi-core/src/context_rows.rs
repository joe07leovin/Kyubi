//! Confirmed, temporal context carried as sealed evidence, independent of destinations.
use crate::{
    DecodeError, ValueError,
    context::{ContextEditionId, Level, PointMeaning, ResolvedContext},
    encoding::{Decoder, Encoder},
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
/// Immutable capability label and representation version.
pub const LABEL: &str = "context-rows";
/// First neutral context snapshot representation.
pub const VERSION: &str = "1";
/// One asset, including hierarchy containers explicitly supplied by the schema.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Asset {
    /// Stable hash of the complete named hierarchy prefix.
    pub id: String,
    /// Human label, without inferred words.
    pub label: String,
    /// Pack-supplied level identity.
    pub level: Option<String>,
    /// Only a dictionary-recognized, confirmed kind.
    pub kind: Option<String>,
}
/// Explicit parent/child membership, not a guessed relationship.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
    /// Stable relationship identity.
    pub id: String,
    /// Parent asset identity.
    pub parent: String,
    /// Child asset identity.
    pub child: String,
}
/// One confirmed signal meaning; unknown individual fields stay absent.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Point {
    /// Canonical source-channel identity, also carried by readable readings.
    pub id: String,
    /// Owning asset identity.
    pub asset: String,
    /// Confirmed member label.
    pub label: Option<String>,
    /// Confirmed dictionary quantity.
    pub measure: Option<String>,
    /// Confirmed unit text.
    pub unit: Option<String>,
    /// Confirmed dictionary signal category.
    pub sort: Option<String>,
}
/// Complete confirmed set. Removed members are represented by their absence in the next set.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    /// Approved mapping revision, not delivery time.
    pub version: String,
    /// Reserved immutable edition identity; editions are a later capability.
    pub edition: Option<ContextEditionId>,
    /// Effective host wall time in milliseconds.
    pub valid_from: i64,
    /// All confirmed assets.
    pub assets: Vec<Asset>,
    /// All confirmed relationships.
    pub parts: Vec<Part>,
    /// All confirmed point ownership and meaning.
    pub points: Vec<Point>,
    /// Effective rows; unchanged members retain their original revision and start.
    pub current: Vec<Projection>,
    /// Previous meanings closed by this transition, including removals.
    pub closed: Vec<Projection>,
}
fn identity(parts: impl IntoIterator<Item = impl AsRef<str>>) -> String {
    let mut encoder = Encoder::new(b"kyubi.context.identity.v1");
    for part in parts {
        encoder.text(part.as_ref());
    }
    encoder.finish().to_string()
}
fn opt(e: &mut Encoder, value: &Option<String>) {
    e.option_tag(value.is_some());
    if let Some(value) = value {
        e.text(value);
    }
}
fn read_opt(d: &mut Decoder<'_>) -> Result<Option<String>, DecodeError> {
    if d.option_tag()? {
        Ok(Some(d.text()?.into()))
    } else {
        Ok(None)
    }
}
impl Snapshot {
    /// Empty confirmed context is valid and closes a previously delivered set.
    pub fn new(version: String, valid_from: i64) -> Self {
        Self {
            version,
            valid_from,
            edition: None,
            assets: vec![],
            parts: vec![],
            points: vec![],
            current: vec![],
            closed: vec![],
        }
    }
    /// Add an already confirmed/resolved row. No schema vocabulary or guessing is performed.
    pub fn add(
        &mut self,
        point: String,
        context: &ResolvedContext,
        meaning: &PointMeaning,
        unit: Option<String>,
    ) -> Result<(), String> {
        let Some(owner) = &context.owner else {
            return Ok(());
        };
        let mut prefix: Vec<Level> = Vec::new();
        let mut parent = None;
        let mut selected = None;
        for level in context.path.components() {
            prefix.push(level.clone());
            let id = identity(
                prefix
                    .iter()
                    .flat_map(|l| [l.id.as_str(), l.segment.as_str()]),
            );
            if !self.assets.iter().any(|a| a.id == id) {
                self.assets.push(Asset {
                    id: id.clone(),
                    label: level.segment.clone(),
                    level: Some(level.id.clone()),
                    kind: None,
                });
            }
            if let Some(parent) = parent {
                let relation = Part {
                    id: identity([&parent, &id]),
                    parent,
                    child: id.clone(),
                };
                if !self.parts.contains(&relation) {
                    self.parts.push(relation);
                }
            }
            parent = Some(id.clone());
            if prefix
                .iter()
                .map(|l| l.segment.as_str())
                .collect::<Vec<_>>()
                .join("/")
                == *owner
            {
                selected = Some(id);
                break;
            }
        }
        let Some(asset) = selected else { return Ok(()) };
        if let Some(kind) = meaning.kind.value() {
            let row = self
                .assets
                .iter_mut()
                .find(|a| a.id == asset)
                .ok_or("Missing owning asset")?;
            if row.kind.as_ref().is_some_and(|previous| previous != kind) {
                return Err("Conflicting confirmed asset kinds".into());
            }
            row.kind = Some(kind.clone());
        }
        self.points.push(Point {
            id: point,
            asset,
            label: context.name.clone(),
            measure: meaning.measure.value().cloned(),
            unit,
            sort: meaning.sort.value().cloned(),
        });
        self.assets.sort_by(|a, b| a.id.cmp(&b.id));
        self.parts.sort_by(|a, b| a.id.cmp(&b.id));
        self.points.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(())
    }
    /// Reconcile a full approved set against the preceding sealed context.
    /// Only changed/removed meanings close; exact replay leaves the same rows open.
    pub fn transition(&mut self, previous: Option<&Self>) -> Result<(), String> {
        let fresh = self.rows();
        let mut old: BTreeMap<_, _> = previous
            .map(Self::rows)
            .unwrap_or_default()
            .into_iter()
            .map(|r| ((r.entity, r.id.clone()), r))
            .collect();
        self.current.clear();
        self.closed.clear();
        for row in fresh {
            match old.remove(&(row.entity, row.id.clone())) {
                Some(before) if before.fields == row.fields => self.current.push(before),
                Some(mut before) => {
                    if before.version == row.version || before.valid_from > row.valid_from {
                        return Err("Context revision is not a new chronological meaning".into());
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
                return Err("Context removal predates its meaning".into());
            }
            before.valid_to = Some(self.valid_from);
            self.closed.push(before);
        }
        self.validate()
    }
    /// Validate references before sealing or admitting a destination write.
    pub fn validate(&self) -> Result<(), String> {
        if self.version.is_empty() {
            return Err("Context version is empty".into());
        }
        let assets = self
            .assets
            .iter()
            .map(|a| a.id.as_str())
            .collect::<BTreeSet<_>>();
        if assets.len() != self.assets.len()
            || self
                .assets
                .iter()
                .any(|a| a.id.is_empty() || a.label.is_empty())
        {
            return Err("Duplicate or empty asset identity".into());
        }
        for part in &self.parts {
            if part.parent == part.child
                || !assets.contains(part.parent.as_str())
                || !assets.contains(part.child.as_str())
            {
                return Err("Context relationship has a missing or cyclic endpoint".into());
            }
        }
        let mut edges: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        let mut degrees: BTreeMap<&str, usize> = assets.iter().map(|id| (*id, 0)).collect();
        let mut relations = BTreeSet::new();
        for part in &self.parts {
            if part.id.is_empty() || !relations.insert(&part.id) {
                return Err("Duplicate relationship identity".into());
            }
            edges.entry(&part.parent).or_default().push(&part.child);
            *degrees
                .get_mut(part.child.as_str())
                .ok_or("Missing child")? += 1;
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
                let n = degrees.get_mut(child).ok_or("Missing hierarchy member")?;
                *n -= 1;
                if *n == 0 {
                    ready.push(child);
                }
            }
        }
        if count != assets.len() {
            return Err("Cyclic context hierarchy".into());
        }
        let mut ids = BTreeSet::new();

        for point in &self.points {
            if point.id.is_empty()
                || !ids.insert(&point.id)
                || !assets.contains(point.asset.as_str())
            {
                return Err("Context point has a missing asset or duplicate identity".into());
            }
        }
        let mut expected = self.clone();
        expected.current.clear();
        expected.closed.clear();
        let expected: BTreeMap<_, _> = expected
            .rows()
            .into_iter()
            .map(|r| ((r.entity, r.id), r.fields))
            .collect();
        if !self.current.is_empty() {
            let actual: BTreeMap<_, _> = self
                .current
                .iter()
                .map(|r| ((r.entity, r.id.clone()), r.fields.clone()))
                .collect();
            if actual != expected || actual.len() != self.current.len() {
                return Err("Effective context differs from its approved set".into());
            }
        }
        let mut closed = BTreeSet::new();
        for row in &self.current {
            if row.valid_to.is_some() || row.version.is_empty() || row.valid_from > self.valid_from
            {
                return Err("Invalid current context interval".into());
            }
        }
        for row in &self.closed {
            if row.version.is_empty()
                || row.valid_to != Some(self.valid_from)
                || row.valid_from > self.valid_from
                || !closed.insert((row.entity, &row.id, &row.version))
            {
                return Err("Invalid closed context interval".into());
            }
        }
        Ok(())
    }
    pub(crate) fn encode(&self, e: &mut Encoder) {
        e.text(&self.version);
        opt(e, &self.edition.as_ref().map(|v| v.0.clone()));
        e.i64(self.valid_from);
        e.u64(self.assets.len() as u64);
        for a in &self.assets {
            e.text(&a.id).text(&a.label);
            opt(e, &a.level);
            opt(e, &a.kind);
        }
        e.u64(self.parts.len() as u64);
        for p in &self.parts {
            e.text(&p.id).text(&p.parent).text(&p.child);
        }
        e.u64(self.points.len() as u64);
        for p in &self.points {
            e.text(&p.id).text(&p.asset);
            for v in [&p.label, &p.measure, &p.unit, &p.sort] {
                opt(e, v);
            }
        }
        for rows in [&self.current, &self.closed] {
            e.u64(rows.len() as u64);
            for r in rows {
                r.encode(e);
            }
        }
    }
    pub(crate) fn decode(d: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        let version = d.text()?.into();
        let edition = read_opt(d)?.map(ContextEditionId);
        let valid_from = d.i64()?;
        let mut assets = Vec::new();
        for _ in 0..d.u64()? {
            assets.push(Asset {
                id: d.text()?.into(),
                label: d.text()?.into(),
                level: read_opt(d)?,
                kind: read_opt(d)?,
            });
        }
        let mut parts = Vec::new();
        for _ in 0..d.u64()? {
            parts.push(Part {
                id: d.text()?.into(),
                parent: d.text()?.into(),
                child: d.text()?.into(),
            });
        }
        let mut points = Vec::new();
        for _ in 0..d.u64()? {
            points.push(Point {
                id: d.text()?.into(),
                asset: d.text()?.into(),
                label: read_opt(d)?,
                measure: read_opt(d)?,
                unit: read_opt(d)?,
                sort: read_opt(d)?,
            });
        }
        let mut current = Vec::new();
        for _ in 0..d.u64()? {
            current.push(Projection::decode(d)?);
        }
        let mut closed = Vec::new();
        for _ in 0..d.u64()? {
            closed.push(Projection::decode(d)?);
        }
        let value = Self {
            version,
            edition,
            valid_from,
            assets,
            parts,
            points,
            current,
            closed,
        };
        value
            .validate()
            .map_err(|_| ValueError::InvalidContextSnapshot)?;
        Ok(value)
    }
    /// Canonical logical fields used by every destination layout.
    pub fn rows(&self) -> Vec<Projection> {
        if !self.current.is_empty() {
            return self.current.clone();
        }
        let mut rows = Vec::new();
        for asset in &self.assets {
            rows.push(Projection::new(
                Entity::Asset,
                &asset.id,
                self,
                BTreeMap::from([
                    ("label".into(), Some(asset.label.clone())),
                    ("level".into(), asset.level.clone()),
                    ("kind".into(), asset.kind.clone()),
                ]),
            ));
        }
        for part in &self.parts {
            rows.push(Projection::new(
                Entity::Part,
                &part.id,
                self,
                BTreeMap::from([
                    ("parent".into(), Some(part.parent.clone())),
                    ("child".into(), Some(part.child.clone())),
                ]),
            ));
        }
        for point in &self.points {
            rows.push(Projection::new(
                Entity::Point,
                &point.id,
                self,
                BTreeMap::from([
                    ("asset".into(), Some(point.asset.clone())),
                    ("label".into(), point.label.clone()),
                    ("measure".into(), point.measure.clone()),
                    ("unit".into(), point.unit.clone()),
                    ("sort".into(), point.sort.clone()),
                ]),
            ));
        }
        rows
    }
}
/// Neutral row category; physical table/measurement/topic names are layout data.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Entity {
    /// A confirmed hierarchy member.
    Asset,
    /// A confirmed containment edge.
    Part,
    /// A confirmed signal owner and meaning.
    Point,
}
/// Layout input without any physical destination identifier.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Projection {
    /// Structural row category.
    pub entity: Entity,
    /// Stable logical identity.
    pub id: String,
    /// Context revision that introduced the row.
    pub version: String,
    /// Reserved edition identity.
    pub edition: Option<ContextEditionId>,
    /// Effective time, milliseconds.
    pub valid_from: i64,
    /// Exclusive effective end, absent for the current meaning.
    pub valid_to: Option<i64>,
    /// Named immutable format slots; values originate only in confirmed context.
    pub fields: BTreeMap<String, Option<String>>,
}
impl Projection {
    fn new(
        entity: Entity,
        id: &str,
        snapshot: &Snapshot,
        fields: BTreeMap<String, Option<String>>,
    ) -> Self {
        Self {
            entity,
            id: id.into(),
            version: snapshot.version.clone(),
            edition: snapshot.edition.clone(),
            valid_from: snapshot.valid_from,
            valid_to: None,
            fields,
        }
    }
}

impl Projection {
    fn encode(&self, e: &mut Encoder) {
        e.u8(match self.entity {
            Entity::Asset => 0,
            Entity::Part => 1,
            Entity::Point => 2,
        })
        .text(&self.id)
        .text(&self.version);
        opt(e, &self.edition.as_ref().map(|v| v.0.clone()));
        e.i64(self.valid_from)
            .opt_i64(self.valid_to)
            .u64(self.fields.len() as u64);
        for (k, v) in &self.fields {
            e.text(k);
            opt(e, v);
        }
    }
    fn decode(d: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        let entity = match d.u8()? {
            0 => Entity::Asset,
            1 => Entity::Part,
            2 => Entity::Point,
            _ => return Err(ValueError::InvalidContextSnapshot.into()),
        };
        let id = d.text()?.into();
        let version = d.text()?.into();
        let edition = read_opt(d)?.map(ContextEditionId);
        let valid_from = d.i64()?;
        let valid_to = if d.option_tag()? {
            Some(d.i64()?)
        } else {
            None
        };
        let mut fields = BTreeMap::new();
        for _ in 0..d.u64()? {
            let key = d.text()?.into();
            let value = read_opt(d)?;
            if fields.insert(key, value).is_some() {
                return Err(ValueError::InvalidContextSnapshot.into());
            }
        }
        Ok(Self {
            entity,
            id,
            version,
            edition,
            valid_from,
            valid_to,
            fields,
        })
    }
}
