//! Reading collector identity, installed sources and backfill settings.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context as _, anyhow};
use kyubi_context::schema_pack::{Catalog, Engine, Selection};
use kyubi_core::EdgeId;
use kyubi_history_contract::DEFAULT_DEDUPE_SKEW;
use serde::Deserialize;

/// The file, validated.
#[derive(Debug, Clone)]
pub struct Channels {
    /// Installed source configuration captured from the reviewed collection bundle.
    pub installed: kyubi_adapter_contract::installed_sources::InstalledSources,
    /// Validated source channels selected by the current overlay.
    pub installed_channels: Vec<kyubi_core::SourceChannel>,
    /// Workspace catalog includes disabled mappings; None for legacy configuration.
    pub mapping_catalog: Option<Vec<kyubi_core::SourceChannel>>,
    /// `[edge] id`, if the file sets it.
    pub edge: Option<EdgeId>,
    /// Approved site for newly sealed records; older evidence retains the box identity.
    pub site: Option<EdgeId>,
    /// Captured schema selection and resolver. No selection retains exact addresses.
    pub context: Engine,
    context_selection: Selection,
    naming_selection: kyubi_context::naming_pack::Selection,
    dictionary_selection: kyubi_context::dictionary_pack::Selection,
    /// Ranked catalogue backing the captured site dictionary, when provisioned.
    pub site_vocabulary: Option<crate::site_vocabulary::Vocabulary>,
    /// The selected dictionary packs as loaded; the site's signed words are applied only for a
    /// reader that needs them ([`Channels::site_words`]).
    pub ontology: Option<kyubi_context::dictionary_pack::Dictionary>,
    /// `[edge] log_dir`, the raw log's folder, as written (relative to where Kyubi is started).
    pub log_dir: Option<PathBuf>,
    /// Optional separate raw WAL for the Business tab.
    pub business_log_dir: Option<PathBuf>,
    /// `[edge] state_dir`, as written.
    pub state_dir: Option<PathBuf>,
    /// `[backfill] dedupe_skew_ms`: same-value history samples this close to a stored one are
    /// duplicates (ADR 0015); 5 ms if not set.
    pub dedupe_skew: Duration,
    /// Whether the existing connection file explicitly owns this override.
    pub dedupe_override: bool,
    /// Enabled installed delivery connections; `None` means publishing is off.
    pub kokonoe: Option<crate::kokonoe_config::KokonoeConfig>,
}

/// The raw log's folder when neither `--log` nor `[edge] log_dir` says.
pub const DEFAULT_LOG_DIR: &str = "data/raw";

/// The file as written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChannelsFile {
    edge: Option<EdgeSection>,
    #[serde(default)]
    context: Selection,
    #[serde(default)]
    naming: kyubi_context::naming_pack::Selection,
    #[serde(default)]
    dictionary: kyubi_context::dictionary_pack::Selection,
    #[serde(default)]
    source: Vec<kyubi_adapter_contract::installed_sources::InstalledConnection>,
    #[serde(default)]
    runtime: Vec<kyubi_adapter_contract::installed_sources::RuntimeProfile>,
    #[serde(default)]
    json_ingress: Option<kyubi_ingest_json::server_settings::JsonIngressSettings>,
    #[serde(default)]
    backfill: BackfillSection,
}

/// `[backfill]`.
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct BackfillSection {
    /// Dedupe tolerance in milliseconds of source time (ADR 0015).
    dedupe_skew_ms: Option<u32>,
}

/// `[edge]`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EdgeSection {
    /// This edge's id (ADR 0004): `[a-z0-9-]`, 1 to 64 characters.
    id: String,
    site: Option<String>,
    /// The raw log's folder; `data/raw` if not set.
    log_dir: Option<PathBuf>,
    business_log_dir: Option<PathBuf>,
    /// Runtime state (mapping bundles, history, proposals); the folder of the log if not set.
    state_dir: Option<PathBuf>,
}

impl Channels {
    /// Reads and validates the file.
    pub fn load(path: &Path) -> anyhow::Result<Self> {
        let mut channels = Self::load_file(path)?;
        channels.load_context(path)?;
        Ok(channels)
    }

