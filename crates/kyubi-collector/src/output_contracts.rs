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

/// Where one site's contracts are: its configuration (whose definitions log is the master copy
/// of every signed version and the schema it was signed on) and its delivery state folder
/// (the cache the output hosts and screens read, rebuilt from the log). The one place the
/// cache's folder names are joined.
#[derive(Debug, Clone)]
pub struct Store {
    config: PathBuf,
    state: PathBuf,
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

/// The signed contract of `output` in force: the latest version the definitions log holds.
/// A file in the cache alone is never a signed contract.
///
/// # Errors
/// The log cannot be read, or the log holds this output's versions but they do not replay
/// (held, with why).
pub fn signed(store: &Store, output: &str, settings: &Settings) -> Result<Option<Contract>> {
    let sealed = replay(store.config(), settings)?;
    if let Some(why) = sealed.held.get(output) {
        anyhow::bail!("contract of {output} is held: {why}");
    }
    Ok(sealed.latest(output).cloned())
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

/// The contract a host delivers under, read before each batch. While the cached version is the
/// one in force (`current`) nothing changes; a new one is used only as the definitions log
/// seals it, with the exact schema it was signed on, and the cache is repaired from the log
/// when it differs.
///
/// # Errors
/// The log cannot be read; this output's versions do not replay; a contract file the log does
/// not hold; the signed schema does not read; or the contract in force disappeared.
pub fn newer(
    store: &Store,
    output: &str,
    current: Option<&str>,
) -> Result<Option<Arc<dyn kyubi_sink_process::ContractCheck>>> {
    let settings = Settings::shipped().map_err(anyhow::Error::msg)?;
    let file = cached(store, output, &settings);
    if let (Some(current), Ok(Some(file))) = (current, &file)
        && file.cite() == current
    {
        // Checked against the log when it was taken; a changed file under the same version is
        // never taken (the one in force stays).
        return Ok(None);
    }
    let sealed = replay(store.config(), &settings)?;
    if let Some(why) = sealed.held.get(output) {
        anyhow::bail!("contract of {output} is held: {why}");
    }
    let Some(latest) = sealed.latest(output) else {
        anyhow::ensure!(
            !matches!(file, Ok(Some(_))),
            "contract of {output}: its file is not in the definitions log (signed before contracts \
             were sealed, or written by hand): re-sign it"
        );
        anyhow::ensure!(current.is_none(), "contract of {output} is missing");
        return Ok(None);
    };
    let schema = sealed
        .schema_of(latest)
        .with_context(|| format!("contract of {output} cannot be checked"))?;
    if !matches!(&file, Ok(Some(f)) if f.digest() == latest.digest() && f.version == latest.version)
    {
        // The cache differs from the log (damaged, tampered, or not yet written): the log wins.
        tracing::warn!(
            "the cached contract of {output} differs from the definitions log; repaired"
        );
        cache(store, latest, &schema)?;
    }
    if current == Some(latest.cite().as_str()) {
        return Ok(None);
    }
    Ok(Some(Arc::new(Check {
        contract: latest.clone(),
        schema,
        settings,
    })))
}

/// The exact edge schema a contract's `base` was signed on: the one cached at signing when the
/// base carries a fingerprint (checked against it), else the library's kept version (current
/// or retired).
///
/// # Errors
/// The base does not read; the cached schema is not the one its name says; or the version is
/// neither cached nor kept, or does not read under this version of Kyubi (said with the version
/// to re-sign on).
pub fn schema_of(
    store: &Store,
    library: &Library,
    settings: &Settings,
    base: &str,
) -> Result<EdgeSchema> {
    let cited = Cited::parse(base).map_err(anyhow::Error::msg)?;
    if let Some(fingerprint) = cited.fingerprint {
        let path = store.schemas().join(format!("{fingerprint}.json"));
        let limit = std::num::NonZeroUsize::new(settings.max_bytes).context("max_bytes is zero")?;
        match kyubi_fs::read_bounded(&path, limit) {
            Ok(bytes) => {
                let central = Central::shipped().map_err(anyhow::Error::msg)?;
                if let Ok(schema) = EdgeSchema::parse_frozen(&bytes, &central, settings)
                    && schema.fingerprint() == fingerprint
                    && schema.cite() == cited.cite()
                {
                    return Ok(schema);
                }
                // A damaged or changed cache file is never taken; the library or the log decide.
                tracing::warn!(
                    "the cached schema {} does not match its name",
                    path.display()
                );
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
        }
    }
    library.resolve(base).cloned().map_err(anyhow::Error::msg)
}

/// Sign one contract version: under the log's one writer, the version must be the next one the
/// definitions log holds for this output (never two contents under one `output@N`), and it is
/// sealed with the exact schema it is signed on and the digest of the version it replaces;
/// then it is cached. Signing the version in force again changes nothing. Returns the contract
/// as sealed (pinned to the schema).
///
/// # Errors
/// The contract is not signed on `schema`; its version is not the next one (review again); the
/// log cannot be read or written; or the cache cannot be written (the log holds it; the next
/// start repairs the cache).
pub fn seal_signed(
    log: &crate::definitions_log::Writing,
    store: &Store,
    contract: &Contract,
    schema: &EdgeSchema,
    by: &str,
    at_ms: i64,
) -> Result<Contract> {
    use kyubi_output_mapping::records::{EdgeSchemaFrozen, OutputContractSigned};
    anyhow::ensure!(
        schema.is_cited_by(&contract.base),
        "contract of {} is not signed on {}",
        contract.output,
        schema.pin()
    );
    let pinned = Contract {
        base: schema.pin(),
        ..contract.clone()
    };
    let settings = Settings::shipped().map_err(anyhow::Error::msg)?;
    let sealed = log.seal_if(
        || -> Result<(Vec<kyubi_core::Record>, Contract)> {
            let sealed = replay(store.config(), &settings)?;
            if let Some(why) = sealed.held.get(&pinned.output) {
                anyhow::bail!("contract of {} is held: {why}", pinned.output);
            }
            let latest = sealed.latest(&pinned.output);
            if let Some(latest) = latest
                && latest.digest() == pinned.digest()
            {
                // Signed already (a retry, or the same contract again): nothing new to seal.
                return Ok((Vec::new(), latest.clone()));
            }
            let next = latest.map_or(1, |l| l.version.saturating_add(1));
            anyhow::ensure!(
                pinned.version == next,
                "contract of {}: version {} is not the next one ({next}); review again",
                pinned.output,
                pinned.version
            );
            let records = vec![
                kyubi_core::Record::of(&EdgeSchemaFrozen::of(schema, by, at_ms))?,
                kyubi_core::Record::of(&OutputContractSigned::of(
                    &pinned,
                    latest.map(Contract::digest),
                    by,
                    at_ms,
                ))?,
            ];
            Ok((records, pinned.clone()))
        },
        |e| e,
    )?;
    cache(store, &sealed, schema)?;
    Ok(sealed)
}

/// Write one contract and its schema to the cache; a cached schema whose bytes are not the ones
/// its name says is replaced.
fn cache(store: &Store, contract: &Contract, schema: &EdgeSchema) -> Result<()> {
    std::fs::create_dir_all(store.schemas())?;
    cache_schema(store, schema)?;
    kyubi_fs::save(
        &store.file(&contract.output),
        &serde_json::to_vec_pretty(contract)?,
    )
    .with_context(|| format!("the contract of {} was not cached", contract.output))
}

/// Cache one schema under its fingerprint, unless a file there already holds exactly it.
fn cache_schema(store: &Store, schema: &EdgeSchema) -> Result<()> {
    let fingerprint = schema.fingerprint();
    let path = store.schemas().join(format!("{fingerprint}.json"));
    let holds = std::fs::read(&path)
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

/// Every signed contract version in the definitions log, per output and oldest first, every
/// schema frozen by a signing (by fingerprint, its bytes checked), where each was sealed, the
/// outputs whose versions do not replay (held, with why) and records that do not read.
#[derive(Debug, Clone, Default)]
pub struct Signed {
    /// Each output's signed versions, oldest first.
    pub contracts: BTreeMap<String, Vec<Contract>>,
    /// Each frozen schema by fingerprint.
    pub schemas: BTreeMap<String, EdgeSchema>,
    /// Where each was sealed (record and chain hash): `contract:<output>@<version>` and
    /// `schema:<fingerprint>`.
    pub sealed: BTreeMap<String, (u64, [u8; 32])>,
    /// Outputs whose versions do not replay (a version out of order, a `before` that is not the
    /// version it follows, a record this build cannot read): held, with why.
    pub held: BTreeMap<String, String>,
    /// Records that do not read and name no output, with where they are.
    pub unreadable: Vec<String>,
}

/// One running contract and the schema it was signed on, as the definitions exporter writes them
/// (the same signed files as rules: `kyubi rules export`).
#[derive(Debug, Clone)]
pub struct Running {
    /// The output.
    pub output: String,
    /// The contract's version.
    pub version: u32,
    /// The contract, canonical JSON.
    pub contract: String,
    /// Where the contract version was sealed.
    pub contract_sealed: (u64, [u8; 32]),
    /// The schema's export name (`<id>.v<version>`, a plain name) and version.
    pub schema: (String, u32),
    /// The schema, canonical JSON.
    pub schema_canonical: String,
    /// Where the schema was sealed.
    pub schema_sealed: (u64, [u8; 32]),
}

impl Signed {
    /// The version of `output` in force: the latest signed.
    #[must_use]
    pub fn latest(&self, output: &str) -> Option<&Contract> {
        self.contracts.get(output)?.last()
    }

    /// The version of `output` signed as `version`.
    #[must_use]
    pub fn version(&self, output: &str, version: u32) -> Option<&Contract> {
        self.contracts
            .get(output)?
            .iter()
            .rev()
            .find(|c| c.version == version)
    }

    /// The exact schema `contract` was signed on, as the log froze it, checked against the
    /// central schema.
    ///
    /// # Errors
    /// The contract carries no fingerprint, the log froze no such schema, or it does not read
    /// under this version of Kyubi.
    pub fn schema_of(&self, contract: &Contract) -> Result<EdgeSchema> {
        let cited = Cited::parse(&contract.base).map_err(anyhow::Error::msg)?;
        let fingerprint = cited
            .fingerprint
            .with_context(|| format!("{} names no exact schema", contract.base))?;
        let schema = self
            .schemas
            .get(fingerprint)
            .with_context(|| format!("the definitions log froze no schema {}", contract.base))?;
        let central = Central::shipped().map_err(anyhow::Error::msg)?;
        let settings = Settings::shipped().map_err(anyhow::Error::msg)?;
        let bytes = serde_json::to_vec(schema)?;
        EdgeSchema::parse_frozen(&bytes, &central, &settings)
            .map_err(anyhow::Error::msg)
            .with_context(|| {
                format!(
                    "{} does not read under this version of Kyubi",
                    contract.base
                )
            })
    }

    /// The running (latest) version of every output with the schema it was signed on, and the
    /// outputs left out, each with why (never silently).
    #[must_use]
    pub fn running(&self) -> (Vec<Running>, Vec<(String, String)>) {
        let mut out = Vec::new();
        let mut left = Vec::new();
        for (output, why) in &self.held {
            left.push((output.clone(), why.clone()));
        }
        for (output, versions) in &self.contracts {
            if self.held.contains_key(output) {
                continue;
            }
            let Some(latest) = versions.last() else {
                continue;
            };
            let Some(fingerprint) = Cited::parse(&latest.base).ok().and_then(|c| c.fingerprint)
            else {
                left.push((
                    output.clone(),
                    format!("{} names no exact schema", latest.base),
                ));
                continue;
            };
            let (Some(schema), Some(contract_sealed), Some(schema_sealed)) = (
                self.schemas.get(fingerprint),
                self.sealed
                    .get(&format!("contract:{output}@{}", latest.version))
                    .copied(),
                self.sealed.get(&format!("schema:{fingerprint}")).copied(),
            ) else {
                left.push((
                    output.clone(),
                    format!("the log holds no frozen schema for {}", latest.base),
                ));
                continue;
            };
            out.push(Running {
                output: output.clone(),
                version: latest.version,
                contract: serde_json::to_string(latest).unwrap_or_default(),
                contract_sealed,
                schema: (format!("{}.v{}", schema.id, schema.version), schema.version),
                schema_canonical: serde_json::to_string(schema).unwrap_or_default(),
                schema_sealed,
            });
        }
        (out, left)
    }
}

/// Replay the definitions log of `config`, one page (`settings.log_page_records`) at a time:
/// every signed contract version and frozen schema. A version out of order, a `before` that is
/// not the version it follows, or a record this build cannot read holds only its output (with
/// why); a record naming no output is listed. The replay goes on.
///
/// # Errors
/// The log cannot be opened or read.
pub fn replay(config: &Path, settings: &Settings) -> Result<Signed> {
    use kyubi_output_mapping::records::{EdgeSchemaFrozen, OutputContractSigned};
    let mut signed = Signed::default();
    crate::definitions_log::for_each_page(
        config,
        kyubi_core::Limit::new(settings.log_page_records)?,
        |rows| {
            for row in rows {
                let at = (row.id().get(), *row.hash().as_bytes());
                if let Some(frozen) = row.record().open::<EdgeSchemaFrozen>() {
                    match frozen.map_err(|e| e.to_string()).and_then(|f| {
                        let schema = f.schema()?;
                        Ok((f.fingerprint, schema))
                    }) {
                        Ok((fingerprint, schema)) => {
                            signed
                                .sealed
                                .entry(format!("schema:{fingerprint}"))
                                .or_insert(at);
                            signed.schemas.insert(fingerprint, schema);
                        }
                        Err(why) => signed
                            .unreadable
                            .push(format!("record {}: a frozen schema: {why}", at.0)),
                    }
                } else if let Some(version) = row.record().open::<OutputContractSigned>() {
                    let version = match version {
                        Ok(version) => version,
                        Err(e) => {
                            signed
                                .unreadable
                                .push(format!("record {}: a signed contract: {e}", at.0));
                            continue;
                        }
                    };
                    let contract = match version.contract() {
                        Ok(contract) => contract,
                        Err(why) => {
                            // Hold the output it names, when that much reads.
                            match serde_json::from_str::<serde_json::Value>(&version.canonical)
                                .ok()
                                .and_then(|v| v.get("output")?.as_str().map(str::to_owned))
                            {
                                Some(output) => {
                                    signed.held.insert(
                                        output,
                                        format!(
                                            "record {} does not read under this version of Kyubi: {why}",
                                            at.0
                                        ),
                                    );
                                }
                                None => signed
                                    .unreadable
                                    .push(format!("record {}: a signed contract: {why}", at.0)),
                            }
                            continue;
                        }
                    };
                    let versions = signed.contracts.entry(contract.output.clone()).or_default();
                    let last = versions.last();
                    let next = last.map_or(1, |l| l.version.saturating_add(1));
                    let follows = version.before == last.map(Contract::digest);
                    if contract.version != next || !follows {
                        signed
                            .held
                            .entry(contract.output.clone())
                            .or_insert_with(|| {
                                format!(
                                    "record {}: version {} does not follow version {} it names",
                                    at.0,
                                    contract.version,
                                    last.map_or(0, |l| l.version)
                                )
                            });
                    }
                    signed.sealed.insert(
                        format!("contract:{}@{}", contract.output, contract.version),
                        at,
                    );
                    versions.push(contract);
                }
            }
            Ok(true)
        },
    )?;
    Ok(signed)
}

/// Rebuild the cache from the definitions log: every frozen schema (a file whose bytes are not
/// the ones its name says is replaced) and the version in force of each output (a damaged or
/// differing file is replaced). One output that cannot be written does not stop the others.
/// Returns what was left out, each with why: held outputs, files the log does not hold, and
/// writes that failed.
///
/// # Errors
/// The log cannot be read.
pub fn rebuild(store: &Store) -> Result<Vec<(String, String)>> {
    let settings = Settings::shipped().map_err(anyhow::Error::msg)?;
    let sealed = replay(store.config(), &settings)?;
    let mut left: Vec<(String, String)> = sealed
        .held
        .iter()
        .map(|(o, w)| (o.clone(), w.clone()))
        .collect();
    for (fingerprint, schema) in &sealed.schemas {
        if let Err(e) = cache_schema(store, schema) {
            left.push((format!("schema {fingerprint}"), format!("{e:#}")));
        }
    }
    for output in sealed.contracts.keys() {
        if sealed.held.contains_key(output) {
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
            left.push((output.clone(), format!("{e:#}")));
        }
    }
    // A file the log does not hold is never trusted; said here, held when its host starts.
    if let Ok(entries) = std::fs::read_dir(store.folder()) {
        for entry in entries.flatten() {
            let path = entry.path();
            if let Some(output) = path
                .extension()
                .filter(|x| *x == "json")
                .and(path.file_stem())
                .and_then(|s| s.to_str())
                && !sealed.contracts.contains_key(output)
            {
                left.push((
                    output.to_owned(),
                    "its contract file is not in the definitions log: re-sign it".into(),
                ));
            }
        }
    }
    Ok(left)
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
        seal_signed(&log, &store, &contract, &schema, "anna", 1).unwrap();
        let check = check(&store, "test-db").unwrap().unwrap();
        assert_eq!(check.cite(), "test-db@1");
        // The contract's table names reach the package as `table:` lines.
        assert!(
            check
                .lines()
                .iter()
                .any(|l| l.part == "table:asset.current" && l.field == "assets_current")
        );
        assert!(!check.containers().is_empty());
        let mut fields = target(&contract, &schema);
        assert_eq!(check.check(&fields), Ok(()));
        // A mapped column dropped on the target: the check names it.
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
        // Another schema the output was signed on later (not in the shipped library at all).
        let mut two = one.clone();
        two.version = one.version + 100;
        two.title = format!("{} (later)", one.title);
        two.field.retain(|f| f.name != "reading.unit");
        let v1 = seal_signed(&log, &store, &first("db", &one), &one, "anna", 1).unwrap();
        let mut v2 = Contract::propose("db", &two, &central, None);
        v2.version = 2;
        let v2 = seal_signed(&log, &store, &v2, &two, "anna", 2).unwrap();
        assert_eq!(check(&store, "db").unwrap().unwrap().cite(), "db@2");
        // v1 proposed again through review and signed: version 3, v1's lines and base.
        let sealed = replay(store.config(), &settings).unwrap();
        let again = sealed.version("db", 1).unwrap().clone();
        let earlier = schema_of(&store, &library, &settings, &again.base).unwrap();
        let reviewed = Contract::review(Some(&v2), again, &earlier, &central, &settings).unwrap();
        let (v3, _) = Contract::apply(Some(&v2), reviewed, "anna").unwrap();
        seal_signed(&log, &store, &v3, &earlier, "anna", 3).unwrap();
        for rebuilt in [false, true] {
            if rebuilt {
                // The cache is only a cache: lost, it is rebuilt from the log.
                std::fs::remove_dir_all(store.folder()).unwrap();
                assert!(rebuild(&store).unwrap().is_empty());
            }
            let running = check(&store, "db").unwrap().unwrap();
            assert_eq!(running.cite(), "db@3");
            assert_eq!(running.lines(), mapped_lines(&v1, &one));
            assert_eq!(running.check(&target(&v1, &one)), Ok(()));
        }
        let sealed = replay(store.config(), &settings).unwrap();
        let versions = &sealed.contracts["db"];
        assert_eq!(
            versions.iter().map(|c| c.version).collect::<Vec<_>>(),
            [1, 2, 3]
        );
        assert_eq!(versions[2].base, one.pin());
        assert_eq!(sealed.schemas.len(), 2);
        assert!(sealed.held.is_empty());
    }

    /// One signer at a time from the log: a version that is not the next is refused (a stale
    /// review), the same contract signed again seals nothing, and a new content always takes a
    /// new version.
    #[test]
    fn versions_come_from_the_log_and_signing_the_same_contract_twice_seals_once() {
        let (_dir, store, log) = site();
        let schema = sql();
        let settings = Settings::shipped().unwrap();
        let v1 = seal_signed(&log, &store, &first("db", &schema), &schema, "anna", 1).unwrap();
        // A retry of the same signing: nothing new.
        seal_signed(&log, &store, &v1, &schema, "anna", 2).unwrap();
        assert_eq!(
            replay(store.config(), &settings).unwrap().contracts["db"].len(),
            1
        );
        // Another content under version 1 again, or a version further on: refused.
        let mut other = v1.clone();
        other.losses.insert("relationship".into());
        let why = seal_signed(&log, &store, &other, &schema, "anna", 3)
            .unwrap_err()
            .to_string();
        assert!(why.contains("not the next one"), "{why}");
        other.version = 3;
        assert!(seal_signed(&log, &store, &other, &schema, "anna", 4).is_err());
        other.version = 2;
        seal_signed(&log, &store, &other, &schema, "anna", 5).unwrap();
        let sealed = replay(store.config(), &settings).unwrap();
        assert_eq!(
            sealed.contracts["db"]
                .iter()
                .map(|c| c.version)
                .collect::<Vec<_>>(),
            [1, 2]
        );
    }

    /// The host never trusts the cache: a tampered file is not taken (the log's version is,
    /// and the cache is repaired); a damaged one is repaired; a file the log does not hold is
    /// refused with why; a damaged cached schema is replaced from the log.
    #[test]
    fn the_cache_is_checked_against_the_log_and_repaired_from_it() {
        let (_dir, store, log) = site();
        let schema = sql();
        let signed = seal_signed(&log, &store, &first("db", &schema), &schema, "anna", 1).unwrap();
        // Tampered: another content under the same version.
        let mut forged = signed.clone();
        forged.line.clear();
        kyubi_fs::save(&store.file("db"), &serde_json::to_vec(&forged).unwrap()).unwrap();
        let taken = check(&store, "db").unwrap().unwrap();
        assert_eq!(taken.lines(), mapped_lines(&signed, &schema));
        assert_eq!(
            cached(&store, "db", &Settings::shipped().unwrap())
                .unwrap()
                .unwrap(),
            signed
        );
        // Damaged: not even a contract. Repaired at start.
        std::fs::write(store.file("db"), "{not json").unwrap();
        assert!(rebuild(&store).unwrap().is_empty());
        assert!(check(&store, "db").unwrap().is_some());
        // A cached schema with other bytes under its name: replaced from the log.
        let path = store
            .schemas()
            .join(format!("{}.json", schema.fingerprint()));
        std::fs::write(&path, "{}").unwrap();
        rebuild(&store).unwrap();
        let kept: EdgeSchema = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(kept.fingerprint(), schema.fingerprint());
        // A file the log does not hold: never taken, said why.
        let mut stranger = signed.clone();
        stranger.output = "stranger".into();
        kyubi_fs::save(
            &store.file("stranger"),
            &serde_json::to_vec(&stranger).unwrap(),
        )
        .unwrap();
        let why = check(&store, "stranger").err().unwrap().to_string();
        assert!(why.contains("not in the definitions log"), "{why}");
        assert!(
            rebuild(&store)
                .unwrap()
                .iter()
                .any(|(o, w)| o == "stranger" && w.contains("not in the definitions log"))
        );
    }

    /// A version out of order in the log (sealed around the signer) holds only its output; the
    /// replay goes on, the others run, and the export says what it left out.
    #[test]
    fn a_version_out_of_order_holds_only_its_output_and_the_export_says_so() {
        let (_dir, store, log) = site();
        let schema = sql();
        let settings = Settings::shipped().unwrap();
        seal_signed(&log, &store, &first("good", &schema), &schema, "anna", 1).unwrap();
        let mut skipped = first("bad", &schema);
        skipped.base = schema.pin();
        skipped.version = 5;
        log.seal(vec![
            kyubi_core::Record::of(&OutputContractSigned::of(&skipped, None, "mallory", 2))
                .unwrap(),
        ])
        .unwrap();
        let sealed = replay(store.config(), &settings).unwrap();
        assert!(
            sealed.held["bad"].contains("does not follow"),
            "{:?}",
            sealed.held
        );
        assert!(!sealed.held.contains_key("good"));
        let why = check(&store, "bad").err().unwrap().to_string();
        assert!(why.contains("held"), "{why}");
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
    }

    /// A contract signed on a released version this build keeps but cannot read is held with
    /// the version to re-sign on; a contract on a schema whose content changed is refused.
    #[test]
    fn a_retired_or_changed_schema_holds_only_its_contract_with_why() {
        let (library, settings) = library().unwrap();
        let (_dir, store, _) = site();
        let why = schema_of(&store, &library, &settings, "postgres-context@1")
            .unwrap_err()
            .to_string();
        assert!(why.contains("re-sign on sql-context@"), "{why}");
        let current = library.get("sql-context").unwrap();
        let forged = format!("{}#{}", current.cite(), "0".repeat(64));
        let why = schema_of(&store, &library, &settings, &forged)
            .unwrap_err()
            .to_string();
        assert!(why.contains("content changed"), "{why}");
        assert!(schema_of(&store, &library, &settings, &current.pin()).is_ok());
    }
}
