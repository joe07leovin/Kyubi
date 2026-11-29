//! Each output's signed mapping contract (docs/designs/output-mapping.md), handed to its host
//! so the target's own description is checked against it before every batch. The host knows
//! no schema; this module reads the contract, its edge schema and the limits, and nothing else.
//!
//! The master copy of every signed contract version, and of the exact edge schema each was
//! signed on, is the site's definitions log (`OutputContractSigned`, `EdgeSchemaFrozen`), as for
//! rules. The contracts folder is a cache rebuilt from the log at start and written on signing.
use anyhow::{Context, Result};
use kyubi_adapter_contract::adapter_sink::DescribedField;
use kyubi_output_mapping::{Central, Cited, Contract, Description, EdgeSchema, Library, Settings};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

/// The cache folder's name inside a delivery state folder; only [`Store`] joins it.
const FOLDER: &str = "output-contracts";

/// The folder, beside the cached contracts, that keeps every edge schema a contract was signed
/// on, as it was then and named by its fingerprint (`<sha256>.json`).
const SCHEMAS: &str = "schemas";

/// Where a cached contract file the definitions log does not hold is moved, said, never read.
const QUARANTINE: &str = "not-in-log";

/// Where one site's contracts are: its configuration (whose definitions log is the master copy
/// of every signed version and the schema it was signed on) and its delivery state folder (the
/// cache rebuilt from the log). It keeps what it has read of the log, so the log is replayed
/// once and then only its new records are read; clones share that. The one place the cache's
/// folder names are joined.
#[derive(Debug, Clone)]
pub struct Store {
    config: PathBuf,
    state: PathBuf,
    index: Arc<std::sync::Mutex<Index>>,
}

/// What a store has read of the definitions log.
#[derive(Debug, Default)]
struct Index {
    after: Option<kyubi_core::SeqId>,
    signed: Signed,
    /// Records read in all (each once): for the bound on how much a store reads.
    read: u64,
}

impl Store {
    /// The store of the configuration `config`, with the default delivery state folder.
    #[must_use]
    pub fn of(config: &Path) -> Self {
        Self::at(
            config,
            &crate::state::dir(config).join(crate::run_kokonoe::DIR),
        )
    }

    /// The store of `config` whose delivery state is in `state` (a host's own positions root).
    #[must_use]
    pub fn at(config: &Path, state: &Path) -> Self {
        Self {
            config: config.to_owned(),
            state: state.to_owned(),
            index: Arc::default(),
        }
    }

    /// The configuration whose definitions log holds the contracts.
    #[must_use]
    pub fn config(&self) -> &Path {
        &self.config
    }

    /// The cache folder.
    #[must_use]
    pub fn folder(&self) -> PathBuf {
        self.state.join(FOLDER)
    }

    fn schemas(&self) -> PathBuf {
        self.folder().join(SCHEMAS)
    }

    fn file(&self, output: &str) -> PathBuf {
        self.folder().join(format!("{output}.json"))
    }

    /// Every signed version the log holds now: what this store read before, plus the records
    /// sealed since (read once each).
    ///
    /// # Errors
    /// The log cannot be read.
    pub fn sealed(&self) -> Result<Signed> {
        let settings = Settings::shipped().map_err(anyhow::Error::msg)?;
        let mut index = self
            .index
            .lock()
            .map_err(|_| anyhow::anyhow!("the contracts index failed"))?;
        let mut after = index.after;
        let mut read = 0;
        let mut signed = std::mem::take(&mut index.signed);
        let outcome = crate::definitions_log::for_each_page_after(
            &self.config,
            after,
            kyubi_core::Limit::new(settings.log_page_records)?,
            |rows| {
                for row in rows {
                    signed.apply(row);
                    after = Some(row.id());
                    read += 1;
                }
                Ok(true)
            },
        );
        index.signed = signed;
        index.after = after;
        index.read += read;
        outcome?;
        Ok(index.signed.clone())
    }

    /// Records this store has read from the log in all.
    #[must_use]
    pub fn records_read(&self) -> u64 {
        self.index.lock().map_or(0, |i| i.read)
    }
}

/// The edge-schema library shipped beside the program (context/edge).
///
/// # Errors
/// The central schema, the settings or the library folder does not read.
pub fn library() -> Result<(Library, Settings)> {
    let central = Central::shipped().map_err(anyhow::Error::msg)?;
    let settings = Settings::shipped().map_err(anyhow::Error::msg)?;
    let folder = crate::deploy_folder::context_folder("edge")
        .context("no context/edge folder beside the program")?;
    let library = Library::load(&folder, &central, &settings).map_err(anyhow::Error::msg)?;
    Ok((library, settings))
}

/// The mapping settings shipped with the program.
///
/// # Errors
/// They do not read.
pub fn mapping_settings() -> Result<Settings> {
    Settings::shipped().map_err(anyhow::Error::msg)
}

/// The signed contract of `output` in force: the latest version the definitions log accepted
/// (a version that did not replay never counts). A file in the cache alone is never a signed
/// contract.
///
/// # Errors
/// The log cannot be read.
pub fn signed(store: &Store, output: &str) -> Result<Option<Contract>> {
    Ok(store.sealed()?.latest(output).cloned())
}

/// The version number the next signing of `output` takes.
///
/// # Errors
/// The log cannot be read.
pub fn next_version(store: &Store, output: &str) -> Result<u32> {
    Ok(store.sealed()?.next_version(output))
}

/// Why `output` is held, when its versions in the log do not replay; it runs again once a new
/// version is signed over the last one that did.
///
/// # Errors
/// The log cannot be read.
pub fn held(store: &Store, output: &str) -> Result<Option<String>> {
    Ok(store.sealed()?.held.get(output).cloned())
}

