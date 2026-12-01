//! The document engine's bounds and choices: config/documents.toml, or the site's copy beside its
//! configuration. Data, never code.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// Optional site drawing profile. Older sites use the shipped profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drawing: Option<crate::drawing::Profile>,
    /// Concurrent passage searches, admitted before queuing CPU work; service restart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub searches: Option<std::num::NonZeroUsize>,
    /// Maximum UTF-8 bytes in a search question; service restart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search_bytes: Option<std::num::NonZeroUsize>,
    /// Document seal requests waiting at once; document-service restart.
    pub seal_queue: std::num::NonZeroUsize,
    /// Largest document read.
    pub document_bytes: usize,
    /// Largest upload receipt file read back (a receipt holds a digest, a name and a kind).
    pub receipt_bytes: std::num::NonZeroUsize,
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
    /// Maximum watched directory entries visited per refresh, including skipped entries.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scan_entries: Option<std::num::NonZeroUsize>,
    /// Looks in a row at which a watched file must have the same length and modified time
    /// before it is read: a file still being copied or written is never taken half done. A
    /// site's copy written before this key takes the shipped value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stable_looks: Option<std::num::NonZeroUsize>,
    /// Total encrypted version bytes on disk. Older site settings use the shipped quota.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub store_bytes: Option<std::num::NonZeroU64>,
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
    /// How many of a machine's own path names, counted from the machine upward, must be
    /// written inside a document item's name for the pair to be proposed when the names are
    /// not the same. 0 proposes by the same name only.
    pub item_name_parts: usize,
    /// Most sheets read from one workbook.
    pub sheets: usize,
    /// The first wait before a document that could not be sealed is tried again, ms; each
    /// failure doubles it up to `seal_retry_max_ms`. A site's copy written before these keys
    /// takes the shipped values.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seal_retry_first_ms: Option<std::num::NonZeroU64>,
    /// The longest wait between tries, ms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seal_retry_max_ms: Option<std::num::NonZeroU64>,
    /// Declared items: their limits and where one sits when its source gives no place. A
    /// site's copy written before this table takes the shipped one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub declared: Option<Declared>,
    /// Most findings of one document shown at once, so a person can see a whole drawing before
    /// confirming it; the list's page size bounds how many documents, not what is in one. A
    /// site's copy written before this key shows up to `findings`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub findings_shown: Option<std::num::NonZeroUsize>,
    /// The media type a file attached to an Ask question is read as, by the ending of its name
    /// (`".csv" = "text/csv"`); a file with any other ending is refused. A site's copy written
    /// before this table takes the shipped one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attach_media_types: Option<std::collections::BTreeMap<String, String>>,
}

/// The bounds and the default place of declared items (`[declared]`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Declared {
    /// Most open declarations held; an item beyond it is refused and counted.
    pub items: usize,
    /// Closed declarations the read side keeps to show (the log keeps every one).
    pub closed: usize,
    /// Longest item name or source identifier, in bytes; a longer one is refused, never cut.
    pub name_bytes: usize,
    /// The name of the group an item sits in when its source gives no place; `{document}` is
    /// the document's name.
    pub group: String,
}

impl Settings {
    /// The shipped settings.
    ///
    /// # Errors
    /// The shipped file is not valid (a build fault).
    pub fn shipped() -> Result<Self, String> {
        let shipped = Self::parse(include_str!("../../../config/documents.toml"))?;
        if shipped.seal_retry_first_ms.is_none() || shipped.seal_retry_max_ms.is_none() {
            return Err("the shipped settings name the seal retry waits".into());
        }
        if shipped.attach_media_types.is_none() {
            return Err("the shipped settings name the attachable file endings".into());
        }
        if shipped.declared.is_none() {
            return Err("the shipped settings name the declared items' bounds".into());
        }
        Ok(shipped)
    }

    /// Captured query concurrency and UTF-8 byte budgets, with shipped data for older files.
    ///
    /// # Errors
    /// The shipped policy omits a query budget.
    pub fn search_budget(
        &self,
    ) -> Result<(std::num::NonZeroUsize, std::num::NonZeroUsize), String> {
        let shipped = match (self.searches, self.search_bytes) {
            (Some(_), Some(_)) => None,
            _ => Some(Self::shipped()?),
        };
        Ok((
            self.searches
                .or_else(|| shipped.as_ref().and_then(|s| s.searches))
                .ok_or("missing shipped document searches budget")?,
            self.search_bytes
                .or_else(|| shipped.as_ref().and_then(|s| s.search_bytes))
                .ok_or("missing shipped document search_bytes budget")?,
        ))
    }

