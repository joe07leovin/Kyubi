//! Temporal context shares one neutral projection and layout across SQL and HTTP destinations.
use crate::values::{Binder, Param};
use crate::{
    Error, Row,
    layout::Layout,
    profile::{SqlPlan, render},
};
use kyubi_core::context_rows::{Projection, Snapshot};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
/// How a site-owned table represents changes. Managed tables retain their existing behavior.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum History {
    /// Each meaning is inserted; the next start implies the preceding end.
    #[default]
    AppendOnly,
    /// Close the preceding meaning by updating its end column.
    CloseByUpdate,
    /// Keep one mutable row per identity.
    CurrentState,
}
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
/// One entity projection; every destination identifier is reviewed layout data.
pub struct Table {
    /// Logical type key for every selected column, supplied by the layout.
    #[serde(default)]
    pub types: BTreeMap<String, String>,
    /// Reference attribute to the selected target type.
    #[serde(default)]
    pub references: BTreeMap<String, String>,
    /// Logical columns composing the destination's unique key.
    pub keys: Vec<String>,
    /// Named, explicit reason for duplicating attributes across selections.
    pub denormalization: Option<String>,
    /// The destination owns this table; never issue DDL for it.
    #[serde(default)]
    pub existing: bool,
    /// Explicit update modes require UPDATE permission at connect.
    #[serde(default)]
    pub history: History,
    /// Logical row family.
    pub entity: String,
    /// SQL identifier template over the configured evidence table.
    pub table: String,
    /// JSON collection and Influx measurement name.
    pub document: String,
    /// Immutable semantic role to physical column/field spelling.
    pub columns: BTreeMap<String, String>,
}
impl Table {
    pub(crate) fn type_key(&self, role: &str) -> &str {
        self.types.get(role).map(String::as_str).unwrap_or("")
    }
    fn key(&self, role: &str) -> Result<&str, Error> {
        self.columns
            .get(role)
            .map(String::as_str)
            .ok_or_else(|| Error::Detail(format!("Context layout is missing required role {role}")))
    }
    pub(crate) fn name(&self, base: &str) -> Result<String, Error> {
        let name = render(
            &self.table,
            &BTreeMap::from([("table".into(), base.into())]),
        )?;
        crate::table(&name)?;
        Ok(name)
    }
}
/// Refuse ambiguous identifiers, missing ownership and incomplete projections.
pub fn validate(layout: &Layout) -> Result<(), Error> {
    if layout.context.is_empty() {
        return Ok(());
    }
    if layout
        .column
        .iter()
        .filter(|c| c.field == crate::layout::Field::PointIdentity)
        .count()
        != 1
        || !layout
            .column
            .iter()
            .any(|c| c.field == crate::layout::Field::PointIdentity && c.point.is_none())
    {
        return Err(Error::Detail(
            "Context layout requires one unconditional point identity column".into(),
        ));
    }
    let mut tables = BTreeSet::new();
    let mut documents = BTreeSet::new();
    let mut attributes = BTreeMap::new();
    let entities: BTreeSet<_> = layout.context.iter().map(|t| t.entity.as_str()).collect();
    for table in &layout.context {
        if table.entity.is_empty()
            || !tables.insert(table.name("")?)
            || !documents.insert(&table.document)
        {
            return Err(Error::Detail("Duplicate or empty context selection".into()));
        }
        crate::table(&table.document)?;
        if layout.json_metadata.contains_key(&table.document)
            || layout
                .column
                .iter()
                .any(|c| c.name == table.document || c.json_scope == table.document)
        {
            return Err(Error::Detail(
                "Context document shadows reading metadata".into(),
            ));
        }
        let mut columns = BTreeSet::new();
        for (role, column) in &table.columns {
            crate::table(column)?;
            if !columns.insert(column) || !table.types.contains_key(role) {
                return Err(Error::Detail(format!(
                    "Table {}: duplicate column or missing type for {role}",
                    table.table
                )));
            }
            if ![
                "log",
                "id",
                "version",
                "edition",
                "valid_from",
                "valid_to",
                "signature",
            ]
            .contains(&role.as_str())
                && attributes
                    .insert((&table.entity, role), &table.table)
                    .is_some()
                && table
                    .denormalization
                    .as_ref()
                    .is_none_or(|reason| reason.trim().is_empty())
            {
                return Err(Error::Detail(format!(
                    "Type {}: attribute {role} stored twice without a named denormalization",
                    table.entity
                )));
            }
        }
        for role in [
            "log",
            "id",
            "version",
            "edition",
            "valid_from",
            "valid_to",
            "signature",
        ] {
            table.key(role)?;
        }
        if table.keys.is_empty()
            || table.keys.iter().collect::<BTreeSet<_>>().len() != table.keys.len()
        {
            return Err(Error::Detail(format!(
                "Table {}: empty or duplicate keys",
                table.table
            )));
        }
        for key in &table.keys {
            table.key(key)?;
        }
        for (field, target) in &table.references {
            table.key(field)?;
            if !entities.contains(target.as_str()) {
                return Err(Error::Detail(format!(
                    "Table {}: reference {field} has no join path to {target}",
                    table.table
                )));
            }
        }
    }
    let root = layout
        .context_root
        .as_deref()
        .ok_or_else(|| Error::Detail("Context layout requires a reading join type".into()))?;
    if !entities.contains(root) {
        return Err(Error::Detail(format!(
            "No selected table for reading join type {root}"
        )));
    }
    let mut reached = BTreeSet::from([root]);
    loop {
        let before = reached.len();
        for table in &layout.context {
            for target in table.references.values() {
                if reached.contains(table.entity.as_str()) || reached.contains(target.as_str()) {
                    reached.insert(table.entity.as_str());
                    reached.insert(target.as_str());
                }
            }
        }
        if reached.len() == before {
            break;
        }
    }
    if let Some(missing) = entities.difference(&reached).next() {
        return Err(Error::Detail(format!(
            "Type {missing}: no join path to readings"
        )));
    }
    Ok(())
}
fn signature(row: &Projection) -> Result<String, Error> {
    use sha2::{Digest, Sha256};
    Ok(crate::hex(&Sha256::digest(
        serde_json::to_vec(&row.fields).map_err(crate::failure)?,
    )))
}
fn values(log: &str, row: &Projection) -> Result<BTreeMap<String, Value>, Error> {
    let mut values: BTreeMap<_, _> = row
        .fields
        .iter()
        .map(|(k, v)| (k.clone(), json!(v)))
        .collect();
    values.extend(BTreeMap::from([
        ("log".into(), json!(log)),
        ("id".into(), json!(row.id)),
        ("version".into(), json!(row.version)),
        ("edition".into(), json!(row.edition)),
        ("valid_from".into(), json!(row.valid_from)),
        ("valid_to".into(), json!(row.valid_to)),
        ("signature".into(), json!(signature(row)?)),
    ]));
    Ok(values)
}
/// Current and closed rows in the same layout-selected document shape.
pub fn documents(
    tables: &[Table],
    log: &str,
    snapshot: &Snapshot,
) -> Result<Map<String, Value>, Error> {
    snapshot.validate().map_err(Error::Detail)?;
    let mut rows = snapshot.rows();
    rows.extend(snapshot.closed.clone());
    let mut output = Map::new();
    for table in tables {
        let mut objects = Vec::new();
        for row in rows.iter().filter(|r| r.entity == table.entity) {
            let values = values(log, row)?;
            let object: Map<_, _> = table
                .columns
                .iter()
                .map(|(role, name)| {
                    Ok((
                        name.clone(),
                        values.get(role).cloned().ok_or(Error::Protocol)?,
                    ))
                })
                .collect::<Result<_, Error>>()?;
            objects.push(Value::Object(object));
        }
        output.insert(table.document.clone(), Value::Array(objects));
    }
    Ok(output)
}
/// Render dialect-owned creation statements without making a network request.
pub fn prepare(layout: &Layout, base: &str, plan: &SqlPlan) -> Result<Vec<String>, Error> {
    let Some(template) = &plan.context_prepare else {
        return Ok(vec![]);
    };
    let mut names = BTreeSet::from([base.to_owned(), layout.table(base)?]);
    for table in &layout.context {
        if !names.insert(table.name(base)?) {
            return Err(Error::Detail(
                "Context tables must be distinct from evidence, readings and one another".into(),
            ));
        }
    }
    let mut statements = Vec::new();
    for table in &layout.context {
        if table.existing {
            continue;
        }
        let definitions = table
            .columns
            .iter()
            .map(|(role, name)| {
                let key = table.type_key(role);
                Ok(format!(
                    "{name} {}",
                    plan.types.get(key).ok_or(Error::Protocol)?
                ))
            })
            .collect::<Result<Vec<_>, Error>>()?
            .join(",");
        statements.push(render(
            template,
            &BTreeMap::from([
                ("context_table".into(), table.name(base)?),
                ("context_definitions".into(), definitions),
                (
                    "context_keys".into(),
                    table
                        .keys
                        .iter()
                        .map(|key| table.key(key))
                        .collect::<Result<Vec<_>, Error>>()?
                        .join(","),
                ),
            ]),
        )?);
    }
    Ok(statements)
}
/// Close changed/removed members and open new meanings inside the evidence transaction.
/// Physical identifiers come exclusively from the selected layout; every value goes
/// through the profile's value plan (bound, or the dialect's escaping function).
pub fn statements(
    layout: &Layout,
    base: &str,
    plan: &SqlPlan,
    row: &Row,
) -> Result<Vec<(String, Vec<Param>)>, Error> {
    let Some(snapshot) = &row.context else {
        return Ok(vec![]);
    };
    if plan.context_prepare.is_none() {
        return Err(Error::Detail(
            "SQL profile has no temporal context support".into(),
        ));
    }
    snapshot.validate().map_err(Error::Detail)?;
    let rows = snapshot.rows();
    let mut statements = Vec::new();
    for table in &layout.context {
        let name = table.name(base)?;
        let log = table.key("log")?;
        let id = table.key("id")?;
        let version = table.key("version")?;
        let to = table.key("valid_to")?;
        let members: Vec<_> = rows.iter().filter(|r| r.entity == table.entity).collect();
        for closed in snapshot.closed.iter().filter(|r| {
            r.entity == table.entity && (!table.existing || table.history != History::AppendOnly)
        }) {
            let end = closed.valid_to.ok_or(Error::Protocol)?;
            let mut b = Binder::new(plan);
            let text = |v: &str| Param::Text(v.into());
            let sql = format!(
                "UPDATE {name} SET {to}={} WHERE {log}={} AND {id}={} AND {version}={} AND ({to} IS NULL OR {to}={})",
                b.value(Param::Integer(end))?,
                b.value(text(&row.log))?,
                b.value(text(&closed.id))?,
                b.value(text(&closed.version))?,
                b.value(Param::Integer(end))?,
            );
            statements.push((sql, b.params));
        }
        for member in members {
            let values = values(&row.log, member)?;
            if table.existing && table.history == History::CurrentState {
                let mut b = Binder::new(plan);
                let assignments = table
                    .columns
                    .iter()
                    .filter(|(role, _)| !matches!(role.as_str(), "log" | "id"))
                    .map(|(role, column)| {
                        Ok(format!(
                            "{column}={}",
                            b.value(Param::from_value(
                                values.get(role).cloned().ok_or(Error::Protocol)?,
                                false
                            )?)?
                        ))
                    })
                    .collect::<Result<Vec<_>, Error>>()?
                    .join(",");
                let sql = format!(
                    "UPDATE {name} SET {assignments} WHERE {log}={} AND {id}={} AND {}<=",
                    b.value(Param::Text(row.log.clone()))?,
                    b.value(Param::Text(member.id.clone()))?,
                    table.key("valid_from")?
                );
                let sql = format!("{sql}{}", b.value(Param::Integer(member.valid_from))?);
                statements.push((sql, b.params));
            }
            let names = table
                .columns
                .values()
                .cloned()
                .collect::<Vec<_>>()
                .join(",");
            let mut b = Binder::new(plan);
            let literals = table
                .columns
                .keys()
                .map(|k| {
                    let value = values.get(k).cloned().ok_or(Error::Protocol)?;
                    if value.is_boolean() {
                        return Err(Error::Protocol);
                    }
                    b.value(Param::from_value(value, false)?)
                })
                .collect::<Result<Vec<_>, Error>>()?
                .join(",");
            let text = |v: &str| Param::Text(v.into());
            let mut predicate = format!(
                "{log}={} AND {id}={}",
                b.value(text(&row.log))?,
                b.value(text(&member.id))?
            );
            if !table.existing || table.history != History::CurrentState {
                predicate.push_str(&format!(
                    " AND {version}={}",
                    b.value(text(&member.version))?
                ));
            }
            let sql = format!(
                "INSERT INTO {name} ({names}) SELECT {literals} WHERE NOT EXISTS (SELECT 1 FROM {name} WHERE {predicate})"
            );
            statements.push((sql, b.params));
        }
    }
    Ok(statements)
}

