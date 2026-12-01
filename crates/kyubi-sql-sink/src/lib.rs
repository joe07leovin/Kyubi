//! Shared sealed-row identity and transaction orchestration. Drivers own SQL dialects.
/// Shared temporal context projection using reviewed layout identifiers.
pub mod context_layout;
/// Current tables with real foreign keys, and per-kind views.
pub mod current;
/// Default normalized table derivation.
pub mod derive;
/// Validation of destination-owned tables through reviewed catalog queries.
pub mod existing;
pub mod layout;
pub mod mapped;
/// A signed contract's table names: checked, applied, and renamed to (rows kept).
pub mod names;
pub mod readable;
pub mod rows;
use async_trait::async_trait;
use kyubi_core::{Envelope, LogId, SeqId};
use kyubi_sink_process::Error;
pub use readable::Readable;
pub mod profile;
/// Reviewed site-owned key mappings.
pub mod site_mapping;
pub mod values;
pub use values::Param;

type MeasureLabels = std::collections::BTreeMap<String, kyubi_context_contract::ConceptLabel>;

fn measure_labels(
    rows: &[kyubi_adapter_contract::adapter_sink::MappingRow],
) -> Result<MeasureLabels, Error> {
    let mut labels = MeasureLabels::new();
    for row in rows {
        if let Some(text) = row
            .fields
            .get(kyubi_adapter_contract::adapter_sink::MEASURE_LABEL)
        {
            let label = serde_json::from_str(text)
                .map_err(|e| Error::Detail(format!("invalid measure label: {e}")))?;
            if labels.insert(row.channel.clone(), label).is_some() {
                return Err(Error::Detail(format!(
                    "duplicate measurement label for channel {}",
                    row.channel
                )));
            }
        }
    }
    Ok(labels)
}

/// When each channel's measure label took effect (`MEASURE_LABEL_SINCE`), by channel. A label
/// given without its time is refused, never dated by a guess.
fn label_since(
    rows: &[kyubi_adapter_contract::adapter_sink::MappingRow],
) -> Result<std::collections::BTreeMap<String, i64>, Error> {
    use kyubi_adapter_contract::adapter_sink::{MEASURE_LABEL, MEASURE_LABEL_SINCE};
    rows.iter()
        .filter(|row| row.fields.contains_key(MEASURE_LABEL))
        .map(|row| {
            let since = row
                .fields
                .get(MEASURE_LABEL_SINCE)
                .and_then(|ms| ms.trim().parse::<i64>().ok())
                .filter(|ms| *ms >= 0)
                .ok_or_else(|| {
                    Error::Detail(format!(
                        "measurement label of channel {} has no valid time it took effect",
                        row.channel
                    ))
                })?;
            Ok((row.channel.clone(), since))
        })
        .collect()
}

/// A reading names its measure by number. With the labels `apart` (a labels table keeps them),
/// the number only, so a label that changes never changes a stored reading or splits its history;
/// otherwise the label beside the number, so it is never lost.
fn apply_label(row: &mut Row, labels: &MeasureLabels, apart: bool) {
    let label = row.readable.point_id.as_ref().and_then(|id| labels.get(id));
    row.readable.measure = label.map(|label| label.concept);
    row.readable.measure_label = label.filter(|_| !apart).cloned();
}

