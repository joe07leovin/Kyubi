//! Normalized table derivation from captured context declarations.
use crate::{
    Error,
    context_layout::{History, Table},
    layout::Layout,
    profile::render,
};
use kyubi_context_contract::context_rows::Definition;
use serde::Deserialize;
use std::collections::BTreeMap;
/// Physical spelling policy, with no list of context types or attributes.
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Derivation {
    /// New table name template over table and entity.
    pub table: String,
    /// Versioned table name when an existing override's declared shape changes.
    pub changed_table: String,
    /// Digest characters retained in versioned identifiers (reviewed policy).
    pub shape_chars: std::num::NonZeroUsize,
    /// Document/measurement name template over entity.
    pub document: String,
    /// Temporal/identity metadata role to physical spelling.
    pub metadata: BTreeMap<String, String>,
    /// Logical storage type of each metadata role.
    pub types: BTreeMap<String, String>,
    /// Temporal thing key roles.
    pub keys: Vec<String>,
    /// Metadata key roles preceding a relation's two endpoint keys.
    pub relation_keys: Vec<String>,
    /// Explicitly excluded types; exclusion never removes remote data.
    #[serde(default)]
    pub exclude: Vec<String>,
    /// Current tables with real foreign keys, and per-kind views, when wanted.
    #[serde(default)]
    pub current: Option<crate::current::Policy>,
}
/// An entity's shape digest, as table names carry it (the policy's number of characters).
pub(crate) fn shape(definition: &Definition, policy: &Derivation) -> Result<String, Error> {
    use sha2::{Digest, Sha256};
    let digest = kyubi_fs::hex::encode(&Sha256::digest(
        serde_json::to_vec(definition).map_err(crate::failure)?,
    ));
    Ok(digest
        .get(..policy.shape_chars.get())
        .ok_or_else(|| Error::Detail("Shape digest length exceeds digest".into()))?
        .to_owned())
}
impl Layout {
    /// Derive each declared type; optional layout entries rename or select its columns.
    pub fn project(&self, schema: &BTreeMap<String, Definition>) -> Result<Self, Error> {
        let Some(policy) = &self.derive else {
            return Ok(self.clone());
        };
        let mut output = self.clone();
        output.context.clear();
        for (entity, definition) in schema {
            if policy.exclude.contains(entity) {
                continue;
            }
            let shape = shape(definition, policy)?;
            let bindings = BTreeMap::from([
                ("shape".into(), shape.clone()),
                ("table".into(), "{table}".into()),
                ("entity".into(), entity.clone()),
            ]);
            let override_table = self.context.iter().find(|table| &table.entity == entity);
            if let Some(selected) = override_table.filter(|t| t.existing) {
                output.context.push(selected.clone());
                continue;
            }
            let mut columns = policy.metadata.clone();
            let mut types = policy.types.clone();
            for (attribute, data_type) in &definition.attributes {
                if columns.contains_key(attribute) {
                    return Err(Error::Detail(format!(
                        "Type {entity}: attribute {attribute} collides with a metadata selector"
                    )));
                }
                columns.insert(
                    attribute.clone(),
                    override_table
                        .and_then(|table| table.columns.get(attribute))
                        .cloned()
                        .unwrap_or_else(|| attribute.clone()),
                );
                types.insert(attribute.clone(), data_type.clone());
            }
            let mut keys = if definition.endpoints.is_empty() {
                policy.keys.clone()
            } else {
                policy
                    .relation_keys
                    .iter()
                    .chain(&definition.endpoints)
                    .cloned()
                    .collect()
            };
            let mut table = render(&policy.table, &bindings)?;
            let mut document = render(&policy.document, &bindings)?;
            let mut existing = false;
            let mut history = History::AppendOnly;
            let mut denormalization = None;
            if let Some(selected) = override_table {
                existing = selected.existing;
                history = selected.history;
                denormalization = selected.denormalization.clone();
                table = selected.table.clone();
                document = selected.document.clone();
                keys = selected.keys.clone();
                for role in policy.metadata.keys() {
                    if let Some(name) = selected.columns.get(role) {
                        columns.insert(role.clone(), name.clone());
                    }
                }
                let old_attributes: BTreeMap<_, _> = selected
                    .types
                    .iter()
                    .filter(|(key, _)| !policy.metadata.contains_key(*key))
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                if !existing
                    && (old_attributes != definition.attributes
                        || selected.references != definition.references)
                {
                    table = render(
                        &policy.changed_table,
                        &BTreeMap::from([("name".into(), table), ("shape".into(), shape)]),
                    )?;
                }
            }
            output.context.push(Table {
                lookups: override_table
                    .map(|t| t.lookups.clone())
                    .unwrap_or_default(),
                entity: entity.clone(),
                table,
                document,
                columns,
                types,
                references: definition.references.clone(),
                keys,
                existing,
                history,
                denormalization,
            });
        }
        output.current = match &policy.current {
            Some(current) => crate::current::project(
                current,
                policy,
                schema,
                self.context_root.as_deref(),
                crate::current::point_type(self).as_deref(),
            )?,
            None => Vec::new(),
        };
        crate::context_layout::validate(&output)?;
        Ok(output)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    fn schema() -> BTreeMap<String, Definition> {
        let mut schema = BTreeMap::new();
        for name in ["sensor", "equipment", "document", "ticket"] {
            schema.insert(
                name.into(),
                Definition {
                    attributes: BTreeMap::from([("title".into(), "text".into())]),
                    ..Default::default()
                },
            );
        }
        schema
            .get_mut("sensor")
            .unwrap()
            .attributes
            .insert("owner".into(), "short_text".into());
        schema
            .get_mut("sensor")
            .unwrap()
            .references
            .insert("owner".into(), "equipment".into());
        for (name, target) in [("documentation", "document"), ("work", "ticket")] {
            schema.insert(
                name.into(),
                Definition {
                    attributes: BTreeMap::from([
                        ("source".into(), "short_text".into()),
                        ("target".into(), "short_text".into()),
                        ("note".into(), "text".into()),
                    ]),
                    references: BTreeMap::from([
                        ("source".into(), "equipment".into()),
                        ("target".into(), target.into()),
                    ]),
                    endpoints: vec!["source".into(), "target".into()],
                    ..Default::default()
                },
            );
        }
        schema
    }
    fn layout() -> Layout {
        let mut layout = Layout::parse(include_str!("../layouts/context.toml")).unwrap();
        layout.context.clear();
        layout.context_root = Some("sensor".into());
        layout
    }
    #[test]
    fn four_things_two_relations_derive_keys_attributes_and_joins() {
        let schema = schema();
        let projected = layout().project(&schema).unwrap();
        assert_eq!(projected.context.len(), 6);
        for table in &projected.context {
            let definition = &schema[&table.entity];
            assert_eq!(table.references, definition.references);
            let expected = if definition.endpoints.is_empty() {
                vec!["log", "id", "version"]
            } else {
                vec!["log", "version", "source", "target"]
            };
            assert_eq!(table.keys, expected);
            assert_eq!(table.columns.len(), definition.attributes.len() + 7);
        }
        let mut changed = schema.clone();
        changed
            .get_mut("equipment")
            .unwrap()
            .attributes
            .insert("rating".into(), "float".into());
        changed.insert("extra".into(), schema["work"].clone());
        let next = layout().project(&changed).unwrap();
        assert_eq!(next.context.len(), 7);
        assert_eq!(
            next.context
                .iter()
                .find(|t| t.entity == "equipment")
                .unwrap()
                .types["rating"],
            "float"
        );
        let mut duplicate = projected.clone();
        let mut table = duplicate.context[0].clone();
        table.table.push_str("_copy");
        table.document.push_str("_copy");
        duplicate.context.push(table);
        assert!(
            crate::context_layout::validate(&duplicate)
                .unwrap_err()
                .to_string()
                .contains("stored twice")
        );
        duplicate.context.last_mut().unwrap().denormalization = Some("site export".into());
        crate::context_layout::validate(&duplicate).unwrap();
    }
    #[test]
    fn changed_schema_uses_new_table_without_altering_previous_one() {
        let mut layout = layout();
        let schema = schema();
        layout.context = layout.project(&schema).unwrap().context;
        let mut retargeted = schema.clone();
        retargeted.remove("ticket");
        retargeted
            .get_mut("work")
            .unwrap()
            .references
            .insert("target".into(), "document".into());
        let projected = layout.project(&retargeted).unwrap();
        assert_ne!(
            projected
                .context
                .iter()
                .find(|t| t.entity == "work")
                .unwrap()
                .table,
            layout
                .context
                .iter()
                .find(|t| t.entity == "work")
                .unwrap()
                .table
        );
        let mut changed = schema;
        changed
            .get_mut("equipment")
            .unwrap()
            .attributes
            .insert("rating".into(), "float".into());
        let next = layout.project(&changed).unwrap();
        let table = next
            .context
            .iter()
            .find(|t| t.entity == "equipment")
            .unwrap();
        assert_ne!(table.table, "{table}_equipment");
        let plan =
            toml::from_str(include_str!("../../../connectors/native-postgres/sql.toml")).unwrap();
        let sql = crate::context_layout::prepare(&next, "fixture", &plan).unwrap();
        assert!(
            sql.iter()
                .all(|s| s.starts_with("CREATE TABLE IF NOT EXISTS"))
        );
        assert!(
            !sql.iter()
                .any(|s| s.contains("ALTER") || s.contains("DROP"))
        );
        layout
            .derive
            .as_mut()
            .unwrap()
            .exclude
            .push("documentation".into());
        layout
            .derive
            .as_mut()
            .unwrap()
            .exclude
            .push("document".into());
        assert_eq!(layout.project(&changed).unwrap().context.len(), 4);
    }
}
