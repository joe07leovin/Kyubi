//! Each output's signed mapping contract (docs/designs/output-mapping.md), handed to its host
//! so the target's own description is checked against it before every batch. The host knows
//! no schema; this module reads the contract, its edge schema and the limits, and nothing else.
use anyhow::{Context, Result};
use kyubi_adapter_contract::adapter_sink::DescribedField;
use kyubi_output_mapping::{Central, Contract, Description, EdgeSchema, Library, Settings};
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
    let schema = current_schema(&library, &contract.base, output, true)?;
    Ok(Some(Arc::new(Check {
        contract,
        schema,
        settings,
    })))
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