/// Exact evidence under a stable log/position key. A conflicting value must fail.
pub struct Row {
    /// This row accounts input, and must not become a history sample.
    pub folded: bool,
    /// Immutable site identity, sealed or the original box for older evidence.
    pub site: String,
    /// The site's name as its signed set-up gave it ("Porto Plant"), for readable rows; None
    /// when no name was signed. Never part of the evidence key.
    pub site_name: Option<String>,
    /// Complete log name from the host header.
    pub log_name: String,
    /// Full log identity, independent of the destination session.
    pub log: String,
    /// Unsigned sequence encoded without signed-database overflow.
    pub position: String,
    /// Lossless hexadecimal sealed-envelope bytes.
    pub evidence: String,
    /// Queryable companion fields under the same evidence key.
    pub readable: Readable,
    /// Sealed context set, when this row changes confirmed meaning.
    pub context: Option<kyubi_context_contract::context_rows::Snapshot>,
    /// What the output's format writes of this record (the CLR writer's typed rows); none when
    /// the format declares its kind not sent.
    pub typed: Vec<kyubi_clr::output::TypedRow>,
}
impl Row {
    /// One lossless row construction shared by every destination.
    ///
    /// # Errors
    /// The record's site is unknown to this reader, or its context does not open; the row is
    /// refused, never guessed.
    pub fn from_envelope(log: &LogId, envelope: &Envelope) -> Result<Self, RowRefused> {
        kyubi_observation_contract::validate(envelope.record())?;
        Ok(Self {
            folded: envelope
                .open::<kyubi_observation_contract::FoldedReadings>()
                .is_some(),
            site: envelope.site(log)?.to_string(),
            site_name: None,
            log_name: log.to_string(),
            log: log.genesis().to_string(),
            position: envelope.id().get().to_string(),
            evidence: kyubi_fs::hex::encode(&envelope.to_bytes()),
            readable: Readable::from_envelope(envelope),
            context: envelope
                .open::<kyubi_context_contract::context_rows::Snapshot>()
                .transpose()?,
            typed: Vec::new(),
        })
    }
    /// The same row carrying what the format writes of it.
    #[must_use]
    pub fn with_rows(mut self, typed: Vec<kyubi_clr::output::TypedRow>) -> Self {
        self.typed = typed;
        self
    }
    /// The same row carrying the site's signed name.
    #[must_use]
    pub fn named(mut self, site_name: Option<&str>) -> Self {
        self.site_name = site_name.map(str::to_owned);
        self
    }
}
/// The site's signed name the host gives a destination (`SITE_NAME_ENV`); None when not named.
pub fn site_name() -> Option<String> {
    kyubi_adapter_contract::adapter_sink::site_name()
}
/// The reviewed table is an unqualified ASCII identifier, never a SQL fragment.
pub fn table(value: &str) -> Result<&str, Error> {
    if value.is_empty()
        || !value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        || value.as_bytes()[0].is_ascii_digit()
    {
        return Err(Error::Protocol);
    }
    Ok(value)
}
/// Transaction port consumed by the shared delivery coordinator.
/// Implementations compare replayed evidence exactly. Raw SQL drivers implement [`Driver`]
/// instead; only a reviewed [`profile::Planned`] session supplies these operations.
///
/// An incomplete transaction cannot compile (this compiled before the split):
/// ```compile_fail
/// use kyubi_sql_sink::Database;
/// struct Incomplete;
/// #[async_trait::async_trait]
/// impl Database for Incomplete {}
/// ```
/// Rollback is required too; it cannot silently inherit a no-op:
/// ```compile_fail
/// use kyubi_sql_sink::{Database, Row};
/// use kyubi_sink_process::Error;
/// struct MissingRollback;
/// #[async_trait::async_trait]
/// impl Database for MissingRollback {
///     async fn prepare(&mut self) -> Result<(), Error> { Ok(()) }
///     async fn begin(&mut self) -> Result<(), Error> { Ok(()) }
///     async fn put(&mut self, _: &Row) -> Result<(), Error> { Ok(()) }
///     async fn commit(&mut self) -> Result<(), Error> { Ok(()) }
/// }
/// ```
#[async_trait]
pub trait Database: Send {
    /// Prepare row-dependent schema before the batch transaction (DDL may commit implicitly).
    async fn preflight(&mut self, _row: &Row) -> Result<(), Error> {
        Ok(())
    }
    /// Each measured channel's measure with its label and when that label took effect (ms, the
    /// signed decision that worded it); kept apart from the readings, by the next
    /// [`Database::prepare`], when the output has a labels table. `opened_ms` is when the output
    /// opened, by this host's clock: it dates a one-time change to rows already there, never a
    /// label. Whether it does: otherwise each reading carries its label.
    fn labels(
        &mut self,
        _labels: Vec<(String, kyubi_context_contract::ConceptLabel, i64)>,
        _opened_ms: i64,
    ) -> bool {
        false
    }
    /// Create the reviewed table if absent, preserving all existing rows.
    async fn prepare(&mut self) -> Result<(), Error>;
    /// Optional catalog inspection through the reviewed row session; no raw SQL escapes here.
    async fn describe(
        &mut self,
        _only: &[String],
    ) -> Result<Vec<kyubi_adapter_contract::adapter_sink::DescribedField>, Error> {
        Err(Error::Detail(
            "this output cannot describe its target".into(),
        ))
    }
    /// The map's fields as this database holds them, for the output's map gate: by default the
    /// containers are its tables, described as they are.
    async fn describe_mapped(
        &mut self,
        only: &[String],
        _lines: &[kyubi_adapter_contract::adapter_sink::MappedLine],
    ) -> Result<Vec<kyubi_adapter_contract::adapter_sink::DescribedField>, Error> {
        self.describe(only).await
    }
    /// What landed in the readings table, newest first, at most `limit`.
    async fn arrived(
        &mut self,
        _limit: std::num::NonZeroUsize,
        _after: Option<String>,
    ) -> Result<
        (
            Vec<kyubi_adapter_contract::adapter_sink::ArrivedItem>,
            Option<String>,
        ),
        Error,
    > {
        Err(Error::Detail(
            "this output cannot read back what arrived".into(),
        ))
    }
    /// What `row` would be written as under `lines`, rendered by the code that writes it: a
    /// reading's row (its table and each column with its value), or for a context snapshot a
    /// statement per table it writes. Nothing is written or changed.
    fn preview(
        &self,
        _lines: &[kyubi_adapter_contract::adapter_sink::MappedLine],
        _row: &Row,
    ) -> Result<Vec<kyubi_adapter_contract::adapter_sink::PreviewItem>, Error> {
        Err(Error::Detail(
            "this output cannot show what it will send without sending it".into(),
        ))
    }
    /// Write from a signed contract's lines from now on (the layout is only the proposal);
    /// empty lines restore the layout. A transport without a layout ignores them.
    async fn map(
        &mut self,
        _lines: &[kyubi_adapter_contract::adapter_sink::MappedLine],
    ) -> Result<(), Error> {
        Ok(())
    }
    async fn begin(&mut self) -> Result<(), Error>;
    /// Insert or verify an identical existing row, never overwrite conflicting evidence.
    async fn put(&mut self, row: &Row) -> Result<(), Error>;
    /// Return only after the database confirms commit.
    async fn commit(&mut self) -> Result<(), Error>;
    /// Abort failed work; a disconnected session must be discarded by its owner.
    async fn rollback(&mut self);
    /// Whether this error means the far side will never accept the row (profile data).
    fn refused(&self, _error: &Error) -> bool {
        false
    }
    /// What the output's format writes of `envelopes` (the CLR writer's typed rows, read from
    /// where the last confirmed batch left the writer); none for a database that writes no format.
    fn rows(
        &self,
        _envelopes: &[Envelope],
    ) -> Result<Option<kyubi_clr::writer::Batch<kyubi_clr::output::TypedRow>>, Error> {
        Ok(None)
    }
    /// The target confirmed `envelopes`: the format reads on from after them.
    fn confirmed(&mut self, _envelopes: &[Envelope]) -> Result<(), Error> {
        Ok(())
    }
    /// What the rows confirmed since the last call were written without, taken once.
    fn lost(&mut self) -> Option<kyubi_adapter_contract::adapter_sink::Lost> {
        None
    }
    /// The contract the next rows are written under, as the host cites it.
    fn contract(&mut self, _cited: Option<&str>) {}
    /// Resume mid-log from the record in force before the next one.
    fn resume(&mut self, _in_force: &Envelope) {}
}
/// Optional parameter transport. Both operations are required before it can be advertised.
#[async_trait]
pub trait Parameters: Send {
    /// Execute with values carried separately from statement text.
    async fn execute_bound(&mut self, sql: &str, params: &[Param]) -> Result<(), Error>;
    /// Query with values carried separately from statement text.
    async fn query_bound(&mut self, sql: &str, params: &[Param]) -> Result<Option<String>, Error>;
}
/// Raw SQL session, independent of row storage and transaction coordination.
#[async_trait]
pub trait Driver: Send {
    /// Execute a profile-owned statement over this existing session.
    async fn statement(&mut self, sql: &str) -> Result<(), Error>;
    /// Read one scalar from a profile-owned query over this existing session.
    async fn scalar(&mut self, sql: &str) -> Result<Option<String>, Error>;
    /// Explicit optional capability; returning a port requires implementing its operations.
    fn parameters(&mut self) -> Option<&mut dyn Parameters> {
        None
    }
    /// Dispatch bound values only through the declared parameter port.
    async fn execute(&mut self, sql: &str, params: &[Param]) -> Result<(), Error> {
        if params.is_empty() {
            self.statement(sql).await
        } else {
            self.parameters()
                .ok_or(Error::Protocol)?
                .execute_bound(sql, params)
                .await
        }
    }
    /// Dispatch a scalar query through its declared transport.
    async fn query(&mut self, sql: &str, params: &[Param]) -> Result<Option<String>, Error> {
        if params.is_empty() {
            self.scalar(sql).await
        } else {
            self.parameters()
                .ok_or(Error::Protocol)?
                .query_bound(sql, params)
                .await
        }
    }
}
/// A far-side answer with its own code; the driver reports it, profile data classifies it.
pub fn answered(code: impl std::fmt::Display, reason: impl std::fmt::Display) -> Error {
    Error::Answered {
        code: code.to_string(),
        reason: reason.to_string(),
    }
}
/// Persist the batch in input order. A lost commit acknowledgement is safe to replay.
/// A row the far side will never accept (by profile data) is reported as refused after
/// the rows before it are committed, so nothing else in the batch is held back by it.
pub async fn deliver(
    database: &mut dyn Database,
    log: &LogId,
    envelopes: Vec<Envelope>,
) -> Result<SeqId, Error> {
    deliver_named(database, log, None, envelopes).await
}
/// [`deliver`], with readable rows carrying the site's signed name. A record the format refuses
/// ends the batch as a refusal by the database does: the records before it are written and
/// confirmed, and it is reported refused, for the host to set aside.
pub async fn deliver_named(
    database: &mut dyn Database,
    log: &LogId,
    site_name: Option<&str>,
    envelopes: Vec<Envelope>,
) -> Result<SeqId, Error> {
    deliver_with_labels(
        database,
        log,
        site_name,
        (&MeasureLabels::new(), true),
        envelopes,
    )
    .await
}

