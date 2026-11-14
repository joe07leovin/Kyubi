//! Read-only SQL polling, reusing all three Batch 1 drivers and the shared cursor lifecycle.
use crate::{Connect, poll::PollDatabase};
use async_trait::async_trait;
use kyubi_core::{
    adapter::AdapterManifest, adapter_source::*, adapter_versions::PeerVersion,
    connection_setup::SetupDraft, credentials::CredentialValues,
};
use kyubi_poll_source::{Cursors, Observation, PollSource, Polling, SourceDocuments};
use std::num::{NonZeroU64, NonZeroUsize};
/// Package-owned polling budgets.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    /// Maximum encoded replay boundary bytes.
    pub position_bytes: NonZeroUsize,
    /// Optional fixture source-mode environment selector.
    pub mode_environment: String,
    /// Bounded engine profile bytes.
    pub profile_bytes: NonZeroUsize,
    /// Private runtime worker threads.
    pub runtime_threads: NonZeroUsize,
    /// Protocol response rows retained per poll.
    pub rows: NonZeroUsize,
    /// Exact encoded reading payload ceiling.
    pub row_bytes: NonZeroUsize,
    /// Whole SELECT/connect deadline.
    pub timeout_ms: NonZeroU64,
    /// Reference fixture pacing.
    pub poll_ms: NonZeroU64,
}
/// Read immutable package limits.
pub fn policy() -> Result<Policy, String> {
    kyubi_poll_source::document(
        "policy.toml",
        include_str!("../../../connectors/native-sql-in/policy.toml"),
    )
    .map_err(|_| "Invalid SQL source policy".into())
}
/// Source inventory with only implemented driver/version declarations.
pub static DOCUMENTS: SourceDocuments = SourceDocuments {
    setup: std::borrow::Cow::Borrowed(include_str!("../../../connectors/native-sql-in/setup.toml")),
    versions: std::borrow::Cow::Borrowed(include_str!(
        "../../../connectors/native-sql-in/versions.toml"
    )),
    rating: std::borrow::Cow::Borrowed(include_str!(
        "../../../connectors/native-sql-in/rating.toml"
    )),
    namespace: std::borrow::Cow::Borrowed("sql-poll"),
    contract: CREDENTIAL_SOURCE_VERSION,
    position_bytes: || Ok(policy()?.position_bytes),
};
static SELECTED: std::sync::OnceLock<SourceDocuments> = std::sync::OnceLock::new();
fn documents() -> &'static SourceDocuments {
    SELECTED.get().unwrap_or(&DOCUMENTS)
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct EngineProfile {
    setup: Option<String>,
    id: String,
    artifact: String,
    arguments: Vec<String>,
    public_reference: String,
    versions: Vec<String>,
    settings: std::collections::BTreeMap<String, String>,
}
fn select_profile(raw: &str) -> Result<(), String> {
    if raw.len() > policy()?.profile_bytes.get() {
        return Err("SQL profile exceeds byte budget".into());
    }
    let p: EngineProfile =
        kyubi_poll_source::document("profile.toml", raw).map_err(|_| "Invalid SQL profile")?;
    if p.id.is_empty()
        || p.artifact.is_empty()
        || p.arguments.is_empty()
        || p.public_reference.is_empty()
        || p.versions.is_empty()
    {
        return Err("SQL profile needs identity, artifact, versions and public sources".into());
    }
    let mut setup: toml::Value =
        kyubi_poll_source::document("setup.toml", p.setup.as_deref().unwrap_or(&DOCUMENTS.setup))
            .map_err(|_| "Invalid source form")?;
    setup["id"] = toml::Value::String(p.id);
    for (key, value) in p.settings {
        let fields = setup["fields"]
            .as_array_mut()
            .ok_or("Missing source fields")?;
        let field = fields
            .iter_mut()
            .find(|f| f["id"].as_str() == Some(&key))
            .ok_or("Unknown SQL profile setting")?;
        field["default"] = toml::Value::String(value);
    }
    let mut versions = DOCUMENTS.compatibility()?;
    versions
        .speaks
        .first_mut()
        .ok_or("Missing version rule")?
        .accepted = p.versions;
    versions.validate()?;
    let docs = SourceDocuments {
        setup: std::borrow::Cow::Owned(
            toml::to_string(&setup).map_err(|_| "Cannot capture source form")?,
        ),
        versions: std::borrow::Cow::Owned(
            toml::to_string(&versions).map_err(|_| "Cannot capture versions")?,
        ),
        rating: DOCUMENTS.rating.clone(),
        namespace: DOCUMENTS.namespace.clone(),
        contract: DOCUMENTS.contract,
        position_bytes: DOCUMENTS.position_bytes,
    };
    docs.declaration()?.initial_draft()?;
    SELECTED
        .set(docs)
        .map_err(|_| "SQL profile already selected".into())
}
/// Installed native manifest.
pub fn manifest(path: String, hash: String, bytes: u64) -> Result<AdapterManifest, String> {
    let mut manifest = documents().manifest(path, hash, bytes)?;
    if let kyubi_core::adapter::EntryPoint::Native { arguments, .. } = &mut manifest.entry {
        arguments.insert(0, "--poll-source".into());
    }
    Ok(manifest)
}
#[derive(Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ValueColumn {
    column: String,
    #[serde(rename = "type")]
    kind: String,
}
/// Validated neutral source table layout and reviewed SELECT grammar.
#[derive(Clone)]
pub struct Schema {
    key: String,
    signed_key: bool,
    values: Vec<ValueColumn>,
    time: String,
    time_format: String,
    query: String,
    cast: String,
    type_casts: std::collections::BTreeMap<String, String>,
    contiguous: bool,
}
impl Schema {
    /// Build a schema from source setup data, refusing unknown types and unsafe identifiers.
    pub fn parse(s: &SetupDraft) -> Result<Self, SourceFailure> {
        let get = |k: &str| s.values.get(k).cloned().ok_or(SourceFailure::Configuration);
        let key = get("key_column")?;
        crate::table(&key).map_err(|_| SourceFailure::Configuration)?;
        if !matches!(get("key_type")?.as_str(), "unsigned" | "signed") {
            return Err(SourceFailure::Configuration);
        }
        let values: Vec<ValueColumn> = serde_json::from_str(&get("value_columns")?)
            .map_err(|_| SourceFailure::Configuration)?;
        if values.is_empty() {
            return Err(SourceFailure::Configuration);
        }
        let mut names = std::collections::BTreeSet::new();
        for c in &values {
            crate::table(&c.column).map_err(|_| SourceFailure::Configuration)?;
            if !names.insert(&c.column)
                || !matches!(
                    c.kind.as_str(),
                    "json" | "text" | "signed" | "unsigned" | "float" | "boolean"
                )
            {
                return Err(SourceFailure::Configuration);
            }
        }
        let time = get("time_column")?;
        if !time.is_empty() {
            crate::table(&time).map_err(|_| SourceFailure::Configuration)?;
        }
        let policy = get("key_policy")?;
        if !matches!(policy.as_str(), "increasing" | "contiguous") {
            return Err(SourceFailure::Configuration);
        }
        let query = get("query_template")?;
        if !query.to_ascii_uppercase().starts_with("SELECT ") || query.contains(';') {
            return Err(SourceFailure::Configuration);
        }
        Ok(Self {
            signed_key: get("key_type")? == "signed",
            key,
            values,
            time,
            time_format: get("time_format")?,
            query,
            cast: get("cast_template")?,
            type_casts: serde_json::from_str(&get("type_casts")?)
                .map_err(|_| SourceFailure::Configuration)?,
            contiguous: policy == "contiguous",
        })
    }
    /// Render only original placeholders, never re-interpret identifiers or values.
    pub fn query(&self, table: &str, after: u64, limit: usize) -> Result<String, SourceFailure> {
        crate::table(table).map_err(|_| SourceFailure::Configuration)?;
        let cast = |column: &str, kind: &str| {
            self.type_casts
                .get(kind)
                .unwrap_or(&self.cast)
                .replace("{column}", column)
        };
        let fields = std::collections::BTreeMap::from([
            ("key", cast(&self.key, "key")),
            ("key_column", self.key.clone()),
            (
                "values",
                self.values
                    .iter()
                    .map(|c| cast(&c.column, &c.kind))
                    .collect::<Vec<_>>()
                    .join(","),
            ),
            (
                "time",
                if self.time.is_empty() {
                    "NULL".into()
                } else {
                    cast(&self.time, &self.time_format)
                },
            ),
            ("table", table.into()),
            ("after", after.to_string()),
            ("limit", limit.to_string()),
        ]);
        let mut out = String::new();
        let mut rest = self.query.as_str();
        while let Some(at) = rest.find('{') {
            out.push_str(&rest[..at]);
            rest = &rest[at + 1..];
            let end = rest.find('}').ok_or(SourceFailure::Configuration)?;
            out.push_str(
                fields
                    .get(&rest[..end])
                    .ok_or(SourceFailure::Configuration)?,
            );
            rest = &rest[end + 1..];
        }
        out.push_str(rest);
        if out.contains(';') || out.contains("--") || out.contains("/*") {
            return Err(SourceFailure::Configuration);
        }
        Ok(out)
    }
    fn row(&self, cells: Vec<Option<String>>) -> Result<crate::poll::PollRow, SourceFailure> {
        if cells.len() != self.values.len() + 2 {
            return Err(SourceFailure::Configuration);
        }
        let raw_key = cells[0].as_ref().ok_or(SourceFailure::Configuration)?;
        let key = if self.signed_key {
            u64::try_from(
                raw_key
                    .parse::<i64>()
                    .map_err(|_| SourceFailure::Configuration)?,
            )
            .map_err(|_| SourceFailure::Configuration)?
        } else {
            raw_key.parse().map_err(|_| SourceFailure::Configuration)?
        };
        let mut values = std::collections::BTreeMap::new();
        for (c, cell) in self.values.iter().zip(&cells[1..cells.len() - 1]) {
            let raw = match cell {
                None => "null".into(),
                Some(v) => match c.kind.as_str() {
                    "text" => serde_json::to_string(v).map_err(|_| SourceFailure::Configuration)?,
                    "json" => {
                        let _: &serde_json::value::RawValue =
                            serde_json::from_str(v).map_err(|_| SourceFailure::Configuration)?;
                        v.clone()
                    }
                    "signed" => v
                        .parse::<i64>()
                        .map_err(|_| SourceFailure::Configuration)?
                        .to_string(),
                    "unsigned" => v
                        .parse::<u64>()
                        .map_err(|_| SourceFailure::Configuration)?
                        .to_string(),
                    "float" => {
                        let n = v.parse::<f64>().map_err(|_| SourceFailure::Configuration)?;
                        if !n.is_finite() {
                            return Err(SourceFailure::Configuration);
                        }
                        serde_json::to_string(&n).map_err(|_| SourceFailure::Configuration)?
                    }
                    "boolean" => match v.as_str() {
                        "true" | "1" => "true".into(),
                        "false" | "0" => "false".into(),
                        _ => return Err(SourceFailure::Configuration),
                    },
                    _ => return Err(SourceFailure::Configuration),
                },
            };
            values.insert(
                c.column.clone(),
                serde_json::value::RawValue::from_string(raw)
                    .map_err(|_| SourceFailure::Configuration)?,
            );
        }
        let value = if values.len() == 1 {
            values
                .values()
                .next()
                .ok_or(SourceFailure::Configuration)?
                .get()
                .to_owned()
        } else {
            serde_json::to_string(&values).map_err(|_| SourceFailure::Configuration)?
        };
        let source_time_ms = cells
            .last()
            .and_then(|v| v.as_deref())
            .map(|v| kyubi_poll_source::parse_time(v, &self.time_format))
            .transpose()?;
        Ok(crate::poll::PollRow {
            key,
            value,
            source_time_ms,
        })
    }
}
/// Shared read lifecycle, without engine or driver copies.
pub type Native<D> = Polling<Sql<D>>;
/// Owned SELECT-only session. No destination preparation or transaction write is called.
pub struct Sql<D> {
    database: Box<dyn PollDatabase>,
    table: String,
    schema: Schema,
    _driver: std::marker::PhantomData<D>,
}
impl<D> Sql<D> {
    /// Inject a read-only row transport for the selected schema.
    pub fn with_database(
        database: Box<dyn PollDatabase>,
        s: &SetupDraft,
    ) -> Result<Self, SourceFailure> {
        Ok(Self {
            database,
            table: s.values["table"].clone(),
            schema: Schema::parse(s)?,
            _driver: std::marker::PhantomData,
        })
    }
}
#[async_trait]
impl<D: Connect + PollDatabase> PollSource for Sql<D> {
    fn documents() -> &'static SourceDocuments {
        documents()
    }
    fn validate(s: &SetupDraft) -> Result<(), SourceFailure> {
        documents()
            .declaration()
            .map_err(|_| SourceFailure::Configuration)?
            .validate_draft_details(s)
            .map_err(|_| SourceFailure::Configuration)?;
        crate::table(&s.values["table"]).map_err(|_| SourceFailure::Configuration)?;
        Schema::parse(s)?;
        let port = s.values["port"]
            .parse::<u16>()
            .map_err(|_| SourceFailure::Configuration)?;
        if port == 0 {
            return Err(SourceFailure::Configuration);
        }
        Ok(())
    }
    fn channels(s: &SetupDraft) -> Result<Vec<WireChannel>, SourceFailure> {
        Self::validate(s)?;
        Ok(vec![documents().channel(&s.values["table"])])
    }
    async fn connect(
        s: &SetupDraft,
        c: &CredentialValues,
    ) -> Result<(Self, Vec<PeerVersion>), SourceFailure> {
        Self::validate(s)?;
        let timeout = std::time::Duration::from_millis(
            policy()
                .map_err(|_| SourceFailure::Configuration)?
                .timeout_ms
                .get(),
        );
        let mut resolved = CredentialValues::new();
        for field in documents()
            .credentials()
            .map_err(|_| SourceFailure::Configuration)?
        {
            let key = match field.purpose {
                kyubi_core::credentials::CredentialPurpose::Username => "username",
                kyubi_core::credentials::CredentialPurpose::Password => "password",
                kyubi_core::credentials::CredentialPurpose::Token => "token",
            };
            if resolved
                .insert(
                    key.into(),
                    c.get(&field.field)
                        .ok_or(SourceFailure::Authentication)?
                        .clone(),
                )
                .is_some()
            {
                return Err(SourceFailure::Configuration);
            }
        }
        let (database, version) = tokio::time::timeout(timeout, D::connect(s, &resolved))
            .await
            .map_err(|_| SourceFailure::Unreachable)?
            .map_err(|_| SourceFailure::Unreachable)?;
        Ok((
            Self {
                database: Box::new(database),
                schema: Schema::parse(s)?,
                _driver: std::marker::PhantomData,
                table: s.values["table"].clone(),
            },
            vec![PeerVersion {
                label: documents()
                    .compatibility()
                    .map_err(|_| SourceFailure::Configuration)?
                    .speaks
                    .first()
                    .ok_or(SourceFailure::Configuration)?
                    .label
                    .clone(),
                version: Some(version),
            }],
        ))
    }
    async fn poll(
        &mut self,
        cursors: &Cursors,
        selected: &[WireChannel],
        limit: usize,
    ) -> Result<Vec<Observation>, SourceFailure> {
        let p = policy().map_err(|_| SourceFailure::Configuration)?;
        let selected = selected.first().ok_or(SourceFailure::Configuration)?;
        let after = cursors.stored(&self.table)?;
        let rows = tokio::time::timeout(
            std::time::Duration::from_millis(p.timeout_ms.get()),
            self.database.select(&self.schema.query(
                &self.table,
                after,
                limit.min(p.rows.get()),
            )?),
        )
        .await
        .map_err(|_| SourceFailure::Disconnected)?
        .map_err(|_| SourceFailure::Disconnected)?;
        let mut previous = after;
        let mut observations = Vec::new();
        if rows.len() > limit.min(p.rows.get()) {
            return Err(SourceFailure::Budget);
        }
        for cells in rows {
            let row = self.schema.row(cells)?;
            if row.key <= previous
                || self.schema.contiguous
                    && row.key != previous.checked_add(1).ok_or(SourceFailure::Budget)?
            {
                return Err(SourceFailure::Configuration);
            }
            previous = row.key;
            // Preserve the source field byte-for-byte as JSON text rather than coercing types.
            let _: &serde_json::value::RawValue =
                serde_json::from_str(&row.value).map_err(|_| SourceFailure::Configuration)?;
            let payload=kyubi_process::encode_bounded(&serde_json::json!({"identity":{"table":self.table,"key":row.key},"value_json":row.value,"source_time_ms":row.source_time_ms}),p.row_bytes.get()).map_err(|_|SourceFailure::Budget)?;
            observations.push(Observation {
                resource: self.table.clone(),
                position: row.key,
                sample: WireSample {
                    channel: selected.clone(),
                    payload,
                    source_time_ms: row.source_time_ms,
                    quality: Some(kyubi_core::QualityClass::Good.code()),
                    status: None,
                },
            });
        }
        Ok(observations)
    }
}
/// Serve the existing credential-aware source contract; source polling never writes SQL.
pub async fn run<D: Connect + PollDatabase>(args: &[String]) -> Result<(), String> {
    let limits = kyubi_source_process::server::arguments(args)?;
    kyubi_source_process::server::serve(
        tokio::io::stdin(),
        tokio::io::stdout(),
        &mut Native::<D>::default(),
        limits,
    )
    .await
    .map_err(|e| e.to_string())
}

