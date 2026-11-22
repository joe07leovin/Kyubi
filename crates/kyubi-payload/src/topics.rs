//! Where a message goes: the topic levels a publication layout spells, and the one way a topic is
//! joined from a root, the point's levels and a leaf.

use std::collections::BTreeMap;

use kyubi_presentation::QualityWords;

/// Topic segment spellings selected by the site.
#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Topics {
    /// Values root.
    pub values: String,
    /// Metadata root.
    pub meta: String,
    /// Unmapped namespace.
    pub unmapped: String,
    /// Raw-address namespace.
    pub raw: String,
    /// State leaf.
    pub state: String,
    /// Recovery leaf.
    pub recovery: String,
    /// Equipment metadata leaf.
    pub equipment: String,
    /// Collector status leaf.
    pub status: String,
}

/// A topic: `<root>/<levels>/<leaf>`.
pub fn join(root: &str, levels: &str, leaf: &str) -> String {
    format!("{root}/{levels}/{leaf}")
}

/// The shipped publication layout's topics and keys with the shipped quality words: what a
/// message looks like before a site chooses its own layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shipped {
    /// Topic spellings.
    pub topics: Topics,
    /// Logical field slot to emitted JSON key.
    pub keys: BTreeMap<String, String>,
    /// The quality words.
    pub quality: QualityWords,
}

#[derive(serde::Deserialize)]
struct File {
    topics: Topics,
    keys: BTreeMap<String, String>,
}

impl Shipped {
    /// The shipped layout (config/publication-layout.toml) and quality words.
    ///
    /// # Errors
    /// The shipped document does not parse.
    pub fn load() -> Result<Self, String> {
        let file: File = toml::from_str(include_str!("../../../config/publication-layout.toml"))
            .map_err(|e| e.to_string())?;
        Ok(Self {
            topics: file.topics,
            keys: file.keys,
            quality: QualityWords::default(),
        })
    }

    /// The spelling of a message under this layout (no point identity key).
    pub fn spelling(&self) -> crate::Spelling<'_> {
        crate::Spelling {
            keys: &self.keys,
            quality: &self.quality,
            point_identity: None,
        }
    }
}
