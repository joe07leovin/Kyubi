//! The one loader for files a person edits: packs, grammars, formulas, schemas.
//!
//! - **YAML, strictly**: one document; no anchors, aliases, tags or merge keys; a key twice is
//!   refused. Every plain value is text (`no`, `1e3`, `08`, `~` stay text) until the file's own
//!   types ask for something else: a number field reads `08` as 8, a flag field takes only
//!   `true` or `false`, a text field keeps `no` as `no`.
//! - **TOML** reads into the same model: a file in either form gives the same typed value.
//! - **Errors** say what is wrong in plain words, at a line and column.
//! - **Limits** (size, depth, longest value, values in all) come from settings (`strict.toml`).
mod de;
mod node;
mod write;

pub use node::{Node, Value};
use serde::de::DeserializeOwned;
use std::path::Path;

const SHIPPED: &str = include_str!("../strict.toml");

/// Where in the file, both from 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct At {
    /// Line.
    pub line: usize,
    /// Column.
    pub column: usize,
}

/// Why a file was refused, in plain words, with where when known.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub struct Refused {
    /// What is wrong.
    pub message: String,
    /// Where, when known.
    pub at: Option<At>,
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.at {
            Some(at) => write!(
                f,
                "line {}, column {}: {}",
                at.line, at.column, self.message
            ),
            None => f.write_str(&self.message),
        }
    }
}

impl Refused {
    pub(crate) fn new(message: impl Into<String>, at: Option<At>) -> Self {
        Self {
            message: message.into(),
            at,
        }
    }
}

/// The limits files are read within.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    /// Largest file, bytes.
    pub bytes: usize,
    /// Deepest nesting.
    pub depth: usize,
    /// Longest value, bytes.
    pub scalar_bytes: usize,
    /// Most values in one file.
    pub nodes: usize,
}

impl Limits {
    /// The shipped limits.
    ///
    /// # Panics
    /// Never: the shipped file is checked by a test.
    #[must_use]
    #[expect(clippy::expect_used, reason = "the shipped file is checked by a test")]
    pub fn shipped() -> Self {
        Self::parse(SHIPPED).expect("shipped strict.toml")
    }

    /// Limits from text; a zero is refused.
    ///
    /// # Errors
    /// Not TOML, an unknown key, or a zero.
    pub fn parse(text: &str) -> Result<Self, Refused> {
        let limits: Self = toml::from_str(text)
            .map_err(|e| Refused::new(format!("strict file limits: {}", e.message()), None))?;
        if [
            limits.bytes,
            limits.depth,
            limits.scalar_bytes,
            limits.nodes,
        ]
        .contains(&0)
        {
            return Err(Refused::new(
                "strict file limits: every limit is above 0",
                None,
            ));
        }
        Ok(limits)
    }

    /// `strict.toml` beside the configuration, else the shipped limits.
    ///
    /// # Errors
    /// The file is there but cannot be read or is refused.
    pub fn for_config(config: &Path) -> Result<Self, Refused> {
        let path = config.with_file_name("strict.toml");
        match std::fs::read_to_string(&path) {
            Ok(text) => Self::parse(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::shipped()),
            Err(e) => Err(Refused::new(format!("{}: {e}", path.display()), None)),
        }
    }
}

/// The two forms a person may write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// Strict YAML.
    Yaml,
    /// TOML.
    Toml,
}

impl Format {
    /// The form of a file by its extension (`.yaml`, `.yml`, `.toml`).
    pub fn of(path: &Path) -> Option<Self> {
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "yaml" | "yml" => Some(Self::Yaml),
            "toml" => Some(Self::Toml),
            _ => None,
        }
    }
}

/// Read text into the model (a tree of text, lists and tables, each with where it was).
///
/// # Errors
/// Too large or too deep, a YAML feature this loader does not take, a key twice, not YAML or
/// not TOML.
pub fn parse(text: &str, format: Format, limits: Limits) -> Result<Node, Refused> {
    if text.len() > limits.bytes {
        return Err(Refused::new(
            format!(
                "the file is {} bytes, more than {}",
                text.len(),
                limits.bytes
            ),
            None,
        ));
    }
    match format {
        Format::Yaml => node::from_yaml(text, limits),
        Format::Toml => node::from_toml(text, limits),
    }
}

/// Read text as `T`.
///
/// # Errors
/// As [`parse`], or the values do not fit `T` (said with where).
pub fn load<T: DeserializeOwned>(text: &str, format: Format, limits: Limits) -> Result<T, Refused> {
    let node = parse(text, format, limits)?;
    T::deserialize(de::Reader(&node))
}

/// Read a file as `T`, its form from its extension.
///
/// # Errors
/// The file cannot be read, has another extension, or as [`load`]; the message names the file.
pub fn load_file<T: DeserializeOwned>(path: &Path, limits: Limits) -> Result<T, Refused> {
    let format = Format::of(path).ok_or_else(|| {
        Refused::new(
            format!(
                "{}: a file a person edits is .yaml or .toml",
                path.display()
            ),
            None,
        )
    })?;
    let text = std::fs::read_to_string(path)
        .map_err(|e| Refused::new(format!("{}: {e}", path.display()), None))?;
    load(&text, format, limits).map_err(|e| Refused {
        message: format!("{}: {}", path.display(), e.message),
        at: e.at,
    })
}

/// The model written as strict YAML (every value quoted: it reads back the same).
pub fn to_yaml(node: &Node) -> String {
    write::yaml(node)
}

/// The model written as TOML (every value as text: it reads back the same).
///
/// # Errors
/// The model's top is not a table, or a list mixes tables and values in a way TOML cannot hold.
pub fn to_toml(node: &Node) -> Result<String, Refused> {
    write::toml(node)
}