async fn deliver_with_labels(
    database: &mut dyn Database,
    log: &LogId,
    site_name: Option<&str>,
    labels: (&MeasureLabels, bool),
    envelopes: Vec<Envelope>,
) -> Result<SeqId, Error> {
    let through = envelopes.last().ok_or(Error::Protocol)?.id();
    let mut write = envelopes.len();
    let mut refused = None;
    if let Some(batch) = database.rows(&envelopes)?
        && let Some((at, reason)) = batch.refused
    {
        write = envelopes
            .iter()
            .position(|e| e.id() == at)
            .ok_or(Error::Protocol)?;
        refused = Some(Error::Refused { at, reason });
    }
    if write > 0 {
        match transaction(database, log, site_name, labels, &envelopes[..write]).await {
            Ok(()) => {}
            Err((index, error)) if index < write && database.refused(&error) => {
                if index > 0 {
                    transaction(database, log, site_name, labels, &envelopes[..index])
                        .await
                        .map_err(|(_, error)| error)?;
                }
                write = index;
                refused = Some(Error::Refused {
                    at: envelopes[index].id(),
                    reason: error.to_string(),
                });
            }
            Err((_, error)) => return Err(error),
        }
        if write > 0 {
            database.confirmed(&envelopes[..write])?;
        }
    }
    match refused {
        Some(error) => Err(error),
        None => Ok(through),
    }
}
/// One transaction; a failure names the row index (the batch length for commit).
/// Why a record cannot become a row: its site is unknown, or its context does not open.
#[derive(Debug, thiserror::Error)]
pub enum RowRefused {
    /// The record's site is unknown to this reader.
    #[error(transparent)]
    Site(#[from] kyubi_core::SiteUnknown),
    /// The record's context snapshot does not open.
    #[error("context snapshot does not open: {0}")]
    Context(#[from] kyubi_core::DecodeError),
}

/// A row that cannot be built is refused, named once with its reason.
fn site_refused(error: RowRefused) -> Error {
    Error::Detail(error.to_string())
}

async fn transaction(
    database: &mut dyn Database,
    log: &LogId,
    site_name: Option<&str>,
    (labels, apart): (&MeasureLabels, bool),
    envelopes: &[Envelope],
) -> Result<(), (usize, Error)> {
    // What the format writes of each record, read once for the whole transaction.
    let mut typed: std::collections::BTreeMap<SeqId, Vec<kyubi_clr::output::TypedRow>> =
        std::collections::BTreeMap::new();
    if let Some(batch) = database.rows(envelopes).map_err(|e| (0, e))? {
        for (at, row) in batch.items {
            typed.entry(at).or_default().push(row);
        }
    }
    let row = |index: usize, envelope: &Envelope| {
        Row::from_envelope(log, envelope)
            .map(|mut row| {
                apply_label(&mut row, labels, apart);
                row.named(site_name)
                    .with_rows(typed.get(&envelope.id()).cloned().unwrap_or_default())
            })
            .map_err(|e| (index, site_refused(e)))
    };
    for (index, envelope) in envelopes.iter().enumerate() {
        database
            .preflight(&row(index, envelope)?)
            .await
            .map_err(|e| (index, e))?;
    }
    database.begin().await.map_err(|e| (envelopes.len(), e))?;
    for (index, envelope) in envelopes.iter().enumerate() {
        let row = row(index, envelope)?;
        if let Err(error) = database.put(&row).await {
            database.rollback().await;
            return Err((index, error));
        }
    }
    if let Err(error) = database.commit().await {
        database.rollback().await;
        return Err((envelopes.len(), error));
    }
    Ok(())
}

/// Package-owned documents passed explicitly; no registry of adapter identities.
pub struct Documents<'a> {
    /// Optional generic SQL lifecycle data.
    pub sql: Option<&'a str>,
    /// Form declaration.
    pub setup: &'a str,
    /// Explicit Reference-field purposes and resolved value bounds.
    pub credentials: &'a str,
    /// Delivery budgets.
    pub delivery: &'a str,
    /// Compatibility labels.
    pub versions: &'a str,
    /// Reference conditions.
    pub rating: &'a str,
    pub namespace: &'a str,
    /// The package's own backend (without a SQL plan) answers "describe yourself" for its
    /// contract check; a SQL plan describes by its catalog question instead.
    pub describes: bool,
    /// Whether the package writes from the signed contract's lines (`mapped`): the host sends
    /// them with every batch. False for one whose writer is a CLR write profile (the lines only
    /// say which of its fields the contract maps).
    pub writes_lines: bool,
}
/// Read a concrete package's runtime policy through the standard data port.
pub fn policy(default: &str) -> Result<toml::Value, String> {
    kyubi_sink_process::data::toml("policy.toml", default)
}
#[derive(serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct CredentialFile {
    credentials: Vec<kyubi_credentials::CredentialDeclaration>,
}
impl profile::SqlPlan {
    fn declare_records(
        &self,
        manifest: &mut kyubi_adapter_contract::adapter::AdapterManifest,
    ) -> Result<(), String> {
        if self.context_prepare.is_some() {
            kyubi_sink_context::enable(manifest)?;
        }
        if let Some(contract) = &self.rules_evidence {
            manifest
                .sink
                .as_mut()
                .ok_or("Missing sink declaration")?
                .capabilities
                .insert(kyubi_adapter_contract::adapter_sink::Capability::Rules);
            manifest.compatibility.speaks.push(
                kyubi_adapter_contract::adapter_versions::VersionRule {
                    label: contract.label.clone(),
                    accepted: vec![contract.version.clone()],
                    minimum: None,
                    maximum: None,
                },
            );
        }
        Ok(())
    }

    fn record_versions(&self) -> Vec<kyubi_adapter_contract::adapter_versions::PeerVersion> {
        let mut peers = if self.context_prepare.is_some() {
            kyubi_sink_context::speaks()
        } else {
            Vec::new()
        };
        peers.extend(self.rules_evidence.iter().map(|contract| {
            kyubi_adapter_contract::adapter_versions::PeerVersion {
                label: contract.label.clone(),
                version: Some(contract.version.clone()),
            }
        }));
        peers
    }
}

