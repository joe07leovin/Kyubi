//! A generic, read-only SQL source: one reader over PostgreSQL, TimescaleDB, MySQL, MariaDB
//! and SQL Server. The product is a dialect file; what to read is a profile. Every session is
//! read only where the product allows, every read runs in a transaction that is rolled back,
//! and every statement is parsed and checked before it runs.
pub mod catalogue;
pub mod db;
pub mod pool;
pub mod position;
pub mod profile;
pub mod statement;

use async_trait::async_trait;
use db::{Kind, Table};
use kyubi_adapter_contract::{
    adapter_capabilities::{DiscoveredChannel, DiscoveryHints},
    adapter_source::*,
    adapter_versions::PeerVersion,
    connection_setup::SetupDraft,
};
use kyubi_credentials::CredentialValues;
use kyubi_plant_source::{Documents, Driver};
use profile::{Dialect, Limits, Plan, Profile, Refused};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

/// Package-owned forms, limits and compatibility.
pub static DOCUMENTS: Documents = Documents {
    setup: include_str!("../../../connectors/native-sql-in/setup.toml"),
    policy: include_str!("../../../connectors/native-sql-in/policy.toml"),
    versions: include_str!("../../../connectors/native-sql-in/versions.toml"),
    rating: include_str!("../../../connectors/native-sql-in/rating.toml"),
    events: true,
};

/// Standard installed package inventory.
///
/// # Errors
/// A package document does not parse.
pub fn manifest(
    path: String,
    hash: String,
    bytes: u64,
) -> Result<kyubi_adapter_contract::adapter::AdapterManifest, String> {
    DOCUMENTS.manifest(path, hash, bytes)
}

/// Immutable package budgets.
///
/// # Errors
/// The policy does not parse.
pub fn policy() -> Result<kyubi_plant_source::Policy, String> {
    DOCUMENTS.policy()
}

/// Serve the source exchange; there are no write operations.
///
/// # Errors
/// The exchange ended in a failure.
pub async fn run(args: &[String]) -> Result<(), String> {
    kyubi_plant_source::serve::<Peer>(args).await
}

/// The plain reason goes to the host's kept error tail; the wire carries the category.
fn said(failure: SourceFailure, reason: &str) -> SourceFailure {
    eprintln!("native-sql-in: {reason}");
    failure
}

fn setting<'a>(s: &'a SetupDraft, id: &str) -> Result<&'a str, SourceFailure> {
    s.values.get(id).map(String::as_str).ok_or_else(|| {
        said(
            SourceFailure::Configuration,
            &format!("setting {id} is missing"),
        )
    })
}

/// Everything a source's settings decide, with no database I/O.
pub struct Settings {
    /// The product's SQL.
    pub dialect: Dialect,
    /// The checked reads.
    pub plans: Vec<Plan>,
    /// The profile (labels for browsing).
    pub profile: Profile,
    /// Limits.
    pub limits: Limits,
    /// Nothing written yet: Kyubi builds the reads from the database's catalogue, or from the
    /// own SELECT, when the source connects.
    pub derive: Option<Derive>,
    /// The least time between two reads of the database.
    pub every: std::time::Duration,
}

/// Where built reads come from.
#[derive(Debug, Clone)]
pub enum Derive {
    /// Every table the catalogue lists.
    Tables,
    /// One own SELECT (Advanced).
    Query(String),
}

