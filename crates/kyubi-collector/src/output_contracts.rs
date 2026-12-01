//! Each output's signed mapping contract (docs/designs/output-mapping.md), handed to its host
//! so the target's own description is checked against it before every batch. The host knows
//! no schema; this module reads the contract, its edge schema and the limits, and nothing else.
use anyhow::{Context, Result};
use kyubi_adapter_contract::adapter_sink::DescribedField;
use kyubi_clr::profile_record::FormatProfile;
use kyubi_output_mapping::{
    Central, Contract, Description, EdgeSchema, FormatPin, Library, Settings,
};
use std::{collections::BTreeSet, path::Path, sync::Arc, time::Duration};

/// The folder, in the state folder, that holds each output's signed contract
/// (`<output>.json`).
pub const FOLDER: &str = "output-contracts";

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
    /// Whether the contract still pins what the output delivers under (its edge schema's
    /// fingerprint and its format's digest, [`Contract::pinned`]): checked before every batch.
    pinned: std::result::Result<(), String>,
}

impl kyubi_sink_process::ContractCheck for Check {
    fn cite(&self) -> String {
        self.contract.cite()
    }
    fn language(&self) -> Option<&str> {
        self.contract.language.as_deref()
    }
    fn lines(&self) -> Vec<kyubi_adapter_contract::adapter_sink::MappedLine> {
        mapped_lines(&self.contract, &self.schema)
    }
    fn describe_every(&self) -> Duration {
        Duration::from_millis(self.settings.describe_every_ms)
    }
    fn describe_patience(&self) -> Duration {
        Duration::from_millis(self.settings.describe_patience_ms)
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
        // Pins first: a target that still matches never lets an output write under a schema or
        // format the contract was not signed for.
        self.pinned.clone()?;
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
    format: &Writes,
) -> Result<Option<Arc<dyn kyubi_sink_process::ContractCheck>>> {
    newer(state, output, None, format)
}

/// What an output writes under now, as its contract must pin it: the format its settings name
/// ([`format_record`]), or why that cannot be told (the output is then held, never delivered
/// unchecked).
pub type Writes = std::result::Result<Option<FormatPin>, String>;

/// Read a revised map before delivery. An unreadable or missing signed revision pauses delivery;
/// a revision whose pins (its edge schema's fingerprint, the format `format` the output writes
/// under now) no longer hold pauses it before every batch, naming the pin that changed.
///
/// # Errors
/// The signed map disappeared, cannot be read, or refers to an unknown schema.
pub fn newer(
    state: &Path,
    output: &str,
    current: Option<&str>,
    format: &Writes,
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
    let schema = current_schema(&library, &contract.base, output, true)?;
    let pinned = match format {
        Ok(format) => contract
            .pinned(&schema, format.as_ref())
            .map_err(|e| e.to_string()),
        Err(why) => Err(format!(
            "contract cannot be checked: the format {output} writes: {why}"
        )),
    };
    Ok(Some(Arc::new(Check {
        contract,
        schema,
        settings,
        pinned,
    })))
}

/// The write profile an output writes under, as the record that seals it (kind 42): the format
/// its `format` setting names (`setting`), else the first its package serves
/// (`compatibility`). None when the package serves no format, or a representation that names
/// no version (`id@version` names a write profile, context/formats/README.md; any other shape
/// is the package's own and pins none). The same profile and digest the output's own writer
/// loads ([`kyubi_clr::writer::Writer::selected`]), with metric languages from the program's
/// context folder.
///
/// # Errors
/// The format is not one the package serves, or the profile does not read.
pub fn format_record(
    compatibility: &kyubi_adapter_contract::adapter_versions::Compatibility,
    setting: Option<&str>,
) -> std::result::Result<Option<FormatProfile>, String> {
    let serves = compatibility.formats();
    let named = match setting {
        Some(named) => named,
        None => match serves.first() {
            Some(first) => first.as_str(),
            None => return Ok(None),
        },
    };
    if !serves.iter().any(|s| s == named) {
        return Err(format!(
            "it names format `{named}`; its package writes {}",
            serves.join(", ")
        ));
    }
    if !named.contains('@') {
        return Ok(None);
    }
    let languages = crate::deploy_folder::context_folder("languages")
        .ok_or("no context/languages folder beside the program")?;
    kyubi_clr::writer::shipped_record(named, &languages).map(Some)
}

/// The record of the profile `pin` names, to seal when a contract first pins it: the shipped
/// profile at that cite, refused when its digest is not the pinned one (a record never says a
/// contract pinned a profile it did not).
///
/// # Errors
/// The profile does not read, or its digest is not the pin's.
pub fn pinned_record(pin: &FormatPin) -> std::result::Result<FormatProfile, String> {
    let languages = crate::deploy_folder::context_folder("languages")
        .ok_or("no context/languages folder beside the program")?;
    let record = kyubi_clr::writer::shipped_record(&pin.cite, &languages)?;
    if record.digest_hex() != pin.digest {
        return Err(format!(
            "format {} is {} here, not the pinned {}",
            pin.cite,
            record.digest_hex(),
            pin.digest
        ));
    }
    Ok(record)
}

/// The pin a contract carries for a sealed profile: its cite and digest.
#[must_use]
pub fn pin_of(record: &FormatProfile) -> FormatPin {
    FormatPin {
        cite: record.cite.clone(),
        digest: record.digest_hex(),
    }
}

/// Seal `record` in the definitions log (`log`): the profile a contract now pins, sealed before
/// the contract is kept, so every batch written under it is answered by the log.
///
/// # Errors
/// The record is refused by its owner, or the log cannot be written.
pub fn seal_profile(log: &crate::definitions_log::Writing, record: &FormatProfile) -> Result<()> {
    let sealed = kyubi_core::Record::of(record).map_err(|e| anyhow::anyhow!("{e}"))?;
    log.seal(vec![sealed])
}

/// A contract (or a draft of one) made on an edge-schema version this version of Kyubi does
/// not have. It reads in plain words, with the output's name; `details` keeps the versions for
/// the program's log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OtherForm {
    /// The output's name, as the screens show it.
    pub output: String,
    /// The version the contract cites (`<id>@<v>`).
    pub base: String,
    /// The version of that edge schema this version has, if any.
    pub has: Option<String>,
    /// Older (`Less`) or newer (`Greater`) than the version here, when both are numbered.
    pub age: Option<std::cmp::Ordering>,
    /// Signed, or only a draft not signed yet.
    pub signed: bool,
}
impl OtherForm {
    /// The versions, for the program's log.
    #[must_use]
    pub fn details(&self) -> String {
        match &self.has {
            Some(has) => format!("{}: on {}; this version has {has}", self.output, self.base),
            None => format!(
                "{}: on {}; this version has no edge schema of that name",
                self.output, self.base
            ),
        }
    }
}
impl std::fmt::Display for OtherForm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let form = match (&self.has, self.age) {
            (None, _) => "a form this version of Kyubi does not have",
            (Some(_), Some(std::cmp::Ordering::Less)) => "an older form",
            (Some(_), Some(std::cmp::Ordering::Greater)) => "a newer form",
            (Some(_), _) => "another form",
        };
        if self.signed {
            write!(f, "{} was signed on {form}: sign it again", self.output)
        } else {
            write!(
                f,
                "{}: draft made on {form}: check it and sign it again",
                self.output
            )
        }
    }
}
impl std::error::Error for OtherForm {}

