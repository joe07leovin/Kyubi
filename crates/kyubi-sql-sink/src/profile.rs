//! Reviewed data profiles over existing sink transports. No vendor registry or engine code.
use super::{Connect, Database, Documents, Driver, Error, Row, failure};
use crate::values::{Binder, Param};
use async_trait::async_trait;
use kyubi_adapter_contract::{
    adapter::{AdapterManifest, EntryPoint, PackageFile},
    adapter_versions::Compatibility,
    connection_setup::{SetupAdapter, SetupDraft, SetupField},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroUsize,
    path::{Path, PathBuf},
};
/// SQL lifecycle and row statements supplied by a reviewed profile.
#[derive(Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SqlPlan {
    /// The target a row format names its column types for (`[native.<target>]`); none: this
    /// plan writes no format rows (an output that writes them refuses to open without it).
    #[serde(default)]
    pub row_target: Option<String>,
    /// Optional wire contract for storing independently sealed rules evidence.
    pub rules_evidence: Option<SealedContract>,
    /// Maximum catalog JSON bytes accepted before parsing destination metadata.
    pub catalog_bytes: Option<NonZeroUsize>,
    /// Maximum physical identifier bytes, supplied by the SQL family profile.
    pub identifier_bytes: Option<NonZeroUsize>,
    /// Read-only query returning visible table names as a JSON array.
    pub catalog_tables: Option<String>,
    /// Read-only query returning unique/primary column sets as JSON arrays.
    pub catalog_keys: Option<String>,
    /// Read-only catalog query, returning a JSON array of column name/type pairs.
    pub catalog_columns: Option<String>,
    /// Dialect aliases used when comparing catalog types with declared SQL types.
    #[serde(default)]
    pub catalog_aliases: BTreeMap<String, String>,
    /// Explicit widening relationships, indexed by the expected base type.
    #[serde(default)]
    pub catalog_widening: BTreeMap<String, Vec<String>>,
    /// Evidence columns supplied by this profile, validated when all tables preexist.
    #[serde(default)]
    pub evidence_columns: BTreeMap<String, String>,
    /// Read-only permission query returning 1 when UPDATE is granted on the bound table name.
    pub update_permission: Option<String>,
    /// Session settings that are safe without schema creation privileges.
    #[serde(default)]
    pub prepare_existing: Vec<String>,
    /// Query which actually reports the connected peer's version.
    pub version_query: String,
    /// Optional capture group one selecting a version from a reported banner.
    pub version_pattern: Option<String>,
    /// Idempotent schema/session preparation statements.
    pub prepare: Vec<String>,
    /// Dialect-owned idempotent creation template for layout-selected context tables.
    pub context_prepare: Option<String>,
    /// Creation template for a current table (one row per identity) over `{current_table}`,
    /// `{current_definitions}`, `{current_keys}` and `{current_references}`; absent: none.
    #[serde(default)]
    pub context_current_prepare: Option<String>,
    /// One FOREIGN KEY clause over `{columns}`, `{target}` and `{target_columns}`.
    #[serde(default)]
    pub context_reference: Option<String>,
    /// A per-kind view over `{view}`, `{current_table}`, `{column}` and `{kind}` (a literal).
    #[serde(default)]
    pub context_kind_view: Option<String>,
    /// Statements adding the readings table's FOREIGN KEY to the point register, over
    /// `{readings}`, `{name}`, `{columns}`, `{target}`, `{target_columns}`; rows already there
    /// are not checked. Empty: no readings link.
    #[serde(default)]
    pub context_readings_reference: Vec<String>,
    /// A query answering 0 when that key is not there yet; absent when the statements check.
    #[serde(default)]
    pub context_readings_reference_exists: Option<String>,
    /// Rename a table, keeping its rows (`{from}`, `{to}`): how a signed contract's new table
    /// name is taken. Absent: such a contract is refused while the old table is there.
    #[serde(default)]
    pub rename_table: Option<String>,
    /// Words this database refuses as a table name (a contract naming one is refused).
    #[serde(default)]
    pub reserved_words: Vec<String>,
    /// A history table's FOREIGN KEY to an identity table, added to a table that may already
    /// hold rows without checking them (`{table}`, `{name}`, `{columns}`, `{target}`,
    /// `{target_columns}`). Empty: history tables get none.
    #[serde(default)]
    pub context_history_reference: Vec<String>,
    /// Whether that constraint is there already (`{table}`, `{name}`): a count.
    #[serde(default)]
    pub context_history_reference_exists: Option<String>,
    /// Mark it checked once no row breaks it (`{table}`, `{name}`).
    #[serde(default)]
    pub context_history_validate: Vec<String>,
    /// "What arrived": a read-only query answering one readings row as text, newest first,
    /// over `{readings}` and `{offset}`; absent when this target is not read back.
    #[serde(default)]
    pub readings_arrived: Option<String>,
    /// Transaction begin, or absent for acknowledged individual statements.
    pub begin: Option<String>,
    /// Transaction commit; must accompany begin and rollback.
    pub commit: Option<String>,
    /// Transaction rollback; absent only with begin/commit absent.
    pub rollback: Option<String>,
    /// Row statements in their required order.
    pub put: Vec<String>,
    /// The statement writing one row of a table with its own key (a format's labels table,
    /// made by `context_current_prepare`) over `{readings}`, `{columns}` and `{values}`: a plain
    /// insert, so a row whose key is taken fails its batch, never skipped; absent: this profile
    /// writes no such table (an output whose format has one does not open).
    #[serde(default)]
    pub keyed_put: Option<String>,
    /// Zero-based history statement positions. None: legacy profile, refused for fold receipts.
    /// An explicitly empty set declares that every statement writes evidence/current state.
    pub history_put: Option<BTreeSet<usize>>,
    /// INSERT/SELECT-only statements for destination-owned evidence and readings.
    pub put_existing: Option<Vec<String>>,
    /// Existing evidence check before writes; conflicting evidence always fails.
    pub verify_before: Option<String>,
    /// Evidence readback after writes; missing/changed evidence fails.
    pub verify_after: Option<String>,
    /// A verified complete single-row write may be skipped on exact replay.
    #[serde(default)]
    pub skip_existing: bool,
    /// Logical type names mapped to reviewed SQL types by the dialect data.
    #[serde(default)]
    pub types: BTreeMap<String, String>,
    /// Type keys rendered as exact text by this destination.
    #[serde(default)]
    pub text_types: BTreeSet<String>,
    /// Literal prefix supplied by the SQL dialect (for example Unicode strings).
    #[serde(default)]
    pub string_prefix: String,
    /// Maximum readback wait for an asynchronously applied durable statement.
    #[serde(default)]
    pub verify_wait_ms: u64,
    /// Readback polling interval; positive whenever a wait is configured.
    #[serde(default)]
    pub verify_poll_ms: u64,
    /// SQL true literal for this grammar; false is declared separately.
    pub true_literal: String,
    /// SQL false literal for this grammar.
    pub false_literal: String,
    /// Exact transactional rows or the explicitly documented may-repeat case.
    pub replay: String,
    /// Far-side codes meaning a row is never accepted (exact, or a prefix ending in `*`).
    /// Anything else is "try again". Each profile names the public page its codes come from.
    #[serde(default)]
    pub refused_codes: Vec<String>,
    /// How values reach the database: bound parameters, or one declared escaping function.
    pub values: crate::values::ValuePlan,
}
/// Record contract whose envelopes the reviewed statements retain losslessly.
#[derive(Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SealedContract {
    /// Negotiated contract label.
    pub label: String,
    /// Exact wire version.
    pub version: String,
}