impl Documents<'_> {
    /// Validated package-owned requirements; field names never choose credential purpose.
    ///
    /// # Errors
    /// The data is malformed or does not cover the exact declared Reference fields.
    pub fn credential_requirements(
        &self,
    ) -> Result<Vec<kyubi_credentials::CredentialDeclaration>, String> {
        let data: CredentialFile =
            kyubi_sink_process::data::toml("credentials.toml", self.credentials)
                .map_err(|_| "Invalid credential declaration data")?;
        kyubi_adapter_contract::adapter::validate_credential_fields(
            &self.declaration()?,
            &data.credentials,
        )
        .map_err(|error| error.to_string())?;
        Ok(data.credentials)
    }
    /// Read the generic SQL lifecycle document, if supplied.
    pub fn sql_plan(&self) -> Result<Option<profile::SqlPlan>, String> {
        self.sql
            .map(|default| kyubi_sink_process::data::toml("sql.toml", default))
            .transpose()
    }

    /// Decode delivery limits from the reviewed package.
    pub fn delivery(&self) -> Result<kyubi_adapter_contract::adapter_sink::DeliveryPolicy, String> {
        kyubi_sink_process::data::toml("delivery.toml", self.delivery).map_err(|e| e.to_string())
    }
    /// Decode supported peer evidence and representations.
    pub fn compatibility(
        &self,
    ) -> Result<kyubi_adapter_contract::adapter_versions::Compatibility, String> {
        kyubi_sink_process::data::toml("versions.toml", self.versions).map_err(|e| e.to_string())
    }
    /// Build the form using representation choices from compatibility data.
    pub fn declaration(
        &self,
    ) -> Result<kyubi_adapter_contract::connection_setup::SetupAdapter, String> {
        Ok(self.compatibility()?.setup(
            kyubi_sink_process::data::toml("setup.toml", self.setup).map_err(|e| e.to_string())?,
        ))
    }
    /// Refuse unknown fields and representations before any connection.
    pub fn validate(
        &self,
        settings: &kyubi_adapter_contract::connection_setup::SetupDraft,
    ) -> Result<(), Error> {
        self.credential_requirements().map_err(Error::Detail)?;
        self.declaration()
            .map_err(Error::Detail)?
            .validate_draft_details(settings)
            .map_err(|error| Error::Detail(error.to_string()))?;
        self.compatibility()
            .map_err(Error::Detail)?
            .check_selection(settings)
            .map_err(|error| Error::Detail(error.to_string()))
    }
    /// Build the shared native package manifest with only declared reference fields.
    pub fn manifest(
        &self,
        path: String,
        sha256: String,
        bytes: u64,
    ) -> Result<kyubi_adapter_contract::adapter::AdapterManifest, String> {
        use kyubi_adapter_contract::adapter::PackageFile;
        let declaration = self.declaration()?;
        let credentials = self.credential_requirements()?;
        let mut manifest = kyubi_sink_process::package::manifest(
            kyubi_sink_process::package::NativeArtifact {
                file: PackageFile {
                    path,
                    sha256,
                    bytes,
                },
                version: env!("CARGO_PKG_VERSION").into(),
            },
            declaration,
            self.delivery()?,
            kyubi_sink_process::data::toml("rating.toml", self.rating)
                .map_err(|e| e.to_string())?,
            credentials,
            vec![self.namespace.into()],
            self.compatibility()?,
        )?;
        manifest
            .validate_credentials()
            .map_err(|error| error.to_string())?;
        if let Some(plan) = self.sql_plan()? {
            plan.declare_records(&mut manifest)?;
        }
        Ok(manifest)
    }
}
/// The output's writer: the write profile its `format` setting names among the shapes this
/// package serves, of the `row` family every SQL output takes (`formats.toml`).
///
/// # Errors
/// The format is not one this package serves, or does not load.
pub fn writer(
    documents: &Documents<'_>,
    settings: &kyubi_adapter_contract::connection_setup::SetupDraft,
) -> Result<kyubi_clr::writer::Writer, Error> {
    kyubi_clr::writer::Writer::selected(
        settings
            .values
            .get(kyubi_adapter_contract::adapter_versions::FORMAT)
            .map(String::as_str),
        &kyubi_sink_process::data::text("formats.toml", include_str!("../formats.toml"))
            .map_err(Error::Detail)?,
        &documents.compatibility().map_err(Error::Detail)?.formats(),
    )
    .map_err(Error::Detail)
}
/// Safe fixed protocol failure: driver diagnostics may contain credentials or evidence.
pub fn failure<E>(_: E) -> Error {
    Error::Protocol
}
/// Extract one explicitly resolved secret, never persist or log its value.
pub fn credential<'a>(
    values: &'a kyubi_credentials::CredentialValues,
    name: &str,
) -> Result<&'a str, Error> {
    values.get(name).map(|v| v.expose()).ok_or(Error::Protocol)
}
/// Database transport opening and peer evidence belong to the driver.
#[async_trait]
pub trait Connect: Driver + Sized + 'static {
    /// Establish the same transport with profile-owned session/version choices.
    async fn connect_profile(
        settings: &kyubi_adapter_contract::connection_setup::SetupDraft,
        credentials: &kyubi_credentials::CredentialValues,
        plan: &profile::SqlPlan,
    ) -> Result<(Self, String), Error>;
    /// Open a transport without a profile (not a row transaction).
    async fn connect(
        settings: &kyubi_adapter_contract::connection_setup::SetupDraft,
        credentials: &kyubi_credentials::CredentialValues,
    ) -> Result<(Self, String), Error>;
}
/// Shared SQL sink session; no dialect, protocol or driver dispatch.
pub struct Sql<'a, D> {
    /// Package metadata, injected by the concrete package.
    pub documents: &'a Documents<'a>,
    database: Option<Box<dyn Database>>,
    profile: Option<profile::SqlPlan>,
    _driver: std::marker::PhantomData<D>,
    log: Option<LogId>,
    site_name: Option<String>,
    labels: MeasureLabels,
    /// Whether a labels table keeps the labels apart from the readings.
    labels_apart: bool,
    peers: Vec<kyubi_adapter_contract::adapter_versions::PeerVersion>,
    /// The signed contract's lines the next delivery is written from.
    lines: Vec<kyubi_adapter_contract::adapter_sink::MappedLine>,
    /// The contract the host cites for the next rows (kept for a session opened later).
    contract: Option<String>,
}
impl<'a, D> Sql<'a, D> {
    /// Attach a reviewed data plan, without selecting a vendor in shared code.
    pub fn with_profile(mut self, plan: profile::SqlPlan) -> Self {
        self.profile = Some(plan);
        self
    }
    /// Construct an unopened package session.
    pub fn new(documents: &'a Documents<'a>) -> Self {
        Self {
            documents,
            database: None,
            profile: None,
            _driver: std::marker::PhantomData,
            log: None,
            site_name: None,
            labels: MeasureLabels::new(),
            labels_apart: false,
            peers: Vec::new(),
            lines: Vec::new(),
            contract: None,
        }
    }
}
#[async_trait]
impl<D: Connect> kyubi_sink_process::server::Backend for Sql<'_, D> {
    fn speaks(&self) -> Vec<kyubi_adapter_contract::adapter_versions::PeerVersion> {
        if let Some(plan) = &self.profile {
            plan.record_versions()
        } else {
            self.documents
                .sql_plan()
                .ok()
                .flatten()
                .map(|p| p.record_versions())
                .unwrap_or_default()
        }
    }
    fn peer_versions(&self) -> Vec<kyubi_adapter_contract::adapter_versions::PeerVersion> {
        self.peers.clone()
    }
    async fn validate(
        &mut self,
        settings: kyubi_adapter_contract::connection_setup::SetupDraft,
    ) -> Result<(), Error> {
        self.documents.validate(&settings)?;
        if let Some(plan) = &self.profile {
            plan.validate()?;
        }
        let base = table(settings.values.get("table").ok_or(Error::Protocol)?)?;
        let layout = layout::Layout::selected(&settings)?;
        layout.table(base)?;
        let plan = self
            .profile
            .clone()
            .or(self.documents.sql_plan().map_err(failure)?)
            .ok_or_else(|| Error::Detail("SQL destination requires a reviewed SQL plan".into()))?;
        layout.definitions(&plan.types)?;
        crate::context_layout::prepare(&layout, base, &plan)?;
        // The format's tables are named and typed before anything connects.
        rows::RowTables::new(
            writer(self.documents, &settings)?.profile(),
            plan.row_target()?,
            &plan,
            base,
        )?;
        Ok(())
    }
    async fn open(
        &mut self,
        log: LogId,
        settings: kyubi_adapter_contract::connection_setup::SetupDraft,
        mappings: Vec<kyubi_adapter_contract::adapter_sink::MappingRow>,
        credentials: kyubi_credentials::CredentialValues,
    ) -> Result<(), Error> {
        let labels = measure_labels(&mappings)?;
        self.validate(settings.clone())
            .await
            .map_err(|error| Error::Detail(format!("Destination settings: {error}")))?;
        if self.profile.is_none() {
            self.profile = self.documents.sql_plan().map_err(failure)?;
        }
        let plan = self
            .profile
            .as_ref()
            .ok_or_else(|| Error::Detail("SQL destination requires a reviewed SQL plan".into()))?;
        let (driver, version) = D::connect_profile(&settings, &credentials, plan)
            .await
            .map_err(|error| Error::Detail(format!("Destination connection: {error}")))?;
        let version = plan.version(&version)?;
        let mut writer = writer(self.documents, &settings)?;
        writer.open(log.clone());
        writer.contract(self.contract.as_deref());
        let mut database: Box<dyn Database> = Box::new(profile::Planned::new(
            driver,
            plan.clone(),
            &settings,
            writer,
        )?);
        let compatibility = self.documents.compatibility().map_err(Error::Detail)?;
        self.peers = compatibility
            .speaks
            .iter()
            .map(
                |rule| kyubi_adapter_contract::adapter_versions::PeerVersion {
                    label: rule.label.clone(),
                    version: Some(version.clone()),
                },
            )
            .collect();
        compatibility
            .check_peer(&self.peers)
            .map_err(|error| Error::Detail(error.to_string()))?;
        // A label row is dated by when the label took effect (its signed decision, given with
        // it), never by this host's clock: a backlog delivered after a relabel is labelled by
        // when each reading was observed. The clock dates only a one-time change.
        let since = label_since(&mappings)?;
        let opened_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
        let apart = database.labels(
            labels
                .iter()
                .map(|(channel, label)| {
                    (
                        channel.clone(),
                        label.clone(),
                        since.get(channel).copied().unwrap_or(0),
                    )
                })
                .collect(),
            opened_ms,
        );
        database
            .prepare()
            .await
            .map_err(|error| Error::Detail(format!("Destination table preparation: {error}")))?;
        self.database = Some(database);
        self.log = Some(log);
        self.site_name = site_name();
        self.labels = labels;
        self.labels_apart = apart;
        Ok(())
    }
    async fn describe(
        &mut self,
        only: Vec<String>,
    ) -> Result<Vec<kyubi_adapter_contract::adapter_sink::DescribedField>, Error> {
        self.database
            .as_mut()
            .ok_or(Error::Io)?
            .describe_mapped(&only, &self.lines)
            .await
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
        self.database
            .as_mut()
            .ok_or(Error::Io)?
            .arrived(limit, after)
            .await
    }
    fn lines(&mut self, lines: Vec<kyubi_adapter_contract::adapter_sink::MappedLine>) {
        self.lines = lines;
    }
    fn contract(&mut self, contract: Option<String>) {
        if let Some(database) = self.database.as_mut() {
            database.contract(contract.as_deref());
        }
        self.contract = contract;
    }
    fn resume(&mut self, in_force: Envelope) {
        if let Some(database) = self.database.as_mut() {
            database.resume(&in_force);
        }
    }
    /// What the delivery would write of `envelopes`, by its own writer, without writing it: each
    /// record the format writes as its statements, each it declares not sent or refuses with why
    /// (never hidden), newest first. The writer's reader is left as it was.
    async fn preview(
        &mut self,
        envelopes: Vec<Envelope>,
        lines: Vec<kyubi_adapter_contract::adapter_sink::MappedLine>,
        limit: std::num::NonZeroUsize,
    ) -> Result<(Vec<kyubi_adapter_contract::adapter_sink::PreviewItem>, u64), Error> {
        use kyubi_sink_process::preview;
        let database = self.database.as_ref().ok_or(Error::Io)?;
        let log = self.log.as_ref().ok_or(Error::Protocol)?;
        let batch = database
            .rows(&envelopes)?
            .ok_or_else(|| Error::Detail("this output writes no format".into()))?;
        let mut items: Vec<(SeqId, kyubi_adapter_contract::adapter_sink::PreviewItem)> = batch
            .not_sent
            .iter()
            .map(|n| (n.at, preview::declared(n.at.get(), &n.kind, &n.why)))
            .collect();
        if let Some((at, why)) = &batch.refused {
            let mut pieces = Vec::new();
            preview::push(&mut pieces, format!("refused, not sent: {why}"));
            items.push((*at, preview::item("refused", pieces)));
        }
        let mut typed: std::collections::BTreeMap<SeqId, Vec<kyubi_clr::output::TypedRow>> =
            std::collections::BTreeMap::new();
        for (at, row) in batch.items {
            typed.entry(at).or_default().push(row);
        }
        for envelope in &envelopes {
            let Some(rows) = typed.remove(&envelope.id()) else {
                continue;
            };
            let mut row = Row::from_envelope(log, envelope)
                .map_err(|e| Error::Detail(e.to_string()))?;
            apply_label(&mut row, &self.labels, self.labels_apart);
            let row = row.named(self.site_name.as_deref()).with_rows(rows);
            for item in database.preview(&lines, &row)? {
                items.push((envelope.id(), item));
            }
        }
        let more = items.len().saturating_sub(limit.get());
        // Newest first, each record's statements in the order they are sent.
        items.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
        let items = items
            .into_iter()
            .take(limit.get())
            .map(|(_, item)| item)
            .collect();
        Ok((items, u64::try_from(more).unwrap_or(u64::MAX)))
    }
    async fn deliver(&mut self, envelopes: Vec<Envelope>) -> Result<SeqId, Error> {
        self.database
            .as_mut()
            .ok_or(Error::Io)?
            .map(&self.lines)
            .await?;
        let result = deliver_with_labels(
            self.database.as_mut().ok_or(Error::Io)?.as_mut(),
            self.log.as_ref().ok_or(Error::Protocol)?,
            self.site_name.as_deref(),
            (&self.labels, self.labels_apart),
            envelopes,
        )
        .await;
        // A refused row leaves the session usable; anything else is discarded.
        if result.is_err() && !matches!(result, Err(Error::Refused { .. })) {
            self.database = None;
        }
        result
    }
    fn lost(&mut self) -> Option<kyubi_adapter_contract::adapter_sink::Lost> {
        self.database.as_mut().and_then(|database| database.lost())
    }
    async fn close(&mut self) -> Result<(), Error> {
        self.database = None;
        self.log = None;
        Ok(())
    }
}