    /// Reads and validates the file alone: no packs, no site words (for what only needs the
    /// file's own settings, such as where the state folder is).
    pub fn load_file(path: &Path) -> anyhow::Result<Self> {
        use std::io::Read as _;
        // Bootstrap admission ceiling: policy location cannot be known until
        // channels are parsed. This is not a deployment-tuning default.
        const MAX_BOOTSTRAP_CONFIG_BYTES: u64 = 64 * 1024 * 1024;
        let file =
            std::fs::File::open(path).with_context(|| format!("cannot read {}", path.display()))?;
        let metadata = file.metadata()?;
        anyhow::ensure!(
            metadata.is_file() && metadata.len() <= MAX_BOOTSTRAP_CONFIG_BYTES,
            "configuration must be a bounded regular file"
        );
        let mut text = String::new();
        file.take(MAX_BOOTSTRAP_CONFIG_BYTES + 1)
            .read_to_string(&mut text)?;
        anyhow::ensure!(
            text.len() as u64 <= MAX_BOOTSTRAP_CONFIG_BYTES,
            "configuration exceeded its bootstrap byte ceiling"
        );
        Self::parse(&text).with_context(|| format!("{} is not valid", path.display()))
    }

    /// Open the provisioned index beside the selected site dictionary.
    fn load_site_vocabulary(
        &self,
        config: &Path,
    ) -> anyhow::Result<Option<crate::site_vocabulary::Vocabulary>> {
        if self.dictionary_selection.packs.is_empty() {
            return Ok(None);
        }
        let Some(dir) = &self.dictionary_selection.directory else {
            return Ok(None);
        };
        let dir = config.parent().unwrap_or(Path::new(".")).join(dir);
        if dir.file_name().is_none_or(|name| name != "dictionary") {
            return Ok(None);
        }
        crate::site_vocabulary::Vocabulary::open(dir.with_file_name("ontology.sqlite"))
    }

    /// The configured schema selection with its folder resolved against the configuration.
    /// With no folder configured, the schema packs shipped beside the program (a new box, the
    /// first run's Form).
    pub fn context_choice(&self, config: &Path) -> Selection {
        let mut selection = self.context_selection.clone();
        selection.directory = match selection.directory {
            Some(d) if d.is_absolute() => Some(d),
            Some(d) => Some(config.parent().unwrap_or(Path::new(".")).join(d)),
            None => crate::deploy_folder::schema_folder(),
        };
        selection
    }

    /// The folders the selected schema, naming and dictionary packs are read from, and the
    /// site's uploaded schema packs: what a view built from this configuration depends on
    /// besides the configuration and the mapping.
    pub fn pack_folders(&self, config: &Path) -> Vec<PathBuf> {
        let beside = |d: &PathBuf| {
            if d.is_absolute() {
                d.clone()
            } else {
                config.parent().unwrap_or(Path::new(".")).join(d)
            }
        };
        let mut folders: Vec<PathBuf> = [
            self.context_choice(config).directory,
            self.naming_selection
                .directory
                .as_ref()
                .map(beside)
                .or_else(|| crate::deploy_folder::context_folder("naming")),
            self.dictionary_selection
                .directory
                .as_ref()
                .map(beside)
                .or_else(|| crate::deploy_folder::context_folder("dictionary")),
            Some(crate::state::schema_packs_of(self)),
        ]
        .into_iter()
        .flatten()
        .collect();
        if let Some(dictionary) = &self.ontology {
            folders.extend(dictionary.language_folders.iter().cloned());
        }
        folders.sort();
        folders.dedup();
        folders
    }