impl SqlPlan {
    /// The target this plan's rows are typed for (`row_target`).
    ///
    /// # Errors
    /// The plan names none: it cannot write a format's rows.
    pub fn row_target(&self) -> Result<&str, Error> {
        self.row_target.as_deref().ok_or_else(|| {
            Error::Detail("this SQL profile names no row target for its format's columns".into())
        })
    }
    fn history(&self, folded: bool) -> Result<Option<&BTreeSet<usize>>, Error> {
        if !folded {
            return Ok(None);
        }
        self.history_put.as_ref().map(Some).ok_or_else(||Error::Detail(
            "Destination profile does not classify history statements; folded evidence was not acknowledged".into()))
    }
    /// Prevent server truncation using the profile's identifier budget.
    pub fn identifiers(&self, layout: &crate::layout::Layout, base: &str) -> Result<(), Error> {
        let Some(limit) = self.identifier_bytes else {
            return Ok(());
        };
        let mut names = vec![base.to_owned(), layout.table(base)?];
        names.extend(layout.column.iter().map(|column| column.name.clone()));
        for table in &layout.context {
            names.push(table.name(base)?);
            names.extend(table.columns.values().cloned());
        }
        for lookup in layout
            .column
            .iter()
            .filter_map(|column| column.lookup.as_ref())
            .chain(
                layout
                    .context
                    .iter()
                    .flat_map(|table| table.lookups.values()),
            )
        {
            names.extend([
                lookup.table.clone(),
                lookup.key.clone(),
                lookup.natural.clone(),
            ]);
        }
        for name in names {
            if name.len() > limit.get() {
                return Err(Error::Detail(format!(
                    "SQL identifier {name} exceeds profile limit {} bytes",
                    limit.get()
                )));
            }
        }
        Ok(())
    }
    /// Whether the far side's coded answer means the row is never accepted.
    pub fn refuses(&self, error: &Error) -> bool {
        let Error::Answered { code, .. } = error else {
            return false;
        };
        code == crate::values::UNWRITABLE
            || self
                .refused_codes
                .iter()
                .any(|known| match known.strip_suffix('*') {
                    Some(prefix) => code.starts_with(prefix),
                    None => code == known,
                })
    }
}
/// A SQL-over-HTTP transport choice, independent of any server identity.
impl SqlPlan {
    /// Validate choices before a connection can run any statement.
    pub fn validate(&self) -> Result<(), Error> {
        let transactions = [
            self.begin.is_some(),
            self.commit.is_some(),
            self.rollback.is_some(),
        ];
        if self.rules_evidence.as_ref().is_some_and(|contract| {
            contract.label.trim().is_empty()
                || contract.version.trim().is_empty()
                || self.replay != "exact"
                || self.verify_before.is_none()
        }) || self.version_query.is_empty()
            || self.put.is_empty()
            || self.context_prepare.is_some()
                && (!transactions[0] || self.verify_before.is_none() || self.verify_after.is_none())
            || self.verify_wait_ms > 0 && self.verify_poll_ms == 0
            || transactions.iter().any(|v| *v != transactions[0])
            || !matches!(self.replay.as_str(), "exact" | "may-repeat")
            || self.skip_existing && (self.verify_before.is_none() || self.put.len() != 1)
            || self.replay == "exact" && (!transactions[0] || self.verify_after.is_none())
        {
            return Err(Error::Protocol);
        }
        if let Some(history) = &self.history_put
            && history.iter().any(|i| {
                *i >= self.put.len() || self.put_existing.as_ref().is_some_and(|p| *i >= p.len())
            })
        {
            return Err(Error::Protocol);
        }
        self.values.validate(&self.prepare)?;
        if let Some(pattern) = &self.version_pattern {
            regex::Regex::new(pattern).map_err(failure)?;
        }
        Ok(())
    }
    /// Normalize actual reported text, never synthesize a peer version.
    pub fn version(&self, text: &str) -> Result<String, Error> {
        if let Some(pattern) = &self.version_pattern {
            let regex = regex::Regex::new(pattern).map_err(failure)?;
            return regex
                .captures(text)
                .and_then(|c| c.get(1))
                .map(|v| v.as_str().to_owned())
                .ok_or(Error::Protocol);
        }
        text.split_whitespace()
            .next()
            .map(str::to_owned)
            .ok_or(Error::Protocol)
    }
}
/// Fill only placeholders in the original template, never re-interpret inserted data.
pub fn render(template: &str, bindings: &BTreeMap<String, String>) -> Result<String, Error> {
    render_with(template, |key| {
        bindings.get(key).cloned().ok_or(Error::Protocol)
    })
}
/// Fill each placeholder from `fill`, in template order.
pub fn render_with(
    template: &str,
    mut fill: impl FnMut(&str) -> Result<String, Error>,
) -> Result<String, Error> {
    let mut chars = template.chars().peekable();
    let mut out = String::new();
    while let Some(c) = chars.next() {
        match c {
            '{' => {
                if chars.peek() == Some(&'{') {
                    chars.next();
                    out.push('{');
                    continue;
                }
                let mut key = String::new();
                let mut closed = false;
                for c in chars.by_ref() {
                    if c == '}' {
                        closed = true;
                        break;
                    }
                    if c == '{' {
                        return Err(Error::Protocol);
                    }
                    key.push(c);
                }
                if !closed {
                    return Err(Error::Protocol);
                }
                out.push_str(&fill(&key)?);
            }
            '}' => {
                if chars.next() != Some('}') {
                    return Err(Error::Protocol);
                }
                out.push('}')
            }
            _ => out.push(c),
        }
    }
    Ok(out)
}
/// One row's scalar values by placeholder name. They are values, never identifiers.
pub fn row_values(row: &Row) -> Result<BTreeMap<String, crate::values::Param>, Error> {
    use crate::values::Param;
    let mut fields = BTreeMap::from([
        ("log".into(), Param::Text(row.log.clone())),
        ("position".into(), Param::Text(row.position.clone())),
        ("evidence".into(), Param::Text(row.evidence.clone())),
    ]);
    let sequence = row.position.parse::<u64>().map_err(failure)?;
    fields.insert(
        "sequence_key".into(),
        Param::Integer(i64::from_be_bytes(sequence.to_be_bytes())),
    );
    Ok(fields)
}
fn layout_bindings(
    layout: &crate::layout::Layout,
    table: &str,
    plan: &SqlPlan,
) -> Result<BTreeMap<String, String>, Error> {
    use crate::layout::Field;
    let log = layout.key(Field::EvidenceLog)?.to_owned();
    let position = layout.key(Field::EvidencePosition)?.to_owned();
    Ok(BTreeMap::from([
        ("table".into(), super::table(table)?.into()),
        ("readings".into(), layout.table(table)?),
        ("columns".into(), layout.names()),
        ("definitions".into(), layout.definitions(&plan.types)?),
        ("keys".into(), format!("{log},{position}")),
        ("identity_log".into(), log),
        ("identity_position".into(), position),
    ]))
}
/// One statement plan wraps the same wire driver, without a second vendor adapter.
pub struct Planned<D> {
    driver: D,
    plan: SqlPlan,
    table: String,
    layout: crate::layout::Layout,
    /// The reviewed layout, kept as the proposal a signed contract's lines reshape.
    proposal: crate::layout::Layout,
    /// The lines the layout was last reshaped by.
    lines: Vec<kyubi_adapter_contract::adapter_sink::MappedLine>,
    /// Channels in the point register, as committed (log, channel): a reading of one of them
    /// sends no register write. Bounded by the site's configured channels.
    registered: std::collections::BTreeSet<(String, String)>,
    /// Channels registered in the open transaction; counted only once it commits.
    registering: std::collections::BTreeSet<(String, String)>,
    /// The signed contract's table names; none keeps the layout's own.
    names: crate::names::Names,
    /// The layout as the lines reshape it, before names: what the tables were called.
    own: crate::layout::Layout,
    /// Tables already under their contract name this session (bounded by the contract).
    moved: BTreeSet<String>,
    /// History foreign keys in place this session (bounded by the contract).
    linked: BTreeSet<String>,
    /// What adding a foreign key found and left as it was (one per constraint), shown first in
    /// what arrived.
    reports: Vec<String>,
    /// The output's writer: the write profile its `format` names, the only place a row is built.
    writer: kyubi_clr::writer::Writer,
    /// The tables its rows are written to.
    rows: crate::rows::RowTables,
    /// Each measured channel's measure, by point id: its label and when that label took effect.
    measures: BTreeMap<String, kyubi_clr::measures::Measured>,
}
impl<D: Driver> Planned<D> {
    /// Capture the table binding and immutable data plan.
    pub fn new(
        driver: D,
        plan: SqlPlan,
        settings: &SetupDraft,
        writer: kyubi_clr::writer::Writer,
    ) -> Result<Self, Error> {
        plan.validate()?;
        Self::with_layout(
            driver,
            plan,
            crate::layout::Layout::selected(settings)?,
            settings.values.get("table").ok_or(Error::Protocol)?,
            writer,
        )
    }
    /// Compose an already reviewed layout and an open writer with an injected driver (also used
    /// by the shared suite).
    pub fn with_layout(
        mut driver: D,
        plan: SqlPlan,
        layout: crate::layout::Layout,
        base: &str,
        writer: kyubi_clr::writer::Writer,
    ) -> Result<Self, Error> {
        plan.validate()?;
        let rows = crate::rows::RowTables::new(writer.profile(), plan.row_target()?, &plan, base)?;
        if plan.values.bound() && driver.parameters().is_none() {
            return Err(Error::Detail(
                "SQL profile binds values but this transport cannot; declare escaped values".into(),
            ));
        }
        crate::context_layout::validate(&layout)?;
        // The plant model's tables are written from the format's own model rows.
        if (layout.derive.is_some() || !layout.context.is_empty()) && !writer.writes_model() {
            return Err(Error::Detail(format!(
                "this layout keeps the plant model's tables and format {} writes no plant-model rows",
                writer.profile().cite()
            )));
        }
        // What the layout's upgrade path took out, said once here and first in what arrived.
        for said in &layout.carried {
            eprintln!("{said}");
        }
        Ok(Self {
            driver,
            plan,
            proposal: layout.clone(),
            own: layout.clone(),
            lines: Vec::new(),
            names: Default::default(),
            moved: Default::default(),
            linked: Default::default(),
            reports: Vec::new(),
            layout,
            table: super::table(base)?.into(),
            registered: Default::default(),
            registering: Default::default(),
            writer,
            rows,
            measures: BTreeMap::new(),
        })
    }
    /// What the writer writes of each channel's measure: its number and label in every reading,
    /// and, where the format has a labels table, the number each label that table does not hold
    /// as its meaning and language's newest yet is written under (after that newest), read from
    /// the table now. Two hosts that read the same newest number both take the next: the table's
    /// key refuses the second's row, its batch fails, and it opens again and reads anew.
    async fn numbered(&mut self) -> Result<kyubi_clr::measures::Measures, Error> {
        use kyubi_clr::{measures::Measures, output::Part};
        let measures = Measures::new(self.measures.clone());
        let Some(table) = self.rows.labels().cloned() else {
            return Ok(measures);
        };
        let column = |part: Part| {
            table.column(part).map(str::to_owned).ok_or_else(|| {
                Error::Detail(format!(
                    "{}: the format writes no {part:?} there",
                    table.name
                ))
            })
        };
        let (concept, language, sequence, label, source) = (
            column(Part::Measure)?,
            column(Part::MeasureLanguage)?,
            column(Part::LabelSequence)?,
            column(Part::MeasureLabel)?,
            column(Part::MeasureLabelSource)?,
        );
        let name = table.name.clone();
        let mut numbers = BTreeMap::new();
        for measured in self.measures.values() {
            let key = measured.key();
            if numbers.contains_key(&key) {
                continue;
            }
            // The meaning and language, bound once per place they are named. Each answer is
            // text in every dialect (CONCAT, CASE), as a profile's queries answer.
            let of = |b: &mut Binder<'_>| -> Result<String, Error> {
                Ok(format!(
                    "{concept}={} AND {language}={}",
                    b.value(Param::Unsigned(u64::from(key.0.get())))?,
                    b.value(Param::Text(key.1.clone()))?
                ))
            };
            let mut b = Binder::new(&self.plan);
            let newest = format!(
                "SELECT CONCAT('', MAX({sequence})) FROM {name} WHERE {}",
                of(&mut b)?
            );
            let newest: u64 = match self.driver.query(&newest, &b.params).await? {
                Some(n) if !n.trim().is_empty() => n.trim().parse().map_err(|_| {
                    Error::Detail(format!("{name}: the newest label number {n} is no number"))
                })?,
                _ => 0,
            };
            if newest > 0 {
                let mut b = Binder::new(&self.plan);
                let held = format!(
                    "SELECT CASE WHEN COUNT(*)>0 THEN '1' ELSE '0' END FROM {name} WHERE {} AND \
                     {sequence}={} AND {label}={} AND {source}={}",
                    of(&mut b)?,
                    b.value(Param::Unsigned(newest))?,
                    b.value(Param::Text(measured.label.text.clone()))?,
                    b.value(Param::Text(measured.source()))?,
                );
                if self.driver.query(&held, &b.params).await?.as_deref() == Some("1") {
                    // Held already as the newest: nothing new, no number taken.
                    numbers.insert(key, None);
                    continue;
                }
            }
            numbers.insert(key, Some(newest.saturating_add(1)));
        }
        let version = Measures::version_of(self.measures.values().map(|m| &m.label));
        Ok(measures.numbered(
            numbers
                .into_iter()
                .filter_map(|(key, number)| Some((key, number?)))
                .collect(),
            version,
        ))
    }
    /// The statement that makes `table` from the SQL profile: a table keyed by its own key (a
    /// labels table) as a keyed table is made (`context_current_prepare`), any other by the
    /// `prepare` statements naming `{readings}`.
    fn table_statements(&self, table: &crate::rows::RowTable) -> Result<Vec<String>, Error> {
        let mut bindings = self.base()?;
        bindings.extend(self.rows.bindings(table)?);
        if table.keyed() {
            let template = self.plan.context_current_prepare.as_ref().ok_or_else(|| {
                Error::Detail(format!(
                    "this database profile cannot make {}, a table keyed by its own key",
                    table.name
                ))
            })?;
            return Ok(vec![render(template, &bindings)?]);
        }
        self.plan
            .prepare
            .iter()
            .filter(|sql| sql.contains("{readings}"))
            .map(|sql| render(sql, &bindings))
            .collect()
    }
    async fn confirm_context(
        &mut self,
        layout: &crate::layout::Layout,
        row: &Row,
    ) -> Result<(), Error> {
        for (sql, params) in
            crate::context_layout::confirmations(layout, &self.table, &self.plan, row)?
        {
            if self.driver.query(&sql, &params).await?.as_deref() != Some("1") {
                return Err(Error::Detail("Site context readback differs from the confirmed meaning; evidence was not marked sent".into()));
            }
        }
        Ok(())
    }
    /// The layout for a snapshot's schema, under the contract's names.
    fn projected(
        &self,
        schema: &BTreeMap<String, kyubi_context_contract::context_rows::Definition>,
    ) -> Result<crate::layout::Layout, Error> {
        Ok(self
            .names
            .apply(&self.layout.project(schema)?, Some(&self.layout)))
    }
    /// Whether a table is there (its catalog lists columns for it).
    async fn exists(&mut self, table: &str) -> Result<bool, Error> {
        let query = self.plan.catalog_columns.clone().ok_or_else(|| {
            Error::Detail("this database profile cannot read its catalog to rename tables".into())
        })?;
        let mut binder = Binder::new(&self.plan);
        let value = binder.value(Param::Text(table.into()))?;
        let sql = render(&query, &BTreeMap::from([("table_name".into(), value)]))?;
        // Some catalogs answer nothing at all for a table that is not there.
        let Some(columns) = self.driver.query(&sql, &binder.params).await? else {
            return Ok(false);
        };
        if self
            .plan
            .catalog_bytes
            .is_some_and(|n| columns.len() > n.get())
        {
            return Err(Error::Detail(format!(
                "Table {table}: catalog response too large"
            )));
        }
        let columns: Vec<serde_json::Value> = if columns.trim().is_empty() {
            Vec::new()
        } else {
            serde_json::from_str(&columns).map_err(failure)?
        };
        Ok(!columns.is_empty())
    }
    /// The tables the output's format writes, by name (each `<table>_<profile table>_v<version>`).
    pub fn format_tables(&self) -> Vec<String> {
        self.rows.tables().iter().map(|t| t.name.clone()).collect()
    }
    /// A site-owned database is never changed by Kyubi: every table this output writes (the
    /// evidence table and each table of its format) is made by the site first, from the very
    /// statements a database Kyubi owns is prepared with. One that is not there and the output
    /// does not open, naming every missing table and the statements that make them
    /// (docs/tutorials/adapter-native-postgres.md, "A site-owned database").
    async fn site_tables(&mut self) -> Result<(), Error> {
        let base = self.base()?;
        let mut missing = Vec::new();
        let mut make = Vec::new();
        if !self.exists(&self.table.clone()).await? {
            missing.push(self.table.clone());
            for sql in self.plan.prepare.iter().filter(|sql| {
                !self.plan.prepare_existing.contains(sql) && !sql.contains("{readings}")
            }) {
                make.push(render(sql, &base)?);
            }
        }
        for table in self.rows.tables().to_vec() {
            if self.exists(&table.name).await? {
                continue;
            }
            make.extend(self.table_statements(&table)?);
            missing.push(table.name);
        }
        if missing.is_empty() {
            return Ok(());
        }
        Err(Error::Detail(format!(
            "Tables {} are not there: on a site-owned database the site makes this output's tables first. Make them with: {}",
            missing.join(", "),
            make.join("; ")
        )))
    }
    /// Bring each named table to its contract name: renamed from what it was called, so every
    /// row stays (never dropped, never copied); a table already under its name is left alone.
    /// Two tables, old and new, both there: the new one is used and the old one kept as it is.
    async fn move_tables(
        &mut self,
        named: &crate::layout::Layout,
        own: &crate::layout::Layout,
    ) -> Result<(), Error> {
        for (role, new, was) in self.names.moves(named, own, &self.table)? {
            if self.moved.contains(&new) {
                continue;
            }
            if !self.exists(&new).await? {
                for old in was {
                    if self.exists(&old).await? {
                        let template = self.plan.rename_table.clone().ok_or_else(|| {
                            Error::Detail(format!(
                                "{role}: this database profile cannot rename {old} to {new}"
                            ))
                        })?;
                        let sql = render(
                            &template,
                            &BTreeMap::from([("from".into(), old), ("to".into(), new.clone())]),
                        )?;
                        self.driver.statement(&sql).await?;
                        break;
                    }
                }
            }
            self.moved.insert(new);
        }
        Ok(())
    }
    /// The history tables' FOREIGN KEY constraints, once each: identities already in the table
    /// are filled in first; rows already there that would break a reference are counted and
    /// reported, never deleted (the constraint then holds for new rows only).
    async fn link(&mut self, layout: &crate::layout::Layout) -> Result<(), Error> {
        let links = crate::context_layout::foreign_keys(layout, &self.table, &self.plan)?;
        let mut missing = Vec::new();
        for step in crate::context_layout::link_plans(&links, &self.plan)? {
            if self.linked.contains(&step.name) {
                continue;
            }
            let there = match &step.exists {
                Some(query) => self
                    .driver
                    .scalar(query)
                    .await?
                    .is_some_and(|n| n.trim() != "0"),
                None => false,
            };
            if there {
                self.linked.insert(step.name);
            } else {
                missing.push(step);
            }
        }
        // Every identity table filled from the rows already there before any constraint.
        for step in &missing {
            if let Some(sql) = &step.backfill {
                self.driver.statement(sql).await?;
            }
        }
        for step in missing {
            for sql in &step.add {
                self.driver.statement(sql).await?;
            }
            let broken: u64 = self
                .driver
                .scalar(&step.violations)
                .await?
                .and_then(|n| n.trim().parse().ok())
                .unwrap_or(0);
            if broken > 0 {
                let why = format!(
                    "{}.{}: {broken} rows already there name an id {} never had; kept, not deleted; the foreign key holds for new rows",
                    step.table, step.column, step.target
                );
                eprintln!("{why}");
                self.reports.push(why);
            } else {
                for sql in &step.validate {
                    self.driver.statement(sql).await?;
                }
            }
            self.linked.insert(step.name);
        }
        Ok(())
    }
    /// The reading's channel, as the format writes it (never read from the record here).
    fn channel(&self, row: &Row) -> Option<String> {
        row.typed.iter().find_map(|typed| self.rows.channel(typed))
    }
    fn base(&self) -> Result<BTreeMap<String, String>, Error> {
        layout_bindings(&self.layout, &self.table, &self.plan)
    }
    /// Write each row the format writes of `row` (none for a kind it declares not sent): by
    /// `template` (the `put` statement naming `{readings}`), or, for a table with its own key (a
    /// label's), by the profile's keyed statement, so a key another host took fails the batch and
    /// is never skipped. No `template` writes only the keyed rows.
    async fn write_typed(&mut self, template: Option<&str>, row: &Row) -> Result<(), Error> {
        for typed in &row.typed {
            let table = self.rows.of(typed)?;
            let statement = if table.keyed() {
                self.plan.keyed_put.as_deref().ok_or_else(|| {
                    Error::Detail(format!(
                        "this database profile cannot write {}, a table keyed by its own key",
                        table.name
                    ))
                })?
            } else {
                match template {
                    Some(template) => template,
                    None => continue,
                }
            };
            let (sql, params) = self.bind_row(statement, row, typed)?;
            self.driver.execute(&sql, &params).await?;
        }
        Ok(())
    }
    /// Render one statement writing `typed` (a row of the format): its table's identifiers, its
    /// values in column order, the record's own values (`{log}`, `{position}`, ...) and, for a
    /// time-partitioned target, the row's own time (`{partition_ms}`).
    fn bind_row(
        &self,
        template: &str,
        row: &Row,
        typed: &kyubi_clr::output::TypedRow,
    ) -> Result<(String, Vec<Param>), Error> {
        let mut identifiers = self.base()?;
        identifiers.extend(self.rows.bindings(self.rows.of(typed)?)?);
        let mut values = row_values(row)?;
        // The row's time is the format's time cell, else its observed time: never a made-up one.
        if let Some(time) = self.rows.time_ms(typed) {
            values.insert("partition_ms".into(), Param::Integer(time));
            if let Some(us) = time.checked_mul(1000) {
                values.insert("partition_us".into(), Param::Integer(us));
            }
        } else if template.contains("{partition_") {
            return Err(Error::Detail(format!(
                "a {} row holds no time to partition by: its time and observed-time cells are empty",
                typed.table()
            )));
        }
        let cells = self.rows.values(typed)?;
        let mut binder = Binder::new(&self.plan);
        let sql = render_with(template, |key| {
            if let Some(identifier) = identifiers.get(key) {
                return Ok(identifier.clone());
            }
            if key == "values" {
                return cells
                    .iter()
                    .map(|value| binder.value(value.clone()))
                    .collect::<Result<Vec<_>, Error>>()
                    .map(|v| v.join(","));
            }
            binder.value(values.get(key).cloned().ok_or(Error::Protocol)?)
        })?;
        Ok((sql, binder.params))
    }
    /// Render one statement of the record's own values (`{log}`, `{position}`, ...): identifiers from layout data, every value through the
    /// profile's value plan (a placeholder, or the dialect's escaping function).
    fn bind(&self, template: &str, row: &Row) -> Result<(String, Vec<Param>), Error> {
        let identifiers = self.base()?;
        let values = row_values(row)?;
        let mut binder = Binder::new(&self.plan);
        let sql = render_with(template, |key| {
            if let Some(identifier) = identifiers.get(key) {
                return Ok(identifier.clone());
            }
            binder.value(values.get(key).cloned().ok_or(Error::Protocol)?)
        })?;
        Ok((sql, binder.params))
    }
}
#[async_trait]
impl<D: Driver> Database for Planned<D> {
    fn preview(
        &self,
        lines: &[kyubi_adapter_contract::adapter_sink::MappedLine],
        row: &Row,
    ) -> Result<Vec<kyubi_adapter_contract::adapter_sink::PreviewItem>, Error> {
        // The tables [`Self::map`] would name under these lines, without moving or adding
        // anything at the target.
        let (names, _) = crate::names::Names::split(lines, &self.plan)?;
        let layout = names.apply(&self.proposal, None);
        let named = |table: &str| {
            lines
                .iter()
                .find(|l| l.part.starts_with("table:") && l.field == table)
                .map(|l| l.field.as_str())
        };
        // Shown with its values in place (the dialect's own literals), so a person reads the
        // statement the delivery sends with the values it binds.
        let mut shown = self.plan.clone();
        shown.values = crate::values::ValuePlan::Escaped {
            escape: "double-quote".into(),
            requires: Vec::new(),
        };
        let mut items = Vec::new();
        match &row.model {
            // A context set: every plant model table its delivery writes (identity, history,
            // current, register), one item per statement kind and table, in the order they are
            // sent; how many more rows of the same kind is said, not shown.
            Some(model) => {
                let projected = names.apply(&layout.project(model.schema())?, Some(&layout));
                let statements =
                    crate::context_layout::statements(&projected, &self.table, &shown, row)?;
                let mut groups: Vec<(String, String, usize)> = Vec::new();
                for (sql, _) in statements {
                    let head = head(&sql);
                    match groups.iter_mut().find(|(h, ..)| *h == head) {
                        Some((.., more)) => *more += 1,
                        None => groups.push((head, sql, 0)),
                    }
                }
                items.extend(groups.into_iter().map(|(_, sql, more)| {
                    let mut item = statement_item(&sql, named);
                    if more > 0 {
                        kyubi_sink_process::preview::push(
                            &mut item.pieces,
                            format!("-- and {more} more like it\n"),
                        );
                    }
                    item
                }));
            }
            None => {
                let id = self.channel(row);
                if let Some((sql, _)) =
                    crate::current::reading(&layout, &self.table, &shown, row, id.as_deref())?
                {
                    items.push(statement_item(&sql, named));
                }
            }
        }
        // Each row the format writes of it, column by column, as the delivery binds it.
        for typed in &row.typed {
            let table = self.rows.of(typed)?;
            let mut pieces = Vec::new();
            for ((column, _), value) in self
                .rows
                .columns(table)?
                .into_iter()
                .zip(self.rows.values(typed)?)
            {
                let text = format!(
                    "{column} = {}\n",
                    value.text().unwrap_or_else(|| "NULL".into())
                );
                match lines
                    .iter()
                    .find(|l| kyubi_sink_process::preview::column(&l.field) == column)
                {
                    Some(line) => pieces.push(kyubi_adapter_contract::adapter_sink::PreviewPiece {
                        text,
                        field: Some(line.field.clone()),
                        value: value.text(),
                    }),
                    None => kyubi_sink_process::preview::push(&mut pieces, text),
                }
            }
            for loss in typed.losses() {
                kyubi_sink_process::preview::push(
                    &mut pieces,
                    format!("no value for {}: {}\n", loss.field, loss.reason),
                );
            }
            items.push(kyubi_sink_process::preview::item(
                format!("INSERT INTO {}", table.name),
                pieces,
            ));
        }
        Ok(items)
    }
    async fn describe(
        &mut self,
        only: &[String],
    ) -> Result<Vec<kyubi_adapter_contract::adapter_sink::DescribedField>, Error> {
        crate::existing::describe(&mut self.driver, &self.plan, only).await
    }
    /// The map's logical fields as this output writes them (docs/designs/output-map-gate.md).
    /// Site-owned tables are described as they are: a field can be gone there. The rows of the
    /// format are written to tables Kyubi makes from the format itself, so a mapped field the
    /// format writes is there to be written: a column the readings table has reports its own
    /// type (a type change is still caught), one it has not yet is made on the next delivery.
    async fn describe_mapped(
        &mut self,
        only: &[String],
        lines: &[kyubi_adapter_contract::adapter_sink::MappedLine],
    ) -> Result<Vec<kyubi_adapter_contract::adapter_sink::DescribedField>, Error> {
        if self.proposal.existing || lines.is_empty() {
            return self.describe(only).await;
        }
        let readings = self.rows.readings()?.name.clone();
        let physical: std::collections::BTreeMap<String, String> = crate::existing::describe(
            &mut self.driver,
            &self.plan,
            std::slice::from_ref(&readings),
        )
        .await?
        .into_iter()
        .map(|f| (f.name, f.native))
        .collect();
        let written: BTreeSet<&str> = self
            .writer
            .profile()
            .emitted(kyubi_clr::output::Shape::Reading)
            .collect();
        let container = |l: &kyubi_adapter_contract::adapter_sink::MappedLine| {
            l.field
                .split_once('.')
                .map(|(container, _)| container.to_owned())
        };
        // The containers the format's rows are: those of the lines naming a field it writes.
        // Another container is a plant model table Kyubi makes and widens itself.
        let rows: BTreeSet<String> = lines
            .iter()
            .filter(|l| written.contains(kyubi_sink_process::preview::column(&l.field)))
            .filter_map(container)
            .collect();
        let mut seen = BTreeSet::new();
        Ok(lines
            .iter()
            .filter(|l| container(l).is_some_and(|c| only.contains(&c)))
            .filter_map(|l| {
                let column = kyubi_sink_process::preview::column(&l.field);
                if !container(l).is_some_and(|c| rows.contains(&c)) {
                    return Some(
                        kyubi_adapter_contract::adapter_sink::DescribedField::created(
                            l.field.clone(),
                        ),
                    );
                }
                // Of the row, only a field the format writes is answered, and of two lines for
                // one field only the first: what the row holds, never what a line hopes for.
                (written.contains(column) && seen.insert(column)).then(|| {
                    match physical.get(&format!("{readings}.{column}")) {
                        Some(native) => {
                            kyubi_adapter_contract::adapter_sink::DescribedField::target(
                                l.field.clone(),
                                native.clone(),
                            )
                        }
                        None => kyubi_adapter_contract::adapter_sink::DescribedField::created(
                            l.field.clone(),
                        ),
                    }
                })
            })
            .collect())
    }
    async fn arrived(
        &mut self,
        limit: std::num::NonZeroUsize,
        after: Option<String>,
    ) -> Result<
        (
            Vec<kyubi_adapter_contract::adapter_sink::ArrivedItem>,
            Option<String>,
        ),
        Error,
    > {
        let query =
            self.plan.readings_arrived.clone().ok_or_else(|| {
                Error::Detail("this SQL output cannot read back what arrived".into())
            })?;
        let skip = match after {
            Some(token) => token
                .parse::<usize>()
                .map_err(|_| Error::Detail("not a page of what arrived".into()))?,
            None => 0,
        };
        let readings = self.rows.readings()?.name.clone();
        let mut items = Vec::new();
        // What the layout's upgrade path took out, then what adding a foreign key found, first.
        if skip == 0 {
            items.extend(self.proposal.carried.iter().map(|text| {
                kyubi_adapter_contract::adapter_sink::ArrivedItem {
                    place: "layout".into(),
                    text: text.clone(),
                }
            }));
            items.extend(self.reports.iter().map(|text| {
                kyubi_adapter_contract::adapter_sink::ArrivedItem {
                    place: "foreign keys".into(),
                    text: text.clone(),
                }
            }));
        }
        // One bounded read per row: the far side answers one value per query.
        for offset in skip..skip + limit.get() {
            let sql = render(
                &query,
                &BTreeMap::from([
                    ("readings".into(), readings.clone()),
                    ("offset".into(), offset.to_string()),
                ]),
            )?;
            match self.driver.scalar(&sql).await? {
                Some(text) => items.push(kyubi_adapter_contract::adapter_sink::ArrivedItem {
                    place: readings.clone(),
                    text,
                }),
                None => return Ok((items, None)),
            }
        }
        Ok((items, Some((skip + limit.get()).to_string())))
    }
    async fn map(
        &mut self,
        lines: &[kyubi_adapter_contract::adapter_sink::MappedLine],
    ) -> Result<(), Error> {
        if lines == self.lines.as_slice() {
            return Ok(());
        }
        // The lines name the plant model's tables; the rows are the format's, never reshaped.
        let (names, _) = crate::names::Names::split(lines, &self.plan)?;
        let own = self.proposal.clone();
        let named = names.apply(&own, None);
        if names != self.names {
            self.moved.clear();
            self.linked.clear();
            self.reports.clear();
        }
        self.names = names;
        // Tables the layout lists move to their contract names before anything is created.
        self.move_tables(&named, &own).await?;
        self.own = own;
        self.layout = named;
        self.lines = lines.to_vec();
        self.prepare().await
    }
    fn measures(&mut self, measures: BTreeMap<String, kyubi_clr::measures::Measured>) {
        self.measures = measures;
    }
    async fn prepare(&mut self) -> Result<(), Error> {
        self.plan.identifiers(&self.layout, &self.table)?;
        if self.layout.existing {
            self.site_tables().await?;
        }
        crate::existing::validate(&mut self.driver, &self.plan, &self.layout, &self.table).await?;
        for table in &self.layout.context {
            if table.existing && table.history != crate::context_layout::History::AppendOnly {
                let name = table.name(&self.table)?;
                let query = self.plan.update_permission.as_ref().ok_or_else(|| {
                    Error::Detail(format!(
                        "Table {name} requires UPDATE permission; profile has no permission check"
                    ))
                })?;
                let mut binder = Binder::new(&self.plan);
                let placeholder = binder.value(Param::Text(name.clone()))?;
                let sql = render(query, &BTreeMap::from([("table_name".into(), placeholder)]))?;
                if self.driver.query(&sql, &binder.params).await?.as_deref() != Some("1") {
                    return Err(Error::Detail(format!(
                        "Table {name} requires UPDATE permission for {:?}",
                        table.history
                    )));
                }
            }
        }
        let preparation = if self.layout.existing {
            &self.plan.prepare_existing
        } else {
            &self.plan.prepare
        };
        for sql in preparation.iter().filter(|sql| !sql.contains("{readings}")) {
            self.driver.statement(&render(sql, &self.base()?)?).await?;
        }
        // The format's rows are in tables drawn from the format: a statement of `prepare` naming
        // `{readings}` makes each of them. A site-owned database is never changed by Kyubi: there
        // each is there already ([`Self::site_tables`]).
        let tables = self.rows.tables().to_vec();
        for table in &tables {
            if self.layout.existing {
                continue;
            }
            for sql in self.table_statements(table)? {
                self.driver.statement(&sql).await?;
            }
        }
        // Context tables Kyubi creates are made with the first snapshot (preflight), under the
        // names the contract in force gives them: made here, before the contract's lines
        // arrive, they would come back under their old names after every restart.
        let mut ahead = self.layout.clone();
        ahead.context.retain(|t| t.existing);
        ahead.identities.clear();
        for sql in crate::context_layout::prepare(&ahead, &self.table, &self.plan)? {
            self.driver.statement(&sql).await?;
        }
        // The readings' FOREIGN KEY to the point register, once: by the row's log and point id.
        let readings = self.rows.readings()?;
        if let (Some(log), Some(point)) = (self.rows.log_column(), &readings.point)
            && let Some((exists, statements)) = crate::current::readings_reference(
                &self.layout,
                &self.table,
                &self.plan,
                &readings.name,
                &format!("{log},{point}"),
            )?
        {
            let there = match exists {
                Some(query) => self
                    .driver
                    .scalar(&query)
                    .await?
                    .is_some_and(|n| n.trim() != "0"),
                None => false,
            };
            if !there {
                for sql in statements {
                    self.driver.statement(&sql).await?;
                }
            }
        }
        // Each reading's measure, and each label the labels table does not hold yet, numbered
        // from what it holds now: written by the format, beside the first reading of it.
        let measures = self.numbered().await?;
        self.writer = self.writer.clone().measuring(measures);
        Ok(())
    }
    async fn preflight(&mut self, row: &Row) -> Result<(), Error> {
        if let Some(model) = &row.model {
            let layout = self.projected(model.schema())?;
            // Tables derived from the schema move to their contract names first.
            let own = self.own.project(model.schema())?;
            self.move_tables(&layout, &own).await?;
            crate::existing::validate(&mut self.driver, &self.plan, &layout, &self.table).await?;
            for sql in crate::context_layout::prepare(&layout, &self.table, &self.plan)? {
                self.driver.statement(&sql).await?;
            }
            // Views name kinds a snapshot brings; DDL stays outside the transaction.
            for sql in crate::current::views(&layout, &self.table, &self.plan, model)? {
                self.driver.statement(&sql).await?;
            }
            self.link(&layout).await?;
        }
        Ok(())
    }
    async fn begin(&mut self) -> Result<(), Error> {
        self.registering.clear();
        if let Some(sql) = &self.plan.begin {
            self.driver.statement(sql).await?;
        }
        Ok(())
    }
    async fn put(&mut self, row: &Row) -> Result<(), Error> {
        let _ = self.plan.history(row.folded)?;
        let layout = if let Some(model) = &row.model {
            self.projected(model.schema())?
        } else {
            self.layout.clone()
        };
        crate::existing::validate(&mut self.driver, &self.plan, &layout, &self.table).await?;
        crate::site_mapping::validate_row(&mut self.driver, &self.plan, &layout, &self.rows, row)
            .await?;
        if let Some(query) = &self.plan.verify_before
            && let Some(existing) = {
                let (sql, params) = self.bind(query, row)?;
                self.driver.query(&sql, &params).await?
            }
        {
            if existing != row.evidence {
                return Err(Error::Protocol);
            }
            if self.plan.skip_existing || self.plan.context_prepare.is_some() {
                // Replaying confirmed evidence also fills newly selected context tables.
                for (sql, params) in
                    crate::context_layout::statements(&layout, &self.table, &self.plan, row)?
                {
                    self.driver.execute(&sql, &params).await?;
                }
                self.confirm_context(&layout, row).await?;
                // A label this record carries that the labels table does not hold yet (it is
                // first in this output's delivery, the record itself written before): written
                // now, never lost with the replay.
                return self.write_typed(None, row).await;
            }
        }
        for (sql, params) in
            crate::context_layout::statements(&layout, &self.table, &self.plan, row)?
        {
            self.driver.execute(&sql, &params).await?;
        }
        self.confirm_context(&layout, row).await?;
        // The reading's channel in the point register first: the reading refers to it. Once a
        // channel is committed there, its readings send nothing more.
        let id = self.channel(row);
        let channel = id.clone().map(|id| (row.log.clone(), id));
        if channel
            .as_ref()
            .is_none_or(|c| !self.registered.contains(c) && !self.registering.contains(c))
            && let Some((sql, params)) =
                crate::current::reading(&self.layout, &self.table, &self.plan, row, id.as_deref())?
        {
            self.driver.execute(&sql, &params).await?;
            self.registering.extend(channel);
        }
        let history = self.plan.history(row.folded)?.cloned();
        let statements = if self.layout.existing {
            self.plan.put_existing.as_ref().unwrap_or(&self.plan.put)
        } else {
            &self.plan.put
        }
        .clone();
        for (index, template) in statements.iter().enumerate() {
            // A statement naming `{readings}` writes each row the format writes of this record
            // (none for a kind it declares not sent): the format decides, never this plan.
            if template.contains("{readings}") {
                self.write_typed(Some(template), row).await?;
                continue;
            }
            if history.as_ref().is_some_and(|set| set.contains(&index)) {
                continue;
            }
            let (sql, params) = self.bind(template, row)?;
            self.driver.execute(&sql, &params).await?;
        }
        if let Some(query) = &self.plan.verify_after {
            let (query, params) = self.bind(query, row)?;
            let deadline = tokio::time::Instant::now()
                + std::time::Duration::from_millis(self.plan.verify_wait_ms);
            loop {
                match self.driver.query(&query, &params).await? {
                    Some(value) if value == row.evidence => break,
                    Some(_) => return Err(Error::Protocol),
                    None if tokio::time::Instant::now() < deadline => {
                        tokio::time::sleep(std::time::Duration::from_millis(
                            self.plan.verify_poll_ms,
                        ))
                        .await;
                    }
                    None => return Err(Error::Protocol),
                }
            }
        }
        Ok(())
    }
    async fn commit(&mut self) -> Result<(), Error> {
        if let Some(sql) = &self.plan.commit {
            self.driver.statement(sql).await?;
        }
        self.registered.append(&mut self.registering);
        Ok(())
    }
    async fn rollback(&mut self) {
        // Nothing this transaction registered is known to be there.
        self.registering.clear();
        if let Some(sql) = &self.plan.rollback {
            let _ = self.driver.statement(sql).await;
        }
    }
    fn refused(&self, error: &Error) -> bool {
        self.plan.refuses(error)
    }
    fn rows(
        &self,
        envelopes: &[kyubi_core::Envelope],
    ) -> Result<Option<kyubi_clr::writer::Batch<kyubi_clr::output::TypedRow>>, Error> {
        self.writer
            .rows(envelopes)
            .map(Some)
            .map_err(|e| Error::Detail(e.to_string()))
    }
    fn model(
        &self,
        envelopes: &[kyubi_core::Envelope],
    ) -> Result<Option<kyubi_clr::writer::Batch<kyubi_clr::output::ModelSet>>, Error> {
        self.writer
            .model(envelopes)
            .map(Some)
            .map_err(|e| Error::Detail(e.to_string()))
    }
    fn confirmed(&mut self, envelopes: &[kyubi_core::Envelope]) -> Result<(), Error> {
        let rows = self
            .writer
            .rows(envelopes)
            .map_err(|e| Error::Detail(e.to_string()))?;
        let model = self
            .writer
            .model(envelopes)
            .map_err(|e| Error::Detail(e.to_string()))?;
        self.writer.commit_with_model(&rows, &model);
        Ok(())
    }
    fn lost(&mut self) -> Option<kyubi_adapter_contract::adapter_sink::Lost> {
        self.writer.lost()
    }
    fn contract(&mut self, cited: Option<&str>) {
        self.writer.contract(cited);
    }
    fn resume(&mut self, in_force: &kyubi_core::Envelope) {
        self.writer.resume(in_force);
    }
}
/// A statement's verb and table (`INSERT INTO assets_history`): where its preview goes.
fn head(sql: &str) -> String {
    let words: Vec<&str> = sql.split_whitespace().take(3).collect();
    match words.as_slice() {
        ["INSERT", "INTO", table, ..] | ["DELETE", "FROM", table, ..] => {
            format!("{} {} {}", words[0], words[1], table.trim_end_matches('('))
        }
        [verb, table, ..] => format!("{verb} {table}"),
        _ => sql.chars().take(64).collect(),
    }
}
/// One statement as a preview item, its table marked with the contract line naming it.
fn statement_item<'a>(
    sql: &str,
    named: impl Fn(&str) -> Option<&'a str>,
) -> kyubi_adapter_contract::adapter_sink::PreviewItem {
    let place = head(sql);
    let table = place.rsplit(' ').next().unwrap_or_default().to_owned();
    kyubi_sink_process::preview::item(
        place,
        crate::mapped::preview::statement(sql, &table, named(&table)),
    )
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Definition {
    base: String,
    id: String,
    label: String,
    description: String,
    namespace: String,
    version: String,
    defaults: BTreeMap<String, String>,
    #[serde(default)]
    remove_fields: Vec<String>,
    #[serde(default)]
    fields: Vec<SetupField>,
    compatibility: Compatibility,
    /// Complete override when Reference fields change; otherwise inherit base declaration data.
    credentials: Option<Vec<kyubi_credentials::CredentialDeclaration>>,
    sql: SqlPlan,
}
/// Captured profile bytes and their derived metadata, owned for the process lifetime.
pub struct Profile {
    definition: Definition,
    raw: Vec<u8>,
    setup: String,
    versions: String,
    delivery: String,
    rating: String,
    credentials: String,
}
impl Profile {
    /// Read an explicit package-assembly input, never an installed runtime path.
    pub fn load(base: &Documents<'_>, path: &Path, limit: NonZeroUsize) -> Result<Self, String> {
        let raw = kyubi_fs::read_bounded(path, limit)
            .map_err(|_| "Cannot read bounded assembly profile")?;
        Self::from_default(
            base,
            std::str::from_utf8(&raw).map_err(|_| "Profile must be UTF-8")?,
            limit,
        )
    }
    /// Decode only through the standard reviewed runtime document API.
    pub fn from_default(
        base: &Documents<'_>,
        default: &str,
        limit: NonZeroUsize,
    ) -> Result<Self, String> {
        let text = kyubi_sink_process::data::text("profile.toml", default)?;
        if text.len() > limit.get() {
            return Err("Profile exceeds its byte budget".into());
        }
        let raw = text.into_bytes();
        let definition: Definition = kyubi_sink_process::data::toml(
            "profile.toml",
            std::str::from_utf8(&raw).map_err(|_| "Profile must be UTF-8")?,
        )
        .map_err(|_| "Invalid profile data")?;
        let mut setup: SetupAdapter = kyubi_sink_process::data::toml("setup.toml", base.setup)?;
        if definition.base != setup.id {
            return Err("Profile requires another generic sink".into());
        }
        definition
            .sql
            .validate()
            .map_err(|_| "Invalid statement plan")?;
        definition
            .compatibility
            .validate()
            .map_err(|error| error.to_string())?;
        setup.id = definition.id.clone();
        setup.label = definition.label.clone();
        setup.description = definition.description.clone();
        setup
            .fields
            .retain(|f| !definition.remove_fields.contains(&f.id));
        for field in &definition.fields {
            if setup.fields.iter().any(|f| f.id == field.id) {
                return Err("Profile repeats a setup field".into());
            }
            setup.fields.push(field.clone());
        }
        for (key, value) in &definition.defaults {
            let field = setup
                .fields
                .iter_mut()
                .find(|f| &f.id == key)
                .ok_or("Profile default has no declared field")?;
            field.default = Some(value.clone());
        }
        let setup = toml::to_string(&setup).map_err(|_| "Cannot capture profile descriptor")?;
        let versions = toml::to_string(&definition.compatibility)
            .map_err(|_| "Cannot capture compatibility")?;
        let credentials = match &definition.credentials {
            Some(credentials) => toml::to_string(&super::CredentialFile {
                credentials: credentials.clone(),
            })
            .map_err(|_| "Cannot encode credential declarations")?,
            None => base.credentials.to_owned(),
        };
        let captured = Self {
            definition,
            raw,
            setup,
            versions,
            delivery: base.delivery.into(),
            rating: base.rating.into(),
            credentials,
        };
        let docs = captured.documents();
        if captured.plan().verify_wait_ms > docs.delivery()?.ack_timeout_ms.get() {
            return Err("Readback exceeds delivery budget".into());
        }
        docs.credential_requirements()?;
        docs.declaration()?.initial_draft()?;
        Ok(captured)
    }
    /// Exact bytes included in the reviewed package inventory.
    pub fn bytes(&self) -> &[u8] {
        &self.raw
    }
    /// Generic package identity required by this data file.
    pub fn base(&self) -> &str {
        &self.definition.base
    }
    /// The captured statement/transport choices.
    pub fn plan(&self) -> &SqlPlan {
        &self.definition.sql
    }
    /// Borrow the owned descriptor without leaking its strings.
    pub fn documents(&self) -> Documents<'_> {
        Documents {
            sql: None,
            setup: &self.setup,
            credentials: &self.credentials,
            versions: &self.versions,
            delivery: &self.delivery,
            rating: &self.rating,
            namespace: &self.definition.namespace,
            describes: false,
            writes_lines: true,
        }
    }
    /// Emit a native manifest inventorying both executable and exact profile bytes.
    pub fn manifest(
        &self,
        path: String,
        hash: String,
        bytes: u64,
    ) -> Result<AdapterManifest, String> {
        use sha2::{Digest, Sha256};
        let mut m = self.documents().manifest(path, hash, bytes)?;
        self.plan().declare_records(&mut m)?;
        m.version = self.definition.version.clone();
        m.data.insert("profile.toml".into(), "profile.toml".into());
        m.files.push(PackageFile {
            path: "profile.toml".into(),
            sha256: kyubi_core::Hash32::from_bytes(Sha256::digest(&self.raw).into()).to_string(),
            bytes: self.raw.len() as u64,
        });
        if let EntryPoint::Native { arguments, .. } = &mut m.entry {
            *arguments = vec!["--profile-relative".into(), "profile.toml".into()];
        }
        Ok(m)
    }
    /// Package the existing executable and data for normal review/install.
    pub fn package(
        &self,
        executable: &Path,
        directory: &Path,
        name: String,
        hash: String,
        bytes: u64,
    ) -> Result<(), String> {
        if Path::new(&name).components().count() != 1
            || !matches!(
                Path::new(&name).components().next(),
                Some(std::path::Component::Normal(_))
            )
            || matches!(name.as_str(), "adapter.toml" | "profile.toml")
        {
            return Err("Artifact must be a package executable filename".into());
        }
        let manifest = self.manifest(name.clone(), hash, bytes)?;
        std::fs::create_dir(directory).map_err(|_| "Package directory must be new")?;
        std::fs::copy(executable, directory.join(name))
            .map_err(|_| "Cannot copy generic executable")?;
        kyubi_fs::save(&directory.join("profile.toml"), &self.raw)
            .map_err(|_| "Cannot copy profile")?;
        kyubi_fs::save(
            &directory.join("adapter.toml"),
            toml::to_string(&manifest)
                .map_err(|_| "Cannot encode profile manifest")?
                .as_bytes(),
        )
        .map_err(|_| "Cannot write profile manifest".to_owned())
    }
}
/// Capture startup-only profile arguments; installed paths are relative to the executable.
pub fn arguments(args: &[String]) -> Result<(Option<PathBuf>, &[String]), String> {
    if args
        .first()
        .is_some_and(|a| a == "--profile" || a == "--profile-relative")
    {
        let file = args.get(1).ok_or("Missing profile file")?;
        let path = if args[0] == "--profile-relative" {
            let p = Path::new(file);
            if p.components().count() != 1
                || !matches!(p.components().next(), Some(std::path::Component::Normal(_)))
            {
                return Err("Installed profile must be a package filename".into());
            }
            std::env::current_exe()
                .map_err(|_| "Cannot locate generic executable")?
                .parent()
                .ok_or("Missing package directory")?
                .join(p)
        } else {
            file.into()
        };
        Ok((Some(path), &args[2..]))
    } else {
        Ok((None, args))
    }
}
/// What every SQL output on the shared runner declares beside its documents' manifest, whichever
/// way its binary starts: a package that reads its own catalog, or whose own backend describes
/// (`Documents::describes`), describes its target (its contract is checked before each batch); each writes from its contract's lines and shows what
/// it would send; one whose plan reads its table back (or that has no plan) shows what arrived.
///
/// # Errors
/// The SQL plan does not read, or the manifest has no sink declaration.
pub fn declare(
    profiled: bool,
    docs: &Documents<'_>,
    m: &mut kyubi_adapter_contract::adapter::AdapterManifest,
    context: bool,
) -> Result<(), String> {
    if !profiled
        && match docs.sql_plan()? {
            Some(plan) => plan.catalog_columns.is_some(),
            None => docs.describes,
        }
    {
        kyubi_sink_process::package::enable_describe(m)?;
    }
    if profiled || docs.writes_lines {
        kyubi_sink_process::package::enable_mapped(m)?;
    }
    kyubi_sink_process::package::enable_preview(m)?;
    if docs
        .sql_plan()?
        .is_none_or(|plan| plan.readings_arrived.is_some())
    {
        kyubi_sink_process::package::enable_arrived(m)?;
    }
    if context
        && !m.sink.as_ref().is_some_and(|s| {
            s.capabilities
                .contains(&kyubi_adapter_contract::adapter_sink::Capability::Context)
        })
    {
        kyubi_sink_context::enable(m)?;
    }
    Ok(())
}

