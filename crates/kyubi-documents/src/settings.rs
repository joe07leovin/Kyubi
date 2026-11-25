//! The document engine's bounds and choices: config/documents.toml, or the site's copy beside its
//! configuration. Data, never code.
use serde::{Deserialize, Serialize};

/// Bounds and choices of the document engine.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// Largest manual-upload/attachment display filename, in UTF-8 bytes.
    pub name_bytes: std::num::NonZeroUsize,
    /// Largest document read.
    pub document_bytes: usize,
    /// Most pages read from one PDF.
    pub pages: usize,
    /// Largest text kept from one page.
    pub page_chars: usize,
    /// Most XML elements read from one DEXPI file.
    pub xml_nodes: usize,
    /// Deepest XML nesting read.
    pub xml_depth: usize,
    /// Largest inflated PDF stream, a multiple of its compressed size at most.
    pub inflate_ratio: usize,
    /// Largest inflated PDF stream in bytes.
    pub stream_bytes: usize,
    /// Most findings kept from one document.
    pub findings: usize,
    /// Most lines read from one logbook.
    pub lines: usize,
    /// How a plant tag is spelled (a regular expression), for P&IDs and logbooks.
    pub tag_pattern: String,
    /// Documents kept at most by the read side (older versions of a name stay sealed).
    pub documents: usize,
    /// Most encrypted versions/unfinished files admitted to the application-owned store.
    pub store_versions: std::num::NonZeroUsize,
    /// Logical encrypted-store byte budget, including framing and unfinished files.
    pub store_bytes: std::num::NonZeroU64,
    /// Largest search input, in UTF-8 bytes.
    pub query_bytes: std::num::NonZeroUsize,
    /// Largest requested result count for one document search.
    pub query_results: std::num::NonZeroUsize,
    /// Most passage-vector components compared by one complete ranking.
    pub query_vector_ops: std::num::NonZeroUsize,
    /// Most admitted document queries, held until their computation finishes.
    pub query_jobs: std::num::NonZeroUsize,
    /// Directory entries/failed opens examined in one owned scan turn, including invalid names.
    pub scan_entries: std::num::NonZeroUsize,
    /// Aggregate content and metadata bytes admitted in one scan turn.
    pub scan_bytes: std::num::NonZeroUsize,
    /// Queued document requests; preparing/publishing remains owned and sequential.
    pub work_items: std::num::NonZeroUsize,
    /// Largest filing hint retained for a document version, in UTF-8 bytes.
    pub hint_bytes: std::num::NonZeroUsize,
    /// The embedding model of the passage index (a pack name).
    pub embedding: String,
    /// Dimensions of a passage vector.
    pub dims: usize,
    /// Largest passage in characters.
    pub passage_chars: usize,
    /// Passages kept in the index at most.
    pub passages: usize,
    /// Longest logbook event kept, in characters; longer lines are cut.
    pub event_chars: usize,
    /// Most filing places proposed for one document.
    pub proposed: usize,
    /// Most sheets read from one workbook.
    pub sheets: usize,
}

impl Settings {
    /// The shipped settings.
    ///
    /// # Errors
    /// The shipped file is not valid (a build fault).
    pub fn shipped() -> Result<Self, String> {
        Self::parse(include_str!("../../../config/documents.toml"))
    }

    /// Settings from a file's text.
    ///
    /// # Errors
    /// The text is not valid settings.
    pub fn parse(text: &str) -> Result<Self, String> {
        // A site's older settings inherit only newly introduced storage/ingestion policy from the
        // shipped data. Existing required fields and unknown-field refusal remain intact.
        let mut values: toml::Table = toml::from_str(text).map_err(|e| e.to_string())?;
        let shipped: toml::Table = toml::from_str(include_str!("../../../config/documents.toml"))
            .map_err(|e| e.to_string())?;
        for name in [
            "name_bytes",
            "store_versions",
            "store_bytes",
            "query_bytes",
            "query_results",
            "query_vector_ops",
            "query_jobs",
            "scan_entries",
            "scan_bytes",
            "work_items",
            "hint_bytes",
        ] {
            if !values.contains_key(name) {
                values.insert(
                    name.into(),
                    shipped
                        .get(name)
                        .cloned()
                        .ok_or_else(|| format!("shipped {name} missing"))?,
                );
            }
        }
        let settings: Self = toml::Value::Table(values)
            .try_into()
            .map_err(|e: toml::de::Error| e.to_string())?;
        regex::Regex::new(&settings.tag_pattern).map_err(|e| format!("tag_pattern: {e}"))?;
        if settings.document_bytes == 0 || settings.pages == 0 || settings.findings == 0 {
            return Err("document_bytes, pages and findings must be above zero".into());
        }
        if settings.dims == 0 || settings.passage_chars == 0 {
            return Err("dims and passage_chars must be above zero".into());
        }
        if crate::index::embedder(&settings).is_none() {
            return Err(format!("embedding: no model named {}", settings.embedding));
        }
        Ok(settings)
    }

    /// Storage policy for every owned content publisher, independent of read-side retention.
    pub fn storage_budget(&self) -> crate::store::StorageBudget {
        crate::store::StorageBudget {
            versions: self.store_versions,
            bytes: self.store_bytes,
        }
    }

    /// The site's copy beside the configuration, else the shipped one.
    ///
    /// # Errors
    /// The site's copy cannot be read or is not valid.
    pub fn for_config(config: &std::path::Path) -> Result<Self, String> {
        let path = config
            .parent()
            .unwrap_or(std::path::Path::new("."))
            .join("documents.toml");
        match std::fs::read_to_string(&path) {
            Ok(text) => Self::parse(&text).map_err(|e| format!("{}: {e}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self::shipped(),
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }
}
