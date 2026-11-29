use crate::Refused;
use serde::Deserialize;

const SHIPPED: &str = include_str!("../../../config/output-mapping.toml");

/// The feature's limits (`config/output-mapping.toml`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// Lines one mapping may hold.
    pub max_lines: usize,
    /// Bytes of one mapping, edge schema or description read.
    pub max_bytes: usize,
    /// Fields one edge schema or description may hold.
    pub max_fields: usize,
    /// How long a target's description is trusted.
    pub describe_every_ms: u64,
    /// Records read from the definitions log at once when the signed contracts and their
    /// frozen schemas are replayed.
    pub log_page_records: u32,
    /// Bytes of the name of who signed a contract, as its sealed record carries it.
    pub max_by_bytes: usize,
    /// Edge schema styles whose target keeps one type per field once made (a database table):
    /// a re-sign that changes a field's type there waits for a new versioned target (hole 46).
    /// Every other style takes the new type with the next message.
    pub fixed_type_styles: Vec<String>,
    /// What arrived.
    pub arrived: ArrivedSettings,
    /// Inbound: how a source's names are read and mapped in.
    pub source: SourceSettings,
    /// Will send.
    pub preview: PreviewSettings,
    /// Readable SQL table names.
    pub names: NameSettings,
}

/// Inbound contracts' limits and their one default (`[source]`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceSettings {
    /// Bytes of one source name read; a longer name waits, refused, never read.
    pub max_name_bytes: usize,
    /// Levels one source name may have; a deeper one waits, refused.
    pub max_levels: usize,
    /// Confirmed names (value pins) one inbound contract may hold.
    pub max_values: usize,
    /// Tags with a broken contract one screen page lists (the count is always whole).
    pub max_shown: usize,
    /// Records "What came in" shows for one source: the newest record of each of its names,
    /// newest first, as received (the count is always whole).
    pub came_in: usize,
    /// The edge schema a source maps in from when its card names none, and the one whose
    /// fields say which central part each of the site's own levels is.
    pub default_edge_schema: String,
}

/// What a readable table name may be (each database's own limit and words are in its profile).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NameSettings {
    /// Characters a name may start with.
    pub first: String,
    /// Characters the rest of a name may be.
    pub rest: String,
    /// The longest name.
    pub max_chars: usize,
    /// Hex characters of the suffix added when two contracts in one database would clash.
    pub suffix_chars: usize,
    /// Words no table may be called.
    pub reserved: std::collections::BTreeSet<String>,
    /// Output settings that do not pick the database.
    pub own_settings: std::collections::BTreeSet<String>,
}

/// What arrived: shown by default, the most a page may ask for, rows per SQL table.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArrivedSettings {
    /// Shown by default.
    pub default: usize,
    /// The hard upper bound of one page.
    pub max: usize,
    /// Latest rows read per SQL table.
    pub rows_per_table: usize,
}

/// Will send: readings rendered and items shown.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreviewSettings {
    /// The newest readings rendered.
    pub records: usize,
    /// The most items shown; the rest is counted.
    pub items: usize,
}

impl Settings {
    /// The shipped settings.
    ///
    /// # Errors
    /// The shipped file does not read (a build fault, caught by the tests).
    pub fn shipped() -> Result<Self, Refused> {
        Self::parse(SHIPPED)
    }

    /// Settings from text, checked.
    ///
    /// # Errors
    /// Not a settings file, a zero limit, or a default above the hard bound.
    pub fn parse(text: &str) -> Result<Self, Refused> {
        let settings: Self = kyubi_strict::load(
            text,
            kyubi_strict::Format::Toml,
            kyubi_strict::Limits::shipped(),
        )
        .map_err(|e| Refused::new(format!("output-mapping settings: {e}")))?;
        let a = &settings.arrived;
        let s = &settings.source;
        if s.max_name_bytes == 0
            || s.max_levels == 0
            || s.max_values == 0
            || s.max_shown == 0
            || s.came_in == 0
            || s.default_edge_schema.is_empty()
        {
            return Err(Refused::new(
                "output-mapping settings: a [source] limit is 0",
            ));
        }
        if settings.max_lines == 0
            || settings.log_page_records == 0
            || settings.max_by_bytes == 0
            || settings.max_bytes == 0
            || settings.max_fields == 0
            || a.default == 0
            || a.max == 0
            || a.rows_per_table == 0
            || settings.preview.records == 0
            || settings.preview.items == 0
            || settings.names.max_chars == 0
            || settings.names.first.is_empty()
            || settings.names.rest.is_empty()
            || !(1..=64).contains(&settings.names.suffix_chars)
            || settings.names.suffix_chars >= settings.names.max_chars
        {
            return Err(Refused::new("output-mapping settings: a limit is 0"));
        }
        if a.default > a.max || a.rows_per_table > a.max {
            return Err(Refused::new(
                "output-mapping settings: what arrived shows more by default than its hard bound",
            ));
        }
        Ok(settings)
    }
}
