//! Current tables with real foreign keys (owner 2026-11-23): the derived context tables keep
//! history (one row per version), so an id is not unique there and a database cannot enforce a
//! reference to it. Beside them, a layout may ask for one current table per entity: one row per
//! identity (`log`, `id`), the references as real FOREIGN KEY constraints to the referenced
//! entity's current table, written in reference order inside the evidence transaction
//! (referenced rows first; removals last, referencing rows first), so no constraint is ever
//! violated, deferred or not. Per-kind views ("pumps", "tanks") over the current table of the
//! kind's entity are created before the transaction, when a snapshot names a new kind.
//!
//! The readings link in too: a point register (`[derive.current] register`) lists every channel
//! a reading ever named, one row each, never removed. Each reading's channel is registered in the
//! same transaction just before the reading, the readings table gets a real FOREIGN KEY to the
//! register, and the current point table does too. A reading is never refused or dropped for a
//! renamed or removed signal: the register keeps it.
//!
//! A current table's name may carry the entity's shape digest (`{shape}`), as the history tables
//! do: a pack that changes an entity's attributes gets a new table, never a write into a table
//! without the new column. The register and the kind views keep stable names.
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
    /// Table name template over `{table}` (the configured base), `{entity}` and `{shape}` (the
    /// entity's shape digest).
    pub table: String,
    /// The point register's name template over `{table}`; absent: no register, no readings link.
    #[serde(default)]
    pub register: Option<String>,
    /// Per-kind views, when wanted.
    pub kinds: Option<KindViews>,
    /// The labels table, when readings store meanings by number.
    #[serde(default)]
    pub labels: Option<LabelsTable>,
    /// The migrations table: which one-time changes to rows already there are done. Required
    /// with a labels table (older readings gain their measure's number once).
    #[serde(default)]
    pub migrations: Option<MigrationsTable>,
}

/// The one-time changes done to a destination's rows already there: one row per change, with
/// when it was done, so a change runs once per table, never at every open.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MigrationsTable {
    /// Name template over `{table}`.
    pub table: String,
    /// Column names by role: `name`, `since`.
    pub columns: BTreeMap<String, String>,
}

/// One one-time change: the statements that make its table, ask whether it is done, and say
/// it is done (once, whoever says it first).
pub struct Migration {
    /// Makes the migrations table when absent.
    pub create: String,
    /// Counts the rows saying this change is done (0 or 1).
    pub done: (String, Vec<Param>),
    /// Says this change is done, dated `at_ms`; nothing when it is said already.
    pub mark: (String, Vec<Param>),
}

/// The statements of the one-time change `change` (none when the layout keeps no labels apart).
///
/// # Errors
/// The layout keeps labels apart but names no migrations table, a name is not an identifier,
/// or the profile has no type for a column.
pub fn migration(
    layout: &Layout,
    base: &str,
    plan: &SqlPlan,
    change: &str,
    at_ms: i64,
) -> Result<Option<Migration>, Error> {
    let (Some(template), Some(current)) = (
        &plan.context_current_prepare,
        layout.derive.as_ref().and_then(|d| d.current.as_ref()),
    ) else {
        return Ok(None);
    };
    if !labels_kept_apart(layout, plan) {
        return Ok(None);
    }
    let policy = current.migrations.as_ref().ok_or_else(|| {
        Error::Detail("A layout with a labels table needs a migrations table".into())
    })?;
    let name = render(
        &policy.table,
        &BTreeMap::from([("table".into(), base.into())]),
    )?;
    crate::table(&name)?;
    let column = |role: &str| {
        let column = policy.columns.get(role).ok_or_else(|| {
            Error::Detail(format!("The migrations table needs the {role} column"))
        })?;
        crate::table(column)?;
        Ok::<_, Error>(column.clone())
    };
    let (change_column, since) = (column("name")?, column("since")?);
    let kind = |kind: &str| plan.types.get(kind).ok_or(Error::Protocol);
    let short_text = kind("short_text")?;
    let required = if short_text.to_ascii_uppercase().contains("NOT NULL") {
        ""
    } else {
        " NOT NULL"
    };
    let create = render(
        template,
        &BTreeMap::from([
            ("current_table".into(), name.clone()),
            (
                "current_definitions".into(),
                format!(
                    "{change_column} {short_text}{required},{since} {}",
                    kind("clock")?
                ),
            ),
            ("current_keys".into(), change_column.clone()),
            ("current_references".into(), String::new()),
        ]),
    )?;
    let mut asked = Binder::new(plan);
    let done = format!(
        "SELECT COUNT(*) FROM {name} WHERE {change_column}={}",
        asked.value(Param::Text(change.to_owned()))?
    );
    let mut said = Binder::new(plan);
    let mark = format!(
        "INSERT INTO {name} ({change_column},{since}) SELECT {},{} WHERE NOT EXISTS \
         (SELECT 1 FROM {name} WHERE {change_column}={})",
        said.value(Param::Text(change.to_owned()))?,
        said.value(Param::Integer(at_ms))?,
        said.value(Param::Text(change.to_owned()))?,
    );
    Ok(Some(Migration {
        create,
        done: (done, asked.params),
        mark: (mark, said.params),
    }))
}

