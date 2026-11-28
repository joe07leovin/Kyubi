//! The site as the rules engine sees it, read from the captured context snapshot through the
//! site's schema pack projection: which projected field holds a thing's name and kind, which
//! entity holds confirmed points and which fields hold a point's measure, sort and unit. No
//! entity, field or kind word is fixed here; they all come from the pack.
//!
//! The same reading Ask's slice uses (rules_ask::project), so a rule drafted from the slice
//! binds to the same things:
//! - the instances of a kind are the things whose projected kind (else level) is that kind;
//! - a path is pairs of a relation entity and a target name ("part", "Seal S-1"), followed from
//!   the relation's first endpoint to its second;
//! - a point is a confirmed member row that references the instance, with exactly the asked
//!   measure and sort; its channel is the row's identity (the raw log's channel identity).

use kyubi_context::shape::{ProjectionRule, Scope};
use kyubi_context_contract::context_rows::{Snapshot, Thing};
use kyubi_rules_contract::rules::Value;
use kyubi_rules_engine::model::{Model, Point};
use kyubi_rules_lang::pack::Pack;
use std::collections::BTreeMap;

/// Which projected field holds what, per entity.
#[derive(Debug, Clone, Default)]
pub(crate) struct SiteModel {
    /// Thing entities: their name field and kind field.
    things: BTreeMap<String, (Vec<String>, Vec<String>)>,
    /// Point entities: measure, sort and unit fields.
    points: BTreeMap<String, (String, String, String)>,
}

fn source(rule: &ProjectionRule, wanted: &str) -> Option<String> {
    rule.fields
        .iter()
        .find(|(_, input)| input.as_str() == wanted)
        .map(|(field, _)| field.clone())
}

fn alternatives(rule: &ProjectionRule, sources: &[String]) -> Vec<String> {
    sources
        .iter()
        .filter_map(|wanted| source(rule, wanted))
        .collect()
}
fn field<'a>(thing: &'a Thing, name: &str) -> Option<&'a str> {
    thing.fields.get(name)?.as_deref()
}

impl SiteModel {
    pub(crate) fn new(projection: &BTreeMap<String, ProjectionRule>) -> Self {
        let mut model = Self::default();
        for (entity, rule) in projection {
            match rule.scope {
                Scope::Hierarchy | Scope::Owner => {
                    model.things.insert(
                        entity.clone(),
                        (
                            alternatives(rule, &rule.field_order().name),
                            alternatives(rule, &rule.field_order().kind),
                        ),
                    );
                }
                Scope::Member => {
                    if let (Some(measure), Some(sort), Some(unit)) = (
                        source(rule, "$measure"),
                        source(rule, "$sort"),
                        source(rule, "$unit"),
                    ) {
                        model.points.insert(entity.clone(), (measure, sort, unit));
                    }
                }
                Scope::Edge => {}
            }
        }
        model
    }

    fn row<'a>(&self, snapshot: &'a Snapshot, id: &str) -> Option<&'a Thing> {
        snapshot
            .things
            .iter()
            .find(|t| t.id == id && self.things.contains_key(&t.entity))
    }

    fn name<'a>(&self, thing: &'a Thing) -> Option<&'a str> {
        let (name, _) = self.things.get(&thing.entity)?;
        name.iter().find_map(|key| field(thing, key))
    }

    fn kind<'a>(&self, thing: &'a Thing) -> Option<&'a str> {
        let (_, kind) = self.things.get(&thing.entity)?;
        kind.iter().find_map(|key| field(thing, key))
    }

    /// The one target of `relation` from `from` named `name`.
    fn follow(
        &self,
        snapshot: &Snapshot,
        from: &str,
        relation: &str,
        name: &str,
    ) -> Option<String> {
        let definition = snapshot.schema.get(relation)?;
        let [start, end] = definition.endpoints.as_slice() else {
            return None;
        };
        let mut found = snapshot
            .things
            .iter()
            .filter(|r| r.entity == relation && field(r, start) == Some(from))
            .filter_map(|r| field(r, end))
            .filter(|to| {
                self.row(snapshot, to)
                    .and_then(|t| self.name(t))
                    .is_some_and(|n| n == name)
            });
        let target = found.next()?.to_owned();
        found.next().is_none().then_some(target)
    }
}