impl Settings {
    /// Read and check the settings.
    ///
    /// # Errors
    /// The first refusal, with its reason said on the error tail.
    pub fn of(s: &SetupDraft) -> Result<Self, SourceFailure> {
        let refused = |e: Refused| said(SourceFailure::Configuration, &e.0);
        let dialect = Dialect::named(setting(s, "dialect")?).map_err(refused)?;
        let limits = profile::limits().map_err(refused)?;
        let table = s.values.get("table").map(String::as_str);
        let reads = s
            .values
            .get("reads")
            .map(String::as_str)
            .filter(|r| !r.trim().is_empty());
        let query = s
            .values
            .get("query")
            .map(String::as_str)
            .filter(|q| !q.trim().is_empty());
        let every = std::time::Duration::from_secs(
            s.values
                .get("every_s")
                .filter(|v| !v.is_empty())
                .map_or(Ok(0), |v| v.parse::<u64>())
                .map_err(|_| refused(Refused("Every is not a whole number of seconds".into())))?,
        );
        let id = setting(s, "profile")?;
        let derive = match (id, reads, query) {
            ("reads", None, None) => Some(Derive::Tables),
            ("reads", None, Some(q)) => {
                if q.len() > limits.query_bytes {
                    return Err(refused(Refused(format!(
                        "The SELECT is over {} bytes",
                        limits.query_bytes
                    ))));
                }
                statement::check(q, &dialect)
                    .map_err(|e| refused(Refused(format!("The SELECT: {e}"))))?;
                Some(Derive::Query(q.to_owned()))
            }
            _ => None,
        };
        let profile = if derive.is_some() {
            Profile::default()
        } else {
            Profile::named(id, table, reads).map_err(refused)?
        };
        let plans = if derive.is_some() {
            vec![]
        } else {
            profile.plans(&dialect, &limits).map_err(refused)?
        };
        let shared = kyubi_plant_source::limits(&policy().map_err(|e| refused(Refused(e)))?);
        for plan in &plans {
            if let Some(table) = &plan.read.quality {
                kyubi_clr::flags::FlagQuality::new(table.clone(), &shared).map_err(|e| {
                    refused(Refused(format!(
                        "Read {}: quality table: {e}",
                        plan.read.id
                    )))
                })?;
            }
        }
        Ok(Self {
            dialect,
            plans,
            profile,
            limits,
            derive,
            every,
        })
    }
}

/// A signal's address: `read/key/column`, with `/` and `%` in the key escaped.
pub fn address(read: &str, key: &str, column: &str) -> String {
    let mut escaped = String::with_capacity(key.len());
    for c in key.chars() {
        match c {
            '%' => escaped.push_str("%25"),
            '/' => escaped.push_str("%2F"),
            c if c.is_control() => escaped.push_str(&format!("%{:02X}", u32::from(c))),
            c => escaped.push(c),
        }
    }
    format!("{read}/{escaped}/{column}")
}

fn channel(address: String) -> WireChannel {
    WireChannel {
        settings: Default::default(),
        protocol: WireProtocol {
            namespace: "sql".into(),
        },
        address,
        encoding: "json".into(),
    }
}

/// One cell as the reading's JSON value.
fn payload(kind: Kind, text: &str, number: bool) -> Vec<u8> {
    let numeric = || {
        // Kept exactly as the database wrote it (12.50 stays 12.50), when it is a JSON number.
        serde_json::from_str::<serde_json::Number>(text.trim())
            .ok()
            .map(|_| text.trim().as_bytes().to_vec())
    };
    let as_text = || {
        serde_json::Value::String(text.to_owned())
            .to_string()
            .into_bytes()
    };
    match kind {
        Kind::Bool => match text {
            "t" | "true" | "1" => b"true".to_vec(),
            "f" | "false" | "0" => b"false".to_vec(),
            _ => as_text(),
        },
        Kind::Int | Kind::Float | Kind::Number => numeric().unwrap_or_else(as_text),
        Kind::Text if number => numeric().unwrap_or_else(as_text),
        Kind::Time | Kind::Text => as_text(),
    }
}

/// A time cell as Unix milliseconds; a time without a zone is UTC.
pub fn millis(text: &str) -> Option<i64> {
    let text = text.trim();
    for format in ["%Y-%m-%d %H:%M:%S%.f%#z", "%Y-%m-%dT%H:%M:%S%.f%#z"] {
        if let Ok(t) = chrono::DateTime::parse_from_str(text, format) {
            return Some(t.timestamp_millis());
        }
    }
    for format in ["%Y-%m-%d %H:%M:%S%.f", "%Y-%m-%dT%H:%M:%S%.f"] {
        if let Ok(t) = chrono::NaiveDateTime::parse_from_str(text, format) {
            return Some(t.and_utc().timestamp_millis());
        }
    }
    chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d")
        .ok()
        .and_then(|d| d.and_hms_opt(0, 0, 0))
        .map(|t| t.and_utc().timestamp_millis())
}

