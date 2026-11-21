//! Schema consequences of dictionary relationships, with spellings supplied by packs.
use kyubi_context_contract::{
    context::{ContextResolver, RelationshipKind},
    context_rows::Definition,
};
use serde::Deserialize;
use std::collections::BTreeMap;
/// Data-defined names and storage types for dictionary-derived references.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    /// Relation type template over source and target.
    pub relation: String,
    /// Source endpoint attribute.
    pub source: String,
    /// Target endpoint attribute (also the single-member reference template).
    pub target: String,
    /// Logical SQL storage type of reference values.
    pub reference_type: String,
}
fn name(template: &str, source: &str, target: &str) -> String {
    template
        .replace("{source}", source)
        .replace("{target}", target)
}
/// Expand inheritance first, then bounded-single references or many-member links.
pub fn apply(
    schema: &mut BTreeMap<String, Definition>,
    resolver: &dyn ContextResolver,
    policy: Option<&Policy>,
) -> Result<(), String> {
    let names: Vec<_> = schema.keys().cloned().collect();
    let original = schema.clone();
    for child in &names {
        for rule in resolver
            .relationships(child)
            .iter()
            .filter(|r| r.relationship == RelationshipKind::Inherits)
        {
            if let Some(parent) = original.get(&rule.target) {
                let definition = schema.get_mut(child).ok_or("Missing declared child")?;
                for (attribute, kind) in &parent.attributes {
                    if definition
                        .attributes
                        .get(attribute)
                        .is_some_and(|old| old != kind)
                    {
                        return Err(format!(
                            "{}: inherited attribute {attribute} contradicts {}",
                            rule.source, rule.sentence
                        ));
                    }
                    definition
                        .attributes
                        .insert(attribute.clone(), kind.clone());
                }
                for (attribute, target) in &parent.references {
                    if definition
                        .references
                        .get(attribute)
                        .is_some_and(|old| old != target)
                    {
                        return Err(format!(
                            "{}: inherited reference {attribute} contradicts {}",
                            rule.source, rule.sentence
                        ));
                    }
                    definition
                        .references
                        .insert(attribute.clone(), target.clone());
                }
            }
        }
    }
    for source in names {
        for rule in resolver
            .relationships(&source)
            .into_iter()
            .filter(|r| r.relationship == RelationshipKind::Contains)
        {
            if !schema.contains_key(&rule.target) {
                continue;
            }
            let policy = policy.ok_or_else(|| {
                format!(
                    "{}: relationship naming policy required for {}",
                    rule.source, rule.sentence
                )
            })?;
            let target = name(&policy.target, &source, &rule.target);
            if rule.cardinality.as_ref().is_some_and(|c| c.max == Some(1)) {
                let definition = schema.get_mut(&source).ok_or("Missing source")?;
                if definition
                    .attributes
                    .get(&target)
                    .is_some_and(|kind| kind != &policy.reference_type)
                    || definition
                        .references
                        .get(&target)
                        .is_some_and(|kind| kind != &rule.target)
                {
                    return Err(format!(
                        "{}: reference {target} already declared",
                        rule.sentence
                    ));
                }
                definition
                    .attributes
                    .insert(target.clone(), policy.reference_type.clone());
                definition.references.insert(target, rule.target);
            } else {
                let relation = name(&policy.relation, &source, &rule.target);
                let from = name(&policy.source, &source, &rule.target);
                if from == target {
                    return Err(format!("{relation}: endpoints must differ"));
                }
                let definition = Definition {
                    attributes: BTreeMap::from([
                        (from.clone(), policy.reference_type.clone()),
                        (target.clone(), policy.reference_type.clone()),
                    ]),
                    references: BTreeMap::from([
                        (from.clone(), source.clone()),
                        (target.clone(), rule.target),
                    ]),
                    endpoints: vec![from, target],
                    ..Default::default()
                };
                if schema.get(&relation).is_some_and(|old| old != &definition) {
                    return Err(format!(
                        "{}: derived relation {relation} contradicts schema",
                        rule.sentence
                    ));
                }
                schema.insert(relation, definition);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::mapping_ontology::Ontology;
    use kyubi_context_contract::context::{Cardinality, RelationshipRule};
    #[test]
    fn inheritance_single_and_many_change_declared_shapes() {
        let mut dictionary = Ontology::new(
            ["parent", "child", "single", "many"]
                .into_iter()
                .map(crate::mapping_ontology::Term::new)
                .collect(),
            vec![],
            vec![],
        );
        let rule = |kind: &str, target: &str, relationship, max| RelationshipRule {
            kind: kind.into(),
            target: target.into(),
            relationship,
            cardinality: Some(Cardinality { min: 0, max }),
            sentence: format!("{kind} -> {target}"),
            source: "fixture".into(),
        };
        dictionary.structural = vec![
            rule("child", "parent", RelationshipKind::Inherits, None),
            rule("child", "single", RelationshipKind::Contains, Some(1)),
            rule("child", "many", RelationshipKind::Contains, None),
        ];
        let mut schema = BTreeMap::from_iter(
            ["parent", "child", "single", "many"].map(|n| (n.into(), Definition::default())),
        );
        schema
            .get_mut("parent")
            .unwrap()
            .attributes
            .insert("rating".into(), "float".into());
        let policy = Policy {
            relation: "{source}_{target}".into(),
            source: "owner".into(),
            target: "{target}_key".into(),
            reference_type: "short_text".into(),
        };
        apply(&mut schema, &dictionary, Some(&policy)).unwrap();
        assert_eq!(schema["child"].attributes["rating"], "float");
        assert_eq!(schema["child"].references["single_key"], "single");
        assert_eq!(schema["child_many"].endpoints, ["owner", "many_key"]);
        let expected = schema.clone();
        apply(&mut schema, &dictionary, Some(&policy)).unwrap();
        assert_eq!(schema, expected);
        let mut conflict =
            BTreeMap::from_iter(["parent", "child"].map(|n| (n.into(), Definition::default())));
        conflict
            .get_mut("parent")
            .unwrap()
            .attributes
            .insert("rating".into(), "float".into());
        conflict
            .get_mut("child")
            .unwrap()
            .attributes
            .insert("rating".into(), "text".into());
        assert!(
            apply(&mut conflict, &dictionary, Some(&policy))
                .unwrap_err()
                .contains("contradicts")
        );
    }
}