impl Model for SiteModel {
    fn instances(&self, snapshot: &Snapshot, kind: &str) -> Vec<String> {
        let mut ids: Vec<String> = snapshot
            .things
            .iter()
            .filter(|t| self.kind(t) == Some(kind))
            .map(|t| t.id.clone())
            .collect();
        ids.sort();
        ids.dedup();
        ids
    }

    fn thing(&self, snapshot: &Snapshot, instance: &str, path: &[String]) -> Option<String> {
        if !path.len().is_multiple_of(2) {
            return None;
        }
        let mut current = self.row(snapshot, instance)?.id.clone();
        for step in path.chunks(2) {
            current = self.follow(snapshot, &current, &step[0], &step[1])?;
        }
        Some(current)
    }

    fn attribute(&self, snapshot: &Snapshot, instance: &str, path: &str, _pack: &Pack) -> Value {
        let mut parts: Vec<String> = path.split('.').map(str::to_owned).collect();
        let Some(attribute) = parts.pop() else {
            return Value::Unknown;
        };
        let Some(id) = self.thing(snapshot, instance, &parts) else {
            return Value::Unknown;
        };
        let Some(thing) = self.row(snapshot, &id) else {
            return Value::Unknown;
        };
        match attribute.as_str() {
            "id" => Value::Thing(id),
            "name" => self
                .name(thing)
                .map_or(Value::Unknown, |n| Value::Text(n.into())),
            "kind" => self
                .kind(thing)
                .map_or(Value::Unknown, |k| Value::Text(k.into())),
            other => field(thing, other).map_or(Value::Unknown, |v| Value::Text(v.into())),
        }
    }