impl Peer {
    /// The database's catalogue: tables, rows, columns and their types, keys and references.
    async fn catalogue_tables(&mut self) -> Result<Vec<catalogue::Table>, SourceFailure> {
        let limits = self.settings.limits.clone();
        let dialect = self.settings.dialect.clone();
        let tables = self
            .read(&dialect.tables, limits.tables + 1)
            .await
            .map_err(|e| {
                if e == SourceFailure::Budget {
                    said(
                        e,
                        &format!(
                            "the database holds more than {} tables; write a profile instead",
                            limits.tables
                        ),
                    )
                } else {
                    e
                }
            })?;
        let columns = self
            .read(&dialect.columns, limits.foreign_keys.saturating_mul(16))
            .await?;
        let primary = self
            .read(&dialect.primary_keys, limits.foreign_keys)
            .await?;
        let (references, _) = self.catalogue().await?;
        catalogue::tables(
            &dialect,
            &tables,
            &columns,
            &primary,
            &references,
            limits.tables,
        )
        .map_err(|e| said(SourceFailure::Budget, &e))
    }

    /// Build the reads nobody wrote: from every table, or from the own SELECT.
    async fn build(&mut self) -> Result<(), SourceFailure> {
        let Some(derive) = self.settings.derive.clone() else {
            return Ok(());
        };
        let limits = self.settings.limits.clone();
        let dialect = self.settings.dialect.clone();
        let mut skipped = vec![];
        let reads = match derive {
            Derive::Query(query) => {
                // One row shows the SELECT's columns and what they hold.
                let sql = Dialect::fill(
                    &dialect.first,
                    &[
                        ("columns", "*"),
                        ("source", &format!("({query}) AS kyubi_read")),
                        ("order", "1"),
                        ("rows", "1"),
                    ],
                );
                let table = self.read(&sql, 1).await?;
                if table.names.is_empty() {
                    return Err(said(
                        SourceFailure::Configuration,
                        "The SELECT returned no row; Kyubi needs one to see its columns",
                    ));
                }
                vec![
                    catalogue::derive_query(&query, &table.names, &table.kinds, &limits)
                        .map_err(|e| said(SourceFailure::Configuration, &e))?,
                ]
            }
            Derive::Tables => {
                self.tables = self.catalogue_tables().await?;
                let mut reads = vec![];
                for table in &self.tables {
                    match catalogue::derive(table, &limits) {
                        Ok(read) => reads.push(read),
                        Err(why) => skipped.push(why),
                    }
                }
                reads
            }
        };
        if reads.is_empty() {
            return Err(said(
                SourceFailure::Configuration,
                &format!("No table here can be read: {}", skipped.join("; ")),
            ));
        }
        for why in &skipped {
            eprintln!("native-sql-in: not read: {why}");
        }
        let profile = Profile {
            id: "built".into(),
            title: "Built from the database".into(),
            reads,
            labels: BTreeMap::new(),
        };
        self.settings.plans = profile
            .plans(&dialect, &limits)
            .map_err(|e| said(SourceFailure::Configuration, &e.0))?;
        self.settings.profile = profile;
        Ok(())
    }

    /// The newest value of each signal of a read, for the set-up screen's preview.
    async fn latest(
        &mut self,
        plan: &Plan,
        rows: usize,
    ) -> Result<BTreeMap<String, String>, SourceFailure> {
        let dialect = self.settings.dialect.clone();
        let sql = match &plan.read.watermark {
            Some(w) => Dialect::fill(
                &dialect.newest,
                &[
                    ("columns", &plan.columns.join(", ")),
                    ("source", &plan.source),
                    (
                        "order",
                        &dialect
                            .ident(w)
                            .map_err(|e| said(SourceFailure::Configuration, &e.0))?,
                    ),
                    ("rows", &rows.to_string()),
                ],
            ),
            None => plan
                .first_sql(&dialect, rows)
                .map_err(|e| said(SourceFailure::Configuration, &e.0))?,
        };
        let table = self.read(&sql, rows).await?;
        let mut latest = BTreeMap::new();
        for row in &table.rows {
            let Some(key) = row.first().cloned().flatten() else {
                continue;
            };
            for (offset, column) in plan.read.values.iter().enumerate() {
                if let Some(value) = row.get(offset + 1).cloned().flatten() {
                    latest
                        .entry(address(&plan.read.id, &key, column))
                        .or_insert(value);
                }
            }
        }
        Ok(latest)
    }
}