    /// Resolve relative schema directories at the composition root, including draft previews.
    pub(crate) fn load_context(&mut self, config: &Path) -> anyhow::Result<()> {
        let limit = crate::settings::bootstrap().runtime.runtime_input_max_bytes;
        self.context = if self.context_selection.packs.is_empty() {
            Engine::empty(limit)
        } else {
            // No folder named: the schema packs shipped beside the program.
            let directory = self.context_choice(config).directory.ok_or_else(|| {
                anyhow!(
                    "[context] directory is required when packs are selected: no schema packs are shipped beside the program"
                )
            })?;
            let company = kyubi_context::schema_pack::company_texts(
                &crate::state::schema_packs_of(self),
                limit,
            )?;
            Catalog::load_with(&directory, &company, limit)?.select(&self.context_selection)?
        };
        let naming = if self.naming_selection.packs.is_empty() {
            kyubi_context::naming_pack::Naming::default()
        } else {
            // No folder named: the naming packs shipped beside the program.
            let directory = match &self.naming_selection.directory {
                Some(d) if d.is_absolute() => d.clone(),
                Some(d) => config.parent().unwrap_or(Path::new(".")).join(d),
                None => crate::deploy_folder::context_folder("naming").ok_or_else(|| {
                    anyhow!("[naming] directory is required when packs are selected: no naming packs are shipped beside the program")
                })?,
            };
            kyubi_context::naming_pack::Naming::load(
                &directory,
                &self.naming_selection.packs,
                limit,
            )
            .map_err(anyhow::Error::msg)?
        };
        let dictionary = if self.dictionary_selection.packs.is_empty() {
            Default::default()
        } else {
            // No folder named: the dictionary packs shipped beside the program.
            let directory = match &self.dictionary_selection.directory {
                Some(d) if d.is_absolute() => d.clone(),
                Some(d) => config.parent().unwrap_or(Path::new(".")).join(d),
                None => crate::deploy_folder::context_folder("dictionary").ok_or_else(|| {
                    anyhow!("[dictionary] directory is required when packs are selected: no dictionary packs are shipped beside the program")
                })?,
            };
            kyubi_context::dictionary_pack::Dictionary::load(
                &directory,
                &self.dictionary_selection.packs,
                limit,
            )
            .map_err(anyhow::Error::msg)?
        };
        self.site_vocabulary = self.load_site_vocabulary(config)?;
        self.ontology = Some(dictionary.clone());
        self.context = self
            .context
            .clone()
            .with_naming(naming)
            .with_dictionary(dictionary)
            .map_err(anyhow::Error::msg)?;
        Ok(())
    }

    /// The site dictionary: these packs with the site's signed words and its label policy, built
    /// once per workspace revision and shared (docs/designs/thesaurus.md). None without packs.
    ///
    /// # Errors
    /// The site's decisions or label settings cannot be read, with why: only a reader that
    /// needs words is refused, never the load.
    pub fn site_words(
        &self,
        config: &Path,
        cache: &crate::site_language::SiteWordsCache,
    ) -> Result<Option<std::sync::Arc<crate::site_language::SiteWords>>, String> {
        let Some(base) = &self.ontology else {
            return Ok(None);
        };
        crate::site_language::site_words(
            cache,
            base,
            &crate::state::dir_of(self),
            config,
            crate::settings::bootstrap().runtime.runtime_input_max_bytes,
        )
        .map(Some)
    }

    /// The site dictionary for a reader that runs once (a command): built for it alone.
    ///
    /// # Errors
    /// As [`Channels::site_words`].
    pub fn site_words_once(
        &self,
        config: &Path,
    ) -> Result<Option<std::sync::Arc<crate::site_language::SiteWords>>, String> {
        self.site_words(config, &crate::site_language::SiteWordsCache::default())
    }

    /// Parses a collection file's text.
    pub fn parse(text: &str) -> anyhow::Result<Self> {
        let file: ChannelsFile = kyubi_config::input::parse_toml(text)?;
        if let Some(settings) = file.json_ingress {
            settings.validate().map_err(anyhow::Error::msg)?;
        }
        let ontology = None;
        let log_dir = file.edge.as_ref().and_then(|edge| edge.log_dir.clone());
        let business_log_dir = file
            .edge
            .as_ref()
            .and_then(|edge| edge.business_log_dir.clone());
        let state_dir = file.edge.as_ref().and_then(|edge| edge.state_dir.clone());
        let site = file
            .edge
            .as_ref()
            .and_then(|e| e.site.as_ref())
            .map(|s| EdgeId::new(s.clone()))
            .transpose()?;
        let edge = file
            .edge
            .map(|edge| EdgeId::new(edge.id.as_str()).map_err(|e| anyhow!("[edge] id: {e}")))
            .transpose()?;
        let installed = kyubi_adapter_contract::installed_sources::InstalledSources {
            connections: file.source,
            runtimes: file.runtime,
            submitted: String::new(),
        };
        let installed_channels = installed
            .connections
            .iter()
            .filter(|source| source.enabled)
            .map(|source| source.declared_channels().map_err(anyhow::Error::msg))
            .collect::<anyhow::Result<Vec<_>>>()?
            .into_iter()
            .flatten()
            .collect();
        let kokonoe = crate::kokonoe_config::destinations(&installed);
        Ok(Self {
            installed,
            installed_channels,
            mapping_catalog: None,
            site,
            edge,
            context: Engine::empty(crate::settings::bootstrap().runtime.runtime_input_max_bytes),
            context_selection: file.context,
            naming_selection: file.naming,
            site_vocabulary: None,
            dictionary_selection: file.dictionary,
            ontology,
            log_dir,
            business_log_dir,
            state_dir,
            dedupe_override: file.backfill.dedupe_skew_ms.is_some(),
            dedupe_skew: file
                .backfill
                .dedupe_skew_ms
                .map_or(DEFAULT_DEDUPE_SKEW, |ms| {
                    Duration::from_millis(u64::from(ms))
                }),
            kokonoe,
        })
    }

