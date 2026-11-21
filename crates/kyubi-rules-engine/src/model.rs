//! Event-time model projection. All row/column vocabulary is injected data.
use kyubi_context_contract::context_rows::{Snapshot, Thing};
use kyubi_rules_contract::rules::Value;
use kyubi_rules_lang::pack::Pack;
use std::collections::BTreeMap;

/// A confirmed input's neutral channel and unit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Point {
    /// Canonical channel hash text matching the raw log's SourceChannel identity.
    pub channel: String,
    /// Canonical UCUM code from the confirmed model.
    pub unit: String,
    /// Owning kind for state-map lookup.
    pub kind: String,
    /// Confirmed semantic measure for state-map lookup.
    pub measure: String,
}
/// A projection over the captured snapshot, never over today's mutable model.
pub trait Model: Send + Sync {
    /// Stable ids matching a declared kind.
    fn instances(&self, snapshot: &Snapshot, kind: &str) -> Vec<String>;
    /// Resolve a thing/path from a stable instance or binding reference.
    fn thing(&self, snapshot: &Snapshot, instance: &str, path: &[String]) -> Option<String>;
    /// Resolve an attribute through captured thing/kind values and units.
    fn attribute(&self, snapshot: &Snapshot, instance: &str, path: &str, pack: &Pack) -> Value;
    /// Only confirmed points with exactly the requested measure and sort may bind.
    fn point(
        &self,
        snapshot: &Snapshot,
        instance: &str,
        measure: &str,
        sort: &str,
    ) -> Option<Point>;
}
/// Site-declared neutral column mapping; a new model is data, never engine vocabulary.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layout {
    /// Entity holding confirmed signals.
    pub point_entity: String,
    /// Point reference to its owner thing.
    pub owner_field: String,
    /// Point's canonical raw channel identity.
    pub channel_field: String,
    /// Confirmed measure column.
    pub measure_field: String,
    /// Confirmed sort column; absent/unsure never binds.
    pub sort_field: String,
    /// Confirmed UCUM column.
    pub unit_field: String,
    /// Relation name to (relation entity, source endpoint, destination endpoint).
    pub relations: BTreeMap<String, (String, String, String)>,
}
fn row<'a>(s: &'a Snapshot, id: &str) -> Option<&'a Thing> {
    s.things.iter().find(|t| t.id == id)
}
fn field<'a>(t: &'a Thing, name: &str) -> Option<&'a str> {
    t.fields.get(name)?.as_deref()
}
impl Model for Layout {
    fn instances(&self, snapshot: &Snapshot, kind: &str) -> Vec<String> {
        let mut ids = snapshot
            .things
            .iter()
            .filter(|t| t.entity == kind)
            .map(|t| t.id.clone())
            .collect::<Vec<_>>();
        ids.sort();
        ids
    }
    fn thing(&self, snapshot: &Snapshot, instance: &str, path: &[String]) -> Option<String> {
        let mut current = instance.to_owned();
        for name in path {
            let t = row(snapshot, &current)?;
            if snapshot
                .schema
                .get(&t.entity)
                .is_some_and(|d| d.references.contains_key(name))
            {
                current = field(t, name)?.into();
            } else {
                let (entity, from, to) = self.relations.get(name)?;
                let mut targets = snapshot
                    .things
                    .iter()
                    .filter(|r| &r.entity == entity && field(r, from) == Some(current.as_str()))
                    .filter_map(|r| field(r, to));
                let target = targets.next()?.to_owned();
                if targets.next().is_some() {
                    return None;
                }
                current = target;
            }
        }
        row(snapshot, &current).map(|_| current)
    }
    fn attribute(&self, snapshot: &Snapshot, instance: &str, path: &str, pack: &Pack) -> Value {
        let mut parts = path.split('.').map(str::to_owned).collect::<Vec<_>>();
        let Some(attribute) = parts.pop() else {
            return Value::Unknown;
        };
        let Some(id) = self.thing(snapshot, instance, &parts) else {
            return Value::Unknown;
        };
        let Some(thing) = row(snapshot, &id) else {
            return Value::Unknown;
        };
        if attribute == "id" {
            return Value::Thing(id);
        }
        if let Some(raw) = field(thing, &attribute) {
            if snapshot
                .schema
                .get(&thing.entity)
                .is_some_and(|d| d.references.contains_key(&attribute))
            {
                return Value::Thing(raw.into());
            }
            if let Some(unit) = pack
                .attribute_units
                .get(&thing.entity)
                .and_then(|v| v.get(&attribute))
            {
                return pack
                    .quantity(&format!("{raw} {unit}"))
                    .unwrap_or(Value::Unknown);
            }
            return match snapshot
                .schema
                .get(&thing.entity)
                .and_then(|d| d.attributes.get(&attribute))
                .map(String::as_str)
            {
                Some("bool") => raw
                    .parse::<bool>()
                    .map(Value::Bool)
                    .unwrap_or(Value::Unknown),
                _ => Value::Text(raw.into()),
            };
        }
        if let Some(value) = pack
            .kind_values
            .get(&thing.entity)
            .and_then(|v| v.get(&attribute))
        {
            if let Some(b) = value.as_bool() {
                return Value::Bool(b);
            }
            if let Some(s) = value.as_str() {
                return pack.quantity(s).unwrap_or_else(|_| Value::Text(s.into()));
            }
        }
        Value::Unknown
    }
    fn point(
        &self,
        snapshot: &Snapshot,
        instance: &str,
        measure: &str,
        sort: &str,
    ) -> Option<Point> {
        let mut points = snapshot.things.iter().filter(|t| {
            t.entity == self.point_entity
                && field(t, &self.owner_field) == Some(instance)
                && field(t, &self.measure_field) == Some(measure)
                && field(t, &self.sort_field) == Some(sort)
        });
        let p = points.next()?;
        if points.next().is_some() {
            return None;
        }
        Some(Point {
            channel: field(p, &self.channel_field)?.into(),
            unit: field(p, &self.unit_field)?.into(),
            kind: row(snapshot, instance)?.entity.clone(),
            measure: measure.into(),
        })
    }
}
