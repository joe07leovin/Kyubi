//! Current tables with real foreign keys (owner 2026-11-23): the derived context tables keep
//! history (one row per version), so an id is not unique there and a database cannot enforce a
//! reference to it. Beside them, a layout may ask for one current table per entity: one row per
//! identity (`log`, `id`), the references as real FOREIGN KEY constraints to the referenced
//! entity's current table, written in reference order inside the evidence transaction
//! (referenced rows first; removals last, referencing rows first), so no constraint is ever
//! violated, deferred or not. Per-kind views ("pumps", "tanks") over the current table of the
//! kind's entity are created before the transaction, when a snapshot names a new kind.
//!
//! Every identifier comes from layout data (`[derive.current]`) and every statement shape from
//! the dialect profile (`context_current_prepare`, `context_reference`, `context_kind_view`); a
//! profile without them writes no current tables. A reference of an entity to itself stays
//! logical (no constraint): its order inside one table cannot be guaranteed.
use crate::values::{Binder, Param};
use crate::{
    Error, Row,
    layout::Layout,
    profile::{SqlPlan, render},
};
use kyubi_context_contract::context_rows::{Definition, Projection, Snapshot};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

/// The metadata roles a current table keeps, in this order; `log` and `id` are its key.
const METADATA: [&str; 4] = ["log", "id", "version", "valid_from"];

/// What a layout asks for (under `[derive.current]`).
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    /// Table name template over `{table}` (the configured base) and `{entity}`.
    pub table: String,
    /// Per-kind views, when wanted.
    pub kinds: Option<KindViews>,
}

/// Per-kind views: the entity and attribute that name a kind, and the view name template over
/// `{table}` and `{kind}` (the kind made an identifier: lower case, other characters `_`).
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KindViews {
    /// The entity whose rows have kinds (the schema pack's asset).
    pub entity: String,
    /// Its attribute holding the kind.
    pub attribute: String,
    /// View name template.
    pub view: String,
}

/// One current table, derived from one entity of the captured schema.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CurrentTable {
    /// The entity.
    pub entity: String,
    /// Name template over `{table}`.
    pub table: String,
    /// Role to physical column: the metadata roles, then each attribute under its own name.
    pub columns: BTreeMap<String, String>,
    /// Role to logical type key.
    pub types: BTreeMap<String, String>,
    /// Reference attribute to the referenced entity (self references left out).
    pub references: BTreeMap<String, String>,
}

impl CurrentTable {
    fn name(&self, base: &str) -> Result<String, Error> {
        let name = render(
            &self.table,
            &BTreeMap::from([("table".into(), base.into())]),
        )?;
        crate::table(&name)?;
        Ok(name)
    }
    fn column(&self, role: &str) -> Result<&str, Error> {
        self.columns.get(role).map(String::as_str).ok_or_else(|| {
            Error::Detail(format!("Current table {}: no {role} column", self.entity))
        })
    }
}

/// The current tables of `schema`, referenced entities before the ones that refer to them.
///
/// # Errors
/// A name or column is not an identifier, an attribute collides with a metadata role, or the
/// references between entities form a cycle (no insert order exists).
pub fn project(
    policy: &Policy,
    metadata: &BTreeMap<String, String>,
    types: &BTreeMap<String, String>,
    schema: &BTreeMap<String, Definition>,
    exclude: &[String],
) -> Result<Vec<CurrentTable>, Error> {
    let mut tables = BTreeMap::new();
    for (entity, definition) in schema.iter().filter(|(e, _)| !exclude.contains(e)) {
        let mut columns = BTreeMap::new();
        let mut kinds = BTreeMap::new();
        for role in METADATA {
            let name = metadata.get(role).ok_or_else(|| {
                Error::Detail(format!("Current tables need the {role} metadata column"))
            })?;
            columns.insert(role.to_owned(), name.clone());
            kinds.insert(
                role.to_owned(),
                types.get(role).cloned().ok_or(Error::Protocol)?,
            );
        }
        let references: BTreeMap<String, String> = definition
            .references
            .iter()
            .filter(|(_, target)| *target != entity && schema.contains_key(*target))
            .map(|(a, t)| (a.clone(), t.clone()))
            .collect();
        for (attribute, data_type) in &definition.attributes {
            if METADATA.contains(&attribute.as_str()) {
                return Err(Error::Detail(format!(
                    "Type {entity}: attribute {attribute} collides with a metadata column"
                )));
            }
            crate::table(attribute)?;
            columns.insert(attribute.clone(), attribute.clone());
            // A reference holds the referenced row's id: the same type, or the constraint is
            // refused by databases that compare declared lengths.
            let kind = if definition.references.contains_key(attribute) {
                kinds["id"].clone()
            } else {
                data_type.clone()
            };
            kinds.insert(attribute.clone(), kind);
        }
        let table = render(
            &policy.table,
            &BTreeMap::from([
                ("table".into(), "{table}".into()),
                ("entity".into(), entity.clone()),
            ]),
        )?;
        tables.insert(
            entity.clone(),
            CurrentTable {
                entity: entity.clone(),
                table,
                columns,
                types: kinds,
                references,
            },
        );
    }
    // Referenced first: repeatedly take the tables whose references are all placed.
    let mut ordered: Vec<CurrentTable> = Vec::new();
    let mut placed = BTreeSet::new();
    while placed.len() < tables.len() {
        let ready: Vec<String> = tables
            .values()
            .filter(|t| !placed.contains(&t.entity))
            .filter(|t| t.references.values().all(|target| placed.contains(target)))
            .map(|t| t.entity.clone())
            .collect();
        if ready.is_empty() {
            return Err(Error::Detail(
                "Current tables: the references between entities form a cycle".into(),
            ));
        }
        for entity in ready {
            placed.insert(entity.clone());
            ordered.push(tables[&entity].clone());
        }
    }
    Ok(ordered)
}