/// The edge schema a contract was signed on (or a draft made on), only if this version of
/// Kyubi has exactly that version: a contract is never checked against a version it was not
/// signed on. Otherwise the output is held with what to do, in plain words.
///
/// # Errors
/// The contract's base names an id this version does not have, or another version of it.
pub fn current_schema(
    library: &kyubi_output_mapping::Library,
    base: &str,
    output: &str,
    signed: bool,
) -> std::result::Result<kyubi_output_mapping::EdgeSchema, OtherForm> {
    let (id, version) = base.split_once('@').unwrap_or((base, ""));
    let other = |has: Option<&kyubi_output_mapping::EdgeSchema>| OtherForm {
        output: output.to_owned(),
        base: base.to_owned(),
        has: has.map(kyubi_output_mapping::EdgeSchema::cite),
        age: has.and_then(|schema| {
            version
                .parse::<u64>()
                .ok()
                .map(|v| v.cmp(&u64::from(schema.version)))
        }),
        signed,
    };
    let Some(schema) = library.get(id) else {
        return Err(other(None));
    };
    if schema.cite() != base {
        return Err(other(Some(schema)));
    }
    Ok(schema.clone())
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
            layout_column: schema.field(&l.field).is_some_and(|f| f.layout_column),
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

    /// Another form reads in plain words with the output's name: older, newer or unknown,
    /// signed or only a draft; the versions stay in the details for the log.
    #[test]
    fn another_form_is_said_in_plain_words() {
        let (library, _) = library().unwrap();
        let schema = library.get("sql-context").unwrap();
        let older = format!("sql-context@{}", schema.version.saturating_sub(1));
        let newer = format!("sql-context@{}", schema.version + 1);
        let said =
            |base: &str, signed: bool| current_schema(&library, base, "lake", signed).unwrap_err();
        if schema.version > 0 {
            assert_eq!(
                said(&older, true).to_string(),
                "lake was signed on an older form: sign it again"
            );
            assert_eq!(
                said(&older, false).to_string(),
                "lake: draft made on an older form: check it and sign it again"
            );
        }
        assert_eq!(
            said(&newer, true).to_string(),
            "lake was signed on a newer form: sign it again"
        );
        let unknown = said("nosuch@1", true);
        assert_eq!(
            unknown.to_string(),
            "lake was signed on a form this version of Kyubi does not have: sign it again"
        );
        assert!(unknown.details().contains("nosuch@1"));
        assert!(said(&newer, true).details().contains(&schema.cite()));
        assert!(current_schema(&library, &schema.cite(), "lake", true).is_ok());
    }

    #[test]
    fn a_signed_contract_is_checked_against_the_target_and_names_what_broke() {
        let dir = tempfile::tempdir().unwrap();
        let central = Central::shipped().unwrap();
        let (library, _) = library().unwrap();
        let schema = library.get("sql-context").unwrap();
        let mut contract = Contract::propose("test-db", schema, &central, None);
        contract.version = 1;
        // No contract signed: no check, the output runs as before.
        assert!(check(dir.path(), "test-db", &Ok(None)).unwrap().is_none());
        std::fs::create_dir_all(dir.path().join(FOLDER)).unwrap();
        kyubi_fs::save(
            &dir.path().join(FOLDER).join("test-db.json"),
            &serde_json::to_vec(&contract).unwrap(),
        )
        .unwrap();
        let check = check(dir.path(), "test-db", &Ok(None)).unwrap().unwrap();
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
            .map(|l| {
                DescribedField::target(
                    l.field.clone(),
                    native_of(schema.field(&l.field).unwrap().described()),
                )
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

    #[test]
    fn a_contract_naming_an_unknown_edge_schema_is_refused_at_start() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(FOLDER)).unwrap();
        let contract = Contract {
            output: "x".into(),
            direction: kyubi_output_mapping::Direction::Out,
            languages: Vec::new(),
            language: None,
            version: 1,
            base: "no-such-schema@1".into(),
            fingerprint: String::new(),
            format: None,
            losses: BTreeSet::new(),
            line: vec![],
            table: vec![],
        };
        kyubi_fs::save(
            &dir.path().join(FOLDER).join("x.json"),
            &serde_json::to_vec(&contract).unwrap(),
        )
        .unwrap();
        assert!(check(dir.path(), "x", &Ok(None)).is_err());
    }

    /// A contract signed for the edge schema and format the output writes, kept where its host
    /// reads it, and the host check built for what the output writes now (`writes`).
    fn signed_check(
        signed: &Contract,
        writes: &Writes,
    ) -> Arc<dyn kyubi_sink_process::ContractCheck> {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(FOLDER)).unwrap();
        kyubi_fs::save(
            &dir.path()
                .join(FOLDER)
                .join(format!("{}.json", signed.output)),
            &serde_json::to_vec(signed).unwrap(),
        )
        .unwrap();
        check(dir.path(), &signed.output, writes).unwrap().unwrap()
    }

    /// The fields the target describes when it holds every mapped field as signed.
    fn matching(contract: &Contract, schema: &EdgeSchema) -> Vec<DescribedField> {
        contract
            .line
            .iter()
            .map(|l| {
                let kind = schema.field(&l.field).unwrap().described().to_owned();
                let native = schema
                    .native
                    .iter()
                    .find(|(_, k)| **k == kind)
                    .map_or(kind, |(n, _)| n.clone());
                DescribedField::target(l.field.clone(), native)
            })
            .collect()
    }

    /// hole 60: the signed contract pins its edge schema's fingerprint and the format its output
    /// writes. Delivering under a contract whose pins no longer hold is refused before the batch
    /// (the host pauses with the reason), naming which pin changed, even when the target still
    /// describes every mapped field as signed.
    #[test]
    fn a_contract_whose_pins_do_not_hold_is_refused_naming_the_pin() {
        let central = Central::shipped().unwrap();
        let (library, _) = library().unwrap();
        let schema = library.get("sql-context").unwrap();
        let compat = |shape: &str| -> kyubi_adapter_contract::adapter_versions::Compatibility {
            serde_json::from_value(serde_json::json!({
                "serves": [{"level": "x", "shape": shape}]
            }))
            .unwrap()
        };
        let record = format_record(&compat("sql-row@5"), None).unwrap().unwrap();
        let writes: Writes = Ok(Some(pin_of(&record)));
        let mut contract =
            Contract::propose("pinned-db", schema, &central, None).pinning(writes.clone().unwrap());
        contract.version = 1;
        assert_eq!(contract.fingerprint, schema.fingerprint());
        let fields = matching(&contract, schema);
        // Signed for exactly what the output writes: delivered.
        assert_eq!(signed_check(&contract, &writes).check(&fields), Ok(()));
        // Signed under another format digest (the profile changed under the same version).
        let mut other_digest = contract.clone();
        other_digest.format.as_mut().unwrap().digest = "0".repeat(64);
        let why = signed_check(&other_digest, &writes)
            .check(&fields)
            .unwrap_err();
        assert!(
            why.starts_with("contract broken:")
                && why.contains("format digest")
                && why.contains(&record.digest_hex()),
            "{why}"
        );
        // The output now writes another format than the one signed.
        let other = format_record(&compat("readable-row@5"), None)
            .unwrap()
            .unwrap();
        let why = signed_check(&contract, &Ok(Some(pin_of(&other))))
            .check(&fields)
            .unwrap_err();
        assert!(
            why.contains("format digest") && why.contains("readable-row@5"),
            "{why}"
        );
        // Signed on another edge-schema fingerprint (its fields changed under one version).
        let mut other_schema = contract.clone();
        other_schema.fingerprint = "f".repeat(64);
        let why = signed_check(&other_schema, &writes)
            .check(&fields)
            .unwrap_err();
        assert!(
            why.starts_with("contract broken:")
                && why.contains("edge-schema fingerprint")
                && why.contains(&schema.fingerprint()),
            "{why}"
        );
        // A contract signed before pins (none) is refused the same way, never delivered.
        let mut unpinned = contract.clone();
        unpinned.fingerprint.clear();
        unpinned.format = None;
        let why = signed_check(&unpinned, &writes).check(&fields).unwrap_err();
        assert!(
            why.contains("edge-schema fingerprint") && why.contains(" none signed"),
            "{why}"
        );
        // What the output writes cannot be told: held, saying why.
        let why = signed_check(&contract, &Err("no such profile".into()))
            .check(&fields)
            .unwrap_err();
        assert!(why.contains("no such profile"), "{why}");
    }

    /// The format an output's contract pins is the one its setting names, else the first its
    /// package serves, with exactly the digest the output's own writer has; a representation
    /// with no version pins none; a format the package does not serve is refused, named.
    #[test]
    fn the_pinned_format_is_the_one_the_output_writes() {
        let compat: kyubi_adapter_contract::adapter_versions::Compatibility =
            serde_json::from_value(serde_json::json!({
                "serves": [
                    {"level": "a", "shape": "readable-json@2"},
                    {"level": "b", "shape": "sealed-readings"}
                ]
            }))
            .unwrap();
        let first = format_record(&compat, None).unwrap().unwrap();
        let writer = kyubi_clr::writer::Writer::shipped("readable-json@2").unwrap();
        assert_eq!(first.cite, "readable-json@2");
        assert_eq!(first.digest_hex(), writer.profile().digest());
        assert_eq!(first, writer.profile().record());
        assert!(
            format_record(&compat, Some("sealed-readings"))
                .unwrap()
                .is_none()
        );
        let refused = format_record(&compat, Some("readable-json@9")).unwrap_err();
        assert!(refused.contains("readable-json@9"), "{refused}");
        let none: kyubi_adapter_contract::adapter_versions::Compatibility =
            serde_json::from_value(serde_json::json!({})).unwrap();
        assert!(format_record(&none, None).unwrap().is_none());
    }

    /// The profile a contract pins is sealed in the definitions log as kind 42 and reads back
    /// as exactly the bytes its digest covers; a pin whose digest is not the profile's is never
    /// sealed.
    #[test]
    fn a_pinned_profile_is_sealed_and_reads_back_from_the_definitions_log() {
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
        let record = pinned_record(&FormatPin {
            cite: "readable-json@2".into(),
            digest: kyubi_clr::writer::Writer::shipped("readable-json@2")
                .unwrap()
                .profile()
                .digest()
                .to_owned(),
        })
        .unwrap();
        seal_profile(
            &crate::definitions_log::Writing::definitions(&config),
            &record,
        )
        .unwrap();
        let rows =
            crate::definitions_log::read(&config, kyubi_core::Limit::new(8).unwrap()).unwrap();
        let opened: Vec<FormatProfile> = rows
            .iter()
            .filter_map(|row| row.record().open::<FormatProfile>())
            .collect::<std::result::Result<_, _>>()
            .unwrap();
        assert_eq!(opened, std::slice::from_ref(&record));
        let forged = FormatPin {
            cite: record.cite.clone(),
            digest: "0".repeat(64),
        };
        assert!(
            pinned_record(&forged)
                .unwrap_err()
                .contains("not the pinned")
        );
    }
}
