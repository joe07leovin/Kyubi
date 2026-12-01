//! The publication layout's context section, shared by broker packages: the keyed stream a
//! transport sends context on, the format that writes the documents, and how the documents are
//! laid out. The documents themselves are the CLR writer's (`kyubi_clr::writer::Writer::documents`
//! under this layout): no package builds them.
use kyubi_sink_process::Error;
use serde::Deserialize;
use std::collections::BTreeMap;
/// Output spelling choices, independent of any broker API.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layout {
    /// The write profile (`id@version`, context/formats) the documents are written in.
    pub format: String,
    /// The selection that determines each retained/keyed document's identity.
    pub root_group: String,
    /// Named selections from declared thing/relation types.
    pub groups: BTreeMap<String, kyubi_clr::output::DocumentGroup>,
    /// Separate keyed stream name, keeping sealed-evidence consumers unchanged.
    pub stream: String,
    /// Logical structural slot to destination JSON spelling.
    pub keys: BTreeMap<String, String>,
}
#[derive(Deserialize)]
struct Document {
    context: Layout,
}
impl Layout {
    /// Read the same pinned publication document used by value publishers.
    ///
    /// # Errors
    /// The document does not read or its context section does not hold.
    pub fn load(key: &str) -> Result<Self, Error> {
        let doc: Document = kyubi_process::data::toml(
            key,
            if key == "layout.toml" {
                include_str!("../../../config/publication-layout.toml")
            } else {
                ""
            },
        )
        .map_err(Error::Detail)?;
        doc.context.validate()?;
        Ok(doc.context)
    }
    /// Reject ambiguous or incomplete output names before delivery.
    ///
    /// # Errors
    /// The stream or the format is unusable, or the documents' layout does not hold.
    pub fn validate(&self) -> Result<(), Error> {
        if self.stream.is_empty() || self.stream.chars().any(char::is_control) {
            return Err(Error::Protocol);
        }
        if self.format.rsplit_once('@').is_none() {
            return Err(Error::Detail(format!(
                "the context layout's format `{}` names no version",
                self.format
            )));
        }
        self.document().validate().map_err(Error::Detail)
    }
    /// How the plant model is laid out as documents, as the writer takes it.
    #[must_use]
    pub fn document(&self) -> kyubi_clr::output::DocumentLayout {
        kyubi_clr::output::DocumentLayout {
            root_group: self.root_group.clone(),
            groups: self.groups.clone(),
            keys: self.keys.clone(),
        }
    }
}
