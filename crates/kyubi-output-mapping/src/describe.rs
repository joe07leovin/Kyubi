use crate::{EdgeSchema, Refused, Settings};
use std::collections::BTreeMap;

/// One field as the target describes it: its own type name, and the central type that name
/// reads as through the edge schema's `native` table (none when the table doesn't know it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldDesc {
    /// The target's own type name (`double precision`, `decimal`, `reference`).
    pub native: String,
    /// The central type it reads as.
    pub kind: Option<String>,
}

/// What a target says about itself, as fields named the way edge schemas name them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Description {
    /// Every field, by name.
    pub fields: BTreeMap<String, FieldDesc>,
}

impl Description {
    fn add(
        &mut self,
        name: String,
        native: &str,
        schema: &EdgeSchema,
        settings: &Settings,
    ) -> Result<(), Refused> {
        if self.fields.len() >= settings.max_fields {
            return Err(Refused::new("target description: more than max_fields"));
        }
        let kind = schema.native.get(&native.to_ascii_lowercase()).cloned();
        self.fields.insert(
            name,
            FieldDesc {
                native: native.into(),
                kind,
            },
        );
        Ok(())
    }

    /// From fields the target named itself, `(name, native type)`: what an output's package
    /// answers when the host asks it to describe its target.
    ///
    /// # Errors
    /// More fields than `max_fields`.
    pub fn from_fields<'a>(
        fields: impl IntoIterator<Item = (&'a str, &'a str)>,
        schema: &EdgeSchema,
        settings: &Settings,
    ) -> Result<Self, Refused> {
        let mut out = Self::default();
        for (name, native) in fields {
            out.add(name.to_owned(), native, schema, settings)?;
        }
        Ok(out)
    }

    /// From SQL `information_schema.columns` rows: `(table, column, data_type)`. Fields are
    /// named `table.column`; foreign keys come as rows whose type is the schema's reference name.
    ///
    /// # Errors
    /// More rows than `max_fields`.
    pub fn from_columns<'a>(
        rows: impl IntoIterator<Item = (&'a str, &'a str, &'a str)>,
        schema: &EdgeSchema,
        settings: &Settings,
    ) -> Result<Self, Refused> {
        let mut out = Self::default();
        for (table, column, kind) in rows {
            out.add(format!("{table}.{column}"), kind, schema, settings)?;
        }
        Ok(out)
    }

    /// From a REST catalog's own answers, read the way the edge schema's `[discover]` says (an
    /// openMAINT / CMDBuild v3 profile names its classes, attributes and domains there): the
    /// list of classes, each class's attributes, and the relations. Attributes are
    /// `Class.attribute`; a relation is `<relation_prefix>Name` of type `relation_type`.
    ///
    /// # Errors
    /// The schema has no `[discover]`, an answer is not the shape it names, too large, or more
    /// fields than `max_fields`.
    pub fn from_catalog(
        classes: &str,
        attributes: &BTreeMap<String, String>,
        relations: &str,
        schema: &EdgeSchema,
        settings: &Settings,
    ) -> Result<Self, Refused> {
        let d = schema
            .discover
            .as_ref()
            .ok_or_else(|| Refused::new(format!("{}: no [discover]", schema.id)))?;
        let items = |text: &str, what: &str| -> Result<Vec<serde_json::Value>, Refused> {
            if text.len() > settings.max_bytes {
                return Err(Refused::new(
                    "target description: an answer larger than max_bytes",
                ));
            }
            let value: serde_json::Value = serde_json::from_str(text)
                .map_err(|e| Refused::new(format!("{}: {what}: {e}", schema.id)))?;
            value
                .get(&d.list)
                .and_then(serde_json::Value::as_array)
                .cloned()
                .ok_or_else(|| Refused::new(format!("{}: {what}: no `{}` list", schema.id, d.list)))
        };
        let text_of =
            |item: &serde_json::Value, key: &str, what: &str| -> Result<String, Refused> {
                item.get(key)
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned)
                    .ok_or_else(|| {
                        Refused::new(format!("{}: {what}: an item without `{key}`", schema.id))
                    })
            };
        let mut out = Self::default();
        for class in items(classes, "classes")? {
            let id = text_of(&class, &d.id_key, "classes")?;
            out.add(id.clone(), &d.class_type, schema, settings)?;
            if let Some(text) = attributes.get(&id) {
                for a in items(text, "attributes")? {
                    let name = text_of(&a, &d.name_key, "attributes")?;
                    let kind = text_of(&a, &d.type_key, "attributes")?;
                    out.add(format!("{id}.{name}"), &kind, schema, settings)?;
                }
            }
        }
        for r in items(relations, "relations")? {
            let id = text_of(&r, &d.id_key, "relations")?;
            out.add(
                format!("{}{id}", d.relation_prefix),
                &d.relation_type,
                schema,
                settings,
            )?;
        }
        Ok(out)
    }

    /// From a declared or registry JSON schema (Kafka, webhook): every property, nested
    /// properties as `parent.child`.
    ///
    /// # Errors
    /// Not a JSON schema, too large or too deep, or more fields than `max_fields`.
    pub fn from_json_schema(
        text: &str,
        schema: &EdgeSchema,
        settings: &Settings,
    ) -> Result<Self, Refused> {
        if text.len() > settings.max_bytes {
            return Err(Refused::new("target description: larger than max_bytes"));
        }
        let value: serde_json::Value =
            serde_json::from_str(text).map_err(|e| Refused::new(format!("JSON schema: {e}")))?;
        let mut out = Self::default();
        let mut stack = vec![(String::new(), &value, 0usize)];
        while let Some((prefix, node, depth)) = stack.pop() {
            if depth > settings.max_fields {
                return Err(Refused::new("JSON schema: nested too deep"));
            }
            let Some(props) = node
                .get("properties")
                .and_then(serde_json::Value::as_object)
            else {
                continue;
            };
            for (name, prop) in props {
                let full = if prefix.is_empty() {
                    name.clone()
                } else {
                    format!("{prefix}.{name}")
                };
                let kind = prop
                    .get("type")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("object");
                if kind == "object" {
                    stack.push((full, prop, depth + 1));
                } else {
                    out.add(full, kind, schema, settings)?;
                }
            }
        }
        Ok(out)
    }
}