/// Rows of one table by id: the row's label and, when it points up, (parent table, parent id).
type Things = BTreeMap<String, (String, Option<(String, String)>)>;

/// One open source.
pub struct Peer {
    pool: pool::Pool,
    settings: Settings,
    /// Positions wholly delivered before the current poll.
    committed: position::Position,
    /// Rows of the current poll, in delivery order.
    rows: Vec<position::Row>,
    /// Last value sent per address, for current-values reads.
    last: BTreeMap<String, Vec<u8>>,
    /// Names for the last browse.
    named: Vec<DiscoveredChannel>,
    timeout: std::time::Duration,
    /// The catalogue, when the reads were built from it.
    tables: Vec<catalogue::Table>,
    /// When the database was last read (the source reads it at most every `every`).
    read_at: Option<std::time::Instant>,
}

fn index(plan: &Plan, column: &str) -> Option<usize> {
    plan.names.iter().position(|n| n == column)
}

impl Peer {
    /// Run `sql` in a read-only transaction that is always rolled back.
    async fn read(&mut self, sql: &str, rows: usize) -> Result<Table, SourceFailure> {
        statement::check(sql, &self.settings.dialect)
            .map_err(|e| said(SourceFailure::Configuration, &e.to_string()))?;
        let fail = |e: db::DbError| {
            let failure = match e {
                db::DbError::Rows(_) => SourceFailure::Budget,
                db::DbError::NotReadOnly(_) => SourceFailure::Configuration,
                _ => SourceFailure::Disconnected,
            };
            said(failure, &e.to_string())
        };
        let timeout = self.timeout;
        let begin = self.settings.dialect.begin.clone();
        let end = self.settings.dialect.end.clone();
        let pool = &mut self.pool;
        // A lease not given back (a failed begin or rollback, a timeout) closes its connection.
        let work = async {
            let mut lease = pool.take().await.map_err(fail)?;
            lease.session().run(&begin).await.map_err(fail)?;
            let table = lease.session().table(sql, rows).await;
            // The transaction is rolled back whatever the read gave; a session that cannot
            // roll back is not trusted again.
            lease.session().run(&end).await.map_err(fail)?;
            pool.give_back(lease);
            table.map_err(fail)
        };
        tokio::time::timeout(timeout, work).await.map_err(|_| {
            said(
                SourceFailure::Disconnected,
                "a read took longer than the timeout",
            )
        })?
    }

    async fn poll_plan(
        &mut self,
        plan: &Plan,
        selected: &BTreeSet<&str>,
        events: &mut Vec<WireEvent>,
    ) -> Result<(), SourceFailure> {
        let read = &plan.read;
        let dialect = &self.settings.dialect;
        let limits = &self.settings.limits;
        let at = self.committed.reads.get(&read.id).cloned();
        let snapshot = read.watermark.is_none();
        let sql = match (&at, snapshot) {
            (_, true) => plan.first_sql(dialect, limits.snapshot_rows + 1),
            (Some(at), false) => plan.page_sql(dialect, at, limits.rows_per_poll),
            (None, false) => plan.first_sql(dialect, limits.rows_per_poll),
        }
        .map_err(|e| said(SourceFailure::Configuration, &e.0))?;
        let cap = if snapshot {
            limits.snapshot_rows
        } else {
            limits.rows_per_poll
        };
        let table = self.read(&sql, cap).await?;
        let key = 0;
        let time = read.time.as_deref().and_then(|c| index(plan, c));
        let status = read.status.as_deref().and_then(|c| index(plan, c));
        let watermark = read.watermark.as_deref().and_then(|c| index(plan, c));
        let number = |i: usize| {
            matches!(
                table.kinds.get(i),
                Some(Kind::Int | Kind::Float | Kind::Number)
            )
        };
        let mut skip = at.as_ref().map_or(0, |a| a.skip);
        for row in &table.rows {
            let Some(key_text) = row.get(key).cloned().flatten() else {
                continue;
            };
            let source_time = time
                .and_then(|i| row.get(i).cloned().flatten())
                .and_then(|t| millis(&t));
            let status = status
                .and_then(|i| row.get(i).cloned().flatten())
                .and_then(|s| s.trim().parse::<u32>().ok());
            // A native status always travels with its quality class.
            let quality = status.zip(read.quality.as_ref()).map(|(s, q)| q.quality(s));
            let mut given = 0;
            for (offset, column) in read.values.iter().enumerate() {
                let i = offset + 1;
                let address = address(&read.id, &key_text, column);
                if !selected.contains(address.as_str()) {
                    continue;
                }
                let Some(text) = row.get(i).cloned().flatten() else {
                    continue;
                };
                let kind = table.kinds.get(i).copied().unwrap_or(Kind::Text);
                let value = payload(kind, &text, read.numbers.contains(column));
                if snapshot {
                    if self.last.get(&address) == Some(&value) {
                        continue;
                    }
                    self.last.insert(address.clone(), value.clone());
                } else if skip > 0 {
                    // Delivered before the restart: the batch ended inside this row.
                    skip -= 1;
                    continue;
                }
                events.push(kyubi_plant_source::reading(
                    channel(address),
                    value,
                    source_time,
                    quality,
                    status,
                ));
                given += 1;
            }
            skip = 0;
            let mark = watermark
                .and_then(|w| row.get(w).cloned().flatten())
                .map(|w| position::At {
                    watermark: w,
                    watermark_number: watermark.is_some_and(number),
                    key: key_text.clone(),
                    key_number: number(key),
                    skip: 0,
                });
            self.rows.push(position::Row {
                read: read.id.clone(),
                at: mark,
                events: given,
            });
        }
        Ok(())
    }

