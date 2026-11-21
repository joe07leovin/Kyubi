//! Which schema each output names signals in (`schemas.toml` beside the configuration), and
//! the names each output's rows carry. An output with no schema keeps today's names (the site
//! schema pack's topic). A schema's names are built once per start from the confirmed model;
//! a signal it cannot name, two signals with one name, or an output naming an unknown schema
//! stops the start with the reason.
//!
//! ```toml
//! [limits]
//! schemas = 32          # schemas in the schemas/ folder, at most
//! file_bytes = 65536    # bytes per schema file, at most
//! [outputs]
//! uns = "data-lake"     # output id = schema id
//! ```

use anyhow::{Context as _, Result, anyhow, ensure};
use kyubi_context::custom_schema::{self, Names, Schema, Signal};
use kyubi_context::mapping::ChannelMapping;
use kyubi_core::adapter_sink::MappingRow;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    limits: Limits,
    #[serde(default)]
    outputs: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Limits {
    schemas: usize,
    file_bytes: usize,
}

/// The settings file beside `config`.
pub fn file(config: &Path) -> PathBuf {
    config.with_file_name("schemas.toml")
}

/// The schemas folder beside `config`.
pub fn dir(config: &Path) -> PathBuf {
    config.with_file_name("schemas")
}

/// The site's schemas and the names each output uses.
#[derive(Debug, Default)]
pub struct OutputSchemas {
    names: BTreeMap<String, Names>,
    outputs: BTreeMap<String, String>,
}

/// The site's schemas, by id; none without `schemas.toml`.
///
/// # Errors
/// The settings or a schema file is refused.
pub fn schemas(config: &Path) -> Result<BTreeMap<String, Schema>> {
    let Some(settings) = settings(config)? else {
        return Ok(BTreeMap::new());
    };
    Ok(custom_schema::read_dir(
        &dir(config),
        settings.limits.schemas,
        settings.limits.file_bytes,
    )?)
}

fn settings(config: &Path) -> Result<Option<File>> {
    let path = file(config);
    match std::fs::read_to_string(&path) {
        Ok(text) => {
            Ok(Some(toml::from_str(&text).with_context(|| {
                format!("{} is not valid", path.display())
            })?))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("cannot read {}", path.display())),
    }
}

impl OutputSchemas {
    /// Read the site's settings and schemas and name the confirmed `mappings` in each schema
    /// an output uses.
    ///
    /// # Errors
    /// A file is refused, an output names an unknown schema, or a schema cannot name a signal.
    pub fn prepare(config: &Path, mappings: &[ChannelMapping]) -> Result<Self> {
        let Some(settings) = settings(config)? else {
            return Ok(Self::default());
        };
        let schemas = custom_schema::read_dir(
            &dir(config),
            settings.limits.schemas,
            settings.limits.file_bytes,
        )?;
        let named: Vec<ChannelMapping> = mappings
            .iter()
            .filter(|m| m.path.is_some())
            .cloned()
            .collect();
        let mut names = BTreeMap::new();
        for (output, schema) in &settings.outputs {
            let found = schemas.get(schema).ok_or_else(|| {
                anyhow!(
                    "output {output} names the schema {schema}, which is not in {}",
                    dir(config).display()
                )
            })?;
            if !names.contains_key(schema) {
                names.insert(schema.clone(), Names::build(found, &named)?);
            }
        }
        Ok(Self {
            names,
            outputs: settings.outputs,
        })
    }