    /// The first and the longest wait between tries to seal a document: this copy's, else the
    /// shipped ones.
    ///
    /// # Errors
    /// The shipped settings are not valid (a build fault).
    pub fn seal_retry(&self) -> Result<(std::time::Duration, std::time::Duration), String> {
        let shipped = match (self.seal_retry_first_ms, self.seal_retry_max_ms) {
            (Some(_), Some(_)) => None,
            _ => Some(Self::shipped()?),
        };
        let pick = |own: Option<std::num::NonZeroU64>,
                    from: fn(&Self) -> Option<std::num::NonZeroU64>| {
            own.or_else(|| shipped.as_ref().and_then(from))
                .map_or(std::time::Duration::ZERO, |ms| {
                    std::time::Duration::from_millis(ms.get())
                })
        };
        Ok((
            pick(self.seal_retry_first_ms, |s| s.seal_retry_first_ms),
            pick(self.seal_retry_max_ms, |s| s.seal_retry_max_ms),
        ))
    }

    /// The declared items' bounds and default place: this copy's, else the shipped ones.
    ///
    /// # Errors
    /// The shipped settings are not valid (a build fault).
    pub fn declared(&self) -> Result<Declared, String> {
        match &self.declared {
            Some(own) => Ok(own.clone()),
            None => Self::shipped()?
                .declared
                .ok_or_else(|| "the shipped settings name the declared items' bounds".into()),
        }
    }

    /// The media type of each file ending an Ask question may carry: this copy's table, else the
    /// shipped one. The engine and the simulator read it the same way.
    ///
    /// # Errors
    /// The shipped settings are not valid (a build fault).
    pub fn attach_media(&self) -> Result<std::collections::BTreeMap<String, String>, String> {
        match &self.attach_media_types {
            Some(own) => Ok(own.clone()),
            None => Self::shipped()?
                .attach_media_types
                .ok_or_else(|| "the shipped settings name the attachable file endings".into()),
        }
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
        if let (Some(first), Some(longest)) =
            (settings.seal_retry_first_ms, settings.seal_retry_max_ms)
            && first > longest
        {
            return Err("seal_retry_first_ms must not be above seal_retry_max_ms".into());
        }
        if settings.dims == 0 || settings.passage_chars == 0 {
            return Err("dims and passage_chars must be above zero".into());
        }
        if let Some(declared) = &settings.declared
            && (declared.name_bytes == 0 || declared.group.trim().is_empty())
        {
            return Err("declared: name_bytes is above zero and group is not empty".into());
        }
        if let Some(table) = &settings.attach_media_types
            && table.iter().any(|(ending, media)| {
                !ending.starts_with('.') || ending.len() < 2 || media.is_empty()
            })
        {
            return Err(
                "attach_media_types: each ending starts with a dot and names a type".into(),
            );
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

/// The media type a file is read as when attached to an Ask question, from the ending of its
/// name (any case; the longest ending that matches), or `None` when no ending of the table
/// fits: such a file is refused, never read as plain text.
#[must_use]
pub fn attach_media_type<'a>(
    name: &str,
    endings: &'a std::collections::BTreeMap<String, String>,
) -> Option<&'a str> {
    let lower = name.to_ascii_lowercase();
    endings
        .iter()
        .filter(|(ending, _)| lower.ends_with(&ending.to_ascii_lowercase()))
        .max_by_key(|(ending, _)| ending.len())
        .map(|(_, media)| media.as_str())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod queue_settings_tests {
    use super::*;
    #[test]
    fn seal_queue_is_required_positive_and_selected_from_settings() {
        let shipped = include_str!("../../../config/documents.toml");
        let selected =
            Settings::parse(&shipped.replace("seal_queue = 16", "seal_queue = 3")).unwrap();
        assert_eq!(selected.seal_queue.get(), 3);
        assert!(Settings::parse(&shipped.replace("seal_queue = 16", "seal_queue = 0")).is_err());
        assert!(Settings::parse(&shipped.replace("seal_queue = 16", "")).is_err());
    }
}