    /// The state folder: `[edge] state_dir`, else the folder that holds the log (`data/`).
    pub fn state_dir(&self) -> PathBuf {
        self.state_dir.clone().unwrap_or_else(|| {
            self.log_dir()
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .map_or_else(Self::default_state_dir, Path::to_owned)
        })
    }

    /// The state folder when nothing says: `data/`.
    pub fn default_state_dir() -> PathBuf {
        PathBuf::from("data")
    }

    /// The raw log's folder: `[edge] log_dir`, else `data/raw`.
    pub fn log_dir(&self) -> PathBuf {
        self.log_dir
            .clone()
            .unwrap_or_else(|| PathBuf::from(DEFAULT_LOG_DIR))
    }

    /// Parses `text`, panicking if it is not valid.
    #[cfg(test)]
    pub fn parse_for_tests(text: &str) -> Self {
        Self::parse(text).unwrap()
    }

    /// This edge's id: `overriding` (from `--edge` or `KYUBI_EDGE_ID`) if
    /// given, otherwise `[edge] id`.
    pub fn edge_id(&self, overriding: Option<&str>) -> anyhow::Result<EdgeId> {
        match (overriding, &self.edge) {
            (Some(id), _) => EdgeId::new(id).map_err(|e| anyhow!("--edge {id:?}: {e}")),
            (None, Some(id)) => Ok(id.clone()),
            (None, None) => Err(anyhow!(
                "no edge id: set `[edge] id` in channels.toml, or pass --edge"
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parser_diagnostics_never_retain_submitted_source_or_values() {
        let marker = "diagnostic-secret-marker";
        for text in [
            format!("[edge]\nid = \"e\"\nsite = [\"{marker}\"]\n"),
            format!("[edge]\nid = \"e\"\n{marker} = true\n"),
            format!("[edge]\nid = \"e\"\nsite = \"{marker}\n"),
            format!("# Ã©\r\n[edge]\r\nid = \"e\"\r\nsite = [\"{marker}\"]\r\n"),
        ] {
            let error = Channels::parse(&text).unwrap_err();
            for rendered in [
                error.to_string(),
                format!("{error:#}"),
                format!("{error:?}"),
            ] {
                assert!(!rendered.contains(marker), "{rendered}");
                assert!(!rendered.contains("site ="), "{rendered}");
                assert!(rendered.contains("line "), "{rendered}");
                assert!(rendered.contains("column "), "{rendered}");
            }
            assert_eq!(error.chain().count(), 1);
        }
    }

    const DEVICE: &str = "";

    #[test]
    fn the_edge_id_comes_from_the_file() {
        let channels = Channels::parse(&format!("[edge]\nid = \"edge-7\"\n{DEVICE}")).unwrap();
        assert_eq!(channels.edge_id(None).unwrap().as_str(), "edge-7");
    }

    #[test]
    fn the_flag_overrides_the_file() {
        let channels = Channels::parse(&format!("[edge]\nid = \"edge-7\"\n{DEVICE}")).unwrap();
        assert_eq!(channels.edge_id(Some("edge-8")).unwrap().as_str(), "edge-8");
        let error = channels.edge_id(Some("Edge 8")).unwrap_err().to_string();
        assert!(error.contains("--edge \"Edge 8\""), "{error}");
    }

    #[test]
    fn without_either_the_edge_id_is_an_error_that_says_where_to_set_it() {
        let channels = Channels::parse(DEVICE).unwrap();
        let error = channels.edge_id(None).unwrap_err().to_string();
        assert!(error.contains("[edge] id"), "{error}");
        assert!(error.contains("--edge"), "{error}");
    }

    #[test]
    fn the_dedupe_skew_is_5_ms_unless_backfill_sets_it() {
        let default = Channels::parse(DEVICE).unwrap();
        assert_eq!(default.dedupe_skew, Duration::from_millis(5));
        let set = Channels::parse(&format!("[backfill]\ndedupe_skew_ms = 20\n{DEVICE}")).unwrap();
        assert_eq!(set.dedupe_skew, Duration::from_millis(20));
        let error = Channels::parse(&format!("[backfill]\nskew = 1\n{DEVICE}"))
            .unwrap_err()
            .to_string();
        assert!(error.contains("schema"), "{error}");
    }

    #[test]
    fn context_defaults_do_not_select_a_schema() {
        use kyubi_context_contract::context::{ContextResolver, Path as ContextPath};
        let mut channels =
            Channels::parse("[edge]\nid='e'\n[context.defaults]\ncustom_level='Anything'\n")
                .unwrap();
        channels.load_context(Path::new("channels.toml")).unwrap();
        assert_eq!(
            channels
                .context
                .resolve(&Default::default(), "raw/+/#")
                .unwrap()
                .path,
            ContextPath::Raw("raw/+/#".into())
        );
    }

    #[test]
    fn the_file_edge_id_follows_the_edge_id_rules() {
        for bad in ["", "Edge-7", "-edge", "edge-", "edge_7", &"e".repeat(65)] {
            let text = format!("[edge]\nid = \"{bad}\"\n{DEVICE}");
            let error = format!("{:#}", Channels::parse(&text).unwrap_err());
            assert!(error.contains("[edge] id"), "{bad:?}: {error}");
        }
        assert!(Channels::parse(&format!("[edge]\nid = \"e\"\nname = \"x\"\n{DEVICE}")).is_err());
    }

    #[test]
    fn the_shipped_example_configuration_loads() {
        // A copy in a folder of the test's own: the repo's file is never read in place.
        let shipped = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config/channels.toml");
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("channels.toml");
        std::fs::copy(&shipped, &path).unwrap();
        let channels = Channels::load(&path).unwrap();
        assert_eq!(channels.edge_id(None).unwrap().as_str(), "edge-dev");
        assert!(channels.installed.connections.is_empty());
    }

    #[test]
    fn the_log_folder_defaults_to_data_raw() {
        let without = Channels::parse(&format!("[edge]\nid = \"e\"\n{DEVICE}")).unwrap();
        assert_eq!(without.log_dir(), PathBuf::from("data/raw"));
        let text = format!("[edge]\nid = \"e\"\nlog_dir = \"/var/lib/kyubi/e/raw\"\n{DEVICE}");
        let with = Channels::parse(&text).unwrap();
        assert_eq!(with.log_dir(), PathBuf::from("/var/lib/kyubi/e/raw"));
    }

    #[test]
    fn a_missing_file_names_its_path() {
        let error = Channels::load(Path::new("/nonexistent/channels.toml")).unwrap_err();
        assert!(
            format!("{error:#}").contains("/nonexistent/channels.toml"),
            "{error:#}"
        );
    }
}

#[cfg(test)]
mod context_tests {
    use super::*;
    #[test]
    fn a_selected_schema_comes_from_its_folder_or_the_shipped_one_and_unknown_names_fail() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("channels.toml");
        std::fs::write(&path, "[edge]\nid='e'\n[context]\npacks=['unknown']\n").unwrap();
        // No folder named: the shipped schema packs, which do not hold it.
        assert!(
            format!("{:#}", Channels::load(&path).unwrap_err()).contains("unknown schema pack")
        );
        let packs = dir.path().join("packs");
        std::fs::create_dir(&packs).unwrap();
        std::fs::write(
            &path,
            "[edge]\nid='e'\n[context]\ndirectory='packs'\npacks=['unknown']\n",
        )
        .unwrap();
        assert!(
            format!("{:#}", Channels::load(&path).unwrap_err()).contains("unknown schema pack")
        );
    }
}
