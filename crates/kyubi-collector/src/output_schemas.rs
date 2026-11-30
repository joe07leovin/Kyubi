//! Custom schemas of the site, as a read side of the definitions log: each schema is its latest
//! sealed `SchemaDefinition` (kyubi-context), never a file. Which output sends in which schema
//! is configuration (`schemas.toml` beside the configuration); an output with no schema keeps
//! today's names (the site schema pack's topic). A schema's names are built from the confirmed
//! model; a signal it cannot name, two signals with one name, or an output naming an unknown
//! schema holds that output with the reason. A settings file or a log that cannot be read holds
//! the outputs it concerns: every output when the file does not read, the outputs it names when
//! the log does not.
//!
//! ```toml
//! [limits]
//! schemas = 32          # schemas the site keeps, at most
//! text_bytes = 8192     # bytes of one schema's text, at most
//! page_records = 4096   # records read from the definitions log at once
//! [outputs]
//! uns = "data-lake"     # output id = schema id
//! ```

use anyhow::{Context as _, Result, anyhow};
use kyubi_adapter_contract::adapter_sink::MappingRow;
use kyubi_context::custom_schema::{Names, Schema, Signal};
use kyubi_context::mapping::ChannelMapping;
use kyubi_context::schema_record::{MAX_TEXT_BYTES, SchemaDefinition};
use serde::Deserialize;
use sha2::{Digest as _, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    limits: Limits,
    #[serde(default)]
    outputs: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct Limits {
    schemas: usize,
    text_bytes: usize,
    page_records: std::num::NonZeroU32,
}

/// The settings file beside `config`.
pub fn file(config: &Path) -> PathBuf {
    config.with_file_name("schemas.toml")
}

fn settings(config: &Path) -> Result<Option<File>> {
    let path = file(config);
    match std::fs::read_to_string(&path) {
        Ok(text) => {
            let file: File = toml::from_str(&text)
                .with_context(|| format!("{} is not valid", path.display()))?;
            anyhow::ensure!(
                file.limits.text_bytes <= MAX_TEXT_BYTES,
                "{}: text_bytes is over the record's {MAX_TEXT_BYTES}",
                path.display()
            );
            Ok(Some(file))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("cannot read {}", path.display())),
    }
}

/// One schema as the log holds it now.
#[derive(Debug, Clone)]
pub struct Kept {
    /// The latest version.
    pub version: u32,
    /// The schema.
    pub schema: Schema,
    /// Its text, as it was put.
    pub text: String,
}

/// Every schema the log holds now, by id; the latest version of every id ever put (a removed
/// schema's count goes on); and the log's head (zero when empty).
///
/// # Errors
/// The log cannot be read, or a schema record is damaged (refused, never guessed).
#[expect(clippy::type_complexity, reason = "three results of one replay")]
pub fn replay(
    config: &Path,
    page: std::num::NonZeroU32,
) -> Result<(BTreeMap<String, Kept>, BTreeMap<String, u32>, [u8; 32])> {
    let rows = crate::definitions_log::read(config, kyubi_core::Limit::new(page.get())?)?;
    let head = rows.last().map_or([0; 32], |e| *e.hash().as_bytes());
    let mut kept = BTreeMap::new();
    let mut versions: BTreeMap<String, u32> = BTreeMap::new();
    for row in &rows {
        let Some(opened) = row.record().open::<SchemaDefinition>() else {
            continue;
        };
        let definition = opened
            .map_err(|e| anyhow!("a schema record in the definitions log is damaged: {e}"))?;
        versions.insert(definition.id.clone(), definition.version);
        match definition.text {
            Some(text) => {
                let schema = Schema::parse(&text)?;
                kept.insert(
                    definition.id,
                    Kept {
                        version: definition.version,
                        schema,
                        text,
                    },
                );
            }
            None => {
                kept.remove(&definition.id);
            }
        }
    }
    Ok((kept, versions, head))
}

/// The confirmed mappings the site's outputs are named from.
pub fn confirmed(config: &Path) -> Result<Vec<ChannelMapping>> {
    let channels = crate::workspace::load(config)?;
    let configured = crate::workspace::sources(&channels);
    Ok(crate::mapping_bundle::current(&crate::state::store(config))
        .and_then(|b| crate::log_view::mappings_at(&b.mapping, &channels, &configured))?
        .into_iter()
        .filter(|m| m.path.is_some())
        .collect())
}

/// Confirmed signals and the kind of each owning machine from the same mapping revision.
pub fn confirmed_for_views(
    config: &Path,
    channels: &crate::channels::Channels,
) -> Result<(Vec<ChannelMapping>, BTreeMap<String, String>)> {
    let bundle = crate::mapping_bundle::current(&crate::state::store(config))?;
    let rows = crate::log_view::confirmed_rows(&bundle.mapping, channels)?;
    let configured = crate::workspace::sources(channels);
    let mappings = crate::log_view::checked_mappings(&rows, channels, &configured)?;
    let mut kinds = BTreeMap::new();
    if channels
        .context
        .columns()
        .any(|c| c.name == "equipment_class")
    {
        let classes: BTreeMap<_, _> = rows
            .iter()
            .filter(|r| !r.equipment_class.trim().is_empty())
            .map(|r| {
                (
                    (r.device.as_str(), r.address.as_str()),
                    r.equipment_class.trim().to_lowercase(),
                )
            })
            .collect();
        for m in &mappings {
            if let Some(owner) = m.path.as_ref().and_then(|p| p.owner.as_ref())
                && let Some(kind) = classes.get(&(m.device.as_str(), m.address.as_str()))
            {
                kinds.insert(owner.clone(), kind.clone());
            }
        }
    }
    Ok((mappings, kinds))
}

/// The site's schemas and the names each output uses.
#[derive(Debug, Default)]
pub struct OutputSchemas {
    names: BTreeMap<String, Names>,
    outputs: BTreeMap<String, String>,
    /// Outputs whose schema this site cannot name with, and why: only they are held.
    refused: BTreeMap<String, String>,
    /// Why every output is held: the settings file does not read, so which output sends in
    /// which schema is not known.
    all: Option<String>,
}

impl OutputSchemas {
    /// Replay the site's schemas and name the confirmed `mappings` in each schema an output
    /// uses. Nothing here stops the host: settings that do not read hold every output, a log
    /// that does not read holds the outputs the settings name, an unknown schema or one that
    /// cannot name a signal holds the outputs that use it; each says why when it asks for its
    /// rows.
    pub fn prepare(config: &Path, mappings: &[ChannelMapping]) -> Self {
        let settings = match settings(config) {
            Ok(Some(settings)) => settings,
            Ok(None) => return Self::default(),
            Err(e) => {
                return Self {
                    all: Some(format!("output schemas: {e:#}")),
                    ..Self::default()
                };
            }
        };
        let kept = match replay(config, settings.limits.page_records) {
            Ok((kept, _, _)) => kept,
            Err(e) => {
                let why = format!("{e:#}");
                return Self {
                    refused: settings
                        .outputs
                        .iter()
                        .map(|(output, schema)| {
                            (
                                output.clone(),
                                format!("output {output}: schema {schema}: {why}"),
                            )
                        })
                        .collect(),
                    outputs: settings.outputs,
                    ..Self::default()
                };
            }
        };
        let named: Vec<ChannelMapping> = mappings
            .iter()
            .filter(|m| m.path.is_some())
            .cloned()
            .collect();
        let mut names = BTreeMap::new();
        let mut refused = BTreeMap::new();
        for (output, schema) in &settings.outputs {
            let Some(found) = kept.get(schema) else {
                refused.insert(
                    output.clone(),
                    format!(
                        "output {output} names the schema {schema}, which this site does not keep"
                    ),
                );
                continue;
            };
            if !names.contains_key(schema) {
                match Names::build(&found.schema, &named) {
                    Ok(built) => {
                        names.insert(schema.clone(), built);
                    }
                    Err(e) => {
                        refused.insert(
                            output.clone(),
                            format!("output {output}: schema {schema}: {e:#}"),
                        );
                    }
                }
            }
        }
        Self {
            names,
            outputs: settings.outputs,
            refused,
            all: None,
        }
    }

    /// `rows` as `output` names them: its schema's name as each confirmed row's topic.
    ///
    /// # Errors
    /// A row's context cannot be read back.
    pub fn rows(&self, output: &str, rows: &[MappingRow]) -> Result<Vec<MappingRow>> {
        if let Some(why) = self.refused.get(output).or(self.all.as_ref()) {
            anyhow::bail!("{why}");
        }
        let Some(names) = self.names_for(output) else {
            return Ok(rows.to_vec());
        };
        rows.iter()
            .map(|row| {
                let mut row = row.clone();
                let signal = Signal {
                    device: row.fields.get("device").cloned().unwrap_or_default(),
                    address: row.fields.get("address").cloned().unwrap_or_default(),
                };
                if let (Some(name), Some(context)) =
                    (names.name(&signal), row.fields.get("context"))
                {
                    let mut context: kyubi_context_contract::context::ResolvedContext =
                        serde_json::from_str(context)?;
                    context.topic = name.to_owned();
                    row.fields
                        .insert("context".into(), serde_json::to_string(&context)?);
                }
                Ok(row)
            })
            .collect()
    }

    /// The settings file read: which output sends in which schema is known.
    #[must_use]
    pub fn readable(&self) -> bool {
        self.all.is_none()
    }

    /// The names `output` sends in, when it has a schema of its own.
    pub fn names_for(&self, output: &str) -> Option<&Names> {
        self.outputs.get(output).and_then(|s| self.names.get(s))
    }
}

/// The site's schemas as the screens read them.
#[derive(Debug, Default)]
pub struct SiteSchemas {
    /// The log's head and the settings: a change made on another view is stale.
    pub view: [u8; 32],
    /// Each schema, with its names (or why it cannot name every signal) and its text.
    pub schemas: BTreeMap<String, (Schema, Result<Names, String>, String)>,
    /// Output id = schema id.
    pub outputs: BTreeMap<String, String>,
}

fn view_of(config: &Path, head: [u8; 32]) -> [u8; 32] {
    let mut digest = Sha256::new();
    digest.update(head);
    if let Ok(bytes) = std::fs::read(file(config)) {
        digest.update(&bytes);
    }
    digest.finalize().into()
}

/// Replay the site's schemas and name the confirmed model in each.
///
/// # Errors
/// The settings, the log or the stored mapping cannot be read.
pub fn site(config: &Path) -> Result<SiteSchemas> {
    let Some(settings) = settings(config)? else {
        return Ok(SiteSchemas {
            view: view_of(config, [0; 32]),
            ..SiteSchemas::default()
        });
    };
    let (kept, _, head) = replay(config, settings.limits.page_records)?;
    let mappings = confirmed(config)?;
    Ok(SiteSchemas {
        view: view_of(config, head),
        schemas: kept
            .into_iter()
            .map(|(id, k)| {
                let names = Names::build(&k.schema, &mappings).map_err(|e| e.to_string());
                (id, (k.schema, names, k.text))
            })
            .collect(),
        outputs: settings.outputs,
    })
}

/// Why a schema change is refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ChangeRefused {
    /// The schemas changed since the view the change was made on.
    #[error("the schemas changed since they were read")]
    Stale,
    /// No such schema.
    #[error("no schema {0}")]
    Unknown(String),
    /// The text is not a schema, names another id, or cannot name every confirmed signal.
    #[error("{0}")]
    Invalid(String),
    /// An output sends in it.
    #[error("output {0} sends in it")]
    InUse(String),
    /// The site has no schemas settings, or the log cannot be read or written.
    #[error("{0}")]
    Unavailable(String),
}

