//! Pack-selected projections of confirmed context; no type or attribute vocabulary is built in.
use kyubi_context_contract::{
    context::{PointMeaning, ResolvedContext},
    context_rows::{Definition, Snapshot, Thing, identity},
};
use serde::Deserialize;
use std::collections::BTreeMap;
/// Source scope for a declared projection.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    /// Every confirmed hierarchy component.
    Hierarchy,
    /// Every consecutive containment edge.
    Edge,
    /// One owning component per source row.
    Owner,
    /// One source member.
    Member,
}
/// Structural sources to try, in order, when reading a projected thing.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectionOrder {
    /// Name sources in descending preference.
    pub name: Vec<String>,
    /// Kind sources in descending preference.
    pub kind: Vec<String>,
}

/// A type's field and identity projection, supplied by a schema pack.
#[derive(Clone, Debug, Deserialize)]
#[serde(try_from = "ProjectionRuleFile")]
pub struct ProjectionRule {
    /// Structural iteration scope.
    pub scope: Scope,
    /// Ordered identity inputs; one opaque structural identity is kept verbatim.
    pub identity: Vec<String>,
    /// Attribute to confirmed input source. Dollar-prefixed names are structural inputs.
    pub fields: BTreeMap<String, String>,
    /// Precedence resolved when loading this pack.
    pub order: ProjectionOrder,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectionRuleFile {
    scope: Scope,
    identity: Vec<String>,
    fields: BTreeMap<String, String>,
    order: Option<ProjectionOrder>,
}

impl TryFrom<ProjectionRuleFile> for ProjectionRule {
    type Error = toml::de::Error;