/// Execute common manifest/package commands, leaving the source of driver bytes unchanged.
pub fn command(
    profile: Option<&Profile>,
    docs: &Documents<'_>,
    args: &[String],
) -> Result<bool, String> {
    command_with_context(profile, docs, args, false)
}
fn command_with_context(
    profile: Option<&Profile>,
    docs: &Documents<'_>,
    args: &[String],
    context: bool,
) -> Result<bool, String> {
    if args.first().is_some_and(|a| a == "--package-manifest") {
        if args.len() != 4 {
            return Err("Expected artifact, hash and bytes".into());
        }
        let bytes = args[3].parse().map_err(|_| "Invalid artifact size")?;
        let mut m = if let Some(p) = profile {
            p.manifest(args[1].clone(), args[2].clone(), bytes)?
        } else {
            docs.manifest(args[1].clone(), args[2].clone(), bytes)?
        };
        declare(profile.is_some(), docs, &mut m, context)?;
        print!(
            "{}",
            toml::to_string(&m).map_err(|_| "Cannot encode manifest")?
        );
        return Ok(true);
    }
    if args.first().is_some_and(|a| a == "--package") {
        if args.len() != 5 {
            return Err("Expected directory, artifact, hash and bytes".into());
        }
        profile
            .ok_or("Packaging requires a data profile")?
            .package(
                &std::env::current_exe().map_err(|_| "Cannot locate executable")?,
                Path::new(&args[1]),
                args[2].clone(),
                args[3].clone(),
                args[4].parse().map_err(|_| "Invalid artifact size")?,
            )?;
        return Ok(true);
    }
    if !args.is_empty() {
        return Err("Unexpected sink arguments".into());
    }
    Ok(false)
}
/// Serve the common transactional/statement sink on an existing native transport.
pub async fn serve<D: Connect>(docs: &Documents<'_>, plan: Option<&SqlPlan>) -> Result<(), String> {
    let mut backend = super::Sql::<D>::new(docs);
    if let Some(plan) = plan {
        backend = backend.with_profile(plan.clone());
    }
    kyubi_sink_process::server::serve(
        tokio::io::stdin(),
        tokio::io::stdout(),
        &mut backend,
        docs.delivery()?,
    )
    .await
    .map_err(|_| "Sink session failed".into())
}