/// The cached file of `output`, as it is on disk (not trusted: compared with the log).
fn cached(store: &Store, output: &str, settings: &Settings) -> Result<Option<Contract>> {
    let path = store.file(output);
    let limit = std::num::NonZeroUsize::new(settings.max_bytes).context("max_bytes is zero")?;
    let text = match kyubi_fs::read_bounded(&path, limit) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
    };
    let contract: Contract = serde_json::from_slice(&text)
        .with_context(|| format!("{} is not a mapping contract", path.display()))?;
    Ok(Some(contract))
}

/// The host check for `output` at start: none while no contract is signed.
///
/// # Errors
/// As [`newer`].
pub fn check(
    store: &Store,
    output: &str,
) -> Result<Option<Arc<dyn kyubi_sink_process::ContractCheck>>> {
    newer(store, output, None)
}

/// The contract a host delivers under, read before each batch: the version in force as the
/// definitions log holds it (only its new records are read), with the exact schema it was
/// signed on. The cache is repaired from the log when it differs; a cache file is never what
/// decides.
///
/// # Errors
/// The log cannot be read; this output is held (its versions do not replay); a contract file
/// the log does not hold; the signed schema does not read; or the contract in force disappeared.
pub fn newer(
    store: &Store,
    output: &str,
    current: Option<&str>,
) -> Result<Option<Arc<dyn kyubi_sink_process::ContractCheck>>> {
    let settings = Settings::shipped().map_err(anyhow::Error::msg)?;
    let sealed = store.sealed()?;
    if let Some(why) = sealed.held.get(output) {
        anyhow::bail!("contract of {output} is held: {why}");
    }
    let Some(latest) = sealed.latest(output) else {
        anyhow::ensure!(
            !matches!(cached(store, output, &settings), Ok(Some(_)))
                && !store
                    .folder()
                    .join(QUARANTINE)
                    .join(format!("{output}.json"))
                    .exists(),
            "contract of {output}: its file is not in the definitions log (signed before contracts \
             were sealed, or written by hand): re-sign it"
        );
        anyhow::ensure!(current.is_none(), "contract of {output} is missing");
        return Ok(None);
    };
    if current == Some(latest.cite().as_str()) {
        return Ok(None);
    }
    let schema = sealed
        .schema_of(latest)
        .with_context(|| format!("contract of {output} cannot be checked"))?;
    let file = cached(store, output, &settings);
    if !matches!(&file, Ok(Some(f)) if f.digest() == latest.digest() && f.version == latest.version)
    {
        // The cache differs from the log (damaged, tampered, or not yet written): the log wins.
        tracing::warn!(
            "the cached contract of {output} differs from the definitions log; repaired"
        );
        cache(store, latest, &schema)?;
    }
    Ok(Some(Arc::new(Check {
        contract: latest.clone(),
        schema,
        settings,
    })))
}

/// The exact edge schema a contract's `base` names, as hosts take it: for a base with a
/// fingerprint, the one the definitions log froze (checked against the central schema), or,
/// for one not frozen yet (a proposal on the library's own version), the library's version with
/// that fingerprint; for a base without one, the library's kept version (current or retired).
///
/// # Errors
/// The base does not read; the version is neither frozen nor kept, or does not read under this
/// version of Kyubi (said with the version to re-sign on); or its content is not the one named.
pub fn schema_of(store: &Store, library: &Library, base: &str) -> Result<EdgeSchema> {
    let cited = Cited::parse(base).map_err(anyhow::Error::msg)?;
    if let Some(fingerprint) = cited.fingerprint {
        let sealed = store.sealed()?;
        if sealed.schemas.contains_key(fingerprint) {
            return sealed.schema_by(fingerprint);
        }
    }
    library.resolve(base).cloned().map_err(anyhow::Error::msg)
}

/// A signing refused because the contract in force moved since the review it was made on
/// (another person signed first): review again.
#[derive(Debug, thiserror::Error)]
#[error("contract of {output}: signed meanwhile (version {now}); review again")]
pub struct Stale {
    /// The output.
    pub output: String,
    /// The version in force now.
    pub now: u32,
}

/// One contract to sign: on `schema`, reviewed against the version in force whose digest is
/// `reviewed` (none for an output never signed). `recovers` says why it is signed over versions
/// that did not replay, when the output is held.
#[derive(Debug, Clone)]
pub struct Signing<'a> {
    /// The contract.
    pub contract: &'a Contract,
    /// The exact schema it is signed on.
    pub schema: &'a EdgeSchema,
    /// The digest of the version in force when it was reviewed.
    pub reviewed: Option<String>,
    /// Why it is signed over versions that did not replay.
    pub recovers: Option<String>,
}

