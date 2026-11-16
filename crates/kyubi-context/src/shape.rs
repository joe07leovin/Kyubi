//! Pack-selected projections of confirmed context; no type or attribute vocabulary is built in.
use kyubi_core::{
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
/// A type's field and identity projection, supplied by a schema pack.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectionRule {
    /// Structural iteration scope.
    pub scope: Scope,
    /// Ordered identity inputs; one opaque structural identity is kept verbatim.
    pub identity: Vec<String>,
    /// Attribute to confirmed input source. Dollar-prefixed names are structural inputs.
    pub fields: BTreeMap<String, String>,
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
                continue;
            };
            if values.is_empty() {
                return Err(format!("Type {entity}: empty identity projection"));
            }
            let opaque = rule.identity.len() == 1
                && ["$channel", "$node", "$owner"].contains(&rule.identity[0].as_str());
            let id = if opaque {
                values[0].into()
            } else {
                identity(values)
            };
            let projected = rule
                .fields
                .iter()
                .map(|(name, source)| (name.clone(), inputs.get(source).cloned().flatten()))
                .collect::<BTreeMap<_, _>>();
            if let Some(existing) = snapshot
                .things
                .iter_mut()
                .find(|t| t.entity == *entity && t.id == id)
            {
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
                snapshot.things.push(Thing {
                    entity: entity.clone(),
                    id,
                    fields: projected,
                });
            }
        }
    }
    snapshot
        .things
        .sort_by(|a, b| (&a.entity, &a.id).cmp(&(&b.entity, &b.id)));
    Ok(())
}
/// Validate projections against the captured shape at configuration load.
pub fn validate(
    schema: &BTreeMap<String, Definition>,
    rules: &BTreeMap<String, ProjectionRule>,
) -> Result<(), String> {
    let mut snapshot = Snapshot::new("validation".into(), 0);
    snapshot.schema = schema.clone();
    snapshot.validate()?;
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