    /// `rows` as `output` names them: its schema's name as each confirmed row's topic.
    ///
    /// # Errors
    /// A row's context cannot be read back.
    pub fn rows(&self, output: &str, rows: &[MappingRow]) -> Result<Vec<MappingRow>> {
        let Some(names) = self.outputs.get(output).and_then(|s| self.names.get(s)) else {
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

    /// Whether `output` has a schema of its own.
    pub fn names_for(&self, output: &str) -> Option<&Names> {
        self.outputs.get(output).and_then(|s| self.names.get(s))
    }
}

/// Refuse an output id or schema id that is not plain.
///
/// # Errors
/// The id is empty, too long or not a-z, 0-9, `-`, `_`.
pub fn check_id(id: &str) -> Result<()> {
    ensure!(
        !id.is_empty()
            && id.len() <= 64
            && id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'),
        "{id:?} is not an id"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use kyubi_context_contract::context::{Level, Path as CtxPath, ResolvedContext};

    fn mapping(address: &str, equipment: &str) -> ChannelMapping {
        ChannelMapping {
            device: kyubi_core::DeviceId::new("plc-1").unwrap(),
            address: kyubi_core::ChannelAddress::new(address).unwrap(),
            path: Some(ResolvedContext {
                path: CtxPath::levels(vec![
                    Level {
                        id: "site".into(),
                        segment: "Site A".into(),
                    },
                    Level {
                        id: "equipment".into(),
                        segment: equipment.into(),
                    },
                ])
                .unwrap(),
                topic: format!("Site A/{equipment}/Speed"),
                owner: None,
                name: Some("Speed".into()),
                role: None,
                edition: None,
            }),
            display_name: None,
            uom: None,
            uom_ucum: None,
            range: None,
            measure: None,
        }
    }

    fn row(m: &ChannelMapping) -> MappingRow {
        MappingRow {
            channel: format!("{}/{}", m.device, m.address),
            fields: BTreeMap::from([
                ("device".into(), m.device.to_string()),
                ("address".into(), m.address.to_string()),
                (
                    "context".into(),
                    serde_json::to_string(m.path.as_ref().unwrap()).unwrap(),
                ),
            ]),
        }
    }

    fn site(outputs: &str) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("channels.toml");
        std::fs::write(
            file(&config),
            format!("[limits]\nschemas = 8\nfile_bytes = 4096\n[outputs]\n{outputs}"),
        )
        .unwrap();
        std::fs::create_dir_all(super::dir(&config)).unwrap();
        std::fs::write(
            super::dir(&config).join("data-lake.toml"),
            "id = \"data-lake\"\ntitle = \"Data lake\"\ntemplate = \"plants.{site}.{equipment}.{signal}\"\ncase = \"snake\"\nmax_bytes = 64\n",
        )
        .unwrap();
        (dir, config)
    }

    fn topic(row: &MappingRow) -> String {
        serde_json::from_str::<ResolvedContext>(&row.fields["context"])
            .unwrap()
            .topic
    }

    #[test]
    fn an_output_names_signals_in_its_schema_and_the_others_keep_todays_names() {
        let (_dir, config) = site("uns = \"data-lake\"\n");
        let mappings = [mapping("D:1", "VSD-1"), mapping("D:2", "VSD-2")];
        let prepared = OutputSchemas::prepare(&config, &mappings).unwrap();
        let rows: Vec<_> = mappings.iter().map(row).collect();
        let lake = prepared.rows("uns", &rows).unwrap();
        assert_eq!(topic(&lake[0]), "plants.site_a.vsd_1.speed");
        assert_eq!(
            topic(&prepared.rows("historian", &rows).unwrap()[0]),
            "Site A/VSD-1/Speed"
        );
        let names = prepared.names_for("uns").unwrap();
        assert_eq!(
            names
                .signal("plants.site_a.vsd_2.speed")
                .map(ToString::to_string)
                .as_deref(),
            Some("plc-1/D:2")
        );
    }

    #[test]
    fn an_unknown_schema_or_a_clash_stops_the_start_with_the_reason() {
        let (_dir, config) = site("uns = \"nowhere\"\n");
        let refused = OutputSchemas::prepare(&config, &[mapping("D:1", "VSD-1")])
            .unwrap_err()
            .to_string();
        assert!(refused.contains("nowhere"), "{refused}");
        let (_dir, config) = site("uns = \"data-lake\"\n");
        let clash = [mapping("D:1", "VSD 1"), mapping("D:2", "VSD-1")];
        let refused = OutputSchemas::prepare(&config, &clash)
            .unwrap_err()
            .to_string();
        assert!(
            refused.contains("plc-1/D:1") && refused.contains("plc-1/D:2"),
            "{refused}"
        );
        // No settings file: no custom schemas, today's names everywhere.
        let dir = tempfile::tempdir().unwrap();
        let none = OutputSchemas::prepare(&dir.path().join("channels.toml"), &clash).unwrap();
        assert!(none.names_for("uns").is_none());
    }
}

/// The site's schemas as the screens read them: each schema with its names (or why it cannot
/// name every confirmed signal) and the outputs that send in it.
#[derive(Debug, Default)]
pub struct SiteSchemas {
    /// A digest of the settings and every schema file: a change made on another is stale.
    pub view: [u8; 32],
    /// Each schema, with its names or its problem.
    pub schemas: BTreeMap<String, (Schema, Result<Names, String>, String)>,
    /// Output id = schema id.
    pub outputs: BTreeMap<String, String>,
}

fn view_digest(config: &Path) -> Result<[u8; 32]> {
    use sha2::{Digest as _, Sha256};
    let mut digest = Sha256::new();
    if let Ok(bytes) = std::fs::read(file(config)) {
        digest.update(&bytes);
    }
    if let Ok(entries) = std::fs::read_dir(dir(config)) {
        let mut paths: Vec<_> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
        paths.sort();
        for path in paths {
            digest.update(
                path.file_name()
                    .map(|n| n.as_encoded_bytes())
                    .unwrap_or_default(),
            );
            digest.update(std::fs::read(&path)?);
        }
    }
    Ok(digest.finalize().into())
}

/// The confirmed mappings the site's outputs are named from.
fn confirmed(config: &Path) -> Result<Vec<ChannelMapping>> {
    let channels = crate::workspace::load(config)?;
    let configured = crate::workspace::sources(&channels);
    crate::mapping_bundle::current(&crate::state::store(config))
        .and_then(|b| crate::log_view::mappings_at(&b.mapping, &channels, &configured))
}

/// Read the site's schemas and name the confirmed model in each.
///
/// # Errors
/// The settings, a schema file or the stored mapping cannot be read.
pub fn site(config: &Path) -> Result<SiteSchemas> {
    let Some(settings) = settings(config)? else {
        return Ok(SiteSchemas {
            view: view_digest(config)?,
            ..SiteSchemas::default()
        });
    };
    let mappings: Vec<ChannelMapping> = confirmed(config)?
        .into_iter()
        .filter(|m| m.path.is_some())
        .collect();
    let mut schemas = BTreeMap::new();
    for (id, schema) in custom_schema::read_dir(
        &dir(config),
        settings.limits.schemas,
        settings.limits.file_bytes,
    )? {
        let names = Names::build(&schema, &mappings).map_err(|e| e.to_string());
        let text =
            std::fs::read_to_string(dir(config).join(format!("{id}.toml"))).unwrap_or_default();
        schemas.insert(id, (schema, names, text));
    }
    Ok(SiteSchemas {
        view: view_digest(config)?,
        schemas,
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
    /// The site has no schemas settings, or a file cannot be written.
    #[error("{0}")]
    Unavailable(String),
}

/// What a change will do, checked on the view `view`; nothing is written.
///
/// # Errors
/// As [`ChangeRefused`].
pub fn check(
    config: &Path,
    view: &[u8; 32],
    id: &str,
    put: Option<&str>,
) -> Result<(), ChangeRefused> {
    let site = site(config).map_err(|e| ChangeRefused::Unavailable(format!("{e:#}")))?;
    if &site.view != view {
        return Err(ChangeRefused::Stale);
    }
    if settings(config).ok().flatten().is_none() {
        return Err(ChangeRefused::Unavailable(format!(
            "{} is missing",
            file(config).display()
        )));
    }
    match put {
        Some(text) => {
            let schema = Schema::parse(text).map_err(|e| ChangeRefused::Invalid(e.to_string()))?;
            if schema.id != id {
                return Err(ChangeRefused::Invalid(format!(
                    "the text names the schema {}, not {id}",
                    schema.id
                )));
            }
            let limits = settings(config).ok().flatten().map(|s| s.limits);
            if let Some(limits) = limits {
                if text.len() > limits.file_bytes {
                    return Err(ChangeRefused::Invalid(format!(
                        "over {} bytes",
                        limits.file_bytes
                    )));
                }
                if !site.schemas.contains_key(id) && site.schemas.len() >= limits.schemas {
                    return Err(ChangeRefused::Invalid(format!(
                        "more than {} schemas",
                        limits.schemas
                    )));
                }
            }
            let mappings: Vec<ChannelMapping> = confirmed(config)
                .map_err(|e| ChangeRefused::Unavailable(format!("{e:#}")))?
                .into_iter()
                .filter(|m| m.path.is_some())
                .collect();
            Names::build(&schema, &mappings).map_err(|e| ChangeRefused::Invalid(e.to_string()))?;
            Ok(())
        }
        None => {
            if !site.schemas.contains_key(id) {
                return Err(ChangeRefused::Unknown(id.into()));
            }
            match site.outputs.iter().find(|(_, s)| s.as_str() == id) {
                Some((output, _)) => Err(ChangeRefused::InUse(output.clone())),
                None => Ok(()),
            }
        }
    }
}

/// Check the change again on `view`, then write it (`put` the text, or remove the schema).
///
/// # Errors
/// As [`check`], or the file cannot be written.
pub fn apply(
    config: &Path,
    view: &[u8; 32],
    id: &str,
    put: Option<&str>,
) -> Result<(), ChangeRefused> {
    check(config, view, id, put)?;
    let path = dir(config).join(format!("{id}.toml"));
    let written = match put {
        Some(text) => std::fs::create_dir_all(dir(config))
            .map_err(anyhow::Error::from)
            .and_then(|()| crate::mapping_export::write_atomically(&path, text.as_bytes())),
        None => std::fs::remove_file(&path).map_err(anyhow::Error::from),
    };
    written.map_err(|e| ChangeRefused::Unavailable(format!("{e:#}")))
}