/// Sign contracts, all or none: under the log's one writer (across handles and processes), each
/// must be reviewed against the version in force now (else [`Stale`]), is given the next version
/// number the log holds for its output (never two contents under one `output@N`), and is sealed
/// with the exact schema and the digest of the version it replaces, in one append; then each is
/// cached. A contract equal to the one in force seals nothing. A held output is signed only with
/// `recovers`, over the last version that replayed. Returns the contracts as sealed.
///
/// # Errors
/// [`Stale`]; a contract not signed on its schema; a held output signed without saying why; the log cannot be read or written; or the cache cannot be written (the
/// log holds them; the next start repairs the cache).
pub fn seal_signed(
    log: &crate::definitions_log::Writing,
    store: &Store,
    signings: &[Signing<'_>],
    by: &str,
    at_ms: i64,
) -> Result<Vec<Contract>> {
    use kyubi_output_mapping::records::{EdgeSchemaFrozen, OutputContractSigned};
    let mut pinned = Vec::new();
    for s in signings {
        anyhow::ensure!(
            s.schema.is_cited_by(&s.contract.base),
            "contract of {} is not signed on {}",
            s.contract.output,
            s.schema.pin()
        );
        pinned.push(Contract {
            base: s.schema.pin(),
            ..s.contract.clone()
        });
    }
    let sealed = log.seal_if(
        || -> Result<(Vec<kyubi_core::Record>, Vec<Contract>)> {
            let sealed = store.sealed()?;
            let mut records = Vec::new();
            let mut out = Vec::new();
            for (s, contract) in signings.iter().zip(&pinned) {
                let output = &contract.output;
                let latest = sealed.latest(output);
                let held = sealed.held.get(output);
                if held.is_none()
                    && let Some(latest) = latest
                    && latest.digest() == contract.digest()
                {
                    // Signed already (a retry, or the same contract again): nothing to seal.
                    out.push(latest.clone());
                    continue;
                }
                if latest.map(Contract::digest) != s.reviewed {
                    return Err(Stale {
                        output: output.clone(),
                        now: latest.map_or(0, |l| l.version),
                    }
                    .into());
                }
                anyhow::ensure!(
                    held.is_none() || s.recovers.is_some(),
                    "contract of {output} is held ({}): sign it again saying why",
                    held.map_or("", String::as_str)
                );
                // The version number is the log's: one past every number this output used.
                let contract = Contract {
                    version: sealed.next_version(output),
                    ..contract.clone()
                };
                records.push(kyubi_core::Record::of(&EdgeSchemaFrozen::of(
                    s.schema, by, at_ms,
                ))?);
                let mut record =
                    OutputContractSigned::of(&contract, latest.map(Contract::digest), by, at_ms);
                record.recovers = held.and(s.recovers.clone());
                records.push(kyubi_core::Record::of(&record)?);
                out.push(contract);
            }
            Ok((records, out))
        },
        |e| e,
    )?;
    for (contract, s) in sealed.iter().zip(signings) {
        cache(store, contract, s.schema)?;
    }
    Ok(sealed)
}

/// Write one contract and its schema to the cache; a cached schema whose bytes are not the ones
/// its name says is replaced.
fn cache(store: &Store, contract: &Contract, schema: &EdgeSchema) -> Result<()> {
    std::fs::create_dir_all(store.schemas())?;
    cache_schema(store, schema)?;
    let settings = Settings::shipped().map_err(anyhow::Error::msg)?;
    if matches!(cached(store, &contract.output, &settings), Ok(Some(c)) if c.digest() == contract.digest() && c.version == contract.version)
    {
        // Holds exactly this version already: not written again.
        return Ok(());
    }
    kyubi_fs::save(
        &store.file(&contract.output),
        &serde_json::to_vec_pretty(contract)?,
    )
    .with_context(|| format!("the contract of {} was not cached", contract.output))
}

/// Cache one schema under its fingerprint, unless a file there already holds exactly it.
fn cache_schema(store: &Store, schema: &EdgeSchema) -> Result<()> {
    let settings = Settings::shipped().map_err(anyhow::Error::msg)?;
    let limit = std::num::NonZeroUsize::new(settings.max_bytes).context("max_bytes is zero")?;
    let fingerprint = schema.fingerprint();
    let path = store.schemas().join(format!("{fingerprint}.json"));
    let holds = kyubi_fs::read_bounded(&path, limit)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<EdgeSchema>(&bytes).ok())
        .is_some_and(|kept| kept.fingerprint() == fingerprint);
    if holds {
        return Ok(());
    }
    std::fs::create_dir_all(store.schemas())?;
    kyubi_fs::save(&path, &serde_json::to_vec_pretty(schema)?)
        .with_context(|| format!("the schema {} was not cached", schema.cite()))
}

/// Every signed contract version the definitions log accepted, per output and oldest first; the
/// versions it did not (out of order, a `before` that is not the version they follow, or not
/// readable by this build), which hold their output; every schema frozen by a signing; where
/// each was sealed; and the records that name no output.
#[derive(Debug, Clone, Default)]
pub struct Signed {
    /// Each output's accepted versions, oldest first.
    pub contracts: BTreeMap<String, Vec<Contract>>,
    /// Each frozen schema by fingerprint.
    pub schemas: BTreeMap<String, EdgeSchema>,
    /// The bytes each was sealed as: `contract:<output>@<version>` and `schema:<fingerprint>`.
    pub canonical: BTreeMap<String, String>,
    /// Where each was sealed (record and chain hash), by the same keys.
    pub sealed: BTreeMap<String, (u64, [u8; 32])>,
    /// Outputs held, with why, until a version is signed over the last accepted one.
    pub held: BTreeMap<String, String>,
    /// The highest version number each output has used, accepted or not (never used again).
    pub used: BTreeMap<String, u32>,
    /// Records that do not read and name no output, with where they are.
    pub unreadable: Vec<String>,
}

/// One running contract and the schema it was signed on, as the definitions exporter writes them
/// (the same signed files as rules: `kyubi rules export`): the bytes they were sealed as.
#[derive(Debug, Clone)]
pub struct Running {
    /// The output.
    pub output: String,
    /// The contract's version.
    pub version: u32,
    /// The contract as sealed.
    pub contract: String,
    /// Where the contract version was sealed.
    pub contract_sealed: (u64, [u8; 32]),
    /// The schema's export name (`<id>.v<version>.<fingerprint>`: two contents under one
    /// version never share a file) and version.
    pub schema: (String, u32),
    /// The schema as sealed.
    pub schema_canonical: String,
    /// Where the schema was sealed.
    pub schema_sealed: (u64, [u8; 32]),
}

impl Signed {
    /// The version of `output` in force: the latest accepted.
    #[must_use]
    pub fn latest(&self, output: &str) -> Option<&Contract> {
        self.contracts.get(output)?.last()
    }