/// Common source mode for an existing SQL wire executable. Engine profiles are only data.
pub fn command<D: Connect + PollDatabase>(args: &[String]) -> Result<(), String> {
    let mut args = args;
    let profile = if args
        .first()
        .is_some_and(|a| matches!(a.as_str(), "--profile" | "--profile-data"))
    {
        let value = args.get(1).ok_or("Missing SQL profile")?;
        if args[0] == "--profile" && !args.get(2).is_some_and(|a| a == "--package-manifest") {
            return Err("--profile is a metadata assembly input; run the captured --profile-data entry after review/install".into());
        }
        let raw = if args[0] == "--profile-data" {
            value.clone()
        } else {
            String::from_utf8(
                kyubi_fs::read_bounded(std::path::Path::new(value), policy()?.profile_bytes)
                    .map_err(|_| "Cannot read SQL profile")?,
            )
            .map_err(|_| "Profile must be UTF-8")?
        };
        select_profile(&raw)?;
        args = &args[2..];
        Some(raw)
    } else {
        None
    };
    if args.first().is_some_and(|a| a == "--package-manifest") {
        if args.len() != 4 {
            return Err("Expected artifact, fingerprint and bytes".into());
        }
        let mut m = manifest(
            args[1].clone(),
            args[2].clone(),
            args[3].parse().map_err(|_| "Invalid artifact bytes")?,
        )?;
        if let Some(raw) = profile
            && let kyubi_core::adapter::EntryPoint::Native { arguments, .. } = &mut m.entry
        {
            arguments.splice(1..1, ["--profile-data".into(), raw]);
        }
        print!(
            "{}",
            toml::to_string(&m).map_err(|_| "Cannot encode SQL profile manifest")?
        );
        return Ok(());
    }
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(policy()?.runtime_threads.get())
        .enable_all()
        .build()
        .map_err(|_| "Cannot start source runtime")?
        .block_on(run::<D>(args))
}

/// Existing wire executables can select source mode in a case-owned fixture environment.
pub fn fixture_mode() -> bool {
    policy()
        .ok()
        .is_some_and(|p| std::env::var_os(p.mode_environment).is_some())
}