    /// Catalogue rows: (table, column, referenced table, referenced column) and (table, column).
    async fn catalogue(
        &mut self,
    ) -> Result<(Vec<[String; 4]>, BTreeMap<String, Vec<String>>), SourceFailure> {
        let limit = self.settings.limits.foreign_keys;
        let fk_sql = self.settings.dialect.foreign_keys.clone();
        let col_sql = self.settings.dialect.columns.clone();
        let keys = self.read(&fk_sql, limit).await?;
        let columns = self.read(&col_sql, limit.saturating_mul(16)).await?;
        let text =
            |row: &Vec<Option<String>>, i: usize| row.get(i).cloned().flatten().unwrap_or_default();
        let fks = keys
            .rows
            .iter()
            .map(|r| [text(r, 0), text(r, 1), text(r, 2), text(r, 3)])
            .collect();
        let mut by_table: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for row in &columns.rows {
            by_table.entry(text(row, 0)).or_default().push(text(row, 1));
        }
        Ok((fks, by_table))
    }

    /// For each row id of `table`: its label and, through the table's first foreign key, its
    /// parent (table and id).
    async fn things(
        &mut self,
        table: &str,
        id: &str,
        fks: &[[String; 4]],
        columns: &BTreeMap<String, Vec<String>>,
        rows: usize,
    ) -> Result<(Things, Option<String>), SourceFailure> {
        let dialect = self.settings.dialect.clone();
        let label = self
            .settings
            .profile
            .labels
            .get(table)
            .cloned()
            .or_else(|| {
                let have = columns.get(table)?;
                self.settings
                    .limits
                    .label_columns
                    .iter()
                    .find(|c| have.iter().any(|h| h.eq_ignore_ascii_case(c)))
                    .and_then(|c| have.iter().find(|h| h.eq_ignore_ascii_case(c)).cloned())
            });
        let parent = fks.iter().find(|fk| fk[0] == table && fk[1] != id).cloned();
        let mut picked = vec![
            dialect
                .ident(id)
                .map_err(|e| said(SourceFailure::Configuration, &e.0))?,
        ];
        let ident = |c: &str| {
            dialect
                .ident(c)
                .map_err(|e| said(SourceFailure::Configuration, &e.0))
        };
        if let Some(label) = &label {
            picked.push(ident(label)?);
        }
        if let Some(fk) = &parent {
            picked.push(ident(&fk[1])?);
        }
        let sql = Dialect::fill(
            &dialect.first,
            &[
                ("columns", &picked.join(", ")),
                ("source", &ident(table)?),
                ("order", &ident(id)?),
                ("rows", &(rows + 1).to_string()),
            ],
        );
        let found = self.read(&sql, rows).await?;
        let mut out = BTreeMap::new();
        for row in found.rows {
            let Some(key) = row.first().cloned().flatten() else {
                continue;
            };
            let name = if label.is_some() {
                row.get(1).cloned().flatten().unwrap_or_else(|| key.clone())
            } else {
                key.clone()
            };
            let up = parent.as_ref().and_then(|fk| {
                let at = if label.is_some() { 2 } else { 1 };
                row.get(at).cloned().flatten().map(|v| (fk[2].clone(), v))
            });
            out.insert(key, (name, up));
        }
        Ok((out, parent.map(|fk| fk[3].clone())))
    }