/// Version/id tags make a replay replace the same Influx point. A close adds only
/// the end-time field; replaying the earlier open cannot erase that field.
pub fn influx(tables: &[Table], log: &str, snapshot: &Snapshot) -> Result<String, Error> {
    let documents = documents(tables, log, snapshot)?;
    let mut lines = String::new();
    fn escape(s: &str) -> String {
        s.replace('\\', "\\\\")
            .replace(',', "\\,")
            .replace(' ', "\\ ")
            .replace('=', "\\=")
    }
    for table in tables {
        for object in documents[&table.document]
            .as_array()
            .ok_or(Error::Protocol)?
        {
            let object = object.as_object().ok_or(Error::Protocol)?;
            let mut tags = Vec::new();
            let mut fields = Vec::new();
            for (role, name) in &table.columns {
                let value = &object[name];
                if value.is_null() {
                    continue;
                }
                let name = escape(name);
                if matches!(role.as_str(), "log" | "id" | "version") {
                    let text = value.as_str().ok_or(Error::Protocol)?;
                    if text.contains(['\r', '\n']) {
                        return Err(Error::Protocol);
                    }
                    tags.push(format!("{name}={}", escape(text)));
                } else {
                    let text = match value {
                        Value::String(s) => serde_json::to_string(s).map_err(crate::failure)?,
                        Value::Number(n) => format!("{n}i"),
                        _ => return Err(Error::Protocol),
                    };
                    fields.push(format!("{name}={text}"));
                }
            }
            let time = object[table.key("valid_from")?]
                .as_i64()
                .ok_or(Error::Protocol)?;
            lines.push_str(&format!(
                "{},{} {} {time}\n",
                table.document,
                tags.join(","),
                fields.join(",")
            ));
        }
    }
    Ok(lines)
}