/// Labels of the meanings readings name by number (docs/designs/thesaurus.md): readings keep the
/// number, this table keeps each label in order: a new label is a new row, numbered after the
/// last one of its meaning and language and dated when it was first written, and never splits a
/// reading's history. The current label is the highest number; the label a reading was shown
/// under is the last one dated at or before the reading's observed time.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LabelsTable {
    /// Name template over `{table}`.
    pub table: String,
    /// Column names by role: `concept`, `language`, `sequence`, `version`, `label`, `source`,
    /// `since`.
    pub columns: BTreeMap<String, String>,
}

/// The roles a labels table holds and their logical types; the first three are its key.
const LABEL_ROLES: [(&str, &str); 7] = [
    ("concept", "unsigned"),
    ("language", "identity_log"),
    ("sequence", "unsigned"),
    ("version", "identity_log"),
    ("label", "text"),
    ("source", "short_text"),
    ("since", "clock"),
];

/// The version of a set of labels: a digest of exactly what it holds, in number order. Two
/// labels of one meaning and language are ordered by their text and source too, so the same
/// set has one version whatever order it came in, and only an exact copy is dropped.
pub fn labels_version(labels: &[kyubi_context_contract::ConceptLabel]) -> String {
    use sha2::{Digest as _, Sha256};
    let source = |label: &kyubi_context_contract::ConceptLabel| {
        serde_json::to_string(&label.source).unwrap_or_default()
    };
    let mut sorted: Vec<_> = labels.iter().collect();
    sorted.sort_by(|a, b| {
        (a.concept, &a.language, &a.text, source(a)).cmp(&(
            b.concept,
            &b.language,
            &b.text,
            source(b),
        ))
    });
    sorted.dedup();
    let bytes = serde_json::to_vec(&sorted).unwrap_or_default();
    kyubi_fs::hex::encode(&Sha256::digest(bytes))[..32].to_owned()
}

/// Whether this output keeps labels apart from its readings, in a labels table: the layout has
/// one, the profile can create it, and the destination's tables are Kyubi's own. Otherwise each
/// reading carries its label beside the number, so no label is ever lost.
pub fn labels_kept_apart(layout: &Layout, plan: &SqlPlan) -> bool {
    plan.context_current_prepare.is_some()
        && layout
            .derive
            .as_ref()
            .and_then(|d| d.current.as_ref())
            .is_some_and(|c| c.labels.is_some())
        && !site_owned(layout)
}