#[expect(clippy::needless_pass_by_value, reason = "used as a map_err function")]
fn unavailable(e: anyhow::Error) -> ChangeRefused {
    ChangeRefused::Unavailable(format!("{e:#}"))
}

/// The record a change makes, checked on the view `view`; nothing is written.
///
/// # Errors
/// As [`ChangeRefused`].
pub fn check(
    config: &Path,
    view: &[u8; 32],
    id: &str,
    put: Option<&str>,
    by: &str,
    at_ms: i64,
) -> Result<SchemaDefinition, ChangeRefused> {
    let settings = settings(config).map_err(unavailable)?.ok_or_else(|| {
        ChangeRefused::Unavailable(format!("{} is missing", file(config).display()))
    })?;
    let (kept, versions, head) =
        replay(config, settings.limits.page_records).map_err(unavailable)?;
    if &view_of(config, head) != view {
        return Err(ChangeRefused::Stale);
    }
    match put {
        Some(text) => {
            if text.len() > settings.limits.text_bytes {
                return Err(ChangeRefused::Invalid(format!(
                    "over {} bytes",
                    settings.limits.text_bytes
                )));
            }
            let schema = Schema::parse(text).map_err(|e| ChangeRefused::Invalid(e.to_string()))?;
            if schema.id != id {
                return Err(ChangeRefused::Invalid(format!(
                    "the text is the schema {}, not {id}",
                    schema.id
                )));
            }
            if !kept.contains_key(id) && kept.len() >= settings.limits.schemas {
                return Err(ChangeRefused::Invalid(format!(
                    "more than {} schemas",
                    settings.limits.schemas
                )));
            }
            let mappings = confirmed(config).map_err(unavailable)?;
            Names::build(&schema, &mappings).map_err(|e| ChangeRefused::Invalid(e.to_string()))?;
        }
        None => {
            if !kept.contains_key(id) {
                return Err(ChangeRefused::Unknown(id.into()));
            }
            if let Some((output, _)) = settings.outputs.iter().find(|(_, s)| s.as_str() == id) {
                return Err(ChangeRefused::InUse(output.clone()));
            }
        }
    }
    let definition = SchemaDefinition {
        id: id.into(),
        version: versions
            .get(id)
            .copied()
            .unwrap_or(0)
            .checked_add(1)
            .ok_or_else(|| ChangeRefused::Invalid("too many versions".into()))?,
        text: put.map(str::to_owned),
        by: by.into(),
        at_ms,
    };
    kyubi_core::RecordKind::check(&definition).map_err(ChangeRefused::Invalid)?;
    Ok(definition)
}

/// Check the change again on `view` and seal it in the definitions log `log`.
///
/// # Errors
/// As [`check`], or the log cannot be written.
pub fn apply(
    log: &crate::definitions_log::Writing,
    view: &[u8; 32],
    id: &str,
    put: Option<&str>,
    by: &str,
    at_ms: i64,
) -> Result<(), ChangeRefused> {
    log.seal_if(
        || {
            let definition = check(log.config(), view, id, put, by, at_ms)?;
            let record = kyubi_core::Record::of(&definition)
                .map_err(|e| ChangeRefused::Invalid(e.to_string()))?;
            Ok((vec![record], ()))
        },
        unavailable,
    )
}

#[cfg(test)]
#[path = "output_schemas_tests.rs"]
mod tests;
