//! The document engine's bounds and choices: config/documents.toml, or the site's copy beside its
//! configuration. Data, never code.
use serde::{Deserialize, Serialize};

/// Bounds and choices of the document engine.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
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
        let settings: Self = toml::from_str(text).map_err(|e| e.to_string())?;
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