    /// The version of `output` accepted as `version`.
    #[must_use]
    pub fn version(&self, output: &str, version: u32) -> Option<&Contract> {
        self.contracts
            .get(output)?
            .iter()
            .rev()
            .find(|c| c.version == version)
    }

    /// The next version number of `output`: one past every number it has used.
    #[must_use]
    pub fn next_version(&self, output: &str) -> u32 {
        self.used.get(output).map_or(1, |v| v.saturating_add(1))
    }

    /// The schema the log froze as `fingerprint`, checked against the central schema.
    ///
    /// # Errors
    /// The log froze no such schema, or it does not read under this version of Kyubi.
    pub fn schema_by(&self, fingerprint: &str) -> Result<EdgeSchema> {
        let schema = self
            .schemas
            .get(fingerprint)
            .with_context(|| format!("the definitions log froze no schema {fingerprint}"))?;
        let central = Central::shipped().map_err(anyhow::Error::msg)?;
        let settings = Settings::shipped().map_err(anyhow::Error::msg)?;
        let bytes = serde_json::to_vec(schema)?;
        EdgeSchema::parse_frozen(&bytes, &central, &settings)
            .map_err(anyhow::Error::msg)
            .with_context(|| {
                format!(
                    "{} does not read under this version of Kyubi",
                    schema.cite()
                )
            })
    }

    /// The exact schema `contract` was signed on, as the log froze it.
    ///
    /// # Errors
    /// The contract carries no fingerprint, or as [`Signed::schema_by`].
    pub fn schema_of(&self, contract: &Contract) -> Result<EdgeSchema> {
        let cited = Cited::parse(&contract.base).map_err(anyhow::Error::msg)?;
        let fingerprint = cited
            .fingerprint
            .with_context(|| format!("{} names no exact schema", contract.base))?;
        self.schema_by(fingerprint)
    }

    /// Take one record of the log (any kind; others are passed by).
    fn apply(&mut self, row: &kyubi_core::Envelope) {
        use kyubi_output_mapping::records::{EdgeSchemaFrozen, OutputContractSigned};
        let at = (row.id().get(), *row.hash().as_bytes());
        if let Some(frozen) = row.record().open::<EdgeSchemaFrozen>() {
            match frozen
                .map_err(|e| e.to_string())
                .and_then(|f| Ok((f.schema()?, f)))
            {
                Ok((schema, f)) => {
                    let key = format!("schema:{}", f.fingerprint);
                    self.sealed.entry(key.clone()).or_insert(at);
                    self.canonical.entry(key).or_insert(f.canonical);
                    self.schemas.insert(f.fingerprint, schema);
                }
                Err(why) => self
                    .unreadable
                    .push(format!("record {}: a frozen schema: {why}", at.0)),
            }
            return;
        }
        let Some(version) = row.record().open::<OutputContractSigned>() else {
            return;
        };
        let version = match version {
            Ok(version) => version,
            Err(e) => {
                self.unreadable
                    .push(format!("record {}: a signed contract: {e}", at.0));
                return;
            }
        };
        let contract = match version.contract() {
            Ok(contract) => contract,
            Err(why) => {
                // Hold the output it names, when that much reads; else list it once.
                match serde_json::from_str::<serde_json::Value>(&version.canonical)
                    .ok()
                    .and_then(|v| v.get("output")?.as_str().map(str::to_owned))
                {
                    Some(output) => {
                        self.held.insert(
                            output,
                            format!(
                                "record {} does not read under this version of Kyubi: {why}",
                                at.0
                            ),
                        );
                    }
                    None => self
                        .unreadable
                        .push(format!("record {}: a signed contract: {why}", at.0)),
                }
                return;
            }
        };
        let output = contract.output.clone();
        let next = self.next_version(&output);
        let follows = version.before == self.latest(&output).map(Contract::digest);
        let used = self.used.entry(output.clone()).or_default();
        *used = (*used).max(contract.version);
        let held = self.held.contains_key(&output);
        if contract.version != next || !follows || (held && version.recovers.is_none()) {
            let why = if held {
                format!(
                    "record {}: version {} was signed while the output was held, without saying why",
                    at.0, contract.version
                )
            } else {
                format!(
                    "record {}: version {} does not follow the version in force",
                    at.0, contract.version
                )
            };
            self.held.entry(output).or_insert(why);
            return;
        }
        // Accepted: in force from here, and a recovery lifts the hold.
        self.held.remove(&output);
        let key = format!("contract:{output}@{}", contract.version);
        self.sealed.insert(key.clone(), at);
        self.canonical.insert(key, version.canonical);
        self.contracts.entry(output).or_default().push(contract);
    }

    /// The running (latest accepted) version of every output with the schema it was signed on,
    /// as sealed, and the outputs left out, each with why (never silently).
    #[must_use]
    pub fn running(&self) -> (Vec<Running>, Vec<(String, String)>) {
        let mut out = Vec::new();
        let mut left: Vec<(String, String)> = self
            .held
            .iter()
            .map(|(o, w)| (o.clone(), w.clone()))
            .collect();
        for (output, versions) in &self.contracts {
            if self.held.contains_key(output) {
                continue;
            }
            let Some(latest) = versions.last() else {
                continue;
            };
            let key = format!("contract:{output}@{}", latest.version);
            let Some(fingerprint) = Cited::parse(&latest.base).ok().and_then(|c| c.fingerprint)
            else {
                left.push((
                    output.clone(),
                    format!("{} names no exact schema", latest.base),
                ));
                continue;
            };
            let schema_key = format!("schema:{fingerprint}");
            let found = (
                self.schemas.get(fingerprint),
                self.canonical.get(&key).filter(|c| !c.is_empty()),
                self.sealed.get(&key).copied(),
                self.canonical.get(&schema_key).filter(|c| !c.is_empty()),
                self.sealed.get(&schema_key).copied(),
            );
            let (Some(schema), Some(contract), Some(contract_sealed), Some(canonical), Some(at)) =
                found
            else {
                left.push((
                    output.clone(),
                    format!("the log holds no sealed bytes for {key} and its schema"),
                ));
                continue;
            };
            out.push(Running {
                output: output.clone(),
                version: latest.version,
                contract: contract.clone(),
                contract_sealed,
                schema: (
                    format!("{}.v{}.{fingerprint}", schema.id, schema.version),
                    schema.version,
                ),
                schema_canonical: canonical.clone(),
                schema_sealed: at,
            });
        }
        (out, left)
    }
}

