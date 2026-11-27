//! Temporal context shares one neutral projection and layout across SQL and HTTP destinations.
use crate::values::{Binder, Param};
use crate::{
    Error, Row,
    layout::Layout,
    profile::{SqlPlan, render},
};
use kyubi_context_contract::context_rows::{Projection, Snapshot};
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
    /// Selected destination columns populated by reviewed natural-key lookups.
    #[serde(default)]
    pub lookups: BTreeMap<String, crate::site_mapping::Lookup>,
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
            if role.contains('.')
                && table
                    .denormalization
                    .as_ref()
                    .is_none_or(|reason| reason.trim().is_empty())
            {
                return Err(Error::Detail(format!(
                    "Table {}: merged attribute {role} requires a named denormalization",
                    table.table
                )));
            }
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
        let required: &[&str] = if table.existing {
            &["id", "valid_from"]
        } else {
            &[
                "log",
                "id",
                "version",
                "edition",
                "valid_from",
                "valid_to",
                "signature",
            ]
        };
        for role in required {
            table.key(role)?;
        }
        if table.existing && table.history != History::AppendOnly {
            table.key("valid_to")?;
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
        for (role, lookup) in &table.lookups {
            table.key(role)?;
            lookup.validate()?;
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
    Ok(kyubi_fs::hex::encode(&Sha256::digest(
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
fn selected_values(
    table: &Table,
    log: &str,
    row: &Projection,
    snapshot: &Snapshot,
) -> Result<BTreeMap<String, Value>, Error> {
    let mut result = values(log, row)?;
    for role in table.columns.keys().filter(|role| role.contains('.')) {
        let (reference, attribute) = role.split_once('.').ok_or(Error::Protocol)?;
        let target = snapshot
            .schema
            .get(&row.entity)
            .and_then(|d| d.references.get(reference))
            .and_then(|target| snapshot.schema.get(target));
        if !target.is_some_and(|definition| definition.attributes.contains_key(attribute)) {
            return Err(Error::Detail(format!(
                "Table {}: unknown merged selector {role}",
                table.table
            )));
        }
        result.insert(
            role.clone(),
            json!(crate::site_mapping::attribute(role, row, snapshot)),
        );
    }
    Ok(result)
}
/// Current and closed rows in the same layout-selected document shape.
pub fn documents(
    tables: &[Table],
    log: &str,
    snapshot: &Snapshot,
) -> Result<Map<String, Value>, Error> {
    snapshot
        .validate()
        .map_err(|error| Error::Detail(error.to_string()))?;
    let mut rows = snapshot.rows();
    rows.extend(snapshot.closed.clone());
    let mut output = Map::new();
    for table in tables {
        let mut objects = Vec::new();
        for row in rows.iter().filter(|r| r.entity == table.entity) {
            let values = selected_values(table, log, row, snapshot)?;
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
    plan.identifiers(layout, base)?;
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
    let links = foreign_keys(layout, base, plan)?;
    let mut statements = Vec::new();
    // Identity tables first: the history tables' constraints point at them.
    for identity in links.identities.values() {
        if !names.insert(identity.table.clone()) {
            return Err(Error::Detail(format!(
                "Context identity table {} collides with another table",
                identity.table
            )));
        }
        statements.push(render(
            template,
            &BTreeMap::from([
                ("context_table".into(), identity.table.clone()),
                (
                    "context_definitions".into(),
                    format!(
                        "{} {},{} {}",
                        identity.log, identity.log_type, identity.id, identity.id_type
                    ),
                ),
                (
                    "context_keys".into(),
                    format!("{},{}", identity.log, identity.id),
                ),
            ]),
        )?);
    }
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
    statements.extend(crate::current::prepare(layout, base, plan)?);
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
    snapshot
        .validate()
        .map_err(|error| Error::Detail(error.to_string()))?;
    let mut statements = identity_rows(layout, base, plan, &row.log, snapshot)?;
    for table in &layout.context {
        let name = table.name(base)?;
        if table.existing
            && table.history != History::CloseByUpdate
            && snapshot
                .closed
                .iter()
                .any(|r| r.entity == table.entity && r.valid_to == Some(r.valid_from))
            && !table.columns.contains_key("sequence")
        {
            return Err(Error::Detail(format!(
                "Table {name}: equal-time changes require a sequence column in this history mode"
            )));
        }
        let expression =
            |role: &str, member: &Projection, b: &mut Binder<'_>| -> Result<String, Error> {
                if role == "sequence" {
                    return b.value(Param::Unsigned(
                        row.position.parse().map_err(crate::failure)?,
                    ));
                }
                if let Some(lookup) = table.lookups.get(role) {
                    return lookup.expression(lookup.input(member, snapshot)?, b);
                }
                let value = selected_values(table, &row.log, member, snapshot)?
                    .get(role)
                    .cloned()
                    .unwrap_or(Value::Null);
                b.value(Param::from_value(value, false)?)
            };
        let predicate =
            |keys: &[String], member: &Projection, b: &mut Binder<'_>| -> Result<String, Error> {
                keys.iter()
                    .map(|role| {
                        Ok(format!(
                            "{}={}",
                            table.key(role)?,
                            expression(role, member, b)?
                        ))
                    })
                    .collect::<Result<Vec<_>, Error>>()
                    .map(|parts| parts.join(" AND "))
            };
        let identity: Vec<_> = ["log", "id"]
            .into_iter()
            .filter(|k| table.columns.contains_key(*k))
            .map(str::to_owned)
            .collect();
        let members = members(table, snapshot)?;
        for closed in snapshot.closed.iter().filter(|r| r.entity == table.entity) {
            let end = closed.valid_to.ok_or(Error::Protocol)?;
            if table.existing && table.history == History::AppendOnly {
                continue;
            } else {
                let to = table.key("valid_to")?;
                let mut b = Binder::new(plan);
                let end_value = b.value(Param::Integer(end))?;
                let keys = if table.history == History::CurrentState && table.existing {
                    identity.clone()
                } else {
                    table.keys.clone()
                };
                let mut filter = predicate(&keys, closed, &mut b)?;
                if table.existing && table.history == History::CurrentState {
                    if let Some(version) = table.columns.get("version") {
                        filter.push_str(&format!(
                            " AND {version}={}",
                            b.value(Param::Text(closed.version.clone()))?
                        ));
                    }
                    if let Some(sequence) = table.columns.get("sequence") {
                        filter.push_str(&format!(
                            " AND {sequence}<{}",
                            b.value(Param::Unsigned(
                                row.position.parse().map_err(crate::failure)?
                            ))?
                        ));
                    }
                }
                let from = table.key("valid_from")?;
                let start = b.value(Param::Integer(closed.valid_from))?;
                let repeated = b.value(Param::Integer(end))?;
                statements.push((format!("UPDATE {name} SET {to}={end_value} WHERE {filter} AND {from}={start} AND ({to} IS NULL OR {to}={repeated})"),b.params));
            }
        }
        for member in &members {
            if table.existing && table.history == History::CurrentState {
                let mut b = Binder::new(plan);
                let assignments = table
                    .columns
                    .iter()
                    .filter(|(role, _)| !identity.contains(role))
                    .map(|(role, column)| {
                        Ok(format!("{column}={}", expression(role, member, &mut b)?))
                    })
                    .collect::<Result<Vec<_>, Error>>()?
                    .join(",");
                let filter = predicate(&identity, member, &mut b)?;
                let from = table.key("valid_from")?;
                let time = b.value(Param::Integer(member.valid_from))?;
                let guard = if let Some(sequence) = table.columns.get("sequence") {
                    let next = b.value(Param::Unsigned(
                        row.position.parse().map_err(crate::failure)?,
                    ))?;
                    format!("({from}<{time} OR ({from}={time} AND {sequence}<={next}))")
                } else {
                    format!("{from}<={time}")
                };
                statements.push((
                    format!("UPDATE {name} SET {assignments} WHERE {filter} AND {guard}"),
                    b.params,
                ));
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
                .map(|role| expression(role, member, &mut b))
                .collect::<Result<Vec<_>, Error>>()?
                .join(",");
            let keys = if table.existing && table.history == History::CurrentState {
                &identity
            } else {
                &table.keys
            };
            let filter = predicate(keys, member, &mut b)?;
            statements.push((format!("INSERT INTO {name} ({names}) SELECT {literals} WHERE NOT EXISTS (SELECT 1 FROM {name} WHERE {filter})"),b.params));
        }
    }
    statements.extend(crate::current::statements(layout, base, plan, row)?);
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

fn members(table: &Table, snapshot: &Snapshot) -> Result<Vec<Projection>, Error> {
    let mut members: Vec<_> = snapshot
        .rows()
        .into_iter()
        .filter(|row| row.entity == table.entity)
        .collect();
    if table.existing && table.history == History::AppendOnly {
        for closed in snapshot
            .closed
            .iter()
            .filter(|row| row.entity == table.entity)
        {
            if !members.iter().any(|member| member.id == closed.id) {
                table.key("valid_to").map_err(|_| {
                    Error::Detail(format!(
                        "Table {}: append-only removal requires a valid_to tombstone column",
                        table.table
                    ))
                })?;
                let mut tombstone = closed.clone();
                tombstone.valid_from = closed.valid_to.ok_or(Error::Protocol)?;
                tombstone.version = snapshot.version.clone();
                members.push(tombstone);
            }
        }
    }
    Ok(members)
}

/// Read back destination-owned meanings before their evidence can be confirmed.
/// Existing newer current-state rows are valid when replaying older sealed evidence.
pub fn confirmations(
    layout: &Layout,
    base: &str,
    plan: &SqlPlan,
    row: &Row,
) -> Result<Vec<(String, Vec<Param>)>, Error> {
    let Some(snapshot) = &row.context else {
        return Ok(vec![]);
    };
    let mut queries = Vec::new();
    for table in layout.context.iter().filter(|t| t.existing) {
        let mut selected = members(table, snapshot)?;
        if table.history != History::AppendOnly {
            selected.extend(
                snapshot
                    .closed
                    .iter()
                    .filter(|r| r.entity == table.entity)
                    .cloned(),
            );
        }
        for member in &selected {
            let values = selected_values(table, &row.log, member, snapshot)?;
            let mut binder = Binder::new(plan);
            let mut filters = Vec::new();
            let mut identity = Vec::new();
            for (role, column) in &table.columns {
                if role == "sequence" || (role == "valid_to" && member.valid_to.is_none()) {
                    continue;
                }
                let value = values.get(role).cloned().unwrap_or(Value::Null);
                let filter = if let Some(lookup) = table.lookups.get(role) {
                    format!(
                        "{column}={}",
                        lookup.expression(lookup.input(member, snapshot)?, &mut binder)?
                    )
                } else if value.is_null() {
                    format!("{column} IS NULL")
                } else {
                    format!(
                        "{column}={}",
                        binder.value(Param::from_value(value, false)?)?
                    )
                };
                if ["log", "id"].contains(&role.as_str()) {
                    identity.push(filter.clone());
                }
                filters.push(filter);
            }
            let mut filter = filters.join(" AND ");
            if table.history == History::CurrentState {
                let time = binder.value(Param::Integer(member.valid_from))?;
                let from = table.key("valid_from")?;
                let newer = if let Some(sequence) = table.columns.get("sequence") {
                    let position = binder.value(Param::Unsigned(
                        row.position.parse().map_err(crate::failure)?,
                    ))?;
                    format!("({from}>{time} OR ({from}={time} AND {sequence}>{position}))")
                } else {
                    format!("{from}>{time}")
                };
                filter = format!("({filter}) OR ({} AND {newer})", identity.join(" AND "));
            }
            queries.push((
                format!("SELECT COUNT(*) FROM {} WHERE {filter}", table.name(base)?),
                binder.params,
            ));
        }
    }
    Ok(queries)
}

/// One entity's history identity table: every id the entity has had, one row each, so a
/// versioned row and a reference can both point at it with a real FOREIGN KEY (a history table
/// keeps every version, so an id is not unique there).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    /// Physical table name (the contract's `<entity>.ids`).
    pub table: String,
    /// Log column.
    pub log: String,
    /// Its SQL type.
    pub log_type: String,
    /// Id column.
    pub id: String,
    /// Its SQL type.
    pub id_type: String,
}
/// One FOREIGN KEY of a history table: its columns (log, then `column`) to an identity table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// The history table.
    pub table: String,
    /// The constraint's name.
    pub name: String,
    /// Its log column.
    pub log: String,
    /// The column holding the id (its own `id`, or a reference).
    pub column: String,
    /// The entity it points at.
    pub entity: String,
    /// It is the table's own id (its identity table is filled from the rows already there).
    pub own: bool,
}
/// The history foreign keys a layout gets: identity tables by entity, the constraints, and each
/// link left out with its reason.
#[derive(Debug, Default)]
pub struct Links {
    /// Identity tables by entity.
    pub identities: BTreeMap<String, Identity>,
    /// The constraints.
    pub links: Vec<Link>,
    /// Links left out, each with its reason.
    pub left_out: Vec<String>,
}
/// The base SQL type, without length or nullability: VARCHAR(256) and VARCHAR(128) NOT NULL
/// may be linked (Postgres, MySQL); VARCHAR and NVARCHAR may not (SQL Server).
fn plain_type(sql: &str) -> String {
    sql.trim()
        .to_ascii_uppercase()
        .split(['(', ' '])
        .next()
        .unwrap_or_default()
        .to_owned()
}
/// A constraint name: readable when the profile's identifier length allows, else a digest.
fn constraint(table: &str, column: &str, plan: &SqlPlan) -> String {
    use sha2::{Digest, Sha256};
    let name = format!("{table}_{column}_fk");
    if plan.identifier_bytes.is_none_or(|n| name.len() <= n.get()) {
        return name;
    }
    let digest = kyubi_fs::hex::encode(&Sha256::digest(name.as_bytes()));
    format!("fk_{}", &digest[..24])
}
/// The identity tables and FOREIGN KEY constraints of a layout's created history tables: one
/// per entity the signed contract names an identity table for (`layout.identities`). Each
/// history table points at its own identity table; each reference at its target's, unless the
/// column's base type differs from the target id's (left out with the reason). None when the
/// profile cannot add them.
///
/// # Errors
/// A name is not an identifier, or the profile has no type for a column.
pub fn foreign_keys(layout: &Layout, base: &str, plan: &SqlPlan) -> Result<Links, Error> {
    let mut links = Links::default();
    if layout.identities.is_empty() {
        return Ok(links);
    }
    if plan.context_history_reference.is_empty() {
        links
            .left_out
            .push("this database profile adds no foreign keys to history tables".into());
        return Ok(links);
    }
    let sql = |table: &Table, role: &str| -> Result<String, Error> {
        plan.types
            .get(table.type_key(role))
            .cloned()
            .ok_or(Error::Protocol)
    };
    let created: Vec<&Table> = layout.context.iter().filter(|t| !t.existing).collect();
    for (entity, name) in &layout.identities {
        let Some(table) = created.iter().find(|t| &t.entity == entity) else {
            continue;
        };
        let (Some(log), Some(id)) = (table.columns.get("log"), table.columns.get("id")) else {
            links
                .left_out
                .push(format!("{entity}: its table has no log and id columns"));
            continue;
        };
        crate::table(name)?;
        links.identities.insert(
            entity.clone(),
            Identity {
                table: name.clone(),
                log: log.clone(),
                log_type: sql(table, "log")?,
                id: id.clone(),
                id_type: sql(table, "id")?,
            },
        );
    }
    for table in &created {
        let name = table.name(base)?;
        let log = table.key("log")?.to_owned();
        if links.identities.contains_key(&table.entity) {
            let column = table.key("id")?.to_owned();
            links.links.push(Link {
                name: constraint(&name, &column, plan),
                table: name.clone(),
                log: log.clone(),
                column,
                entity: table.entity.clone(),
                own: true,
            });
        }
        for (role, target) in &table.references {
            let Some(identity) = links.identities.get(target) else {
                continue;
            };
            if plain_type(&sql(table, role)?) != plain_type(&identity.id_type) {
                links.left_out.push(format!(
                    "{}.{role}: its type differs from {target}'s id type",
                    table.entity
                ));
                continue;
            }
            let column = table.key(role)?.to_owned();
            links.links.push(Link {
                name: constraint(&name, &column, plan),
                table: name.clone(),
                log: log.clone(),
                column,
                entity: target.clone(),
                own: false,
            });
        }
    }
    Ok(links)
}
/// How one constraint is added to a table that may already hold rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkPlan {
    /// The constraint's name.
    pub name: String,
    /// The history table.
    pub table: String,
    /// The column it checks.
    pub column: String,
    /// The identity table it points at.
    pub target: String,
    /// Whether it is there already (a count), when the profile can ask.
    pub exists: Option<String>,
    /// The table's own ids already there, into its identity table first.
    pub backfill: Option<String>,
    /// The statements adding it without checking the rows already there.
    pub add: Vec<String>,
    /// How many rows already there break it (a count; reported, never deleted).
    pub violations: String,
    /// The statements marking it checked, run only when none does.
    pub validate: Vec<String>,
}
/// The statements adding each of `links`' constraints (dialect shape from the profile; the
/// fill and the count are plain SQL over reviewed identifiers).
///
/// # Errors
/// A template does not render.
pub fn link_plans(links: &Links, plan: &SqlPlan) -> Result<Vec<LinkPlan>, Error> {
    let mut out = Vec::new();
    for link in &links.links {
        let identity = &links.identities[&link.entity];
        let bindings = BTreeMap::from([
            ("table".into(), link.table.clone()),
            ("name".into(), link.name.clone()),
            ("columns".into(), format!("{},{}", link.log, link.column)),
            ("target".into(), identity.table.clone()),
            (
                "target_columns".into(),
                format!("{},{}", identity.log, identity.id),
            ),
        ]);
        let all = |templates: &[String]| -> Result<Vec<String>, Error> {
            templates.iter().map(|t| render(t, &bindings)).collect()
        };
        let (t, l, c, i, il, ii) = (
            &link.table,
            &link.log,
            &link.column,
            &identity.table,
            &identity.log,
            &identity.id,
        );
        out.push(LinkPlan {
            name: link.name.clone(),
            table: t.clone(),
            column: c.clone(),
            target: i.clone(),
            exists: plan
                .context_history_reference_exists
                .as_ref()
                .map(|q| render(q, &bindings))
                .transpose()?,
            backfill: link.own.then(|| format!(
                "INSERT INTO {i} ({il},{ii}) SELECT DISTINCT h.{l},h.{c} FROM {t} h WHERE NOT EXISTS (SELECT 1 FROM {i} x WHERE x.{il}=h.{l} AND x.{ii}=h.{c})"
            )),
            add: all(&plan.context_history_reference)?,
            violations: format!(
                "SELECT COUNT(*) FROM {t} h WHERE h.{c} IS NOT NULL AND NOT EXISTS (SELECT 1 FROM {i} x WHERE x.{il}=h.{l} AND x.{ii}=h.{c})"
            ),
            validate: all(&plan.context_history_validate)?,
        });
    }
    Ok(out)
}
/// Every id a created history table's rows carry or their references name, into its entity's
/// identity table (once: INSERT ... WHERE NOT EXISTS), before the rows that point at it.
fn identity_rows(
    layout: &Layout,
    base: &str,
    plan: &SqlPlan,
    log: &str,
    snapshot: &Snapshot,
) -> Result<Vec<(String, Vec<Param>)>, Error> {
    let links = foreign_keys(layout, base, plan)?;
    if links.identities.is_empty() || links.links.is_empty() {
        return Ok(vec![]);
    }
    let mut ids: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    for table in layout.context.iter().filter(|t| !t.existing) {
        let rows = members(table, snapshot)?.into_iter().chain(
            snapshot
                .closed
                .iter()
                .filter(|r| r.entity == table.entity)
                .cloned(),
        );
        for row in rows {
            if links.identities.contains_key(&table.entity) {
                ids.entry(table.entity.as_str())
                    .or_default()
                    .insert(row.id.clone());
            }
            let values = selected_values(table, log, &row, snapshot)?;
            for (role, target) in &table.references {
                if !links.identities.contains_key(target) {
                    continue;
                }
                if let Some(Value::String(id)) = values.get(role)
                    && !id.is_empty()
                {
                    ids.entry(target.as_str()).or_default().insert(id.clone());
                }
            }
        }
    }
    let mut statements = Vec::new();
    for (entity, entity_ids) in ids {
        let identity = &links.identities[entity];
        let (t, lc, ic) = (&identity.table, &identity.log, &identity.id);
        for id in entity_ids {
            let mut b = Binder::new(plan);
            let (l1, i1) = (
                b.value(Param::Text(log.to_owned()))?,
                b.value(Param::Text(id.clone()))?,
            );
            let (l2, i2) = (
                b.value(Param::Text(log.to_owned()))?,
                b.value(Param::Text(id))?,
            );
            statements.push((
                format!("INSERT INTO {t} ({lc},{ic}) SELECT {l1},{i1} WHERE NOT EXISTS (SELECT 1 FROM {t} WHERE {lc}={l2} AND {ic}={i2})"),
                b.params,
            ));
        }
    }
    Ok(statements)
}