    fn point(
        &self,
        snapshot: &Snapshot,
        instance: &str,
        measure: &str,
        sort: &str,
    ) -> Option<Point> {
        let owner = self.row(snapshot, instance)?;
        let mut points = snapshot.things.iter().filter_map(|t| {
            let (measure_field, sort_field, unit_field) = self.points.get(&t.entity)?;
            let references = &snapshot.schema.get(&t.entity)?.references;
            let owned = references.keys().any(|r| field(t, r) == Some(instance));
            (owned
                && field(t, measure_field) == Some(measure)
                && field(t, sort_field) == Some(sort))
            .then(|| (t, field(t, unit_field)))
        });
        let (point, unit) = points.next()?;
        if points.next().is_some() {
            return None;
        }
        Some(Point {
            channel: point.id.clone(),
            unit: unit?.into(),
            kind: self.kind(owner)?.into(),
            measure: measure.into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kyubi_context_contract::context_rows::Definition;

    /// The shipped common pack's projection: assets, parts and points.
    fn projection() -> BTreeMap<String, ProjectionRule> {
        #[derive(serde::Deserialize)]
        struct Pack {
            projection: BTreeMap<String, ProjectionRule>,
        }
        let text = include_str!("../../../../context/schema/common.toml");
        let table: toml::Table = toml::from_str(text).unwrap();
        let projection =
            toml::Table::from_iter([("projection".to_owned(), table["projection"].clone())]);
        toml::Value::Table(projection)
            .try_into::<Pack>()
            .unwrap()
            .projection
    }

    fn thing(entity: &str, id: &str, fields: &[(&str, &str)]) -> Thing {
        Thing {
            entity: entity.into(),
            id: id.into(),
            fields: fields
                .iter()
                .map(|(k, v)| ((*k).into(), Some((*v).into())))
                .collect(),
        }
    }

    fn snapshot() -> Snapshot {
        let mut s = Snapshot::new("one".into(), 0);
        let def =
            |attributes: &[&str], references: &[(&str, &str)], endpoints: &[&str]| Definition {
                attributes: attributes
                    .iter()
                    .map(|a| ((*a).into(), "text".into()))
                    .collect(),
                references: references
                    .iter()
                    .map(|(a, b)| ((*a).into(), (*b).into()))
                    .collect(),
                endpoints: endpoints.iter().map(|e| (*e).into()).collect(),
                acyclic: false,
            };
        s.schema
            .insert("asset".into(), def(&["label", "level", "kind"], &[], &[]));
        s.schema.insert(
            "part".into(),
            def(
                &["parent", "child"],
                &[("parent", "asset"), ("child", "asset")],
                &["parent", "child"],
            ),
        );
        s.schema.insert(
            "point".into(),
            def(
                &["asset", "label", "measure", "unit", "sort"],
                &[("asset", "asset")],
                &[],
            ),
        );
        s.things = vec![
            thing(
                "asset",
                "a-tk1",
                &[("label", "TK-201"), ("level", "unit"), ("kind", "tank")],
            ),
            thing(
                "asset",
                "a-tk2",
                &[("label", "TK-202"), ("level", "unit"), ("kind", "tank")],
            ),
            thing(
                "asset",
                "a-p1",
                &[("label", "P-101"), ("level", "unit"), ("kind", "pump")],
            ),
            thing(
                "asset",
                "a-s1",
                &[("label", "Seal S-1"), ("level", "part"), ("kind", "seal")],
            ),
            thing("part", "p1", &[("parent", "a-p1"), ("child", "a-s1")]),
            thing(
                "point",
                "ch-1",
                &[
                    ("asset", "a-tk1"),
                    ("measure", "temperature"),
                    ("unit", "Cel"),
                    ("sort", "reading"),
                ],
            ),
            thing(
                "point",
                "ch-2",
                &[
                    ("asset", "a-s1"),
                    ("measure", "temperature"),
                    ("unit", "Cel"),
                    ("sort", "reading"),
                ],
            ),
            thing("point", "ch-3", &[("asset", "a-tk2"), ("measure", "level")]),
        ];
        s
    }

    #[test]
    fn a_pack_can_prefer_level_to_kind_on_the_same_row() {
        let mut rules = projection();
        let pack = r#"
            scope = "hierarchy"
            identity = ["$node"]
            fields = { label = "$segment", kind = "$kind", level = "$level" }
            [order]
            name = ["$segment"]
            kind = ["$level", "$kind"]
        "#;
        rules.insert("asset".into(), toml::from_str(pack).unwrap());
        let s = snapshot();
        let owner = s.things.iter().find(|row| row.id == "a-tk1").unwrap();
        let level = field(owner, "level").unwrap();
        assert_ne!(level, field(owner, "kind").unwrap());
        assert_eq!(SiteModel::new(&rules).kind(owner), Some(level));
    }
    #[test]
    fn a_row_without_a_kind_binds_by_its_projected_level() {
        let model = SiteModel::new(&projection());
        let mut s = snapshot();
        let owner = s.things.iter_mut().find(|t| t.id == "a-tk1").unwrap();
        owner.fields.insert("kind".into(), None);
        owner
            .fields
            .insert("level".into(), Some("equipment".into()));
        assert!(
            model
                .instances(&s, "equipment")
                .iter()
                .any(|id| id == "a-tk1")
        );
        assert_eq!(
            model
                .point(&s, "a-tk1", "temperature", "reading")
                .unwrap()
                .kind,
            "equipment"
        );
    }
    #[test]
    fn kinds_names_parts_and_points_come_from_the_packs_projection() {
        let model = SiteModel::new(&projection());
        let s = snapshot();
        assert_eq!(model.instances(&s, "tank"), ["a-tk1", "a-tk2"]);
        assert!(
            model.instances(&s, "asset").is_empty(),
            "an entity is not a kind"
        );
        let seal = model.thing(&s, "a-p1", &["part".into(), "Seal S-1".into()]);
        assert_eq!(seal.as_deref(), Some("a-s1"));
        assert_eq!(
            model.thing(&s, "a-p1", &["part".into(), "Seal S-9".into()]),
            None
        );
        assert_eq!(model.thing(&s, "a-p1", &["part".into()]), None);
        assert_eq!(
            model.attribute(&s, "a-tk1", "name", &crate::book::tests_pack()),
            Value::Text("TK-201".into())
        );
        let point = model.point(&s, "a-tk1", "temperature", "reading").unwrap();
        assert_eq!(
            (
                point.channel.as_str(),
                point.unit.as_str(),
                point.kind.as_str()
            ),
            ("ch-1", "Cel", "tank")
        );
        assert_eq!(
            model
                .point(&s, "a-s1", "temperature", "reading")
                .map(|p| p.kind),
            Some("seal".into())
        );
        // An unconfirmed unit or sort never binds.
        assert_eq!(model.point(&s, "a-tk2", "level", "reading"), None);
        assert_eq!(model.point(&s, "a-tk1", "temperature", "setpoint"), None);
    }
}