/// Creation statements, referenced tables first; none when the profile has no current tables.
///
/// # Errors
/// A name is not an identifier, or the profile has no type for a column.
pub fn prepare(layout: &Layout, base: &str, plan: &SqlPlan) -> Result<Vec<String>, Error> {
    let (Some(template), Some(reference)) =
        (&plan.context_current_prepare, &plan.context_reference)
    else {
        return Ok(Vec::new());
    };
    let by_entity: BTreeMap<&str, &CurrentTable> = layout
        .current
        .iter()
        .map(|t| (t.entity.as_str(), t))
        .collect();
    layout
        .current
        .iter()
        .map(|table| {
            let definitions = table
                .columns
                .iter()
                .map(|(role, name)| {
                    let kind = table.types.get(role).ok_or(Error::Protocol)?;
                    Ok(format!(
                        "{name} {}",
                        plan.types.get(kind).ok_or(Error::Protocol)?
                    ))
                })
                .collect::<Result<Vec<_>, Error>>()?
                .join(",");
            let log = table.column("log")?;
            let mut constraints = String::new();
            for (attribute, target) in &table.references {
                let target = by_entity.get(target.as_str()).ok_or(Error::Protocol)?;
                constraints.push_str(&render(
                    reference,
                    &BTreeMap::from([
                        (
                            "columns".into(),
                            format!("{log},{}", table.column(attribute)?),
                        ),
                        ("target".into(), target.name(base)?),
                        (
                            "target_columns".into(),
                            format!("{},{}", target.column("log")?, target.column("id")?),
                        ),
                    ]),
                )?);
            }
            render(
                template,
                &BTreeMap::from([
                    ("current_table".into(), table.name(base)?),
                    ("current_definitions".into(), definitions),
                    (
                        "current_keys".into(),
                        format!("{},{}", log, table.column("id")?),
                    ),
                    ("current_references".into(), constraints),
                ]),
            )
        })
        .collect()
}

/// A kind as part of an identifier: lower case, anything else `_`.
fn slug(kind: &str) -> String {
    kind.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect()
}

/// A kind written into a view's text: only plain words (letters, digits, space, `-`, `_`, `.`),
/// so the literal can never end early. Other kinds get no view.
fn plain_kind(kind: &str) -> bool {
    !kind.is_empty()
        && kind
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.'))
}

/// One view per kind the snapshot's current rows name, over the kind's entity's current table.
/// Run before the transaction (some databases end a transaction at any DDL).
///
/// # Errors
/// A name is not an identifier.
pub fn views(
    layout: &Layout,
    base: &str,
    plan: &SqlPlan,
    snapshot: &Snapshot,
) -> Result<Vec<String>, Error> {
    let (Some(template), Some(policy)) = (
        &plan.context_kind_view,
        layout
            .derive
            .as_ref()
            .and_then(|d| d.current.as_ref())
            .and_then(|c| c.kinds.as_ref()),
    ) else {
        return Ok(Vec::new());
    };
    let Some(table) = layout.current.iter().find(|t| t.entity == policy.entity) else {
        return Ok(Vec::new());
    };
    let column = table.column(&policy.attribute)?;
    let kinds: BTreeSet<String> = snapshot
        .rows()
        .into_iter()
        .filter(|r| r.entity == policy.entity && r.valid_to.is_none())
        .filter_map(|r| r.fields.get(&policy.attribute).cloned().flatten())
        .filter(|k| plain_kind(k))
        .collect();
    kinds
        .iter()
        .map(|kind| {
            let view = render(
                &policy.view,
                &BTreeMap::from([("table".into(), base.into()), ("kind".into(), slug(kind))]),
            )?;
            crate::table(&view)?;
            render(
                template,
                &BTreeMap::from([
                    ("view".into(), view),
                    ("current_table".into(), table.name(base)?),
                    ("column".into(), column.to_owned()),
                    ("kind".into(), format!("'{kind}'")),
                ]),
            )
        })
        .collect()
}