/// The readable-names and history-foreign-key walk every SQL package runs on a real server.
#[cfg(feature = "test-support")]
pub mod names_walk;
/// The site-owned database walk every SQL package runs on a real server.
#[cfg(feature = "test-support")]
pub mod site_owned_walk;
/// Shared installed-process fixture lifecycle; transport simulators are package-owned.
#[cfg(feature = "test-support")]
#[allow(clippy::unwrap_used, clippy::expect_used)]
pub mod qualification {
    use super::*;
    use kyubi_adapter_contract::adapter_sink::DeliveryPolicy;
    use kyubi_credentials::{CredentialValues, SecretValue};
    use kyubi_sink_process::{
        Delivery, DeliveryFactory, Host,
        conformance::{self, Fixture, RecordedDelivery},
    };
    use std::{
        io::{BufRead, BufReader},
        path::{Path, PathBuf},
        process::{Child, Command, Stdio},
        sync::{Arc, Mutex},
    };
    /// Real installed host and independently recorded remote receipts.
    pub struct Installed {
        package: conformance::InstalledFixture,
        host: Host,
        directory: tempfile::TempDir,
        child: Mutex<Child>,
        confirmed: Arc<Mutex<Vec<SeqId>>>,
        policy: DeliveryPolicy,
        /// The installed output's writer, as its settings select it (none for a package that
        /// writes no format): what the format writes of a record, independently of the output.
        writer: Option<kyubi_clr::writer::Writer>,
    }
    #[derive(Default)]
    struct FixtureOptions<'a> {
        version: Option<&'a str>,
        profile_bytes: Option<&'a [u8]>,
        simulator_arguments: &'a [String],
        context: bool,
    }
    impl Installed {
        /// Start an owned loopback protocol server and install the native artifact.
        pub fn new(
            binary: &Path,
            simulator: &Path,
            documents: &'static Documents<'static>,
            manifest: impl Fn(
                String,
                String,
                u64,
            )
                -> Result<kyubi_adapter_contract::adapter::AdapterManifest, String>,
            version: Option<&str>,
        ) -> Arc<Self> {
            Self::configured(
                binary,
                simulator,
                documents,
                manifest,
                FixtureOptions {
                    version,
                    ..Default::default()
                },
            )
        }
        /// Select the shipped temporal layout over the same real installed host.
        pub fn new_context(
            binary: &Path,
            simulator: &Path,
            documents: &'static Documents<'static>,
            manifest: impl Fn(
                String,
                String,
                u64,
            )
                -> Result<kyubi_adapter_contract::adapter::AdapterManifest, String>,
        ) -> Arc<Self> {
            Self::configured(
                binary,
                simulator,
                documents,
                manifest,
                FixtureOptions {
                    context: true,
                    ..Default::default()
                },
            )
        }
        /// Install a data profile over the same generic binary and existing shared host.
        pub fn new_profile(
            binary: &Path,
            simulator: &Path,
            base: &Documents<'_>,
            path: &Path,
            version: Option<&str>,
        ) -> Arc<Self> {
            let fixture: toml::Value = toml::from_str(
                &std::fs::read_to_string(path.parent().unwrap().join("policy.toml")).unwrap(),
            )
            .unwrap();
            let limit = usize::try_from(fixture["profile_bytes"].as_integer().unwrap())
                .unwrap()
                .try_into()
                .unwrap();
            let profile = crate::profile::Profile::load(base, path, limit).unwrap();
            let documents = profile.documents();
            Self::configured(
                binary,
                simulator,
                &documents,
                |name, hash, bytes| profile.manifest(name, hash, bytes),
                FixtureOptions {
                    version,
                    profile_bytes: Some(profile.bytes()),
                    simulator_arguments: &[path.parent().unwrap().display().to_string()],
                    context: false,
                },
            )
        }
        fn configured(
            binary: &Path,
            simulator: &Path,
            documents: &Documents<'_>,
            manifest: impl Fn(
                String,
                String,
                u64,
            )
                -> Result<kyubi_adapter_contract::adapter::AdapterManifest, String>,
            options: FixtureOptions<'_>,
        ) -> Arc<Self> {
            let FixtureOptions {
                version,
                profile_bytes,
                simulator_arguments,
                context,
            } = options;
            let directory = tempfile::tempdir().unwrap();
            let control = directory.path().join("control");
            std::fs::write(&control, "ready").unwrap();
            let mut command = Command::new(
                std::env::var_os("KYUBI_TEST_PLUGIN_PYTHON").unwrap_or_else(|| "python3".into()),
            );
            command
                .env("KYUBI_FIXTURE_TOKEN", "PRIVATE-CREDENTIAL-CANARY")
                .arg(simulator)
                .args(simulator_arguments)
                .arg("0")
                .arg(directory.path().join("receipts.jsonl"))
                .arg(&control);
            if let Some(version) = version {
                command.arg(version);
            }
            if context {
                command.env(
                    "KYUBI_FIXTURE_LAYOUT",
                    Path::new(env!("CARGO_MANIFEST_DIR")).join("layouts/context.toml"),
                );
            }
            let mut child = command
                .stdout(Stdio::piped())
                .stderr(Stdio::inherit())
                .spawn()
                .unwrap();
            let mut ready = String::new();
            BufReader::new(child.stdout.take().unwrap())
                .read_line(&mut ready)
                .unwrap();
            let endpoint = ready
                .trim()
                .strip_prefix("READY ")
                .expect("simulator readiness");
            let (host, port) = endpoint.rsplit_once(':').unwrap();
            let package =
                conformance::install_native(directory.path(), binary, |name, hash, bytes| {
                    if let Some(profile) = profile_bytes {
                        std::fs::write(directory.path().join("candidate/profile.toml"), profile)
                            .map_err(|_| "Cannot stage reviewed profile")?;
                    }
                    manifest(name, hash, bytes)
                })
                .unwrap();
            let mut settings = package.package.manifest.setup.initial_draft().unwrap();
            if settings.values.contains_key("host") {
                settings.values.insert("host".into(), host.into());
                settings.values.insert("port".into(), port.into());
                settings.values.insert("tls".into(), "disabled".into());
            } else {
                settings.values.insert(
                    "endpoint".into(),
                    format!(
                        "http://{endpoint}/{}",
                        settings.values["endpoint"]
                            .split_once("://")
                            .and_then(|(_, rest)| rest.split_once('/'))
                            .map(|(_, path)| path)
                            .unwrap_or_default()
                    ),
                );
            }
            // The plant model's layout, for a package whose writer has layouts (one writing
            // through a CLR write profile writes context sets as that profile says).
            let model = crate::layout::model_setting().unwrap();
            if context && settings.values.contains_key(&model) {
                settings.values.insert(model, "tables".into());
            }
            let mut credentials = CredentialValues::new();
            for field in &package.package.manifest.credentials {
                credentials.insert(
                    field.field.clone(),
                    SecretValue::new(
                        if field.field == "username" {
                            "fixture"
                        } else {
                            "PRIVATE-CREDENTIAL-CANARY"
                        }
                        .into(),
                        field.value_max_bytes,
                    )
                    .unwrap(),
                );
            }
            let writer = crate::writer(documents, &settings).ok();
            let host = conformance::installed_host(&package, settings, credentials).unwrap();
            Arc::new(Self {
                package,
                host,
                directory,
                child: Mutex::new(child),
                confirmed: Arc::default(),
                policy: documents.delivery().unwrap(),
                writer,
            })
        }
        /// The installed host, as the connection Test and the running output use it.
        pub fn host(&self) -> &Host {
            &self.host
        }
        /// Independent remote rows, not local delivery acknowledgements.
        pub fn rows(&self) -> Vec<serde_json::Value> {
            let path = self.directory.path().join("receipts.jsonl");
            if !path.exists() {
                return vec![];
            }
            std::fs::read_to_string(path)
                .unwrap()
                .lines()
                .map(|l| serde_json::from_str(l).unwrap())
                .collect()
        }
        /// Remote fault control: ready, blocked, or commit with a lost acknowledgement.
        pub fn control(&self, mode: &str) {
            std::fs::write(self.directory.path().join("control"), mode).unwrap();
        }
        /// Owned receipt path for independent inspection.
        pub fn receipts(&self) -> PathBuf {
            self.directory.path().join("receipts.jsonl")
        }
    }
    /// The same acknowledged context scenario and independent query for each SQL/HTTP package.
    pub async fn context(fixture: Arc<Installed>) {
        conformance::context_contract(fixture.as_ref(), &fixture.policy).await;
        let script = "import sys,runpy; from pathlib import Path; runpy.run_path(sys.argv[1])['verify'](Path('.'),False,sys.argv[2],'',0,sys.argv[3])";
        let result = Command::new(std::env::var_os("KYUBI_TEST_PLUGIN_PYTHON").unwrap())
            .args(["-c", script])
            .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/context_probe.py"))
            .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("layouts/context.toml"))
            .arg(fixture.receipts())
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
    /// Qualify every data profile for this generic binary with the existing shared helpers.
    pub async fn profiles(binary: &Path, documents: &Documents<'_>, check: &str) {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let base: toml::Value = toml::from_str(documents.setup).unwrap();
        let mut failures = Vec::new();
        let mut paths: Vec<_> = std::fs::read_dir(root.join("connectors"))
            .unwrap()
            .map(|p| p.unwrap().path().join("profile.toml"))
            .filter(|p| p.is_file())
            .collect();
        paths.sort();
        for path in paths {
            let data: toml::Value =
                toml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            if data.get("base").and_then(toml::Value::as_str) != base["id"].as_str() {
                continue;
            }
            let fixture = || {
                Installed::new_profile(
                    binary,
                    &root.join("crates/kyubi-sql-sink/tests/profile_simulator.py"),
                    documents,
                    &path,
                    None,
                )
            };
            let outcome = match check {
                "contract" => {
                    tokio::spawn(conformance::contract(fixture(), fixture(), fixture())).await
                }
                "replay" => tokio::spawn(replay(fixture())).await,
                "blocked" => tokio::spawn(blocked(fixture())).await,
                "hostile" => tokio::spawn(hostile(fixture())).await,
                _ => panic!("Unknown qualification check"),
            };
            if let Err(error) = outcome {
                failures.push(format!("{}: {error}", path.display()));
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }
    impl Drop for Installed {
        fn drop(&mut self) {
            let child = self.child.get_mut().unwrap();
            let _ = child.kill();
            let _ = child.wait();
        }
    }
    #[async_trait]
    impl DeliveryFactory for Installed {
        async fn open(&self, log: &LogId) -> Result<Box<dyn Delivery>, Error> {
            Ok(Box::new(RecordedDelivery::new(
                self.host.open(log).await?,
                self.policy.clone(),
                self.confirmed.clone(),
            )))
        }
    }
    impl Fixture for Installed {
        fn installation(&self) -> Option<&conformance::InstalledFixture> {
            Some(&self.package)
        }
        fn policy(&self) -> DeliveryPolicy {
            self.policy.clone()
        }
        fn available(&self, available: bool) {
            self.control(if available { "ready" } else { "blocked" });
        }
        fn confirmed(&self) -> Vec<SeqId> {
            self.confirmed.lock().unwrap().clone()
        }
        fn directory(&self) -> &Path {
            self.directory.path()
        }
    }
    /// Values an attacker or a careless device could send, as text readings.
    pub fn hostile_values() -> Vec<String> {
        vec![
            "'".into(),
            "\\".into(),
            ";--".into(),
            "a\0b".into(),
            "x".repeat(1 << 20),
            "line\nbreak".into(),
            "=cmd|' /C calc'!A0".into(),
            "'); DROP TABLE kyubi_evidence;--".into(),
        ]
    }
    /// Hostile values reach the database as values: each is stored exactly as sent or set
    /// aside as never accepted, and no statement text ever holds one. Run unchanged against
    /// the loopback simulator of each SQL profile, which records what arrived as statement
    /// text and what arrived as values.
    pub async fn hostile(fixture: Arc<Installed>) {
        use kyubi_adapter_contract::adapter_sink::SetAsideStore;
        use kyubi_core::LogStore;
        let directory = fixture.directory.path().to_owned();
        std::fs::write(directory.join("trace.on"), "").unwrap();
        let values = hostile_values();
        let log = LogId::raw(kyubi_core::EdgeId::new("hostile-values").unwrap());
        let mut source = kyubi_core::testing::InMemoryLogStore::new(log.clone());
        let records = values
            .iter()
            .enumerate()
            .map(|(index, text)| {
                kyubi_core::Record::RawPayload(kyubi_core::RawReading {
                    channel: kyubi_core::SourceChannel {
                        device: kyubi_core::DeviceId::new("device").unwrap(),
                        adapter: "fixture".into(),
                        address: kyubi_core::ChannelAddress::new("hostile").unwrap(),
                        encoding: kyubi_core::PayloadEncoding::Utf8,
                    },
                    payload: kyubi_core::Payload::from(text.as_bytes().to_vec()),
                    t_wall: kyubi_core::TimestampMs::new(1_700_000_000_000 + index as i64),
                    t_origin: None,
                    t_mono: kyubi_core::MonoNs::new(index as u64),
                    run: kyubi_core::RunId::new(1),
                    source_quality: None,
                    source_id: None,
                    late: None,
                })
            })
            .collect();
        let sealed = source.append(records).await.unwrap();
        let state = tempfile::tempdir().unwrap();
        let store = Arc::new(kyubi_sink_process::FilePositions::new(state.path().into()));
        let before = fixture.confirmed().len();
        let mut sink = kyubi_sink_process::ProcessSink::new(
            "hostile".into(),
            fixture.policy(),
            conformance::host(),
            fixture.clone(),
            store.clone(),
        )
        .unwrap()
        .setting_aside(
            store.clone(),
            kyubi_adapter_contract::adapter_sink::SetAsidePolicy {
                refusals_in_row: 100.try_into().unwrap(),
                store_bytes: (64 << 20).try_into().unwrap(),
            },
        );
        let mut session = fixture.open(&log).await.unwrap();
        while sink.turn(&mut source, &mut *session).await.unwrap() {}
        session.close().await.unwrap();
        assert_eq!(
            kyubi_core::Sink::position(&sink),
            sealed.last().map(Envelope::id)
        );
        let confirmed: Vec<_> = fixture.confirmed()[before..].to_vec();
        let aside: Vec<_> = store
            .list("hostile", &log)
            .unwrap()
            .into_iter()
            .map(|r| r.seq)
            .collect();
        let trace: Vec<serde_json::Value> = std::fs::read_to_string(directory.join("trace.jsonl"))
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        std::fs::remove_file(directory.join("trace.on")).unwrap();
        for entry in &trace {
            let sql = entry["sql"].as_str().unwrap();
            for marker in ["'", "\\", ";--", "\0", "line\n", "=cmd", "DROP", "xxxxxxxx"] {
                assert!(
                    !sql.contains(marker),
                    "statement text holds a value: {sql:.200}"
                );
            }
        }
        let receipts: std::collections::BTreeMap<u64, String> = fixture
            .rows()
            .into_iter()
            .filter(|row| row["log"] == log.genesis().to_string())
            .map(|row| {
                (
                    row["sequence"].as_u64().unwrap(),
                    row["evidence"].as_str().unwrap().to_owned(),
                )
            })
            .collect();
        // What the output's format writes of each record: a value it cannot carry (text with
        // NUL where the target holds none) is written as no value and recorded as a loss.
        let lost: std::collections::BTreeSet<SeqId> = fixture
            .writer
            .clone()
            .map(|mut writer| {
                writer.open(log.clone());
                writer
                    .rows(&sealed)
                    .unwrap()
                    .items
                    .into_iter()
                    .filter(|(_, row)| row.losses().iter().any(|l| l.field.starts_with("value")))
                    .map(|(at, _)| at)
                    .collect()
            })
            .unwrap_or_default();
        for (value, envelope) in values.iter().zip(&sealed) {
            let seq = envelope.id();
            if aside.contains(&seq) {
                assert!(!confirmed.contains(&seq), "set aside and stored: {seq}");
                continue;
            }
            assert!(
                confirmed.contains(&seq),
                "neither stored nor set aside: {seq}"
            );
            assert_eq!(
                receipts.get(&seq.get()),
                Some(&kyubi_fs::hex::encode(&envelope.to_bytes())),
                "sealed evidence stored exactly"
            );
            let arrived = trace.iter().any(|entry| {
                entry["params"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|p| p.as_str() == Some(value.as_str()))
            });
            if lost.contains(&seq) {
                // No value and a recorded loss: never a cut or changed value in its place.
                assert!(!arrived, "value {seq} was recorded lost but arrived");
                assert!(value.contains('\0'), "value {seq} lost: {value:?}");
            } else {
                assert!(arrived, "value {seq} did not arrive exactly as a value");
            }
        }
    }
    /// Deliver a reading from an encrypted WAL through the installed process and check its seal.
    pub async fn encrypted(fixture: &Arc<Installed>) {
        encrypted_with(fixture, |e| kyubi_fs::hex::encode(&e.to_bytes())).await;
    }
    /// [`encrypted`], the receipt holding `evidence` of the sealed record (its bytes, or the
    /// hash a message's audit header carries).
    pub async fn encrypted_with(fixture: &Arc<Installed>, evidence: impl Fn(&Envelope) -> String) {
        use kyubi_core::{LogStore as _, testing::RecordingAlarms};
        use kyubi_security::keyring::{Encrypted, KeyRing};
        use kyubi_security::keys::{KeyProvider as _, StoreKeys};
        use kyubi_wal::{LogMode, Sealing, WalConfig, WalWriter, config::RecordCipher};
        use std::num::{NonZeroU32, NonZeroUsize};

        struct Cipher(KeyRing);
        impl RecordCipher for Cipher {
            fn encrypt(
                &self,
                log: &LogId,
                record: &kyubi_core::Record,
            ) -> Result<kyubi_core::Record, String> {
                self.0
                    .encrypt_record(log, record)
                    .map_err(|error| error.to_string())
            }
            fn decrypt(
                &self,
                log: &LogId,
                record: &kyubi_core::Record,
            ) -> Result<kyubi_core::Record, String> {
                self.0
                    .decrypt_record(log, record)
                    .map_err(|error| error.to_string())
            }
        }

        let state = tempfile::tempdir().unwrap();
        let keys = StoreKeys::with_rounds(state.path().join("keys"), NonZeroU32::MIN);
        keys.issue_recovery().unwrap();
        let ring = KeyRing::open_or_create(
            &state.path().join("keyring.json"),
            &keys,
            NonZeroUsize::new(1 << 20).unwrap(),
            1,
        )
        .unwrap();
        let log = kyubi_core::testing::sample_log();
        let config = WalConfig::builder(
            state.path().join("log"),
            log.clone(),
            LogMode::Sealing,
            Arc::new(RecordingAlarms::default()),
        )
        .cipher(Arc::new(Cipher(ring)))
        .build()
        .unwrap();
        let mut writer = WalWriter::<Sealing>::open(config).await.unwrap();
        use kyubi_core::*;
        let reading = Record::RawPayload(RawReading {
            channel: SourceChannel {
                device: DeviceId::new("fixture").unwrap(),
                adapter: "fixture".into(),
                address: ChannelAddress::new("temperature").unwrap(),
                encoding: PayloadEncoding::I64Be,
            },
            payload: 42_i64.to_be_bytes().to_vec().into(),
            run: RunId::new(1),
            t_wall: TimestampMs::new(1_700_000_000_001),
            t_mono: MonoNs::new(1),
            t_origin: Some(TimestampMs::new(1_700_000_000_000)),
            source_id: None,
            source_quality: None,
            late: None,
        });
        let sealed = writer.append(vec![reading]).await.unwrap();
        assert!(sealed[0].record().open::<Encrypted>().unwrap().is_ok());
        let mut reader = writer.reader();
        let positions = Arc::new(kyubi_sink_process::FilePositions::new(
            state.path().join("positions"),
        ));
        let mut sink = kyubi_sink_process::ProcessSink::new(
            "encrypted".into(),
            fixture.policy(),
            conformance::host(),
            fixture.clone(),
            positions,
        )
        .unwrap();
        let mut session = fixture.host.open(&log).await.unwrap();
        while sink.turn(&mut reader, &mut *session).await.unwrap() {}
        session.close().await.unwrap();
        writer.close().await.unwrap();
        let rows = fixture.rows();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["evidence"], evidence(&sealed[0]));
    }
    /// Keep an unavailable remote from confirming or storing any batch.
    pub async fn blocked(fixture: Arc<Installed>) {
        let log = kyubi_core::testing::sample_log();
        blocked_with(fixture, &kyubi_core::testing::sealed_chain(&log, 4)).await;
    }
    /// [`blocked`] with `envelopes` of the sample log (records the package writes).
    pub async fn blocked_with(fixture: Arc<Installed>, envelopes: &[Envelope]) {
        let log = kyubi_core::testing::sample_log();
        let bytes = envelopes.iter().map(Envelope::to_wire).collect();
        fixture.control("blocked");
        let mut session = fixture.open(&log).await.unwrap();
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(80), session.deliver(bytes))
                .await
                .is_err()
        );
        assert!(fixture.rows().is_empty());
        drop(session);
    }
    /// No WAL storage requirement: replay, lost confirmation, ordering, and independent receipts.
    pub async fn replay(fixture: Arc<Installed>) {
        let log = kyubi_core::testing::sample_log();
        replay_with(fixture, &kyubi_core::testing::sealed_chain(&log, 4), |e| {
            kyubi_fs::hex::encode(&e.to_bytes())
        })
        .await;
    }
    /// [`replay`] of four `envelopes` of the sample log, each receipt holding `evidence` of its
    /// record (the sealed bytes a row keeps, or the hash a message's audit header carries).
    pub async fn replay_with(
        fixture: Arc<Installed>,
        envelopes: &[Envelope],
        evidence: impl Fn(&Envelope) -> String,
    ) {
        let log = kyubi_core::testing::sample_log();
        assert_eq!(envelopes.len(), 4, "four records of the sample log");
        let bytes: Vec<_> = envelopes.iter().map(Envelope::to_wire).collect();
        fixture.control("drop-ack");
        let mut session = fixture.open(&log).await.unwrap();
        assert!(session.deliver(bytes.clone()).await.is_err());
        let _ = session.close().await;
        fixture.control("ready");
        for _ in 0..2 {
            let mut session = fixture.open(&log).await.unwrap();
            assert_eq!(session.deliver(bytes.clone()).await.unwrap().get(), 4);
            session.close().await.unwrap();
        }
        let rows = fixture.rows();
        assert_eq!(rows.len(), 4);
        for (i, row) in rows.iter().enumerate() {
            assert_eq!(row["sequence"].as_u64(), Some(i as u64 + 1));
            assert_eq!(
                row["evidence"].as_str(),
                Some(evidence(&envelopes[i]).as_str())
            );
        }
        conformance::assert_private(fixture.directory());
    }
    /// What the installed package hands the host with its confirmation of `envelopes` (records
    /// of the sample log from its first), as the package's own pipe carries it: nothing with a
    /// delivery whose confirmation was lost, and the delivery's losses, once, when it is
    /// delivered again and confirmed.
    pub async fn lost_on_delivery(
        fixture: Arc<Installed>,
        envelopes: &[Envelope],
    ) -> Option<kyubi_adapter_contract::adapter_sink::Lost> {
        let log = kyubi_core::testing::sample_log();
        let bytes: Vec<_> = envelopes.iter().map(Envelope::to_wire).collect();
        fixture.control("drop-ack");
        let mut session = fixture.open(&log).await.unwrap();
        assert!(session.deliver(bytes.clone()).await.is_err());
        assert_eq!(session.lost(), None, "a failed delivery counts nothing");
        let _ = session.close().await;
        fixture.control("ready");
        let mut session = fixture.open(&log).await.unwrap();
        assert_eq!(
            Some(session.deliver(bytes).await.unwrap()),
            envelopes.last().map(Envelope::id)
        );
        let lost = session.lost();
        assert_eq!(session.lost(), None, "taken once");
        session.close().await.unwrap();
        lost
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    /// A label's time comes with it from the host; a label without one is refused, never dated
    /// by this host's clock.
    #[test]
    fn a_label_is_dated_by_the_time_given_with_it_and_refused_without_one() {
        use kyubi_adapter_contract::adapter_sink::{
            MEASURE_LABEL, MEASURE_LABEL_SINCE, MappingRow,
        };
        let row = |since: Option<&str>| MappingRow {
            channel: "ch-1".into(),
            fields: [(MEASURE_LABEL, "{}")]
                .into_iter()
                .chain(since.map(|ms| (MEASURE_LABEL_SINCE, ms)))
                .map(|(k, v)| (k.to_owned(), v.to_owned()))
                .collect(),
        };
        assert_eq!(
            label_since(&[row(Some("5000"))]).unwrap(),
            std::collections::BTreeMap::from([("ch-1".to_owned(), 5_000)])
        );
        for bad in [None, Some("soon"), Some("-1")] {
            assert!(label_since(&[row(bad)]).is_err(), "{bad:?}");
        }
        let unlabelled = MappingRow {
            channel: "ch-2".into(),
            fields: std::collections::BTreeMap::new(),
        };
        assert!(label_since(&[unlabelled]).unwrap().is_empty());
    }
    #[derive(Default)]
    struct Transaction {
        events: Vec<&'static str>,
        rows: Vec<(String, String, String)>,
        fail_put: bool,
        fail_commit: bool,
        refuse_position: Option<&'static str>,
        refuse_code: &'static str,
    }
    #[async_trait]
    impl Database for Transaction {
        async fn prepare(&mut self) -> Result<(), Error> {
            Ok(())
        }
        async fn begin(&mut self) -> Result<(), Error> {
            self.events.push("begin");
            Ok(())
        }
        async fn put(&mut self, row: &Row) -> Result<(), Error> {
            self.events.push("put");
            if self.fail_put {
                return Err(Error::Io);
            }
            if self.refuse_position == Some(row.position.as_str()) {
                return Err(answered(self.refuse_code, "value too long for column"));
            }
            self.rows
                .push((row.log.clone(), row.position.clone(), row.evidence.clone()));
            Ok(())
        }
        async fn commit(&mut self) -> Result<(), Error> {
            self.events.push("commit");
            if self.fail_commit {
                Err(Error::Io)
            } else {
                Ok(())
            }
        }
        async fn rollback(&mut self) {
            self.events.push("rollback");
            self.rows.clear();
        }
        fn refused(&self, error: &Error) -> bool {
            matches!(error, Error::Answered { code, .. } if code == "22001")
        }
    }
    #[tokio::test]
    async fn a_row_never_accepted_is_refused_after_the_rows_before_it_commit() {
        let log = kyubi_core::testing::sample_log();
        let mut db = Transaction {
            refuse_position: Some("3"),
            refuse_code: "22001",
            ..Default::default()
        };
        let error = deliver(&mut db, &log, kyubi_core::testing::sealed_chain(&log, 4))
            .await
            .unwrap_err();
        let Error::Refused { at, reason } = error else {
            panic!("refusal expected, got {error}")
        };
        assert_eq!(at.get(), 3);
        assert!(reason.contains("value too long") && reason.contains("22001"));
        assert_eq!(
            db.rows.iter().map(|r| r.1.as_str()).collect::<Vec<_>>(),
            ["1", "2"]
        );
        assert_eq!(
            db.events,
            [
                "begin", "put", "put", "put", "rollback", "begin", "put", "put", "commit"
            ]
        );
        // An unknown code is "try again": nothing refused, nothing committed.
        let mut db = Transaction {
            refuse_position: Some("1"),
            refuse_code: "08006",
            ..Default::default()
        };
        let error = deliver(&mut db, &log, kyubi_core::testing::sealed_chain(&log, 2))
            .await
            .unwrap_err();
        assert!(matches!(error, Error::Answered { .. }));
        assert!(db.rows.is_empty());
    }
    #[test]
    fn identifiers_cannot_be_sql_fragments() {
        for value in ["", "1table", "a;DROP TABLE b", "a.b", "a'", "é"] {
            assert!(table(value).is_err());
        }
        assert!(table("evidence_1").is_ok());
        let mut plan: crate::profile::SqlPlan =
            toml::from_str(include_str!("../../../connectors/native-postgres/sql.toml")).unwrap();
        let layout = crate::layout::Layout::parse(include_str!("../layouts/default.toml")).unwrap();
        let name = "a".repeat(plan.identifier_bytes.unwrap().get() + 1);
        assert!(table(&name).is_ok());
        assert!(
            plan.identifiers(&layout, &name)
                .unwrap_err()
                .to_string()
                .contains("profile limit")
        );
        plan.identifier_bytes = std::num::NonZeroUsize::new(layout.table(&name).unwrap().len());
        plan.identifiers(&layout, &name).unwrap();
    }
    #[tokio::test]
    async fn ordered_rows_keep_stable_keys_across_sessions() {
        let log = kyubi_core::testing::sample_log();
        let records = kyubi_core::testing::sealed_chain(&log, 3);
        let mut first = Transaction::default();
        let mut second = Transaction::default();
        assert_eq!(
            deliver(&mut first, &log, records.clone())
                .await
                .unwrap()
                .get(),
            3
        );
        deliver(&mut second, &log, records).await.unwrap();
        assert_eq!(first.rows, second.rows);
        assert_eq!(first.events, vec!["begin", "put", "put", "put", "commit"]);
        assert_eq!(first.rows[0].0, log.genesis().to_string());
        assert_eq!(
            first.rows.iter().map(|r| r.1.as_str()).collect::<Vec<_>>(),
            ["1", "2", "3"]
        );
    }
    #[tokio::test]
    async fn insert_failure_rolls_back_without_commit() {
        let mut db = Transaction {
            fail_put: true,
            ..Default::default()
        };
        let log = kyubi_core::testing::sample_log();
        assert!(
            deliver(&mut db, &log, kyubi_core::testing::sealed_chain(&log, 2))
                .await
                .is_err()
        );
        assert_eq!(db.events, vec!["begin", "put", "rollback"]);
    }
    #[tokio::test]
    async fn uncertain_commit_does_not_acknowledge() {
        let mut db = Transaction {
            fail_commit: true,
            ..Default::default()
        };
        let log = kyubi_core::testing::sample_log();
        assert!(
            deliver(&mut db, &log, kyubi_core::testing::sealed_chain(&log, 1))
                .await
                .is_err()
        );
        assert_eq!(db.events, vec!["begin", "put", "commit", "rollback"]);
    }
}