    async fn browse_all(&mut self) -> Result<Vec<WireChannel>, SourceFailure> {
        let limit = policy()
            .map_err(|e| said(SourceFailure::Configuration, &e))?
            .channels
            .get();
        let plans = self.settings.plans.clone();
        let (fks, columns) = self.catalogue().await?;
        let depth = self.settings.limits.relation_depth;
        let mut channels = vec![];
        let mut named = vec![];
        for plan in &plans {
            let sql = plan
                .keys_sql(&self.settings.dialect, limit + 1)
                .map_err(|e| said(SourceFailure::Configuration, &e.0))?;
            let keys = self.read(&sql, limit).await?;
            let latest = self
                .latest(plan, self.settings.limits.rows_per_poll)
                .await?;
            let rows = self
                .tables
                .iter()
                .find(|t| Some(&t.name) == plan.table.as_ref())
                .and_then(|t| t.rows);
            // The thing each key names: the table its foreign key points to, then upward.
            let mut levels: Vec<(String, Things)> = vec![];
            if let Some(table) = &plan.table {
                let mut next = fks
                    .iter()
                    .find(|fk| &fk[0] == table && fk[1] == plan.read.key)
                    .map(|fk| (fk[2].clone(), fk[3].clone()));
                while let Some((table, id)) = next.take() {
                    if levels.len() == depth || levels.iter().any(|(t, _)| t == &table) {
                        break;
                    }
                    let (rows, parent_id) = self.things(&table, &id, &fks, &columns, limit).await?;
                    let parent_table = rows
                        .values()
                        .find_map(|(_, up)| up.as_ref().map(|u| u.0.clone()));
                    levels.push((table, rows));
                    next = parent_table.zip(parent_id);
                }
            }
            for row in &keys.rows {
                let Some(key) = row.first().cloned().flatten() else {
                    continue;
                };
                // Walk up: the thing, then what it is part of.
                let mut path = vec![];
                let mut properties = BTreeMap::new();
                let mut at = Some(key.clone());
                for (table, rows) in &levels {
                    let Some(id) = at.take() else { break };
                    let Some((name, up)) = rows.get(&id) else {
                        break;
                    };
                    path.push(name.clone());
                    properties.insert(table.clone(), id.clone());
                    at = up.as_ref().map(|u| u.1.clone());
                }
                let thing = path.first().cloned().unwrap_or_else(|| key.clone());
                path.reverse();
                if path.is_empty() {
                    path.push(key.clone());
                }
                // The read (a table, or the own SELECT) is the outermost folder: the set-up
                // screen ticks a whole table by it.
                path.insert(0, plan.read.id.clone());
                properties.insert("read".into(), plan.read.id.clone());
                properties.insert(plan.read.key.clone(), key.clone());
                // What the set-up screen shows beside each signal: how Kyubi reads its table.
                properties.insert(
                    "change column".into(),
                    plan.read
                        .watermark
                        .clone()
                        .unwrap_or_else(|| "none: current values, changes sent".into()),
                );
                if let Some(rows) = rows {
                    properties.insert("table rows".into(), format!("about {rows}"));
                }
                if let Some(fk) = fks
                    .iter()
                    .find(|fk| Some(&fk[0]) == plan.table.as_ref() && fk[1] == plan.read.key)
                {
                    properties.insert(
                        "relation".into(),
                        format!("{} → {}.{}", fk[1], fk[2], fk[3]),
                    );
                }
                let parent_type = levels.first().map(|(t, _)| t.clone());
                for column in &plan.read.values {
                    let ch = channel(address(&plan.read.id, &key, column));
                    if channels.len() == limit {
                        return Err(said(
                            SourceFailure::Budget,
                            &format!(
                                "the database holds more than {limit} signals for this profile"
                            ),
                        ));
                    }
                    let mut props = properties.clone();
                    props.insert("column".into(), column.clone());
                    if let Some(value) = latest.get(&ch.address) {
                        props.insert("latest".into(), value.clone());
                    }
                    named.push(DiscoveredChannel {
                        channel: ch.clone(),
                        name: format!("{thing} {column}"),
                        display_name: format!("{thing} {column}"),
                        path: path.clone(),
                        properties: props,
                        hints: DiscoveryHints {
                            parent_type: parent_type.clone(),
                            unit: plan.read.units.get(column).cloned(),
                            ..Default::default()
                        },
                    });
                    channels.push(ch);
                }
            }
        }
        self.named = named;
        Ok(channels)
    }
}