/// Replay the definitions log of `config` from its start, one page (`settings.log_page_records`)
/// at a time (a [`Store`] keeps what it read and reads only new records after).
///
/// # Errors
/// The log cannot be opened or read.
pub fn replay(config: &Path, settings: &Settings) -> Result<Signed> {
    let mut signed = Signed::default();
    crate::definitions_log::for_each_page(
        config,
        kyubi_core::Limit::new(settings.log_page_records)?,
        |rows| {
            for row in rows {
                signed.apply(row);
            }
            Ok(true)
        },
    )?;
    Ok(signed)
}

/// Rebuild the cache from the definitions log: every frozen schema (a file whose bytes are not
/// the ones its name says is replaced) and the version in force of each output (a damaged or
/// differing file is replaced). One output that cannot be written does not stop the others. A
/// contract file the log does not hold is moved aside (`not-in-log/`) and said; it is never
/// read. Returns what was left out, each once with why.
///
/// # Errors
/// The log cannot be read.
pub fn rebuild(store: &Store) -> Result<Vec<(String, String)>> {
    let settings = Settings::shipped().map_err(anyhow::Error::msg)?;
    let sealed = store.sealed()?;
    let mut left: BTreeMap<String, String> = sealed.held.clone();
    for (fingerprint, schema) in &sealed.schemas {
        if let Err(e) = cache_schema(store, schema) {
            left.insert(format!("schema {fingerprint}"), format!("{e:#}"));
        }
    }
    for output in sealed.contracts.keys() {
        if left.contains_key(output) {
            continue;
        }
        let Some(latest) = sealed.latest(output) else {
            continue;
        };
        let file = cached(store, output, &settings);
        if matches!(&file, Ok(Some(f)) if f.digest() == latest.digest() && f.version == latest.version)
        {
            continue;
        }
        let written = sealed
            .schema_of(latest)
            .and_then(|schema| cache(store, latest, &schema));
        if let Err(e) = written {
            left.insert(output.clone(), format!("{e:#}"));
        }
    }
    if let Ok(entries) = std::fs::read_dir(store.folder()) {
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(output) = path
                .extension()
                .filter(|x| *x == "json")
                .and(path.file_stem())
                .and_then(|s| s.to_str())
                .map(str::to_owned)
            else {
                continue;
            };
            if sealed.contracts.contains_key(&output) || left.contains_key(&output) {
                continue;
            }
            let aside = store.folder().join(QUARANTINE);
            let moved = std::fs::create_dir_all(&aside)
                .and_then(|()| std::fs::rename(&path, aside.join(format!("{output}.json"))));
            left.insert(
                output,
                match moved {
                    Ok(()) => format!(
                        "its contract file is not in the definitions log; moved to {QUARANTINE}/: re-sign it"
                    ),
                    Err(e) => format!(
                        "its contract file is not in the definitions log (not moved: {e}): re-sign it"
                    ),
                },
            );
        }
    }
    Ok(left.into_iter().collect())
}

/// One output's signed contract and the edge schema it maps to.
pub struct Check {
    contract: Contract,
    schema: EdgeSchema,
    settings: Settings,
}

impl kyubi_sink_process::ContractCheck for Check {
    fn cite(&self) -> String {
        self.contract.cite()
    }
    fn lines(&self) -> Vec<kyubi_adapter_contract::adapter_sink::MappedLine> {
        mapped_lines(&self.contract, &self.schema)
    }
    fn describe_every(&self) -> Duration {
        Duration::from_millis(self.settings.describe_every_ms)
    }
    fn containers(&self) -> Vec<String> {
        self.contract
            .line
            .iter()
            .filter_map(|l| l.field.split_once('.').map(|(c, _)| c.to_owned()))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }
    fn check(&self, fields: &[DescribedField]) -> Result<(), String> {
        let described = Description::from_fields(
            fields.iter().map(|f| (f.name.as_str(), f.native.as_str())),
            &self.schema,
            &self.settings,
        )
        .map_err(|e| format!("contract cannot be checked: {e}"))?;
        let breaks = kyubi_output_mapping::drift(&self.contract, &described, |f| {
            self.schema.field(f).map(|x| x.described().to_owned())
        });
        if breaks.is_empty() {
            Ok(())
        } else {
            Err(breaks
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("; "))
        }
    }
}