/// One value of a current row.
fn value(table: &CurrentTable, role: &str, log: &str, member: &Projection) -> Param {
    match role {
        "log" => Param::Text(log.to_owned()),
        "id" => Param::Text(member.id.clone()),
        "version" => Param::Text(member.version.clone()),
        "valid_from" => Param::Integer(member.valid_from),
        attribute => member
            .fields
            .get(attribute)
            .cloned()
            .flatten()
            .filter(|_| table.columns.contains_key(attribute))
            .map_or(Param::Null, Param::Text),
    }
}

/// The current tables brought to the snapshot inside the evidence transaction: every current
/// member written (referenced tables first), then every member no longer current removed
/// (referencing tables first). A replay of an older snapshot changes nothing newer.
///
/// # Errors
/// A name is not an identifier.
pub fn statements(
    layout: &Layout,
    base: &str,
    plan: &SqlPlan,
    row: &Row,
) -> Result<Vec<(String, Vec<Param>)>, Error> {
    let Some(snapshot) = &row.context else {
        return Ok(Vec::new());
    };
    if plan.context_current_prepare.is_none() || layout.current.is_empty() {
        return Ok(Vec::new());
    }
    let rows = snapshot.rows();
    let mut out = Vec::new();
    for table in &layout.current {
        let name = table.name(base)?;
        let (log, id, from) = (
            table.column("log")?,
            table.column("id")?,
            table.column("valid_from")?,
        );
        for member in rows
            .iter()
            .filter(|r| r.entity == table.entity && r.valid_to.is_none())
        {
            let mut b = Binder::new(plan);
            let assignments = table
                .columns
                .iter()
                .filter(|(role, _)| !["log", "id"].contains(&role.as_str()))
                .map(|(role, column)| {
                    Ok(format!(
                        "{column}={}",
                        b.value(value(table, role, &row.log, member))?
                    ))
                })
                .collect::<Result<Vec<_>, Error>>()?
                .join(",");
            let key = format!(
                "{log}={} AND {id}={}",
                b.value(Param::Text(row.log.clone()))?,
                b.value(Param::Text(member.id.clone()))?
            );
            let since = b.value(Param::Integer(member.valid_from))?;
            out.push((
                format!("UPDATE {name} SET {assignments} WHERE {key} AND {from}<={since}"),
                b.params,
            ));
            let mut b = Binder::new(plan);
            let names = table
                .columns
                .values()
                .cloned()
                .collect::<Vec<_>>()
                .join(",");
            let values = table
                .columns
                .keys()
                .map(|role| b.value(value(table, role, &row.log, member)))
                .collect::<Result<Vec<_>, Error>>()?
                .join(",");
            let key = format!(
                "{log}={} AND {id}={}",
                b.value(Param::Text(row.log.clone()))?,
                b.value(Param::Text(member.id.clone()))?
            );
            out.push((
                format!("INSERT INTO {name} ({names}) SELECT {values} WHERE NOT EXISTS (SELECT 1 FROM {name} WHERE {key})"),
                b.params,
            ));
        }
    }
    for table in layout.current.iter().rev() {
        let name = table.name(base)?;
        let (log, id, from) = (
            table.column("log")?,
            table.column("id")?,
            table.column("valid_from")?,
        );
        let current: BTreeSet<&str> = rows
            .iter()
            .filter(|r| r.entity == table.entity && r.valid_to.is_none())
            .map(|r| r.id.as_str())
            .collect();
        for closed in snapshot
            .closed
            .iter()
            .filter(|r| r.entity == table.entity && !current.contains(r.id.as_str()))
        {
            let end = closed.valid_to.ok_or(Error::Protocol)?;
            let mut b = Binder::new(plan);
            let key = format!(
                "{log}={} AND {id}={}",
                b.value(Param::Text(row.log.clone()))?,
                b.value(Param::Text(closed.id.clone()))?
            );
            let until = b.value(Param::Integer(end))?;
            out.push((
                format!("DELETE FROM {name} WHERE {key} AND {from}<={until}"),
                b.params,
            ));
        }
    }
    Ok(out)
}