#[async_trait]
impl Driver for Peer {
    const POSITIONS: bool = true;

    fn documents() -> &'static Documents {
        &DOCUMENTS
    }

    fn channels(s: &SetupDraft) -> Result<Vec<WireChannel>, SourceFailure> {
        let settings = Settings::of(s)?;
        let points: Vec<String> = serde_json::from_str(setting(s, "points")?).map_err(|_| {
            said(
                SourceFailure::Configuration,
                "Selected signals is not a JSON list of addresses",
            )
        })?;
        points
            .into_iter()
            .map(|p| {
                let mut parts = p.splitn(2, '/');
                let read = parts.next().unwrap_or_default();
                let column = p.rsplit('/').next().unwrap_or_default();
                // Built reads are known once connected; until then any well-formed address.
                let known = settings.derive.is_some()
                    || settings.plans.iter().any(|plan| {
                        plan.read.id == read && plan.read.values.iter().any(|v| v == column)
                    });
                if !known || p.matches('/').count() != 2 {
                    return Err(said(
                        SourceFailure::Configuration,
                        &format!("{p} is not read/key/column of this profile"),
                    ));
                }
                Ok(channel(p))
            })
            .collect()
    }

    async fn open(
        s: &SetupDraft,
        c: &CredentialValues,
    ) -> Result<(Self, Vec<PeerVersion>), SourceFailure> {
        Self::connect(Settings::of(s)?, s, c).await
    }

    async fn poll(&mut self, selected: &[WireChannel]) -> Result<Vec<WireEvent>, SourceFailure> {
        // The database is read at most every `every` (a site setting), however fast the host asks.
        if self
            .read_at
            .is_some_and(|at| at.elapsed() < self.settings.every)
        {
            return Ok(vec![]);
        }
        self.read_at = Some(std::time::Instant::now());
        // Everything the last poll gave was delivered before this one was asked for.
        self.committed = self.committed.after(&self.rows, usize::MAX);
        self.rows.clear();
        let selected: BTreeSet<&str> = selected.iter().map(|c| c.address.as_str()).collect();
        let mut events = vec![];
        for plan in self.settings.plans.clone() {
            self.poll_plan(&plan, &selected, &mut events).await?;
        }
        Ok(events)
    }

    async fn browse(&mut self, _s: &SetupDraft) -> Result<Vec<WireChannel>, SourceFailure> {
        self.browse_all().await
    }

    fn names(&self) -> Vec<DiscoveredChannel> {
        self.named.clone()
    }

    fn position(&self, delivered: usize) -> Result<String, SourceFailure> {
        self.committed
            .after(&self.rows, delivered)
            .text()
            .map_err(|e| said(SourceFailure::Budget, &e))
    }

    fn resume(&mut self, position: &str) -> Result<(), SourceFailure> {
        let mut sealed = position::Position::parse(position)
            .map_err(|e| said(SourceFailure::Configuration, &e))?;
        // A read the profile no longer has starts nothing; a new read starts from its first row.
        sealed
            .reads
            .retain(|id, _| self.settings.plans.iter().any(|p| &p.read.id == id));
        self.committed = sealed;
        Ok(())
    }
}