/// The labels table's creation and one insert per label that is not already the current one of
/// its meaning and language (none when the labels are not kept apart, see
/// [`labels_kept_apart`]). A new row is dated by when its label took effect, given with each
/// label: the sealed time of the label-in-force record the collector sealed in the definitions
/// log when that label came into force (docs/designs/thesaurus.md); never a host's clock and
/// never a guess. Each insert takes its number in
/// the same statement as its check, and the meaning, language and number are the table's
/// primary key: two hosts writing at once can never give two labels one number (the second
/// insert is refused by the key). Run outside the evidence transaction.
///
/// # Errors
/// A name is not an identifier, or the profile has no type for a column.
pub fn labels(
    layout: &Layout,
    base: &str,
    plan: &SqlPlan,
    labels: &[(kyubi_context_contract::ConceptLabel, i64)],
) -> Result<Vec<(String, Vec<Param>)>, Error> {
    let (Some(template), Some(policy)) = (
        &plan.context_current_prepare,
        layout
            .derive
            .as_ref()
            .and_then(|d| d.current.as_ref())
            .and_then(|c| c.labels.as_ref()),
    ) else {
        return Ok(Vec::new());
    };
    if !labels_kept_apart(layout, plan) || labels.is_empty() {
        return Ok(Vec::new());
    }
    let name = render(
        &policy.table,
        &BTreeMap::from([("table".into(), base.into())]),
    )?;
    crate::table(&name)?;
    let column = |role: &str| {
        let column = policy
            .columns
            .get(role)
            .ok_or_else(|| Error::Detail(format!("The labels table needs the {role} column")))?;
        crate::table(column)?;
        Ok::<_, Error>(column.clone())
    };
    let mut definitions = Vec::new();
    let mut names = Vec::new();
    for (n, (role, kind)) in LABEL_ROLES.into_iter().enumerate() {
        let column = column(role)?;
        let sql_type = plan.types.get(kind).ok_or(Error::Protocol)?;
        // Key columns are never empty, whatever the profile's type says.
        let required = if n < 3 && !sql_type.to_ascii_uppercase().contains("NOT NULL") {
            " NOT NULL"
        } else {
            ""
        };
        definitions.push(format!("{column} {sql_type}{required}"));
        names.push(column);
    }
    let keys = names[..3].join(",");
    let mut out = vec![(
        render(
            template,
            &BTreeMap::from([
                ("current_table".into(), name.clone()),
                ("current_definitions".into(), definitions.join(",")),
                ("current_keys".into(), keys),
                ("current_references".into(), String::new()),
            ]),
        )?,
        Vec::new(),
    )];
    let version = labels_version(
        &labels
            .iter()
            .map(|(label, _)| label.clone())
            .collect::<Vec<_>>(),
    );
    let [
        concept,
        language,
        sequence,
        version_column,
        label_column,
        source_column,
        since,
    ] = <[String; 7]>::try_from(names.clone()).map_err(|_| Error::Protocol)?;
    let mut seen = BTreeSet::new();
    for (label, took_effect) in labels {
        let tag = label.language.clone().unwrap_or_default();
        if !seen.insert((label.concept, tag.clone())) {
            continue;
        }
        let source = serde_json::to_value(label.source)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .ok_or(Error::Protocol)?;
        let id = Param::Unsigned(u64::from(label.concept.get()));
        let mut b = Binder::new(plan);
        // The meaning and language, bound once per place they are named.
        let of = |b: &mut Binder<'_>| -> Result<String, Error> {
            Ok(format!(
                "{concept}={} AND {language}={}",
                b.value(id.clone())?,
                b.value(Param::Text(tag.clone()))?
            ))
        };
        let values = [b.value(id.clone())?, b.value(Param::Text(tag.clone()))?];
        let next = format!(
            "COALESCE((SELECT MAX({sequence}) FROM {name} WHERE {}),0)+1",
            of(&mut b)?
        );
        let rest = [
            b.value(Param::Text(version.clone()))?,
            b.value(Param::Text(label.text.clone()))?,
            b.value(Param::Text(source.clone()))?,
            // When it took effect: the sealed time of its label-in-force record.
            b.value(Param::Integer(*took_effect))?,
        ];
        let current = format!(
            "SELECT 1 FROM {name} WHERE {} AND {label_column}={} AND {source_column}={} AND \
             {sequence}=(SELECT MAX({sequence}) FROM {name} WHERE {})",
            of(&mut b)?,
            b.value(Param::Text(label.text.clone()))?,
            b.value(Param::Text(source))?,
            of(&mut b)?,
        );
        out.push((
            format!(
                "INSERT INTO {name} ({concept},{language},{sequence},{version_column},\
                 {label_column},{source_column},{since}) SELECT {},{},{next},{} WHERE NOT EXISTS \
                 ({current})",
                values[0],
                values[1],
                rest.join(","),
            ),
            b.params,
        ));
    }
    Ok(out)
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
    /// Its identities are channels (the readings' join type): its (log, id) refer to the register.
    pub registered: bool,
}