/// Construct a statement-capable backend without a vendor dispatch table.
pub fn backend<'a, D: Connect>(
    docs: &'a Documents<'a>,
    plan: Option<&'a SqlPlan>,
) -> Box<dyn kyubi_sink_process::server::Backend + 'a> {
    let backend = super::Sql::<D>::new(docs);
    Box::new(if let Some(p) = plan {
        backend.with_profile(p.clone())
    } else {
        backend
    })
}
/// Startup-only backend composition selected by the generic executable.
pub type BackendFactory = for<'a> fn(
    &'a Documents<'a>,
    Option<&'a SqlPlan>,
) -> Box<dyn kyubi_sink_process::server::Backend + 'a>;
/// Shared argument, package and runtime entry point for profile-capable sinks.
pub fn run_cli(
    base: &Documents<'_>,
    policy_data: &str,
    make: BackendFactory,
) -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (path, args) = arguments(&args)?;
    if path.is_some()
        && !std::env::args().any(|a| a == "--profile-relative")
        && !args
            .first()
            .is_some_and(|a| matches!(a.as_str(), "--package" | "--package-manifest"))
    {
        return Err(
            "--profile is for package assembly; review/install the package before running it"
                .into(),
        );
    }

    let policy: toml::Value = super::policy(policy_data)?;
    let limit = usize::try_from(
        policy["profile_bytes"]
            .as_integer()
            .ok_or("Missing profile byte budget")?,
    )
    .map_err(|_| "Invalid profile budget")?
    .try_into()
    .map_err(|_| "Invalid profile budget")?;
    let profile = path
        .as_ref()
        .map(|p| {
            if std::env::args().any(|a| a == "--profile-relative") {
                Profile::from_default(base, "", limit)
            } else {
                // Explicit --profile is a package assembly input, never an installed-session loader.
                Profile::load(base, p, limit)
            }
        })
        .transpose()?;
    let captured = profile.as_ref().map(Profile::documents);
    let docs = captured.as_ref().unwrap_or(base);
    // Constructing a backend does no I/O. Its declared port drives both the
    // CLI inventory and the served peer labels, including non-SQL sinks.
    let mut backend = make(docs, profile.as_ref().map(Profile::plan));
    if command_with_context(
        profile.as_ref(),
        docs,
        args,
        backend
            .speaks()
            .iter()
            .any(|peer| kyubi_sink_context::speaks().contains(peer)),
    )? {
        return Ok(());
    }
    let threads = usize::try_from(
        policy["runtime_threads"]
            .as_integer()
            .ok_or("Missing runtime threads")?,
    )
    .map_err(|_| "Invalid runtime threads")?;
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(threads)
        .enable_all()
        .build()
        .map_err(|_| "Cannot start runtime")?
        .block_on(async {
            kyubi_sink_process::server::serve(
                tokio::io::stdin(),
                tokio::io::stdout(),
                backend.as_mut(),
                docs.delivery()?,
            )
            .await
            .map_err(|_| "Sink session failed".into())
        })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    fn plan() -> SqlPlan {
        toml::from_str(
            r#"
version_query = "SELECT version()"
version_pattern = "([0-9]+[.][0-9]+[.][0-9]+)"
prepare = []
put = ["insert {values}"]
true_literal = "true"
false_literal = "false"
replay = "may-repeat"
text_types = ["signed", "unsigned", "boolean"]
[values]
mode = "escaped"
escape = "double-quote"
[types]
identity_log="TEXT"
position="TEXT"
record_kind="INT"
code="INT"
clock="BIGINT"
short_text="TEXT"
address="TEXT"
encoding="TEXT"
signed="TEXT"
unsigned="TEXT"
float="DOUBLE"
boolean="TEXT"
text="TEXT"
status="BIGINT"
timestamp="TIMESTAMP"
"#,
        )
        .unwrap()
    }
    #[test]
    fn inventory_binds_captured_profile_and_runtime_requires_bundle_local_path() {
        let base = Documents {
            credentials: "credentials=[]",
            sql: None,
            setup: r#"id="generic"
label="Generic"
description="Neutral test package"
actions=[]
[[fields]]
id="table"
label="Table"
help="Table"
required=true
max_bytes=63
default="evidence"
"#,
            delivery: include_str!("../../../connectors/native-postgres/delivery.toml"),
            versions: include_str!("../../../connectors/native-postgres/versions.toml"),
            rating: include_str!("../../../connectors/native-postgres/rating.toml"),
            namespace: "sql",
            describes: false,
            writes_lines: true,
        };
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("profile.toml");
        let text = r#"base="generic"
id="profile"
label="Profile"
description="Data only"
namespace="sql"
version="1.0.0"
[defaults]
table="evidence"
[[compatibility.speaks]]
label="server"
accepted=["1.0"]
[[compatibility.serves]]
level="server-1"
shape="rows"
[sql]
version_query="SELECT version()"
prepare=[]
put=["INSERT {values}"]
true_literal="true"
false_literal="false"
replay="may-repeat"
[sql.values]
mode="bound"
placeholder="$"
"#;
        std::fs::write(&path, text).unwrap();
        let profile = Profile::load(&base, &path, NonZeroUsize::new(text.len()).unwrap()).unwrap();
        let manifest = profile
            .manifest("adapter.exe".into(), "0".repeat(64), 1)
            .unwrap();
        assert_eq!(manifest.files.len(), 2);
        assert_eq!(manifest.data["profile.toml"], "profile.toml");
        let file = &manifest.files[1];
        assert_eq!(file.path, "profile.toml");
        assert_eq!(file.bytes, text.len() as u64);
        use sha2::{Digest, Sha256};
        assert_eq!(
            file.sha256,
            kyubi_fs::hex::encode(&Sha256::digest(text.as_bytes()))
        );
        std::fs::write(&path, "tampered").unwrap();
        assert_eq!(profile.bytes(), text.as_bytes());
        assert!(Profile::load(&base, &path, NonZeroUsize::new(1).unwrap()).is_err());
        if let EntryPoint::Native {
            arguments: args, ..
        } = manifest.entry
        {
            assert_eq!(args, ["--profile-relative", "profile.toml"]);
        } else {
            panic!("Expected native package");
        }
        assert!(arguments(&["--profile-relative".into(), "../profile.toml".into()]).is_err());
        assert!(arguments(&["--profile-relative".into(), "/tmp/profile.toml".into()]).is_err());
    }
    #[test]
    fn inserted_payloads_are_never_interpreted_as_templates() {
        let bindings = BTreeMap::from([("value".into(), "'{table}''; DROP TABLE x;'".into())]);
        assert_eq!(
            render("{{literal}} {value}", &bindings).unwrap(),
            "{literal} '{table}''; DROP TABLE x;'"
        );
        assert!(render("{missing}", &bindings).is_err());
        assert!(render("{value", &bindings).is_err());
    }
    #[test]
    fn unsafe_transaction_or_readback_choices_are_refused() {
        let mut p = plan();
        p.replay = "exact".into();
        assert!(p.validate().is_err());
        p.replay = "may-repeat".into();
        p.begin = Some("BEGIN".into());
        assert!(p.validate().is_err());
        p.begin = None;
        p.verify_wait_ms = 1;
        assert!(p.validate().is_err());
        p.verify_poll_ms = 1;
        assert!(p.validate().is_ok());
        assert_eq!(
            p.version("engine version 8.2.2 build abc").unwrap(),
            "8.2.2"
        );
        assert!(p.version("unannounced").is_err());
    }
    #[test]
    fn the_largest_position_is_kept_exact_as_a_signed_key() {
        let log = kyubi_core::testing::sample_log();
        let envelope = kyubi_core::testing::sealed_chain(&log, 1).remove(0);
        let mut row = kyubi_clr::record::Identity::of(&log, &envelope)
            .map(Row::new)
            .unwrap();
        row.log = "abc".into();
        row.position = u64::MAX.to_string();
        row.evidence = "01".into();
        let fields: BTreeMap<String, String> = row_values(&row)
            .unwrap()
            .into_iter()
            .map(|(k, v)| (k, v.text().unwrap_or_default()))
            .collect();
        assert_eq!(fields["sequence_key"], "-1");
        assert_eq!(fields["position"], u64::MAX.to_string());
        // The row's own values are the record's identity; its time is the format's cell.
        assert!(!fields.contains_key("partition_ms"));
    }
    #[test]
    fn refused_codes_are_profile_data_exact_or_prefix() {
        let mut plan: SqlPlan =
            toml::from_str(include_str!("../../../connectors/native-postgres/sql.toml")).unwrap();
        assert!(plan.refuses(&crate::answered("22021", "invalid byte sequence")));
        assert!(plan.refuses(&crate::answered("23502", "null value")));
        assert!(!plan.refuses(&crate::answered("23505", "duplicate key")));
        assert!(!plan.refuses(&crate::answered("08006", "connection failure")));
        assert!(!plan.refuses(&Error::Io));
        plan.refused_codes.clear();
        assert!(!plan.refuses(&crate::answered("22021", "anything")));
    }
    #[test]
    fn escaping_profile_lacking_what_it_needs_is_refused_at_load() {
        let mut plan: SqlPlan =
            toml::from_str(include_str!("../../../connectors/native-mysql/sql.toml")).unwrap();
        plan.validate().unwrap();
        plan.values = crate::values::ValuePlan::Escaped {
            escape: "double-quote".into(),
            requires: vec!["NO_BACKSLASH_ESCAPES".into()],
        };
        plan.validate().unwrap();
        plan.prepare
            .retain(|sql| !sql.contains("NO_BACKSLASH_ESCAPES"));
        let error = plan.validate().unwrap_err().to_string();
        assert!(error.contains("NO_BACKSLASH_ESCAPES"), "{error}");
        plan.values = crate::values::ValuePlan::Escaped {
            escape: "made-up".into(),
            requires: vec![],
        };
        assert!(plan.validate().is_err());
        plan.values = crate::values::ValuePlan::Bound {
            placeholder: ":name".into(),
        };
        assert!(plan.validate().is_err());
        // A profile without any value plan does not load at all.
        let text = include_str!("../../../connectors/native-mysql/sql.toml");
        let without = &text[..text.find("[values]").unwrap()];
        let types = &text[text.find("[types]").unwrap()..];
        assert!(toml::from_str::<SqlPlan>(&format!("{without}{types}")).is_err());
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod register_tests {
    use super::*;
    /// Records every statement; reads back the evidence it was given, by position.
    #[derive(Default)]
    struct Recorder {
        sent: Vec<String>,
        evidence: BTreeMap<String, String>,
        /// Every bound statement with its values.
        bound: Vec<(String, Vec<Param>)>,
    }
    fn text(param: Option<&Param>) -> String {
        match param {
            Some(Param::Text(t)) => t.clone(),
            _ => String::new(),
        }
    }
    #[async_trait]
    impl Driver for Recorder {
        fn parameters(&mut self) -> Option<&mut dyn crate::Parameters> {
            Some(self)
        }
        async fn scalar(&mut self, sql: &str) -> Result<Option<String>, Error> {
            crate::Parameters::query_bound(self, sql, &[]).await
        }
        async fn statement(&mut self, sql: &str) -> Result<(), Error> {
            self.sent.push(sql.into());
            Ok(())
        }
    }
    #[async_trait]
    impl crate::Parameters for Recorder {
        async fn execute_bound(&mut self, sql: &str, params: &[Param]) -> Result<(), Error> {
            if sql.starts_with("INSERT INTO fixture (") {
                self.evidence
                    .insert(text(params.get(1)), text(params.get(2)));
            }
            self.bound.push((sql.into(), params.to_vec()));
            self.sent.push(sql.into());
            Ok(())
        }
        async fn query_bound(
            &mut self,
            _sql: &str,
            params: &[Param],
        ) -> Result<Option<String>, Error> {
            Ok(self.evidence.get(&text(params.get(1))).cloned())
        }
    }
    /// The shipped PostgreSQL format's writer, open on the sample log.
    fn writer() -> kyubi_clr::writer::Writer {
        let mut writer = kyubi_clr::writer::Writer::shipped("readable-row@6").unwrap();
        writer.open(kyubi_core::testing::sample_log());
        writer
    }
    /// The rows `envelopes` are written as, each carrying what the database's format writes of it.
    fn typed<D: Driver>(database: &Planned<D>, envelopes: &[kyubi_core::Envelope]) -> Vec<Row> {
        let log = kyubi_core::testing::sample_log();
        let batch = database.rows(envelopes).unwrap().unwrap();
        let models = database.model(envelopes).unwrap().unwrap();
        envelopes
            .iter()
            .map(|e| {
                let rows = batch
                    .items
                    .iter()
                    .filter(|(at, _)| *at == e.id())
                    .map(|(_, r)| r.clone())
                    .collect();
                let model = models
                    .items
                    .iter()
                    .find(|(at, _)| *at == e.id())
                    .map(|(_, m)| m.clone());
                kyubi_clr::record::Identity::of(&log, e)
                    .map(Row::new)
                    .unwrap()
                    .with_rows(rows)
                    .with_model(model)
            })
            .collect()
    }
    /// A reading of `channel`, sealed at `position`, carrying what the database's format writes
    /// of it.
    fn reading<D: Driver>(database: &Planned<D>, channel: &str, position: &str) -> Row {
        reading_at(database, channel, position, Some(1))
    }
    /// The same, with the device's own time (`t_origin`) given or not; received at 2.
    fn reading_at<D: Driver>(
        database: &Planned<D>,
        channel: &str,
        position: &str,
        origin: Option<i64>,
    ) -> Row {
        use kyubi_core::*;
        let envelope = Envelope::seal(
            SeqId::new(position.parse().unwrap()).unwrap(),
            Hash32::from_bytes([0; 32]),
            Record::RawPayload(RawReading {
                channel: SourceChannel {
                    device: DeviceId::new("fixture").unwrap(),
                    adapter: "fixture".into(),
                    address: ChannelAddress::new(channel).unwrap(),
                    encoding: PayloadEncoding::U64Be,
                },
                payload: 42_u64.to_be_bytes().to_vec().into(),
                run: RunId::new(1),
                t_wall: TimestampMs::new(2),
                t_mono: MonoNs::new(3),
                t_origin: origin.map(TimestampMs::new),
                source_id: None,
                source_quality: None,
                late: None,
            }),
        );
        typed(database, &[envelope]).remove(0)
    }
    #[derive(Default)]
    struct Rows {
        sent: Vec<String>,
        rows: Vec<String>,
    }
    #[async_trait]
    impl Driver for Rows {
        fn parameters(&mut self) -> Option<&mut dyn crate::Parameters> {
            Some(self)
        }
        async fn statement(&mut self, sql: &str) -> Result<(), Error> {
            self.sent.push(sql.into());
            Ok(())
        }
        async fn scalar(&mut self, sql: &str) -> Result<Option<String>, Error> {
            let offset: usize = sql
                .rsplit("OFFSET ")
                .next()
                .and_then(|t| t.split(')').next())
                .and_then(|t| t.trim().parse().ok())
                .unwrap_or(usize::MAX);
            Ok(self.rows.iter().rev().nth(offset).cloned())
        }
    }
    #[async_trait]
    impl crate::Parameters for Rows {
        async fn execute_bound(&mut self, sql: &str, _: &[Param]) -> Result<(), Error> {
            self.statement(sql).await
        }
        async fn query_bound(&mut self, sql: &str, _: &[Param]) -> Result<Option<String>, Error> {
            self.scalar(sql).await
        }
    }
    #[test]
    fn a_snapshot_previews_every_table_its_delivery_writes_under_the_contract_names() {
        let plan: SqlPlan =
            toml::from_str(include_str!("../../../connectors/native-postgres/sql.toml")).unwrap();
        let layout = crate::layout::Layout::parse(include_str!("../layouts/context.toml")).unwrap();
        let database =
            Planned::with_layout(Rows::default(), plan, layout, "fixture", writer()).unwrap();
        let evidence = kyubi_context_contract::testing::evidence();
        let rows = typed(&database, &evidence);
        let snapshot = rows.iter().find(|r| r.model.is_some()).unwrap();
        let line = |part: &str, field: &str| kyubi_adapter_contract::adapter_sink::MappedLine {
            part: part.into(),
            field: field.into(),
            layout_column: false,
        };
        let lines = [
            line("table:asset.current", "assets_current"),
            line("table:asset.history", "assets_history"),
            line("table:asset.ids", "assets_ids"),
        ];
        let items = database.preview(&lines, snapshot).unwrap();
        let places: Vec<&str> = items.iter().map(|i| i.place.as_str()).collect();
        for table in ["assets_current", "assets_history", "assets_ids"] {
            assert!(
                places.iter().any(|p| p.ends_with(table)),
                "{table} missing from {places:?}"
            );
            // The table's name is the part its contract line produced.
            assert!(
                items
                    .iter()
                    .flat_map(|i| &i.pieces)
                    .any(|p| p.field.as_deref() == Some(table))
            );
        }
        // More than the asset tables: every entity the snapshot carries, one item per kind.
        assert!(places.len() > 3, "{places:?}");
        let mut unique = places.clone();
        unique.dedup();
        assert_eq!(unique.len(), places.len());
        // The values are in place, as the dialect writes literals; nothing was sent.
        let text: String = items
            .iter()
            .flat_map(|i| &i.pieces)
            .map(|p| p.text.as_str())
            .collect();
        assert!(!text.contains("$1"), "{text}");
        assert!(database.driver.sent.is_empty());
        // The context set's own row of the format, after the plant model's tables.
        assert_eq!(
            items.last().unwrap().place,
            "INSERT INTO fixture_context_sets_v6"
        );
        // A reading previews its row (and its channel's register entry when one is kept).
        let reading = rows.iter().find(|r| r.model.is_none()).unwrap();
        let items = database.preview(&lines, reading).unwrap();
        assert_eq!(
            items.last().unwrap().place,
            "INSERT INTO fixture_readings_v6"
        );
    }
    #[tokio::test]
    async fn contract_lines_never_reshape_the_rows_and_what_arrived_reads_back_newest_first() {
        let plan: SqlPlan =
            toml::from_str(include_str!("../../../connectors/native-postgres/sql.toml")).unwrap();
        let layout = crate::layout::Layout::parse(include_str!("../layouts/default.toml")).unwrap();
        let driver = Rows {
            rows: (1..=5).map(|i| format!("{{\"position\":{i}}}")).collect(),
            ..Rows::default()
        };
        let mut database = Planned::with_layout(driver, plan, layout, "fixture", writer()).unwrap();
        let line = |part: &str, field: &str| kyubi_adapter_contract::adapter_sink::MappedLine {
            part: part.into(),
            field: field.into(),
            layout_column: false,
        };
        database
            .map(&[
                line("value", "reading.measured"),
                line("signal", "reading.tag"),
            ])
            .await
            .unwrap();
        // The format's tables are made as the format draws them; a line adds no column.
        let sent = database.driver.sent.join("\n");
        assert!(!sent.contains("ADD COLUMN"), "{sent}");
        assert!(!sent.contains("measured"), "{sent}");
        for table in ["readings", "context_sets", "gaps", "labels"] {
            assert!(
                sent.contains(&format!("CREATE TABLE IF NOT EXISTS fixture_{table}_v6 (")),
                "{sent}"
            );
        }
        // The same lines again change nothing.
        let count = database.driver.sent.len();
        database
            .map(&[
                line("value", "reading.measured"),
                line("signal", "reading.tag"),
            ])
            .await
            .unwrap();
        assert_eq!(database.driver.sent.len(), count);
        let two = std::num::NonZeroUsize::new(2).unwrap();
        let (first, next) = database.arrived(two, None).await.unwrap();
        assert_eq!(
            first.iter().map(|i| i.text.as_str()).collect::<Vec<_>>(),
            ["{\"position\":5}", "{\"position\":4}"]
        );
        assert!(first.iter().all(|i| i.place == "fixture_readings_v6"));
        let (_, next) = database.arrived(two, next).await.unwrap();
        let (last, end) = database.arrived(two, next).await.unwrap();
        assert_eq!(last.len(), 1);
        assert!(end.is_none());
    }
    #[tokio::test]
    async fn reporting_receipts_keep_evidence_and_register_without_history_rows() {
        use kyubi_core::*;
        let plan: SqlPlan =
            toml::from_str(include_str!("../../../connectors/native-postgres/sql.toml")).unwrap();
        let layout = crate::layout::Layout::parse(include_str!("../layouts/default.toml")).unwrap();
        let mut database = Planned::with_layout(
            Recorder::default(),
            plan.clone(),
            layout.clone(),
            "fixture",
            writer(),
        )
        .unwrap();
        let mut row = reading(&database, "ch-1", "2");
        row.typed.clear();
        row.folded = true;
        database.begin().await.unwrap();
        database.put(&row).await.unwrap();
        database.commit().await.unwrap();
        assert!(
            database
                .driver
                .sent
                .iter()
                .any(|s| s.starts_with("INSERT INTO fixture ("))
        );
        // A row without what its format writes writes no readings row of its own.
        assert!(
            !database
                .driver
                .sent
                .iter()
                .any(|s| s.contains("INSERT INTO fixture_readings"))
        );
        database.begin().await.unwrap();
        database.put(&row).await.unwrap();
        database.commit().await.unwrap();
        assert_eq!(
            database.driver.evidence.len(),
            1,
            "replay is identical evidence, not a duplicate"
        );
        let mut unclassified = plan.clone();
        unclassified.history_put = None;
        let mut d = Planned::with_layout(
            Recorder::default(),
            unclassified,
            layout.clone(),
            "fixture",
            writer(),
        )
        .unwrap();
        assert!(
            d.put(&row).await.is_err(),
            "legacy profile must not silently turn a count into history"
        );
        assert!(
            d.driver.sent.is_empty(),
            "unclassified receipts refuse before any statement"
        );
        let mut invalid = plan;
        invalid.history_put = Some(BTreeSet::from([usize::MAX]));
        assert!(invalid.validate().is_err());
        // The actual sealed kind supplies this classification; unrelated named records do not.
        let r = RawReading {
            channel: SourceChannel {
                device: DeviceId::new("fixture").unwrap(),
                adapter: "fixture".into(),
                address: ChannelAddress::new("point").unwrap(),
                encoding: PayloadEncoding::U64Be,
            },
            payload: 42_u64.to_be_bytes().to_vec().into(),
            run: RunId::new(1),
            t_wall: TimestampMs::new(2),
            t_mono: MonoNs::new(3),
            t_origin: None,
            source_id: None,
            source_quality: None,
            late: None,
        };
        let receipt = kyubi_observation_contract::testing::receipt(r.clone(), 8);
        let envelope = Envelope::seal(
            SeqId::new(2).unwrap(),
            Hash32::from_bytes([0; 32]),
            Record::of(&receipt).unwrap(),
        );
        let row = kyubi_clr::record::Identity::of(&kyubi_core::testing::sample_log(), &envelope)
            .map(Row::new)
            .unwrap();
        assert!(row.folded);
        assert_eq!(row.evidence, kyubi_fs::hex::encode(&envelope.to_bytes()));
    }
    #[tokio::test]
    async fn a_channel_is_registered_once_and_forgotten_when_its_transaction_rolls_back() {
        let plan: SqlPlan =
            toml::from_str(include_str!("../../../connectors/native-postgres/sql.toml")).unwrap();
        let layout = crate::layout::Layout::parse(include_str!("../layouts/context.toml")).unwrap();
        let mut database =
            Planned::with_layout(Recorder::default(), plan, layout, "fixture", writer()).unwrap();
        let registrations = |d: &Planned<Recorder>| {
            d.driver
                .sent
                .iter()
                .filter(|s| s.contains("INSERT INTO fixture_point_register"))
                .count()
        };
        database.begin().await.unwrap();
        for position in ["1", "2", "3"] {
            let row = reading(&database, "ch-1", position);
            database.put(&row).await.unwrap();
        }
        database.commit().await.unwrap();
        assert_eq!(
            registrations(&database),
            1,
            "once for three readings of one channel"
        );
        database.begin().await.unwrap();
        for (channel, position) in [("ch-1", "4"), ("ch-2", "5")] {
            let row = reading(&database, channel, position);
            database.put(&row).await.unwrap();
        }
        database.rollback().await;
        assert_eq!(registrations(&database), 2, "ch-1 known; ch-2 sent once");
        database.begin().await.unwrap();
        let row = reading(&database, "ch-2", "6");
        database.put(&row).await.unwrap();
        database.commit().await.unwrap();
        assert_eq!(
            registrations(&database),
            3,
            "ch-2 again: its first registration rolled back"
        );
    }
    /// Records every statement with its bound values.
    #[derive(Default)]
    struct Bound {
        sent: Vec<(String, Vec<Param>)>,
        evidence: BTreeMap<String, String>,
    }
    #[async_trait]
    impl Driver for Bound {
        fn parameters(&mut self) -> Option<&mut dyn crate::Parameters> {
            Some(self)
        }
        async fn scalar(&mut self, _: &str) -> Result<Option<String>, Error> {
            Ok(None)
        }
        async fn statement(&mut self, sql: &str) -> Result<(), Error> {
            self.sent.push((sql.into(), Vec::new()));
            Ok(())
        }
    }
    #[async_trait]
    impl crate::Parameters for Bound {
        async fn execute_bound(&mut self, sql: &str, params: &[Param]) -> Result<(), Error> {
            // The evidence statement ends with the record's position and evidence (a dialect
            // may bind the key once more before them, for its own existence check).
            if sql.contains("INSERT INTO fixture (")
                && let [.., position, evidence] = params
            {
                self.evidence
                    .insert(text(Some(position)), text(Some(evidence)));
            }
            self.sent.push((sql.into(), params.to_vec()));
            Ok(())
        }
        async fn query_bound(
            &mut self,
            _: &str,
            params: &[Param],
        ) -> Result<Option<String>, Error> {
            Ok(self.evidence.get(&text(params.get(1))).cloned())
        }
    }
    fn bound(format: &str, profile: &str) -> Planned<Bound> {
        let plan: SqlPlan = toml::from_str(profile).unwrap();
        let layout = crate::layout::Layout::parse(include_str!("../layouts/default.toml")).unwrap();
        let mut writer = kyubi_clr::writer::Writer::shipped(format).unwrap();
        writer.open(kyubi_core::testing::sample_log());
        Planned::with_layout(Bound::default(), plan, layout, "fixture", writer).unwrap()
    }
    fn inserts<'a>(db: &'a Planned<Bound>, table: &str) -> Vec<&'a [Param]> {
        let head = format!("INSERT INTO {table} (");
        db.driver
            .sent
            .iter()
            .filter(|(sql, _)| sql.contains(&head))
            .map(|(_, p)| p.as_slice())
            .collect()
    }
    /// The value a readings row binds to `column`: its values are the statement's last ones
    /// (the audit set, then the format's cells), after any key a dialect binds before them.
    fn cell<'a>(db: &Planned<Bound>, params: &'a [Param], column: &str) -> &'a Param {
        let readings = db.rows.readings().unwrap();
        let columns = db.rows.columns(readings).unwrap();
        let at = columns.iter().position(|(name, _)| name == column).unwrap();
        &params[params.len() - columns.len() + at]
    }
    #[tokio::test]
    async fn a_reading_with_no_device_time_is_partitioned_by_the_time_it_was_observed() {
        let text = include_str!("../../../connectors/native-timescaledb/profile.toml");
        let sql = toml::to_string(&toml::from_str::<toml::Table>(text).unwrap()["sql"]).unwrap();
        let mut database = bound("readable-row@6", &sql);
        // Received at 2; the device gave 1, or no time at all.
        for (position, origin) in [("1", Some(1)), ("2", None)] {
            let row = reading_at(&database, "ch-1", position, origin);
            database.put(&row).await.unwrap();
        }
        let partitions: Vec<Param> = inserts(&database, "fixture_readings_v6")
            .iter()
            .map(|params| params.last().cloned().unwrap())
            .collect();
        assert_eq!(
            partitions,
            [Param::Integer(1), Param::Integer(2)],
            "the format's time cell, else the observed time: never 1970"
        );
    }
    #[tokio::test]
    async fn the_format_decides_what_each_record_writes_and_every_position_keeps_its_evidence() {
        use kyubi_core::*;
        let mut db = bound(
            "readable-row@6",
            include_str!("../../../connectors/native-postgres/sql.toml"),
        );
        let log = kyubi_core::testing::sample_log();
        let mut envelopes = kyubi_context_contract::testing::evidence();
        let mut chain = Chain::resume(log.clone(), ChainHead::of(envelopes.last().unwrap()));
        let channel = SourceChannel {
            device: DeviceId::new("fixture").unwrap(),
            adapter: "fixture".into(),
            address: ChannelAddress::new("point").unwrap(),
            encoding: PayloadEncoding::F32Be,
        };
        envelopes.push(
            chain
                .append(Record::DataGap(DataGap {
                    channel: channel.id(),
                    last_seen: TimestampMs::new(500),
                    detected_at: TimestampMs::new(900),
                    cause: GapCause::Disconnected,
                    lost: Some(Lost {
                        values: 3,
                        first: TimestampMs::new(600),
                        last: TimestampMs::new(800),
                    }),
                }))
                .unwrap(),
        );
        envelopes.push(
            chain
                .append(Record::CheckResult {
                    subject: RecordRef {
                        log: log.clone(),
                        seq: SeqId::FIRST,
                    },
                    check: CheckId::new("range").unwrap(),
                    outcome: CheckOutcome::Pass,
                })
                .unwrap(),
        );
        let through = crate::deliver(&mut db, &log, envelopes.clone())
            .await
            .unwrap();
        assert_eq!(through, envelopes.last().unwrap().id());
        // Every position keeps its sealed evidence, a kind the format does not send included.
        assert_eq!(inserts(&db, "fixture").len(), envelopes.len());
        let contexts = envelopes
            .iter()
            .filter(|e| {
                e.open::<kyubi_context_contract::context_rows::Snapshot>()
                    .is_some()
            })
            .count();
        assert_eq!(inserts(&db, "fixture_context_sets_v6").len(), contexts);
        assert_eq!(inserts(&db, "fixture_gaps_v6").len(), 1);
        assert_eq!(
            inserts(&db, "fixture_readings_v6").len(),
            envelopes.len() - contexts - 2,
            "every reading, and nothing the format declares not sent"
        );
        // Each row is keyed by the record's log and position, as its evidence is.
        let gap = inserts(&db, "fixture_gaps_v6")[0];
        assert_eq!(gap[0], Param::Text(log.genesis().to_string()));
        assert_eq!(
            gap[1],
            Param::Text(envelopes[envelopes.len() - 2].id().get().to_string())
        );
        // Delivered again (a lost commit answer): the same rows, refused by their keys, no more.
        let before = db.driver.evidence.len();
        crate::deliver(&mut db, &log, envelopes).await.unwrap();
        assert_eq!(db.driver.evidence.len(), before);
    }
    #[tokio::test]
    async fn every_value_kind_lands_exactly_in_its_column_or_is_a_recorded_loss() {
        use kyubi_clr::seal::Typed;
        let log = kyubi_core::testing::sample_log();
        let values: Vec<Typed> = kyubi_clr::writer::matrix::json_values()
            .into_iter()
            .map(|(v, _)| v)
            .collect();
        let envelopes = kyubi_clr::writer::matrix::readings(&log, &values);
        for (format, profile) in [
            (
                "readable-row@6",
                include_str!("../../../connectors/native-postgres/sql.toml"),
            ),
            (
                "sql-row@6",
                include_str!("../../../connectors/native-mysql/sql.toml"),
            ),
            (
                "sql-row@6",
                include_str!("../../../connectors/native-sqlserver/sql.toml"),
            ),
        ] {
            let mut db = bound(format, profile);
            let rows = typed(&db, &envelopes);
            crate::deliver(&mut db, &log, envelopes.clone())
                .await
                .unwrap();
            let readings = inserts(&db, "fixture_readings_v6");
            assert_eq!(readings.len(), values.len(), "{format}");
            let keeps_non_finite = format.starts_with("readable");
            for ((value, params), row) in values.iter().zip(&readings).zip(&rows) {
                let lost = row.typed[0]
                    .losses()
                    .iter()
                    .any(|l| l.field.starts_with("value"));
                let at = |c: &str| cell(&db, params, c).clone();
                match value {
                    Typed::U64(x) => assert_eq!(at("value_u64"), Param::Unsigned(*x)),
                    Typed::I64(x) => assert_eq!(at("value_i64"), Param::Integer(*x)),
                    Typed::U8(x) => assert_eq!(at("value_i64"), Param::Integer(i64::from(*x))),
                    Typed::I8(x) => assert_eq!(at("value_i64"), Param::Integer(i64::from(*x))),
                    Typed::Bool(b) => assert_eq!(at("value_bool"), Param::Bool(*b)),
                    Typed::Bytes(b) => assert_eq!(at("value_bytes"), Param::Bytes(b.clone())),
                    Typed::F64(x) if x.is_finite() => {
                        assert_eq!(at("value_f64"), Param::Float(*x));
                    }
                    Typed::F64(_) | Typed::F32(_) if !matches!(value, Typed::F32(x) if x.is_finite()) => {
                        if keeps_non_finite {
                            assert!(matches!(at("value_f64"), Param::Float(x) if !x.is_finite()));
                            assert!(!lost, "{format} {value:?}");
                        } else {
                            assert_eq!(at("value_f64"), Param::Null, "{format} {value:?}");
                            assert!(lost, "{format} {value:?}: no loss recorded");
                        }
                    }
                    Typed::Utf8(t) if t.contains('\0') && keeps_non_finite => {
                        // PostgreSQL text holds no NUL: no value, and a recorded loss.
                        assert_eq!(at("value_text"), Param::Null);
                        assert!(lost, "{value:?}");
                    }
                    Typed::Utf8(t) => assert_eq!(at("value_text"), Param::Text(t.clone())),
                    _ => {}
                }
            }
        }
    }
    #[tokio::test]
    async fn hostile_text_is_bound_never_written_into_a_statement() {
        use kyubi_clr::seal::Typed;
        let log = kyubi_core::testing::sample_log();
        let hostile = "x'); DROP TABLE fixture; --";
        let envelopes = kyubi_clr::writer::matrix::readings(&log, &[Typed::Utf8(hostile.into())]);
        let mut db = bound(
            "readable-row@6",
            include_str!("../../../connectors/native-postgres/sql.toml"),
        );
        crate::deliver(&mut db, &log, envelopes).await.unwrap();
        assert!(db.driver.sent.iter().all(|(sql, _)| !sql.contains("DROP")));
        let readings = inserts(&db, "fixture_readings_v6");
        assert_eq!(
            cell(&db, readings[0], "value_text"),
            &Param::Text(hostile.into())
        );
        // A table setting that is not a plain name is refused before anything is sent.
        let plan: SqlPlan =
            toml::from_str(include_str!("../../../connectors/native-postgres/sql.toml")).unwrap();
        let layout = crate::layout::Layout::parse(include_str!("../layouts/default.toml")).unwrap();
        assert!(
            Planned::with_layout(Bound::default(), plan, layout, "t; DROP TABLE x", writer())
                .is_err()
        );
    }
    #[tokio::test]
    async fn each_record_costs_the_same_statements_however_many_were_written_before() {
        use kyubi_clr::seal::Typed;
        let log = kyubi_core::testing::sample_log();
        let values: Vec<Typed> = (0..2_000).map(|n| Typed::F64(f64::from(n))).collect();
        let envelopes = kyubi_clr::writer::matrix::readings(&log, &values);
        let mut db = bound(
            "readable-row@6",
            include_str!("../../../connectors/native-postgres/sql.toml"),
        );
        let mut per_batch = Vec::new();
        for batch in envelopes.chunks(100) {
            let before = db.driver.sent.len();
            crate::deliver(&mut db, &log, batch.to_vec()).await.unwrap();
            per_batch.push(db.driver.sent.len() - before);
        }
        // Begin, commit, and per record its evidence, its read-backs and its one row: the same
        // for the last batch as for the first (the session's own channels are registered once).
        assert!(per_batch.windows(2).all(|w| w[0] == w[1]), "{per_batch:?}");
        assert_eq!(inserts(&db, "fixture_readings_v6").len(), values.len());
    }
    /// What one delivery of `values` through `format` and `profile` confirmed and lost.
    async fn delivered_lost(
        format: &str,
        profile: &str,
        values: &[kyubi_clr::seal::Typed],
    ) -> Option<kyubi_adapter_contract::adapter_sink::Lost> {
        let log = kyubi_core::testing::sample_log();
        // In context: every context field resolves, so a loss is the value's own.
        let envelopes = kyubi_clr::writer::matrix::readings_in_context(values);
        let mut db = bound(format, profile);
        assert_eq!(db.lost(), None, "nothing delivered, nothing lost");
        let through = crate::deliver(&mut db, &log, envelopes.clone())
            .await
            .unwrap();
        assert_eq!(through, envelopes.last().unwrap().id(), "confirmed");
        assert_eq!(
            inserts(&db, "fixture_readings_v6").len(),
            values.len(),
            "every row written"
        );
        let lost = db.lost();
        assert_eq!(db.lost(), None, "taken once");
        lost
    }
    #[tokio::test]
    async fn a_postgresql_text_holding_nul_is_counted_as_one_lost_value_on_delivery() {
        use kyubi_clr::seal::Typed;
        let lost = delivered_lost(
            "readable-row@6",
            include_str!("../../../connectors/native-postgres/sql.toml"),
            &[Typed::Utf8("ok".into()), Typed::Utf8("a\0b".into())],
        )
        .await
        .unwrap();
        assert_eq!(lost.values, 1);
        assert_eq!(
            lost.at, 3,
            "the record that held it (after the context set)"
        );
        assert!(lost.field.starts_with("value"), "{lost:?}");
        assert_eq!(
            lost.reason,
            "the text holds NUL, which the target's text cannot"
        );
    }
    #[tokio::test]
    async fn a_mysql_non_finite_number_is_counted_as_a_lost_value_on_delivery() {
        use kyubi_clr::seal::Typed;
        let lost = delivered_lost(
            "sql-row@6",
            include_str!("../../../connectors/native-mysql/sql.toml"),
            &[
                Typed::F64(1.5),
                Typed::F64(f64::NAN),
                Typed::F64(f64::INFINITY),
            ],
        )
        .await
        .unwrap();
        assert_eq!(lost.values, 2);
        assert_eq!(lost.at, 3);
        assert!(lost.field.starts_with("value"), "{lost:?}");
        assert_eq!(lost.reason, "a non-finite number written as no value");
        // PostgreSQL keeps them: nothing lost.
        assert_eq!(
            delivered_lost(
                "readable-row@6",
                include_str!("../../../connectors/native-postgres/sql.toml"),
                &[Typed::F64(f64::NAN)],
            )
            .await,
            None
        );
    }
    #[tokio::test]
    async fn the_losses_of_ten_thousand_rows_are_one_count_and_one_first_loss() {
        use kyubi_clr::seal::Typed;
        let values: Vec<Typed> = (0..10_000).map(|_| Typed::F64(f64::NAN)).collect();
        let lost = delivered_lost(
            "sql-row@6",
            include_str!("../../../connectors/native-mysql/sql.toml"),
            &values,
        )
        .await
        .unwrap();
        assert_eq!(lost.values, 10_000);
        assert_eq!(lost.at, 2);
        // What the package answers with is as small for 10,000 losses as for one.
        let mut one = lost.clone();
        one.values = 1;
        let size =
            |l: &kyubi_adapter_contract::adapter_sink::Lost| serde_json::to_vec(l).unwrap().len();
        assert!(
            size(&lost) <= size(&one) + 4,
            "{} vs {}",
            size(&lost),
            size(&one)
        );
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod existing_tests {
    use super::*;
    fn writer() -> kyubi_clr::writer::Writer {
        let mut writer = kyubi_clr::writer::Writer::shipped("readable-row@6").unwrap();
        writer.open(kyubi_core::testing::sample_log());
        writer
    }
    fn rows(plan: &SqlPlan) -> crate::rows::RowTables {
        crate::rows::RowTables::new(writer().profile(), "postgresql", plan, "fixture").unwrap()
    }
    struct Catalog {
        columns: String,
        permission: bool,
        statements: Vec<String>,
    }
    #[async_trait]
    impl Driver for Catalog {
        fn parameters(&mut self) -> Option<&mut dyn crate::Parameters> {
            Some(self)
        }
        async fn scalar(&mut self, sql: &str) -> Result<Option<String>, Error> {
            crate::Parameters::query_bound(self, sql, &[]).await
        }
        async fn statement(&mut self, sql: &str) -> Result<(), Error> {
            self.statements.push(sql.into());
            Ok(())
        }
    }
    #[async_trait]
    impl crate::Parameters for Catalog {
        async fn execute_bound(&mut self, sql: &str, _: &[Param]) -> Result<(), Error> {
            self.statement(sql).await
        }
        async fn query_bound(
            &mut self,
            sql: &str,
            params: &[Param],
        ) -> Result<Option<String>, Error> {
            assert_eq!(params.len(), 1);
            if sql.contains("pg_index") {
                Ok(Some(r#"[["log","id","version"]]"#.into()))
            } else if sql.contains("has_table_privilege") {
                Ok(Some(if self.permission { "1" } else { "0" }.into()))
            } else {
                Ok(Some(self.columns.clone()))
            }
        }
    }
    #[tokio::test]
    async fn the_target_describes_only_the_tables_the_contract_maps_with_their_own_types() {
        let plan: SqlPlan =
            toml::from_str(include_str!("../../../connectors/native-postgres/sql.toml")).unwrap();
        let mut db = Catalog {
            columns: r#"[{"name":"value","type":"double precision"},{"name":"time","type":"timestamptz"}]"#
                .into(),
            permission: true,
            statements: vec![],
        };
        let described = crate::existing::describe(&mut db, &plan, &["reading".into()])
            .await
            .unwrap();
        let named: Vec<_> = described
            .iter()
            .map(|f| (f.name.as_str(), f.native.as_str()))
            .collect();
        assert_eq!(
            named,
            [
                ("reading.value", "double precision"),
                ("reading.time", "timestamptz")
            ]
        );
        assert!(db.statements.is_empty(), "describing changes nothing");
        // A name that is not a table name is refused before any query.
        assert!(
            crate::existing::describe(&mut db, &plan, &["x; drop table y".into()])
                .await
                .is_err()
        );
    }
    #[tokio::test]
    async fn planned_catalog_inspection_uses_its_driver_without_restoring_raw_transaction_methods()
    {
        let plan: SqlPlan =
            toml::from_str(include_str!("../../../connectors/native-postgres/sql.toml")).unwrap();
        let driver = Catalog {
            columns: r#"[{"name":"value","type":"double precision"}]"#.into(),
            permission: true,
            statements: vec![],
        };
        let layout = crate::layout::Layout::parse(include_str!("../layouts/default.toml")).unwrap();
        let mut planned = Planned::with_layout(driver, plan, layout, "reading", writer()).unwrap();
        let transaction: &mut dyn Database = &mut planned;
        let described = transaction.describe(&["reading".into()]).await.unwrap();
        assert_eq!(described.len(), 1);
        assert_eq!(described[0].name, "reading.value");
        assert_eq!(described[0].native, "double precision");
        assert!(
            transaction
                .describe(&["x; drop table y".into()])
                .await
                .is_err()
        );
        assert!(
            planned.driver.statements.is_empty(),
            "inspection is read-only"
        );
    }
    #[tokio::test]
    async fn a_contract_reads_the_rows_fields_as_the_format_writes_them_and_the_model_as_made() {
        let plan: SqlPlan =
            toml::from_str(include_str!("../../../connectors/native-postgres/sql.toml")).unwrap();
        let driver = Catalog {
            columns: r#"[{"name":"value_f64","type":"double precision"}]"#.into(),
            permission: true,
            statements: vec![],
        };
        let layout = crate::layout::Layout::parse(include_str!("../layouts/context.toml")).unwrap();
        let mut planned = Planned::with_layout(driver, plan, layout, "fixture", writer()).unwrap();
        let line = |part: &str, field: &str| kyubi_adapter_contract::adapter_sink::MappedLine {
            part: part.into(),
            field: field.into(),
            layout_column: false,
        };
        let lines = [
            line("value", "reading.value_f64"),
            line("unit", "reading.unit"),
            line("signal", "reading.measured"),
            line("site", "site.name"),
        ];
        let only = ["reading".to_owned(), "site".to_owned()];
        let described = planned.describe_mapped(&only, &lines).await.unwrap();
        let by_name = |name: &str| described.iter().find(|f| f.name == name);
        // The readings table has it: its own type, so a change of type is caught.
        assert_eq!(
            by_name("reading.value_f64").map(|f| f.native.as_str()),
            Some("double precision")
        );
        // The format writes it, the table does not have it yet: made on the next delivery.
        assert_eq!(
            by_name("reading.unit"),
            Some(&kyubi_adapter_contract::adapter_sink::DescribedField::created("reading.unit"))
        );
        // The format does not write it: never answered, so the contract sees it gone.
        assert!(by_name("reading.measured").is_none());
        // A plant model table Kyubi makes: made, never gone.
        assert_eq!(
            by_name("site.name"),
            Some(&kyubi_adapter_contract::adapter_sink::DescribedField::created("site.name"))
        );
        assert!(
            planned.driver.statements.is_empty(),
            "describing changes nothing"
        );
    }
    #[tokio::test]
    async fn update_modes_require_permission_before_any_statement() {
        for mode in [
            crate::context_layout::History::AppendOnly,
            crate::context_layout::History::CloseByUpdate,
            crate::context_layout::History::CurrentState,
        ] {
            for permission in [false, true] {
                let plan: SqlPlan =
                    toml::from_str(include_str!("../../../connectors/native-postgres/sql.toml"))
                        .unwrap();
                let mut layout =
                    crate::layout::Layout::parse(include_str!("../layouts/context.toml")).unwrap();
                let mut columns = BTreeMap::new();
                for table in &mut layout.context {
                    table.existing = true;
                    table.history = mode;
                    for (role, name) in &table.columns {
                        columns.insert(name.clone(), plan.types[table.type_key(role)].clone());
                    }
                }
                let columns = serde_json::to_string(
                    &columns
                        .iter()
                        .map(|(name, kind)| serde_json::json!({"name":name,"type":kind}))
                        .collect::<Vec<_>>(),
                )
                .unwrap();
                let driver = Catalog {
                    columns,
                    permission,
                    statements: vec![],
                };
                let rows = rows(&plan);
                let mut database = Planned {
                    driver,
                    plan,
                    rows,
                    writer: writer(),
                    proposal: layout.clone(),
                    own: layout.clone(),
                    lines: Vec::new(),
                    layout,
                    table: "fixture".into(),
                    registered: Default::default(),
                    registering: Default::default(),
                    measures: BTreeMap::new(),
                    names: Default::default(),
                    moved: Default::default(),
                    linked: Default::default(),
                    reports: Vec::new(),
                };
                let result = database.prepare().await;
                if permission || mode == crate::context_layout::History::AppendOnly {
                    result.unwrap();
                    assert!(!database.driver.statements.iter().any(|sql| {
                        sql.contains("fixture_assets")
                            || sql.contains("fixture_parts")
                            || sql.contains("fixture_points")
                    }));
                } else {
                    let error = result.unwrap_err().to_string();
                    assert!(error.contains("requires UPDATE permission"), "{error}");
                    assert!(database.driver.statements.is_empty());
                }
            }
        }
    }
    #[tokio::test]
    async fn missing_or_narrow_columns_refuse_before_any_statement() {
        for columns in ["[]", r#"[{"name":"id","type":"integer"}]"#, "malformed"] {
            let plan: SqlPlan =
                toml::from_str(include_str!("../../../connectors/native-postgres/sql.toml"))
                    .unwrap();
            let mut layout =
                crate::layout::Layout::parse(include_str!("../layouts/context.toml")).unwrap();
            for table in &mut layout.context {
                table.existing = true;
            }
            let driver = Catalog {
                columns: columns.into(),
                permission: true,
                statements: vec![],
            };
            let rows = rows(&plan);
            let mut database = Planned {
                driver,
                plan,
                rows,
                writer: writer(),
                proposal: layout.clone(),
                own: layout.clone(),
                lines: Vec::new(),
                layout,
                table: "fixture".into(),
                registered: Default::default(),
                registering: Default::default(),
                measures: BTreeMap::new(),
                names: Default::default(),
                moved: Default::default(),
                linked: Default::default(),
                reports: Vec::new(),
            };
            let cause = database.prepare().await.unwrap_err().to_string();
            assert!(cause.contains("fixture_assets"), "{cause}");
            assert!(database.driver.statements.is_empty());
        }
    }
}

#[cfg(test)]
#[path = "profile_measure_tests.rs"]
mod measure_tests;