impl Peer {
    /// Connect with checked settings: a read-only session, then the database's versions.
    ///
    /// # Errors
    /// Unreachable, a refused login, a session that is not read only, or a missing version.
    pub async fn connect(
        settings: Settings,
        s: &SetupDraft,
        c: &CredentialValues,
    ) -> Result<(Self, Vec<PeerVersion>), SourceFailure> {
        let policy = policy().map_err(|e| said(SourceFailure::Configuration, &e))?;
        let timeout = std::time::Duration::from_millis(policy.timeout_ms.get());
        let tls = match setting(s, "tls")? {
            "required" => true,
            "disabled" => false,
            _ => {
                return Err(said(
                    SourceFailure::Configuration,
                    "Connection security is required or disabled",
                ));
            }
        };
        let port = setting(s, "port")?
            .parse()
            .map_err(|_| said(SourceFailure::Configuration, "Port is not a port number"))?;
        let server = pool::Server {
            host: setting(s, "host")?.to_owned(),
            port,
            database: setting(s, "database")?.to_owned(),
            tls,
            timeout,
        };
        let limits = &settings.limits;
        let mut pool = pool::Pool::new(
            settings.dialect.clone(),
            server,
            c.clone(),
            pool::PoolLimits {
                size: limits.pool_size,
                idle: Duration::from_secs(limits.pool_idle_s),
                lifetime: Duration::from_secs(limits.pool_lifetime_s),
            },
        );
        // The first session proves the login and that the session is read only.
        let first = pool.take().await.map_err(|e| {
            let failure = match e {
                db::DbError::NotReadOnly(_) => SourceFailure::Configuration,
                _ => SourceFailure::Unreachable,
            };
            said(failure, &e.to_string())
        })?;
        pool.give_back(first);
        let mut peer = Self {
            pool,
            settings,
            committed: position::Position {
                v: 1,
                reads: BTreeMap::new(),
            },
            rows: vec![],
            last: BTreeMap::new(),
            named: vec![],
            timeout,
            tables: vec![],
            read_at: None,
        };
        // Every declared label is reported; one this product has no part in has no version.
        let mut versions = DOCUMENTS
            .compatibility()
            .map_err(|e| said(SourceFailure::Configuration, &e))?
            .unannounced();
        for v in peer.settings.dialect.versions.clone() {
            let table = peer.read(&v.query, 1).await?;
            let text = table
                .rows
                .first()
                .and_then(|r| r.first().cloned().flatten())
                .ok_or_else(|| {
                    said(
                        SourceFailure::Configuration,
                        &format!("{} is not there", v.label),
                    )
                })?;
            let version: String = text
                .trim()
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '.')
                .collect();
            let seen = versions
                .iter_mut()
                .find(|p| p.label == v.label)
                .ok_or_else(|| {
                    said(
                        SourceFailure::Configuration,
                        &format!("{} is not in versions.toml", v.label),
                    )
                })?;
            seen.version = (!version.is_empty()).then(|| version.trim_end_matches('.').to_owned());
        }
        peer.build().await?;
        Ok((peer, versions))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn addresses_escape_what_would_split_them() {
        assert_eq!(address("r", "line/1%", "t"), "r/line%2F1%25/t");
        assert_eq!(address("r", "a\nb", "t"), "r/a%0Ab/t");
    }

    #[test]
    fn cells_become_json_values_without_guessing() {
        assert_eq!(payload(Kind::Int, "42", false), b"42");
        assert_eq!(payload(Kind::Number, "12.50", false), b"12.50");
        assert_eq!(payload(Kind::Float, "NaN", false), b"\"NaN\"");
        assert_eq!(payload(Kind::Bool, "t", false), b"true");
        assert_eq!(payload(Kind::Text, "7.5", false), b"\"7.5\"");
        assert_eq!(payload(Kind::Text, "7.5", true), b"7.5");
        assert_eq!(payload(Kind::Text, "hot \"x\"", true), br#""hot \"x\"""#);
    }

    #[test]
    fn times_from_every_dialect_read_as_utc_millis() {
        assert_eq!(millis("2026-11-21 10:00:00+00"), Some(1_795_255_200_000));
        assert_eq!(
            millis("2026-11-21 11:00:00.5+01:00"),
            Some(1_795_255_200_500)
        );
        assert_eq!(millis("2026-11-21 10:00:00"), Some(1_795_255_200_000));
        assert_eq!(millis("2026-11-21"), Some(1_795_219_200_000));
        assert_eq!(millis("yesterday"), None);
    }
}
