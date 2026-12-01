//! The plant model as keyed documents (hole 60, B7): one JSON document per thing of a layout's
//! root type, holding that thing and the rows that refer to it, built by the CLR from the plant
//! model's rows ([`super::encode_model`]) of a JSON profile. What a transport that keeps one
//! retained document per asset publishes (the MQTT context topics beside Sparkplug).
//!
//! Which types a document holds, under which names, and how every key is spelt is the output's
//! publication layout ([`DocumentLayout`], data its composition root hands the writer); the
//! document's own fields (site, log, position, the set's version and start) are the profile's
//! `context_field`s, and each row's metadata its `model_field`s. The document's address is the
//! transport's addressing, per thing ([`super::Part::Thing`]).
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::{
    Addressing, Cell, Compiled, EncodedMessage, Family, Loss, ModelRow, OutputRecord, Refused,
    addressed_message, encode_model, fields_of, write_json_cell, write_nodes,
};

/// The structural slots every layout spells: the document's own fields and a row's.
const SLOTS: [&str; 13] = [
    "point_identity",
    "site",
    "log",
    "sequence",
    "version",
    "valid_from",
    "valid_to",
    "edition",
    "closed",
    "deleted",
    "id",
    "fields",
    "entity",
];

/// How the plant model is laid out as documents: the publication layout's own data.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocumentLayout {
    /// The group whose things each have a document of their own.
    pub root_group: String,
    /// Named selections of declared types.
    pub groups: BTreeMap<String, DocumentGroup>,
    /// Structural slot or name to the spelling the document uses.
    pub keys: BTreeMap<String, String>,
}

/// One named selection of a document.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocumentGroup {
    /// The pack-defined type.
    pub entity: String,
    /// The attribute naming the document's thing; none: the thing itself.
    pub reference: Option<String>,
    /// One row (or null) instead of an array.
    #[serde(default)]
    pub single: bool,
}

impl DocumentLayout {
    /// Checks the layout before anything is written: the root group is the thing itself, one
    /// row; every slot and every group has a spelling; spellings are distinct, non-empty and
    /// single-line.
    ///
    /// # Errors
    /// The first unusable part, in words.
    pub fn validate(&self) -> Result<(), String> {
        let root = self
            .groups
            .get(&self.root_group)
            .ok_or("the layout's root group is not one of its groups")?;
        if !root.single || root.reference.is_some() {
            return Err("the layout's root group is its thing itself, one row".into());
        }
        if self.groups.values().any(|g| g.entity.is_empty()) {
            return Err("every group of the layout names a type".into());
        }
        if self
            .keys
            .values()
            .any(|s| s.is_empty() || s.chars().any(char::is_control))
            || self.keys.values().collect::<BTreeSet<_>>().len() != self.keys.len()
        {
            return Err("the layout's spellings are distinct, non-empty and single-line".into());
        }
        if let Some(slot) = SLOTS
            .iter()
            .copied()
            .chain(self.groups.keys().map(String::as_str))
            .find(|slot| !self.keys.contains_key(*slot))
        {
            return Err(format!("the layout does not spell `{slot}`"));
        }
        Ok(())
    }

    /// `value` with every object key spelt as the layout spells it.
    fn spelt(&self, value: Value) -> Value {
        match value {
            Value::Object(map) => Value::Object(
                map.into_iter()
                    .map(|(k, v)| (self.keys.get(&k).cloned().unwrap_or(k), self.spelt(v)))
                    .collect(),
            ),
            Value::Array(rows) => Value::Array(rows.into_iter().map(|v| self.spelt(v)).collect()),
            value => value,
        }
    }
}

