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
use std::{collections::BTreeSet, path::Path, sync::Arc, time::Duration};

/// The folder, in the state folder, that holds each output's signed contract
/// (`<output>.json`).
pub const FOLDER: &str = "output-contracts";

/// The folder, beside the contracts, that keeps every edge schema a contract was signed on,
/// frozen as it was then and named by its fingerprint (`<sha256>.json`): content-addressed, so
/// a site, another site and the cloud replica read the same schema for the same contract.
pub const SCHEMAS: &str = "schemas";

/// Where the signed contracts live for a site with the default delivery state folder: the
/// one the output hosts read (`<state>/kokonoe/output-contracts`).
#[must_use]
pub fn folder(config: &Path) -> std::path::PathBuf {
    crate::state::dir(config)
        .join(crate::run_kokonoe::DIR)
        .join(FOLDER)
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

/// The edge-schema library shipped beside the program (context/edge).
///
/// # Errors
/// The central schema, the settings or a library file does not read.
pub fn library() -> Result<(Library, Settings)> {
    let central = Central::shipped().map_err(anyhow::Error::msg)?;
    let settings = Settings::shipped().map_err(anyhow::Error::msg)?;
    let folder = crate::deploy_folder::context_folder("edge")
        .context("no context/edge folder beside the program")?;
    let library = Library::load(&folder, &central, &settings).map_err(anyhow::Error::msg)?;
    Ok((library, settings))
}

/// The signed contract of `output`, if one is signed.
///
/// # Errors
/// The contract does not read or is over the settings' byte limit.
pub fn signed(state: &Path, output: &str, settings: &Settings) -> Result<Option<Contract>> {
    signed_at(state, output, settings)
}

fn signed_at(state: &Path, output: &str, settings: &Settings) -> Result<Option<Contract>> {
    let path = state.join(FOLDER).join(format!("{output}.json"));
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

/// The host check for `output`: none while no contract is signed.
///
/// # Errors
/// The contract or the library does not read, or the contract's edge schema is unknown.
pub fn check(
    state: &Path,
    output: &str,
) -> Result<Option<Arc<dyn kyubi_sink_process::ContractCheck>>> {
    newer(state, output, None)
}

/// Read a revised map before delivery. An unreadable or missing signed revision pauses delivery.
///
/// # Errors
/// The signed map disappeared, cannot be read, or refers to an unknown schema.
pub fn newer(
    state: &Path,
    output: &str,
    current: Option<&str>,
) -> Result<Option<Arc<dyn kyubi_sink_process::ContractCheck>>> {
    let settings = Settings::shipped().map_err(anyhow::Error::msg)?;
    let Some(contract) = signed(state, output, &settings)? else {
        anyhow::ensure!(current.is_none(), "contract of {output} is missing");
        return Ok(None);
    };
    anyhow::ensure!(
        contract.output == output,
        "contract belongs to another output"
    );
    if current == Some(contract.cite().as_str()) {
        return Ok(None);
    };
    let (library, settings) = library()?;
    let schema = schema_of(state, &library, &settings, &contract.base)
        .with_context(|| format!("contract of {output} cannot be checked"))?;
    Ok(Some(Arc::new(Check {
        contract,
        schema,
        settings,
    })))
}

/// The mapping settings shipped with the program.
///
/// # Errors
/// They do not read.
pub fn mapping_settings() -> Result<Settings> {
    Settings::shipped().map_err(anyhow::Error::msg)
}

/// The exact edge schema a contract's `base` was signed on: the one frozen beside the
/// contracts at signing when the base carries a fingerprint, else the library's kept version
/// (current or retired). `state` holds the contracts folder ([`FOLDER`]).
///
/// # Errors
/// The base does not read; the frozen schema is not the one its name says (changed); or the
/// version is neither frozen nor kept, or does not read under this version of Kyubi (said with
/// the version to re-sign on).
pub fn schema_of(
    state: &Path,
    library: &Library,
    settings: &Settings,
    base: &str,
) -> Result<EdgeSchema> {
    let cited = Cited::parse(base).map_err(anyhow::Error::msg)?;
    if let Some(fingerprint) = cited.fingerprint {
        let path = state
            .join(FOLDER)
            .join(SCHEMAS)
            .join(format!("{fingerprint}.json"));
        let limit = std::num::NonZeroUsize::new(settings.max_bytes).context("max_bytes is zero")?;
        match kyubi_fs::read_bounded(&path, limit) {
            Ok(bytes) => {
                let central = Central::shipped().map_err(anyhow::Error::msg)?;
                let schema = EdgeSchema::parse_frozen(&bytes, &central, settings)
                    .map_err(anyhow::Error::msg)
                    .with_context(|| {
                        format!("the frozen schema {} does not read", path.display())
                    })?;
                anyhow::ensure!(
                    schema.fingerprint() == fingerprint && schema.cite() == cited.cite(),
                    "the frozen schema {} is not {base}: it was changed",
                    path.display()
                );
                return Ok(schema);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
        }
    }
    library.resolve(base).cloned().map_err(anyhow::Error::msg)
}

/// Seal one signed contract version and the exact schema it was signed on in the definitions
/// log `log` (the master copy), then write both to the cache in `contracts` ([`folder`]).
///
/// # Errors
/// The records are refused, the log cannot be written, or the cache cannot be written (the
/// log already holds the version; the next start rebuilds the cache from it).
pub fn seal_signed(
    log: &crate::definitions_log::Writing,
    contracts: &Path,
    contract: &Contract,
    schema: &EdgeSchema,
    before: Option<String>,
    by: &str,
    at_ms: i64,
) -> Result<()> {
    use kyubi_output_mapping::records::{EdgeSchemaFrozen, OutputContractSigned};
    anyhow::ensure!(
        schema.is_cited_by(&contract.base),
        "contract of {} is not signed on {}",
        contract.output,
        schema.pin()
    );
    // Sealed pinned to the exact schema, whatever version name it was proposed under.
    let contract = Contract {
        base: schema.pin(),
        ..contract.clone()
    };
    let records = vec![
        kyubi_core::Record::of(&EdgeSchemaFrozen::of(schema, by, at_ms))?,
        kyubi_core::Record::of(&OutputContractSigned::of(&contract, before, by, at_ms))?,
    ];
    log.seal(records)?;
    cache(contracts, &contract, schema)
}

/// Write one contract and its schema to the cache in `contracts`.
fn cache(contracts: &Path, contract: &Contract, schema: &EdgeSchema) -> Result<()> {
    let schemas = contracts.join(SCHEMAS);
    std::fs::create_dir_all(&schemas)?;
    let frozen = schemas.join(format!("{}.json", schema.fingerprint()));
    if !frozen.exists() {
        kyubi_fs::save(&frozen, &serde_json::to_vec_pretty(schema)?)
            .with_context(|| format!("the schema {} was not cached", schema.cite()))?;
    }
    kyubi_fs::save(
        &contracts.join(format!("{}.json", contract.output)),
        &serde_json::to_vec_pretty(contract)?,
    )
    .with_context(|| format!("the contract of {} was not cached", contract.output))
}

/// Every signed contract version in the definitions log, per output and oldest first, and every
/// schema frozen by a signing, by fingerprint (each checked against its fingerprint).
#[derive(Debug, Clone, Default)]
pub struct Signed {
    /// Each output's signed versions, oldest first.
    pub contracts: std::collections::BTreeMap<String, Vec<Contract>>,
    /// Each frozen schema by fingerprint.
    pub schemas: std::collections::BTreeMap<String, EdgeSchema>,
    /// Where each was sealed (record and chain hash): `contract:<output>@<version>` and
    /// `schema:<fingerprint>`.
    pub sealed: std::collections::BTreeMap<String, (u64, [u8; 32])>,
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
    /// The running (latest) version of every output with the schema it was signed on.
    #[must_use]
    pub fn running(&self) -> Vec<Running> {
        let mut out = Vec::new();
        for (output, versions) in &self.contracts {
            let Some(latest) = versions.last() else {
                continue;
            };
            let Some(fingerprint) = Cited::parse(&latest.base).ok().and_then(|c| c.fingerprint)
            else {
                continue;
            };
            let (Some(schema), Some(contract_sealed), Some(schema_sealed)) = (
                self.schemas.get(fingerprint),
                self.sealed
                    .get(&format!("contract:{output}@{}", latest.version))
                    .copied(),
                self.sealed.get(&format!("schema:{fingerprint}")).copied(),
            ) else {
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
        out
    }
}

impl Signed {
    /// The version of `output` signed as `version`.
    #[must_use]
    pub fn version(&self, output: &str, version: u32) -> Option<&Contract> {
        self.contracts
            .get(output)?
            .iter()
            .rev()
            .find(|c| c.version == version)
    }
}

/// Replay the definitions log of `config`: every signed contract version and frozen schema.
///
/// # Errors
/// The log cannot be read, or a record of these kinds is damaged (refused, never guessed).
pub fn replay(config: &Path, settings: &Settings) -> Result<Signed> {
    use kyubi_output_mapping::records::{EdgeSchemaFrozen, OutputContractSigned};
    let rows =
        crate::definitions_log::read(config, kyubi_core::Limit::new(settings.log_page_records)?)?;
    let mut signed = Signed::default();
    for row in &rows {
        if let Some(frozen) = row.record().open::<EdgeSchemaFrozen>() {
            let frozen = frozen.map_err(|e| anyhow::anyhow!("a frozen schema is damaged: {e}"))?;
            let schema = frozen.schema().map_err(anyhow::Error::msg)?;
            signed
                .sealed
                .entry(format!("schema:{}", frozen.fingerprint))
                .or_insert((row.id().get(), *row.hash().as_bytes()));
            signed.schemas.insert(frozen.fingerprint, schema);
        } else if let Some(version) = row.record().open::<OutputContractSigned>() {
            let version =
                version.map_err(|e| anyhow::anyhow!("a signed contract is damaged: {e}"))?;
            let contract = version.contract().map_err(anyhow::Error::msg)?;
            signed.sealed.insert(
                format!("contract:{}@{}", contract.output, contract.version),
                (row.id().get(), *row.hash().as_bytes()),
            );
            signed
                .contracts
                .entry(contract.output.clone())
                .or_default()
                .push(contract);
        }
    }
    Ok(signed)
}

/// Rebuild the contracts cache in `contracts` from the definitions log of `config`: the latest
/// signed version of each output and every frozen schema. A contract file the log does not
/// hold (signed before contracts were sealed) is left as it is.
///
/// # Errors
/// The log cannot be read or the cache cannot be written.
pub fn rebuild(config: &Path, contracts: &Path) -> Result<()> {
    let settings = Settings::shipped().map_err(anyhow::Error::msg)?;
    let signed = replay(config, &settings)?;
    // Every schema a version was signed on, so an earlier version can be signed again.
    let schemas = contracts.join(SCHEMAS);
    for (fingerprint, schema) in &signed.schemas {
        let path = schemas.join(format!("{fingerprint}.json"));
        if !path.exists() {
            std::fs::create_dir_all(&schemas)?;
            kyubi_fs::save(&path, &serde_json::to_vec_pretty(schema)?)?;
        }
    }
    for versions in signed.contracts.values() {
        let Some(latest) = versions.last() else {
            continue;
        };
        let Some(schema) = Cited::parse(&latest.base)
            .ok()
            .and_then(|c| c.fingerprint)
            .and_then(|f| signed.schemas.get(f))
        else {
            continue;
        };
        let state = contracts.parent().unwrap_or(contracts);
        let cached = signed_at(state, &latest.output, &settings)?;
        if cached
            .as_ref()
            .is_some_and(|c| c.digest() == latest.digest())
            && contracts
                .join(SCHEMAS)
                .join(format!("{}.json", schema.fingerprint()))
                .exists()
        {
            continue;
        }
        cache(contracts, latest, schema)?;
    }
    Ok(())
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

    #[test]
    fn a_signed_contract_is_checked_against_the_target_and_names_what_broke() {
        let dir = tempfile::tempdir().unwrap();
        let central = Central::shipped().unwrap();
        let (library, _) = library().unwrap();
        let schema = library.get("sql-context").unwrap();
        let mut contract = Contract::propose("test-db", schema, &central, None);
        contract.version = 1;
        // No contract signed: no check, the output runs as before.
        assert!(check(dir.path(), "test-db").unwrap().is_none());
        std::fs::create_dir_all(dir.path().join(FOLDER)).unwrap();
        kyubi_fs::save(
            &dir.path().join(FOLDER).join("test-db.json"),
            &serde_json::to_vec(&contract).unwrap(),
        )
        .unwrap();
        let check = check(dir.path(), "test-db").unwrap().unwrap();
        assert_eq!(check.cite(), "test-db@1");
        // The contract's table names reach the package as `table:` lines.
        assert!(
            check
                .lines()
                .iter()
                .any(|l| l.part == "table:asset.current" && l.field == "assets_current")
        );
        assert!(!check.containers().is_empty());
        // The target as it is: every mapped field with its own type name.
        let native_of = |kind: &str| {
            schema
                .native
                .iter()
                .find(|(_, k)| k.as_str() == kind)
                .map_or_else(|| kind.to_owned(), |(n, _)| n.clone())
        };
        let mut fields: Vec<DescribedField> = contract
            .line
            .iter()
            .map(|l| DescribedField {
                name: l.field.clone(),
                native: native_of(schema.field(&l.field).unwrap().described()),
            })
            .collect();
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
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("channels.toml");
        std::fs::write(
            &config,
            format!(
                "[edge]
id = \"edge-test\"
state_dir = {:?}
",
                dir.path().join("state")
            ),
        )
        .unwrap();
        let log = crate::definitions_log::Writing::definitions(&config);
        let state = dir.path().join("delivery");
        let contracts = state.join(FOLDER);
        let central = Central::shipped().unwrap();
        let (library, settings) = library().unwrap();
        let one = library.get("sql-context").unwrap().clone();
        // Another schema the output was signed on later (not in the shipped library at all).
        let mut two = one.clone();
        two.version = one.version + 100;
        two.title = format!("{} (later)", one.title);
        two.field.retain(|f| f.name != "reading.unit");
        let mut v1 = Contract::propose("db", &one, &central, None);
        v1.version = 1;
        seal_signed(&log, &contracts, &v1, &one, None, "anna", 1).unwrap();
        let mut v2 = Contract::propose("db", &two, &central, None);
        v2.version = 2;
        seal_signed(&log, &contracts, &v2, &two, Some(v1.digest()), "anna", 2).unwrap();
        let running = check(&state, "db").unwrap().unwrap();
        assert_eq!(running.cite(), "db@2");
        // v1 proposed again through review and signed: version 3, v1's lines and base.
        let sealed = replay(&config, &settings).unwrap();
        let again = sealed.version("db", 1).unwrap().clone();
        let earlier = schema_of(&state, &library, &settings, &again.base).unwrap();
        let reviewed = Contract::review(Some(&v2), again, &earlier, &central, &settings).unwrap();
        let (v3, _) = Contract::apply(Some(&v2), reviewed, "anna").unwrap();
        seal_signed(
            &log,
            &contracts,
            &v3,
            &earlier,
            Some(v2.digest()),
            "anna",
            3,
        )
        .unwrap();
        for rebuilt in [false, true] {
            if rebuilt {
                // The cache is only a cache: lost, it is rebuilt from the log.
                std::fs::remove_dir_all(&contracts).unwrap();
                rebuild(&config, &contracts).unwrap();
            }
            let running = check(&state, "db").unwrap().unwrap();
            assert_eq!(running.cite(), "db@3");
            assert_eq!(running.lines(), mapped_lines(&v1, &one));
            // A target as v1's schema draws it takes the batches; v2's alone would not.
            let fields: Vec<DescribedField> = v1
                .line
                .iter()
                .map(|l| DescribedField {
                    name: l.field.clone(),
                    native: one
                        .native
                        .iter()
                        .find(|(_, k)| k.as_str() == one.field(&l.field).unwrap().described())
                        .map(|(n, _)| n.clone())
                        .unwrap(),
                })
                .collect();
            assert_eq!(running.check(&fields), Ok(()));
        }
        // Three versions, oldest first, each pinned to its schema.
        let sealed = replay(&config, &settings).unwrap();
        let versions = &sealed.contracts["db"];
        assert_eq!(
            versions.iter().map(|c| c.version).collect::<Vec<_>>(),
            [1, 2, 3]
        );
        assert_eq!(versions[2].base, one.pin());
        assert_eq!(sealed.schemas.len(), 2);
    }

    /// A contract signed on a released version this build keeps but cannot read is held with
    /// the version to re-sign on; a contract on a schema whose content changed is refused.
    #[test]
    fn a_retired_or_changed_schema_holds_only_its_contract_with_why() {
        let (library, settings) = library().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let why = schema_of(dir.path(), &library, &settings, "postgres-context@1")
            .unwrap_err()
            .to_string();
        assert!(why.contains("re-sign on sql-context@"), "{why}");
        let current = library.get("sql-context").unwrap();
        let forged = format!("{}#{}", current.cite(), "0".repeat(64));
        let why = schema_of(dir.path(), &library, &settings, &forged)
            .unwrap_err()
            .to_string();
        assert!(why.contains("content changed"), "{why}");
        assert!(schema_of(dir.path(), &library, &settings, &current.pin()).is_ok());
    }

    #[test]
    fn a_contract_naming_an_unknown_edge_schema_is_refused_at_start() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(FOLDER)).unwrap();
        let contract = Contract {
            output: "x".into(),
            direction: kyubi_output_mapping::Direction::Out,
            version: 1,
            base: "no-such-schema@1".into(),
            losses: BTreeSet::new(),
            line: vec![],
            table: vec![],
        };
        kyubi_fs::save(
            &dir.path().join(FOLDER).join("x.json"),
            &serde_json::to_vec(&contract).unwrap(),
        )
        .unwrap();
        assert!(check(dir.path(), "x").is_err());
    }
}