impl CurrentTable {
    /// Its name over the configured base.
    ///
    /// # Errors
    /// Not an identifier.
    pub fn name(&self, base: &str) -> Result<String, Error> {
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
    derivation: &crate::derive::Derivation,
    schema: &BTreeMap<String, Definition>,
    root: Option<&str>,
    point_type: Option<&str>,
) -> Result<Vec<CurrentTable>, Error> {
    let (metadata, types, exclude) = (&derivation.metadata, &derivation.types, &derivation.exclude);
    let mut tables = BTreeMap::new();
    for (entity, definition) in schema.iter().filter(|(e, _)| !exclude.contains(e)) {
        let mut columns = BTreeMap::new();
        let mut kinds = BTreeMap::new();
        for role in METADATA {
            let name = metadata.get(role).ok_or_else(|| {
                Error::Detail(format!("Current tables need the {role} metadata column"))
            })?;
            columns.insert(role.to_owned(), name.clone());
            // A channel's id has the readings' point column type: the register and the readings
            // refer to it, and some databases compare declared types exactly.
            let kind = match (role, point_type) {
                ("id", Some(point)) if root == Some(entity.as_str()) => point.to_owned(),
                _ => types.get(role).cloned().ok_or(Error::Protocol)?,
            };
            kinds.insert(role.to_owned(), kind);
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
                (
                    "shape".into(),
                    crate::derive::shape(definition, derivation)?,
                ),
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
                registered: root == Some(entity.as_str()) && point_type.is_some(),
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
    if site_owned(layout) {
        return Ok(Vec::new());
    }
    let register = Register::of(layout, base)?;
    let mut out = Vec::new();
    // The register first: the readings table and the current point table refer to it.
    if let Some(register) = &register {
        out.push(render(
            template,
            &BTreeMap::from([
                ("current_table".into(), register.name.clone()),
                (
                    "current_definitions".into(),
                    format!(
                        "{} {},{} {}",
                        register.log,
                        plan.types.get(&register.log_type).ok_or(Error::Protocol)?,
                        register.id,
                        plan.types.get(&register.id_type).ok_or(Error::Protocol)?
                    ),
                ),
                (
                    "current_keys".into(),
                    format!("{},{}", register.log, register.id),
                ),
                ("current_references".into(), String::new()),
            ]),
        )?);
    }
    let by_entity: BTreeMap<&str, &CurrentTable> = layout
        .current
        .iter()
        .map(|t| (t.entity.as_str(), t))
        .collect();
    for table in &layout.current {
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
        let mut targets: Vec<(String, String, String)> = Vec::new();
        for (attribute, target) in &table.references {
            let target = by_entity.get(target.as_str()).ok_or(Error::Protocol)?;
            targets.push((
                format!("{log},{}", table.column(attribute)?),
                target.name(base)?,
                format!("{},{}", target.column("log")?, target.column("id")?),
            ));
        }
        if let Some(register) = register.as_ref().filter(|_| table.registered) {
            targets.push((
                format!("{log},{}", table.column("id")?),
                register.name.clone(),
                format!("{},{}", register.log, register.id),
            ));
        }
        let mut constraints = String::new();
        for (columns, target, target_columns) in targets {
            constraints.push_str(&render(
                reference,
                &BTreeMap::from([
                    ("columns".into(), columns),
                    ("target".into(), target),
                    ("target_columns".into(), target_columns),
                ]),
            )?);
        }
        out.push(render(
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
        )?);
    }
    Ok(out)
}

/// The logical type of the readings' point column (the register's and the channels' id type).
pub(crate) fn point_type(layout: &Layout) -> Option<String> {
    layout
        .column
        .iter()
        .find(|c| c.field == crate::layout::Field::PointIdentity)
        .map(|c| layout.type_key(c).to_owned())
}

/// The destination owns its tables (the whole layout, or any context table): Kyubi creates,
/// alters and deletes nothing there, so it keeps no register, current table or view either.
fn site_owned(layout: &Layout) -> bool {
    layout.existing || layout.context.iter().any(|t| t.existing)
}

/// How the readings' FOREIGN KEY is added: a query answering whether it is there already (absent
/// when the statements check that themselves), and the statements.
pub type ReadingsReference = (Option<String>, Vec<String>);

/// The point register of a layout: its name and its two columns, the metadata's log and id.
struct Register {
    name: String,
    log: String,
    id: String,
    log_type: String,
    id_type: String,
}

impl Register {
    fn of(layout: &Layout, base: &str) -> Result<Option<Self>, Error> {
        let Some(derivation) = layout.derive.as_ref().filter(|_| !site_owned(layout)) else {
            return Ok(None);
        };
        let Some(template) = derivation
            .current
            .as_ref()
            .and_then(|c| c.register.as_ref())
        else {
            return Ok(None);
        };
        let name = render(template, &BTreeMap::from([("table".into(), base.into())]))?;
        crate::table(&name)?;
        let column =
            |role: &str| {
                derivation.metadata.get(role).cloned().ok_or_else(|| {
                    Error::Detail(format!("The point register needs the {role} column"))
                })
            };
        let kind = |role: &str| derivation.types.get(role).cloned().ok_or(Error::Protocol);
        Ok(Some(Self {
            name,
            log: column("log")?,
            id: column("id")?,
            log_type: kind("log")?,
            id_type: point_type(layout).ok_or_else(|| {
                Error::Detail("The point register needs the readings' point column".into())
            })?,
        }))
    }

    /// Register one channel unless it is: inside the transaction, before what refers to it.
    fn add(&self, plan: &SqlPlan, log: &str, id: &str) -> Result<(String, Vec<Param>), Error> {
        let mut b = Binder::new(plan);
        let l = b.value(Param::Text(log.into()))?;
        let i = b.value(Param::Text(id.into()))?;
        let l2 = b.value(Param::Text(log.into()))?;
        let i2 = b.value(Param::Text(id.into()))?;
        Ok((
            format!(
                "INSERT INTO {name} ({log},{idc}) SELECT {l},{i} WHERE NOT EXISTS (SELECT 1 FROM {name} WHERE {log}={l2} AND {idc}={i2})",
                name = self.name,
                log = self.log,
                idc = self.id
            ),
            b.params,
        ))
    }
}

/// A reading's channel registered just before the reading is written (same transaction), when the
/// layout keeps a point register. Nothing for a row without a channel or for a context row.
///
/// # Errors
/// The register's name is not an identifier.
pub fn reading(
    layout: &Layout,
    base: &str,
    plan: &SqlPlan,
    row: &Row,
) -> Result<Option<(String, Vec<Param>)>, Error> {
    if row.context.is_some() || plan.context_current_prepare.is_none() {
        return Ok(None);
    }
    let (Some(register), Some(id)) = (Register::of(layout, base)?, &row.readable.point_id) else {
        return Ok(None);
    };
    register.add(plan, &row.log, id).map(Some)
}

/// The readings table's FOREIGN KEY to the register, as the dialect adds it to a table that may
/// already hold readings (existing rows are not checked; new ones are): a query answering whether
/// it is there already (absent when the statements check that themselves), and the statements.
/// None when the layout keeps no register, the destination owns the tables, or the dialect cannot.
///
/// # Errors
/// A name is not an identifier.
pub fn readings_reference(
    layout: &Layout,
    base: &str,
    plan: &SqlPlan,
) -> Result<Option<ReadingsReference>, Error> {
    if layout.existing || plan.context_readings_reference.is_empty() {
        return Ok(None);
    }
    let Some(register) = Register::of(layout, base)? else {
        return Ok(None);
    };
    let readings = layout.table(base)?;
    let name = format!("{readings}_point_fk");
    crate::table(&name)?;
    let bindings = BTreeMap::from([
        ("readings".into(), readings),
        ("name".into(), name),
        (
            "columns".into(),
            format!(
                "{},{}",
                layout.key(crate::layout::Field::EvidenceLog)?,
                layout.key(crate::layout::Field::PointIdentity)?
            ),
        ),
        ("target".into(), register.name.clone()),
        (
            "target_columns".into(),
            format!("{},{}", register.log, register.id),
        ),
    ]);
    let exists = plan
        .context_readings_reference_exists
        .as_ref()
        .map(|q| render(q, &bindings))
        .transpose()?;
    let statements = plan
        .context_readings_reference
        .iter()
        .map(|s| render(s, &bindings))
        .collect::<Result<_, _>>()?;
    Ok(Some((exists, statements)))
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
    if site_owned(layout) {
        return Ok(Vec::new());
    }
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
    if plan.context_current_prepare.is_none() || layout.current.is_empty() || site_owned(layout) {
        return Ok(Vec::new());
    }
    let rows = snapshot.rows();
    let mut out = Vec::new();
    // Every channel the current tables name, registered first.
    if let Some(register) = Register::of(layout, base)? {
        for table in layout.current.iter().filter(|t| t.registered) {
            for member in rows
                .iter()
                .filter(|r| r.entity == table.entity && r.valid_to.is_none())
            {
                out.push(register.add(plan, &row.log, &member.id)?);
            }
        }
    }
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

#[cfg(test)]
mod labels_tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use kyubi_context_contract::{ConceptLabel, LabelSource};

    fn label(concept: u32, text: &str) -> ConceptLabel {
        ConceptLabel {
            concept: std::num::NonZeroU32::new(concept).unwrap(),
            language: Some("pt".into()),
            text: text.into(),
            source: LabelSource::Output,
        }
    }

    fn plan() -> SqlPlan {
        toml::from_str(include_str!("../../../connectors/native-postgres/sql.toml")).unwrap()
    }

    fn layout() -> Layout {
        Layout::parse(include_str!("../layouts/context.toml")).unwrap()
    }

    /// Run the labels' statements on a real SQL engine; each label dated when it took effect.
    fn run(db: &rusqlite::Connection, labels: &[(ConceptLabel, i64)]) -> rusqlite::Result<()> {
        for (sql, params) in super::labels(&layout(), "fixture", &plan(), labels).unwrap() {
            let values: Vec<rusqlite::types::Value> = params
                .iter()
                .map(|p| match p {
                    Param::Text(t) => rusqlite::types::Value::Text(t.clone()),
                    Param::Integer(n) => rusqlite::types::Value::Integer(*n),
                    Param::Unsigned(n) => {
                        rusqlite::types::Value::Integer(i64::try_from(*n).unwrap())
                    }
                    other => panic!("{other:?}"),
                })
                .collect();
            db.execute(&sql, rusqlite::params_from_iter(values))?;
        }
        Ok(())
    }

    /// The label a reading observed at `at` was shown under: the last one dated at or before it;
    /// a reading older than the meaning's first row, the first row's (the label in force when
    /// Kyubi first knew the meaning).
    fn shown_at(db: &rusqlite::Connection, concept: u32, at: i64) -> String {
        db.query_row(
            "SELECT label FROM fixture_labels WHERE concept = ?1              ORDER BY (since_ms <= ?2) DESC,              CASE WHEN since_ms <= ?2 THEN -sequence ELSE sequence END LIMIT 1",
            [i64::from(concept), at],
            |r| r.get(0),
        )
        .unwrap()
    }

    /// Each row's date, in number order.
    fn dates(db: &rusqlite::Connection, concept: u32) -> Vec<i64> {
        db.prepare("SELECT since_ms FROM fixture_labels WHERE concept = ?1 ORDER BY sequence")
            .unwrap()
            .query_map([i64::from(concept)], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    /// A label row is dated exactly by the sealed time given with it (its label-in-force
    /// record), never by when the output opened and never by a guess. The first label, sealed
    /// when Kyubi first knew the meaning (1 000), is the one older readings resolve to; a pack
    /// update that relabels, sealed at its install (5 000) and reaching an output that was down
    /// and opens at 9 000 with a backlog, labels the backlog by when each reading was observed
    /// and never hides the previous label for earlier readings.
    #[test]
    fn a_label_row_is_dated_by_its_sealed_time_never_when_the_output_opened() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        run(&db, &[(label(151, "Temperatura"), 1_000)]).unwrap();
        run(&db, &[(label(151, "Temperatura do ar"), 5_000)]).unwrap();
        assert_eq!(dates(&db, 151), [1_000, 5_000]);
        assert_eq!(
            shown_at(&db, 151, 500),
            "Temperatura",
            "before the first record"
        );
        assert_eq!(shown_at(&db, 151, 3_000), "Temperatura");
        assert_eq!(
            shown_at(&db, 151, 6_000),
            "Temperatura do ar",
            "the backlog"
        );
        assert_eq!(shown_at(&db, 151, 9_500), "Temperatura do ar");
        // The same label again with its same record: nothing new, no date moves.
        run(&db, &[(label(151, "Temperatura do ar"), 5_000)]).unwrap();
        assert_eq!(dates(&db, 151), [1_000, 5_000]);
    }

    /// Two hosts writing one label at once take the same next number: the table's key refuses
    /// the second, so two labels never share a number.
    #[test]
    fn two_hosts_can_never_give_two_labels_one_number() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        run(&db, &[(label(151, "Temperatura"), 1_000)]).unwrap();
        // The other host's insert, numbered as this one's would be (the next after 1).
        db.execute(
            "INSERT INTO fixture_labels (concept, language, sequence, version, label, source, \
             since_ms) VALUES (151, 'pt', 2, 'v', 'Temperatura do ar', 'output', 5000)",
            [],
        )
        .unwrap();
        let racing = db.execute(
            "INSERT INTO fixture_labels (concept, language, sequence, version, label, source, \
             since_ms) VALUES (151, 'pt', 2, 'v', 'Temperatura media', 'output', 5000)",
            [],
        );
        assert!(racing.is_err(), "two labels took one number");
        run(&db, &[(label(151, "Temperatura media"), 6_000)]).unwrap();
        let numbers: Vec<i64> = db
            .prepare("SELECT sequence FROM fixture_labels WHERE concept = 151 ORDER BY sequence")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(numbers, [1, 2, 3]);
    }

    /// Two hosts open at once and both take the next number for their label: the winner's row
    /// lands between the loser's check and its insert, committed by the other session (a trigger
    /// stands in for it: it writes the winner's row and refuses the loser's insert as the key
    /// does, keeping the winner's row as the other session's commit would), so the loser's own
    /// insert is refused. The loser re-opens through its own statements, as an
    /// output that failed to open does, and its label is written under the next number: no
    /// label lost, no number shared.
    #[test]
    fn the_losing_host_reopens_through_its_own_statements_and_writes_its_label() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        run(&db, &[(label(151, "Temperatura"), 1_000)]).unwrap();
        db.execute_batch(
            "CREATE TEMP TABLE raced (done INTEGER);
             CREATE TEMP TRIGGER winner BEFORE INSERT ON fixture_labels
             WHEN NEW.label = 'Temperatura media' AND NOT EXISTS (SELECT 1 FROM raced)
             BEGIN
               INSERT INTO raced VALUES (1);
               INSERT INTO fixture_labels (concept, language, sequence, version, label, source,
                 since_ms)
               VALUES (NEW.concept, NEW.language, NEW.sequence, 'w', 'Temperatura do ar',
                 'output', 5000);
               SELECT RAISE(FAIL, 'UNIQUE constraint failed: the other host took the number');
             END;",
        )
        .unwrap();
        let loser = [(label(151, "Temperatura media"), 6_000)];
        assert!(run(&db, &loser).is_err(), "two labels took one number");
        run(&db, &loser).unwrap();
        let rows: Vec<(i64, String)> = db
            .prepare(
                "SELECT sequence, label FROM fixture_labels WHERE concept = 151 ORDER BY sequence",
            )
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(
            rows,
            [
                (1, "Temperatura".into()),
                (2, "Temperatura do ar".into()),
                (3, "Temperatura media".into())
            ]
        );
        assert_eq!(shown_at(&db, 151, 7_000), "Temperatura media");
    }

    /// The same labels in any order have one version; labels of one meaning that differ only in
    /// their text are two labels, never one.
    #[test]
    fn the_labels_version_holds_each_text() {
        let (a, b) = (label(151, "Temperatura"), label(151, "Temperatura do ar"));
        assert_eq!(
            labels_version(&[a.clone(), b.clone()]),
            labels_version(&[b.clone(), a.clone()])
        );
        assert_eq!(
            labels_version(&[a.clone(), b.clone(), a.clone()]),
            labels_version(&[a.clone(), b.clone()])
        );
        assert_ne!(labels_version(&[a.clone(), b]), labels_version(&[a]));
    }

    /// The statements run on a real SQL engine: a label taken again adds nothing, a new label is
    /// the next row, a label that comes back is a row again; the current label is the highest
    /// number, the label a reading was shown under the last one dated at or before it.
    #[test]
    fn label_rows_are_ordered_so_the_current_and_a_readings_label_are_known() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        let write = |labels: &[ConceptLabel], at_ms: i64| {
            let dated: Vec<_> = labels.iter().map(|l| (l.clone(), at_ms)).collect();
            run(&db, &dated).unwrap();
        };
        write(&[label(151, "Temperatura"), label(7, "Caudal")], 1_000);
        write(&[label(151, "Temperatura"), label(7, "Caudal")], 1_500);
        write(
            &[label(151, "Temperatura do ar"), label(7, "Caudal")],
            2_000,
        );
        write(&[label(151, "Temperatura")], 3_000);
        let rows: Vec<(i64, i64, String, i64)> = db
            .prepare("SELECT concept, sequence, label, since_ms FROM fixture_labels ORDER BY concept, sequence")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(
            rows,
            [
                (7, 1, "Caudal".into(), 1_000),
                (151, 1, "Temperatura".into(), 1_000),
                (151, 2, "Temperatura do ar".into(), 2_000),
                (151, 3, "Temperatura".into(), 3_000),
            ]
        );
        let shown_at = |at: i64| -> String {
            db.query_row(
                "SELECT label FROM fixture_labels WHERE concept = 151 AND since_ms <= ?1                  ORDER BY sequence DESC LIMIT 1",
                [at],
                |r| r.get(0),
            )
            .unwrap()
        };
        assert_eq!(shown_at(2_500), "Temperatura do ar");
        assert_eq!(shown_at(1_200), "Temperatura");
        assert_eq!(shown_at(9_000), "Temperatura");
    }

    /// Site-owned tables and profiles that cannot create the labels table keep no labels apart:
    /// their readings carry the label (the layout's label columns).
    #[test]
    fn labels_are_kept_apart_only_where_a_labels_table_can_be_written() {
        assert!(labels_kept_apart(&layout(), &plan()));
        let mut without = plan();
        without.context_current_prepare = None;
        assert!(!labels_kept_apart(&layout(), &without));
        assert!(
            super::labels(&layout(), "fixture", &without, &[(label(1, "x"), 0)])
                .unwrap()
                .is_empty()
        );
        let mut owned = layout();
        owned.existing = true;
        assert!(!labels_kept_apart(&owned, &plan()));
    }
}