/// `record`'s context set as one document per thing of the layout's root type it holds or
/// closes (in identity order), each addressed by `addressing` with that thing as its
/// [`super::Part::Thing`]; none for a record that holds no context set. A thing gone from the set
/// has its document once more, `deleted`, holding the rows the set closed.
///
/// # Errors
/// The profile is not a JSON profile or writes no context or model fields, the set does not
/// validate, a group the layout keeps single holds more than one row, an address part has no
/// value or the transport cannot carry it, or a document is over the bound.
pub fn encode_documents(
    record: &OutputRecord,
    profile: &Compiled,
    layout: &DocumentLayout,
    addressing: &Addressing,
) -> Result<Vec<EncodedMessage>, Refused> {
    if profile.profile.family != Family::Json {
        return Err(Refused::Family(profile.profile.family));
    }
    let Some(model) = encode_model(record, profile)? else {
        return Ok(Vec::new());
    };
    let root = layout
        .groups
        .get(&layout.root_group)
        .ok_or(Refused::Wire("a layout without its root group"))?;
    // The document's own fields: the profile's context fields.
    let (_, tree, _) = fields_of(record, profile)?;
    let mut losses: Vec<Loss> = model.losses().to_vec();
    let mut head = Vec::new();
    write_nodes(&mut head, tree, record, profile, &mut losses)?;
    let Value::Object(head) = serde_json::from_slice::<Value>(&head)
        .map_err(|_| Refused::Wire("a document head that is no JSON object"))?
    else {
        return Err(Refused::Wire("a document head that is no JSON object"));
    };
    let current = model.current();
    let ids: BTreeSet<&str> = current
        .iter()
        .chain(model.closed())
        .filter(|r| r.entity() == root.entity)
        .map(ModelRow::id)
        .collect();
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        let belongs = |row: &ModelRow, group: &DocumentGroup| {
            row.entity() == group.entity
                && group
                    .reference
                    .as_ref()
                    .map_or(row.id() == id, |field| row.text(field) == Some(id))
        };
        let present = current.iter().any(|r| belongs(r, root));
        let closed: Vec<Value> = model
            .closed()
            .iter()
            .filter(|row| layout.groups.values().any(|group| belongs(row, group)))
            .map(|row| row_value(row, profile))
            .collect::<Result<_, _>>()?;
        let mut document = head.clone();
        document.insert("closed".into(), Value::Array(closed));
        document.insert("deleted".into(), Value::Bool(!present));
        for (name, group) in &layout.groups {
            let members: Vec<&ModelRow> = current.iter().filter(|r| belongs(r, group)).collect();
            let value = if group.single {
                if members.len() > 1 {
                    return Err(Refused::Wire(
                        "a group the layout keeps single holding more than one row",
                    ));
                }
                members
                    .first()
                    .map(|row| row_value(row, profile))
                    .transpose()?
                    .unwrap_or(Value::Null)
            } else {
                Value::Array(
                    members
                        .iter()
                        .map(|row| row_value(row, profile))
                        .collect::<Result<_, _>>()?,
                )
            };
            document.insert(name.clone(), value);
        }
        let bytes = serde_json::to_vec(&layout.spelt(Value::Object(document)))
            .map_err(|_| Refused::Wire("a document that does not serialise"))?;
        let mut thing = record.clone();
        thing.thing = Some(id.to_owned());
        out.push(addressed_message(
            &thing,
            profile,
            addressing,
            bytes,
            losses.clone(),
        )?);
    }
    Ok(out)
}

/// One plant-model row as a document row: its type and identity, the profile's metadata cells
/// by their names, and its attributes under `fields`.
fn row_value(row: &ModelRow, profile: &Compiled) -> Result<Value, Refused> {
    let rules = &profile.profile.values;
    let json = |cell: &Cell| -> Result<Value, Refused> {
        let mut bytes = Vec::new();
        write_json_cell(&mut bytes, cell, rules);
        serde_json::from_slice(&bytes).map_err(|_| Refused::Wire("a cell that is no JSON"))
    };
    let mut value = Map::new();
    value.insert("entity".into(), Value::String(row.entity().to_owned()));
    value.insert("id".into(), Value::String(row.id().to_owned()));
    for cell in row.metadata() {
        value.insert(cell.name().to_owned(), json(cell.cell())?);
    }
    let fields = row
        .attributes()
        .iter()
        .map(|(name, cell)| Ok((name.clone(), json(cell)?)))
        .collect::<Result<Map<_, _>, Refused>>()?;
    value.insert("fields".into(), Value::Object(fields));
    Ok(Value::Object(value))
}