/// A contract's lines as its package receives them: each central part to its field, with the
/// layout column the edge schema says that field is written to (`schema`, the contract's base),
/// and the table names as `table:` and `renamed:` lines. A field a person renamed is no edge
/// field: it carries no column, and the package names its column after the field.
#[must_use]
pub fn mapped_lines(
    contract: &kyubi_output_mapping::Contract,
    schema: &kyubi_output_mapping::EdgeSchema,
) -> Vec<kyubi_adapter_contract::adapter_sink::MappedLine> {
    use kyubi_adapter_contract::adapter_sink::MappedLine;
    let mut lines: Vec<MappedLine> = contract
        .line
        .iter()
        .map(|l| MappedLine {
            part: l.part.clone(),
            field: l.field.clone(),
            // The layout's own column only for the part the edge field is made for: a person
            // who maps another part onto it names a column of its own, never the layout's.
            layout_column: schema
                .field(&l.field)
                .is_some_and(|f| f.layout_column && f.from.as_deref() == Some(l.part.as_str())),
        })
        .collect();
    // Table names travel as lines too (the package reads `table:` and `renamed:` parts;
    // they are no central part, so no other package acts on them).
    for t in &contract.table {
        lines.push(MappedLine {
            part: format!("table:{}", t.role),
            field: t.name.clone(),
            layout_column: false,
        });
        if let Some(from) = &t.from {
            lines.push(MappedLine {
                part: format!("renamed:{}", t.role),
                field: from.clone(),
                layout_column: false,
            });
        }
    }
    lines
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use kyubi_output_mapping::records::OutputContractSigned;

    /// A site: its configuration (whose definitions log is the master copy) and its store.
    fn site() -> (tempfile::TempDir, Store, crate::definitions_log::Writing) {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("channels.toml");
        std::fs::write(
            &config,
            format!(
                "[edge]\nid = \"edge-test\"\nstate_dir = {:?}\n",
                dir.path().join("state")
            ),
        )
        .unwrap();
        let store = Store::at(&config, &dir.path().join("delivery"));
        let log = crate::definitions_log::Writing::definitions(&config);
        (dir, store, log)
    }

    fn sql() -> EdgeSchema {
        library().unwrap().0.get("sql-context").unwrap().clone()
    }

    fn first(output: &str, schema: &EdgeSchema) -> Contract {
        let mut c = Contract::propose(output, schema, &Central::shipped().unwrap(), None);
        c.version = 1;
        c
    }

    /// Sign one contract reviewed against `reviewed`.
    fn sign(
        log: &crate::definitions_log::Writing,
        store: &Store,
        contract: &Contract,
        schema: &EdgeSchema,
        reviewed: Option<&Contract>,
    ) -> Result<Contract> {
        seal_signed(
            log,
            store,
            &[Signing {
                contract,
                schema,
                reviewed: reviewed.map(Contract::digest),
                recovers: None,
            }],
            "anna",
            1,
        )
        .map(|mut sealed| sealed.remove(0))
    }

    /// A target exactly as `schema` draws `contract`'s fields.
    fn target(contract: &Contract, schema: &EdgeSchema) -> Vec<DescribedField> {
        contract
            .line
            .iter()
            .map(|l| DescribedField {
                name: l.field.clone(),
                native: schema
                    .native
                    .iter()
                    .find(|(_, k)| k.as_str() == schema.field(&l.field).unwrap().described())
                    .map(|(n, _)| n.clone())
                    .unwrap(),
            })
            .collect()
    }

    #[test]
    fn a_signed_contract_is_checked_against_the_target_and_names_what_broke() {
        let (_dir, store, log) = site();
        let schema = sql();
        let contract = first("test-db", &schema);
        // No contract signed: no check, the output runs as before.
        assert!(check(&store, "test-db").unwrap().is_none());
        sign(&log, &store, &contract, &schema, None).unwrap();
        let check = check(&store, "test-db").unwrap().unwrap();
        assert_eq!(check.cite(), "test-db@1");
        assert!(
            check
                .lines()
                .iter()
                .any(|l| l.part == "table:asset.current" && l.field == "assets_current")
        );
        assert!(!check.containers().is_empty());
        let mut fields = target(&contract, &schema);
        assert_eq!(check.check(&fields), Ok(()));
        let gone = fields.remove(0);
        let why = check.check(&fields).unwrap_err();
        assert!(
            why.starts_with("contract broken:") && why.contains(&gone.name),
            "{why}"
        );
    }

    /// The definitions log is the master copy: sign v1, sign v2 on another schema, sign v1
    /// again; the output runs under v1's lines and v1's exact schema, also after the cache is
    /// lost and rebuilt from the log.
    #[test]
    fn an_earlier_signed_version_signed_again_runs_with_its_own_schema_from_the_log() {
        let (_dir, store, log) = site();
        let central = Central::shipped().unwrap();
        let (library, settings) = library().unwrap();
        let one = sql();
        let mut two = one.clone();
        two.version = one.version + 100;
        two.title = format!("{} (later)", one.title);
        two.field.retain(|f| f.name != "reading.unit");
        let v1 = sign(&log, &store, &first("db", &one), &one, None).unwrap();
        let mut v2 = Contract::propose("db", &two, &central, None);
        v2.version = 2;
        let v2 = sign(&log, &store, &v2, &two, Some(&v1)).unwrap();
        assert_eq!(check(&store, "db").unwrap().unwrap().cite(), "db@2");
        let again = store.sealed().unwrap().version("db", 1).unwrap().clone();
        let earlier = schema_of(&store, &library, &again.base).unwrap();
        let reviewed = Contract::review(Some(&v2), again, &earlier, &central, &settings).unwrap();
        let (v3, _) = Contract::apply(Some(&v2), reviewed, "anna").unwrap();
        sign(&log, &store, &v3, &earlier, Some(&v2)).unwrap();
        for rebuilt in [false, true] {
            if rebuilt {
                std::fs::remove_dir_all(store.folder()).unwrap();
                assert!(rebuild(&store).unwrap().is_empty());
            }
            let running = check(&store, "db").unwrap().unwrap();
            assert_eq!(running.cite(), "db@3");
            assert_eq!(running.lines(), mapped_lines(&v1, &one));
            assert_eq!(running.check(&target(&v1, &one)), Ok(()));
        }
        let sealed = replay(store.config(), &settings).unwrap();
        assert_eq!(
            sealed.contracts["db"]
                .iter()
                .map(|c| c.version)
                .collect::<Vec<_>>(),
            [1, 2, 3]
        );
        assert_eq!(sealed.contracts["db"][2].base, one.pin());
        assert!(sealed.held.is_empty());
    }

    /// Two people review the same version and sign: the second is told it is stale, through two
    /// handles of the log as through one; the same signing retried seals once; all or none.
    #[test]
    fn a_second_signer_on_the_same_review_is_stale_and_a_retry_seals_once() {
        let (_dir, store, log) = site();
        let schema = sql();
        let v1 = sign(&log, &store, &first("db", &schema), &schema, None).unwrap();
        let mut anna = v1.clone();
        anna.version = 2;
        anna.losses.insert("relationship".into());
        let mut ben = v1.clone();
        ben.version = 2;
        ben.losses.insert("kind".into());
        // Ben signs through another handle of the same log, on his own store.
        let other_log = crate::definitions_log::Writing::definitions(store.config());
        let other = Store::at(store.config(), &store.state);
        sign(&log, &store, &anna, &schema, Some(&v1)).unwrap();
        let err = sign(&other_log, &other, &ben, &schema, Some(&v1)).unwrap_err();
        assert!(err.downcast_ref::<Stale>().is_some(), "{err:#}");
        // Anna's retry: nothing new.
        sign(&log, &store, &anna, &schema, Some(&v1)).unwrap();
        // All or none: one stale signing in a sign seals none of it.
        let mut fresh = first("fresh", &schema);
        fresh.version = 1;
        let batch = seal_signed(
            &log,
            &store,
            &[
                Signing {
                    contract: &fresh,
                    schema: &schema,
                    reviewed: None,
                    recovers: None,
                },
                Signing {
                    contract: &ben,
                    schema: &schema,
                    reviewed: Some(v1.digest()),
                    recovers: None,
                },
            ],
            "anna",
            2,
        );
        assert!(batch.is_err());
        let sealed = store.sealed().unwrap();
        assert!(sealed.latest("fresh").is_none());
        assert_eq!(sealed.contracts["db"].len(), 2);
    }

    /// While one handle holds the log's writer, another (here on its own thread, as another
    /// process would) waits; it goes on once the first is done.
    #[test]
    fn the_writer_lock_holds_across_handles() {
        let (_dir, store, log) = site();
        let schema = sql();
        let (held_tx, held_rx) = std::sync::mpsc::channel();
        let (go_tx, go_rx) = std::sync::mpsc::channel::<()>();
        let config = store.config().to_owned();
        let holder = std::thread::spawn(move || {
            let log = crate::definitions_log::Writing::definitions(&config);
            log.seal_if(
                || -> Result<(Vec<kyubi_core::Record>, ())> {
                    held_tx.send(()).unwrap();
                    go_rx.recv().unwrap();
                    Ok((Vec::new(), ()))
                },
                |e| e,
            )
            .unwrap();
        });
        held_rx.recv().unwrap();
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let signer = {
            let store = store.clone();
            let schema = schema.clone();
            std::thread::spawn(move || {
                let r = sign(&log, &store, &first("db", &schema), &schema, None).map(|_| ());
                done_tx.send(()).unwrap();
                r
            })
        };
        // Not done while the other handle holds the writer: it waits, never overtakes.
        assert!(done_rx.recv_timeout(Duration::from_millis(300)).is_err());
        go_tx.send(()).unwrap();
        holder.join().unwrap();
        done_rx.recv().unwrap();
        signer.join().unwrap().unwrap();
        assert_eq!(store.sealed().unwrap().contracts["db"].len(), 1);
    }

    /// Another process holding the writer lock: the signer waits for it (Unix: an OS lock the
    /// helper takes with flock, the same kind the writer takes).
    #[cfg(unix)]
    #[test]
    fn the_writer_lock_holds_across_processes() {
        use std::io::{BufRead as _, Write as _};
        let Some(python) = std::env::var_os("KYUBI_TEST_PLUGIN_PYTHON") else {
            panic!("KYUBI_TEST_PLUGIN_PYTHON names the Python the process test runs");
        };
        let (_dir, store, log) = site();
        let schema = sql();
        let lock = crate::definitions_log::dir(store.config()).with_file_name("definitions.lock");
        std::fs::create_dir_all(lock.parent().unwrap()).unwrap();
        let mut child = std::process::Command::new(python)
            .args([
                "-c",
                "import fcntl,sys\nf=open(sys.argv[1],'a')\nfcntl.flock(f,fcntl.LOCK_EX)\nprint('LOCKED',flush=True)\nsys.stdin.readline()",
                lock.to_str().unwrap(),
            ])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut line = String::new();
        std::io::BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        assert_eq!(line.trim(), "LOCKED");
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let signer = {
            let store = store.clone();
            let schema = schema.clone();
            std::thread::spawn(move || {
                let r = sign(&log, &store, &first("db", &schema), &schema, None).map(|_| ());
                done_tx.send(()).unwrap();
                r
            })
        };
        assert!(done_rx.recv_timeout(Duration::from_millis(300)).is_err());
        child.stdin.take().unwrap().write_all(b"\n").unwrap();
        child.wait().unwrap();
        done_rx.recv().unwrap();
        signer.join().unwrap().unwrap();
    }

    /// The host never trusts the cache: a tampered or damaged file is repaired from the log; a
    /// damaged cached schema is replaced; a file the log does not hold is moved aside, said,
    /// and its output refused until signed.
    #[test]
    fn the_cache_is_checked_against_the_log_and_repaired_from_it() {
        let (_dir, store, log) = site();
        let schema = sql();
        let settings = Settings::shipped().unwrap();
        let signed = sign(&log, &store, &first("db", &schema), &schema, None).unwrap();
        let mut forged = signed.clone();
        forged.line.clear();
        kyubi_fs::save(&store.file("db"), &serde_json::to_vec(&forged).unwrap()).unwrap();
        let taken = check(&store, "db").unwrap().unwrap();
        assert_eq!(taken.lines(), mapped_lines(&signed, &schema));
        assert_eq!(cached(&store, "db", &settings).unwrap().unwrap(), signed);
        // The version in force is the log's, even when the cache names it already.
        kyubi_fs::save(&store.file("db"), &serde_json::to_vec(&forged).unwrap()).unwrap();
        assert!(newer(&store, "db", Some("db@1")).unwrap().is_none());
        std::fs::write(store.file("db"), "{not json").unwrap();
        assert!(rebuild(&store).unwrap().is_empty());
        assert!(check(&store, "db").unwrap().is_some());
        let path = store
            .schemas()
            .join(format!("{}.json", schema.fingerprint()));
        std::fs::write(&path, "{}").unwrap();
        rebuild(&store).unwrap();
        let kept: EdgeSchema = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(kept.fingerprint(), schema.fingerprint());
        let mut stranger = signed.clone();
        stranger.output = "stranger".into();
        kyubi_fs::save(
            &store.file("stranger"),
            &serde_json::to_vec(&stranger).unwrap(),
        )
        .unwrap();
        let why = check(&store, "stranger").err().unwrap().to_string();
        assert!(why.contains("not in the definitions log"), "{why}");
        let left = rebuild(&store).unwrap();
        assert_eq!(left.iter().filter(|(o, _)| o == "stranger").count(), 1);
        assert!(!store.file("stranger").exists());
        // Moved aside, still refused (never delivering without the contract it had).
        assert!(check(&store, "stranger").is_err());
    }

    /// A version out of order holds only its output; it recovers when a person signs again over
    /// the last version that replayed, saying why; the export says what it leaves out.
    #[test]
    fn a_held_output_recovers_by_signing_again_and_the_export_says_what_it_left_out() {
        let (_dir, store, log) = site();
        let schema = sql();
        let good = sign(&log, &store, &first("good", &schema), &schema, None).unwrap();
        let v1 = sign(&log, &store, &first("bad", &schema), &schema, None).unwrap();
        let mut skipped = v1.clone();
        skipped.version = 5;
        skipped.losses.insert("kind".into());
        log.seal(vec![
            kyubi_core::Record::of(&OutputContractSigned::of(&skipped, None, "mallory", 2))
                .unwrap(),
        ])
        .unwrap();
        let sealed = store.sealed().unwrap();
        assert!(
            sealed.held["bad"].contains("does not follow"),
            "{:?}",
            sealed.held
        );
        assert_eq!(sealed.latest("bad"), Some(&v1));
        assert!(
            check(&store, "bad")
                .err()
                .unwrap()
                .to_string()
                .contains("held")
        );
        assert!(check(&store, "good").unwrap().is_some());
        let (running, left) = sealed.running();
        assert_eq!(
            running
                .iter()
                .map(|r| r.output.as_str())
                .collect::<Vec<_>>(),
            ["good"]
        );
        assert!(left.iter().any(|(o, _)| o == "bad"));
        // The export carries the bytes as sealed, and the schema under its fingerprint.
        assert_eq!(running[0].contract, serde_json::to_string(&good).unwrap());
        assert!(running[0].schema.0.ends_with(&schema.fingerprint()));
        // Signing without saying why is refused; saying why, over the last good version, the
        // output runs again (version 6: no number is used twice).
        let mut fixed = v1.clone();
        fixed.version = 6;
        fixed.losses.insert("relationship".into());
        assert!(sign(&log, &store, &fixed, &schema, Some(&v1)).is_err());
        seal_signed(
            &log,
            &store,
            &[Signing {
                contract: &fixed,
                schema: &schema,
                reviewed: Some(v1.digest()),
                recovers: Some("version 5 was sealed out of order".into()),
            }],
            "anna",
            3,
        )
        .unwrap();
        let sealed = store.sealed().unwrap();
        assert!(!sealed.held.contains_key("bad"));
        assert_eq!(check(&store, "bad").unwrap().unwrap().cite(), "bad@6");
    }

    /// Many outputs: one store reads each record of the log once, whatever it is asked.
    #[test]
    fn one_store_reads_the_log_once_for_many_outputs() {
        let (_dir, store, log) = site();
        let schema = sql();
        let outputs: Vec<String> = (0..64).map(|i| format!("out-{i}")).collect();
        let contracts: Vec<Contract> = outputs.iter().map(|o| first(o, &schema)).collect();
        let signings: Vec<Signing<'_>> = contracts
            .iter()
            .map(|c| Signing {
                contract: c,
                schema: &schema,
                reviewed: None,
                recovers: None,
            })
            .collect();
        seal_signed(&log, &store, &signings, "anna", 1).unwrap();
        let reader = Store::at(store.config(), &store.state);
        for output in &outputs {
            assert!(signed(&reader, output).unwrap().is_some());
            assert!(check(&reader, output).unwrap().is_some());
        }
        // 64 contracts and 64 frozen schemas sealed: each read once.
        assert_eq!(reader.records_read(), 128);
    }

    /// A contract signed on a released version this build keeps but cannot read is held with
    /// the version to re-sign on; a contract on a schema whose content changed is refused.
    #[test]
    fn a_retired_or_changed_schema_holds_only_its_contract_with_why() {
        let (library, _) = library().unwrap();
        let (_dir, store, _) = site();
        let why = schema_of(&store, &library, "postgres-context@1")
            .unwrap_err()
            .to_string();
        assert!(why.contains("re-sign on sql-context@"), "{why}");
        let current = library.get("sql-context").unwrap();
        let forged = format!("{}#{}", current.cite(), "0".repeat(64));
        let why = schema_of(&store, &library, &forged)
            .unwrap_err()
            .to_string();
        assert!(why.contains("content changed"), "{why}");
        assert!(schema_of(&store, &library, &current.pin()).is_ok());
    }
}