    fn try_from(rule: ProjectionRuleFile) -> Result<Self, Self::Error> {
        let order = match rule.order {
            Some(order) => order,
            None => toml::from_str(include_str!("../../../context/projection-order.toml"))?,
        };
        Ok(Self {
            scope: rule.scope,
            identity: rule.identity,
            fields: rule.fields,
            order,
        })
    }
}

/// Emit declared things and relations, merging only compatible confirmed attributes.
pub fn add(
    snapshot: &mut Snapshot,
    rules: &BTreeMap<String, ProjectionRule>,
    channel: &str,
    context: &ResolvedContext,
    meaning: &PointMeaning,
    unit: Option<String>,
    fields: &BTreeMap<String, String>,
) -> Result<(), String> {
    let Some(owner) = &context.owner else {
        return Ok(());
    };
    let mut prefix = vec![];
    let mut parent = None;
    let mut nodes = vec![];
    for level in context.path.components() {
        prefix.push(level);
        let id = identity(
            prefix
                .iter()
                .flat_map(|l| [l.id.as_str(), l.segment.as_str()]),
        );
        nodes.push((id.clone(), parent.clone(), level));
        parent = Some(id);
        if prefix
            .iter()
            .map(|l| l.segment.as_str())
            .collect::<Vec<_>>()
            .join("/")
            == *owner
        {
            break;
        }
    }
    if prefix
        .iter()
        .map(|l| l.segment.as_str())
        .collect::<Vec<_>>()
        .join("/")
        != *owner
    {
        return Ok(());
    }
    let Some((owner_id, _, _)) = nodes.last() else {
        return Ok(());
    };
    for (entity, rule) in rules {
        for (index, (id, parent, level)) in nodes.iter().enumerate() {
            if matches!(rule.scope, Scope::Owner | Scope::Member) && index + 1 != nodes.len() {
                continue;
            }
            if matches!(rule.scope, Scope::Edge) && parent.is_none() {
                continue;
            }
            let mut inputs: BTreeMap<String, Option<String>> = fields
                .iter()
                .map(|(k, v)| (k.clone(), Some(v.clone())))
                .collect();
            inputs.extend([
                ("$entity".into(), Some(entity.clone())),
                ("$channel".into(), Some(channel.into())),
                ("$node".into(), Some(id.clone())),
                ("$parent".into(), parent.clone()),
                ("$owner".into(), Some(owner_id.clone())),
                ("$segment".into(), Some(level.segment.clone())),
                ("$level".into(), Some(level.id.clone())),
                ("$label".into(), context.name.clone()),
                (
                    "$kind".into(),
                    if id == owner_id {
                        meaning.kind.value().cloned()
                    } else {
                        None
                    },
                ),
                ("$measure".into(), meaning.measure.value().cloned()),
                ("$sort".into(), meaning.sort.value().cloned()),
                ("$unit".into(), unit.clone()),
            ]);
            let Some(id) = project_identity(rule, &inputs)? else {
                continue;
            };
            let projected = rule
                .fields
                .iter()
                .map(|(name, source)| {
                    let value = if let Some(target) = source.strip_prefix("$ref:") {
                        let rule = rules
                            .get(target)
                            .ok_or_else(|| format!("Unknown reference projection {target}"))?;
                        let mut related = inputs.clone();
                        related.insert("$entity".into(), Some(target.into()));
                        project_identity(rule, &related)?
                    } else {
                        inputs.get(source).cloned().flatten()
                    };
                    Ok((name.clone(), value))
                })
                .collect::<Result<BTreeMap<_, _>, String>>()?;
            let position = snapshot
                .things
                .binary_search_by(|thing| (&thing.entity, &thing.id).cmp(&(entity, &id)));
            if let Ok(index) = position {
                let existing = &mut snapshot.things[index];
                for (key, value) in projected {
                    let old = existing.fields.entry(key.clone()).or_default();
                    if old.is_some() && value.is_some() && *old != value {
                        return Err(format!(
                            "Type {entity}: conflicting confirmed attribute {key}"
                        ));
                    }
                    if value.is_some() {
                        *old = value;
                    }
                }
            } else {
                let index = position.unwrap_or_else(|index| index);
                snapshot.things.insert(
                    index,
                    Thing {
                        entity: entity.clone(),
                        id,
                        fields: projected,
                    },
                );
            }
        }
    }
    Ok(())
}
fn project_identity(
    rule: &ProjectionRule,
    inputs: &BTreeMap<String, Option<String>>,
) -> Result<Option<String>, String> {
    if rule.identity.is_empty() {
        return Err("Empty identity projection".into());
    }
    let values: Option<Vec<_>> = rule
        .identity
        .iter()
        .map(|key| {
            inputs
                .get(key)
                .and_then(Option::as_deref)
                .filter(|s| !s.is_empty())
        })
        .collect();
    let Some(values) = values else {
        return Ok(None);
    };
    let opaque = rule.identity.len() == 1
        && ["$channel", "$node", "$owner"].contains(&rule.identity[0].as_str());
    Ok(Some(if opaque {
        values[0].into()
    } else {
        identity(values)
    }))
}
/// Validate projections against the captured shape at configuration load.
pub fn validate(
    schema: &BTreeMap<String, Definition>,
    rules: &BTreeMap<String, ProjectionRule>,
) -> Result<(), String> {
    let mut snapshot = Snapshot::new("validation".into(), 0);
    snapshot.schema = schema.clone();
    snapshot.validate().map_err(|error| error.to_string())?;
    for (name, rule) in rules {
        let definition = schema
            .get(name)
            .ok_or_else(|| format!("Projection has unknown type {name}"))?;
        if rule.identity.is_empty() || rule.fields.keys().ne(definition.attributes.keys()) {
            return Err(format!(
                "Type {name}: projection does not match declared attributes/identity"
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    #[test]
    fn pack_only_extra_things_relations_and_attributes_project_confirmed_values() {
        let mut pack: crate::schema_pack::SchemaPack =
            toml::from_str(include_str!("../../../context/schema/common.toml")).unwrap();
        let extra: crate::schema_pack::SchemaPack = toml::from_str(
            r#"
id="extra"
[shape.document]
attributes={title="text"}
[shape.ticket]
attributes={owner="short_text",summary="text"}
references={owner="asset"}
[shape.attachment]
attributes={owner="short_text",document="short_text"}
references={owner="asset",document="document"}
endpoints=["owner","document"]
[projection.document]
scope="owner"
identity=["$entity","$owner"]
fields={title="document_title"}
[projection.ticket]
scope="owner"
identity=["$entity","$owner"]
fields={owner="$owner",summary="ticket_summary"}
[projection.attachment]
scope="owner"
identity=["$entity","$owner"]
fields={owner="$owner",document="$ref:document"}
"#,
        )
        .unwrap();
        let combined_shape_count = pack.shape.len() + extra.shape.len();
        pack.shape.extend(extra.shape);
        pack.projection.extend(extra.projection);
        pack.shape
            .get_mut("asset")
            .unwrap()
            .attributes
            .insert("zone".into(), "text".into());
        pack.projection
            .get_mut("asset")
            .unwrap()
            .fields
            .insert("zone".into(), "zone".into());
        validate(&pack.shape, &pack.projection).unwrap();
        let context = ResolvedContext {
            path: kyubi_context_contract::context::Path::Levels(vec![
                kyubi_context_contract::context::Level {
                    id: "place".into(),
                    segment: "north".into(),
                },
                kyubi_context_contract::context::Level {
                    id: "machine".into(),
                    segment: "tank".into(),
                },
            ]),
            topic: "north/tank".into(),
            owner: Some("north/tank".into()),
            name: Some("temperature".into()),
            role: None,
            edition: None,
        };
        let mut snapshot = Snapshot::new("approved".into(), 1000);
        snapshot.schema = pack.shape;
        let fields = BTreeMap::from([
            ("document_title".into(), "drawing".into()),
            ("ticket_summary".into(), "inspection".into()),
            ("zone".into(), "north".into()),
        ]);
        let meaning = PointMeaning {
            kind: kyubi_context_contract::context::Knowledge::Unsure,
            measure: kyubi_context_contract::context::Knowledge::Unsure,
            sort: kyubi_context_contract::context::Knowledge::Unsure,
        };
        add(
            &mut snapshot,
            &pack.projection,
            "channel",
            &context,
            &meaning,
            None,
            &fields,
        )
        .unwrap();
        snapshot.validate().unwrap();
        assert_eq!(snapshot.schema.len(), combined_shape_count);
        assert_eq!(
            snapshot
                .things
                .iter()
                .filter(|t| t.entity == "document")
                .count(),
            1
        );
        assert!(
            snapshot
                .things
                .iter()
                .filter(|t| t.entity == "asset")
                .all(|t| t.fields["zone"].as_deref() == Some("north"))
        );
        let before = snapshot.clone();
        add(
            &mut snapshot,
            &pack.projection,
            "channel",
            &context,
            &meaning,
            None,
            &fields,
        )
        .unwrap();
        assert_eq!(snapshot, before);
    }
}
