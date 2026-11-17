//! Package-owned publication layout, admitted as runtime data.
use std::collections::{BTreeMap, BTreeSet};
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
/// Complete output spelling table; roles and domain values remain independent.
#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layout {
    /// Topic names, not transport semantics.
    pub topics: Topics,
    /// Optional neutral context document spelling for installed publishers.
    pub context: Option<kyubi_sink_process::context_publication::Layout>,
    /// Installed context capability adds a join identity; standalone legacy encoders keep their bytes.
    #[serde(skip)]
    pub context_identity: bool,
    /// Logical field slot to emitted JSON key.
    pub keys: BTreeMap<String, String>,
    /// Sparkplug shape (`flat` when absent) and its template settings.
    #[serde(default)]
    pub sparkplug: Option<crate::kokonoe_template::TemplateLayout>,
    /// Shared quality table; absent keeps the centrally owned shipped table.
    #[serde(skip)]
    pub quality: kyubi_core::presentation::QualityWords,
}
impl Default for Layout {
    fn default() -> Self {
        #[allow(
            clippy::expect_used,
            reason = "shipped layout validated by package tests"
        )]
        toml::from_str(include_str!("../../../config/publication-layout.toml"))
            .expect("valid shipped publication layout")
    }
}
impl Layout {
    pub(crate) fn point_identity_key(&self) -> Option<&str> {
        if self.context_identity {
            self.context
                .as_ref()?
                .keys
                .get("point_identity")
                .map(String::as_str)
        } else {
            None
        }
    }
    /// Resolve a pinned selected document without trusting arbitrary paths.
    pub fn load(key: &str) -> Result<Self, String> {
        let mut layout: Self = kyubi_sink_process::data::toml(
            key,
            if key == "layout.toml" {
                include_str!("../../../config/publication-layout.toml")
            } else {
                ""
            },
        )?;
        layout.quality = kyubi_sink_process::data::toml(
            "quality-words.toml",
            include_str!("../../../config/quality-words.toml"),
        )?;
        layout.validate()?;
        Ok(layout)
    }
    /// Require all declared roles and reject duplicate, empty or malformed names.
    pub fn validate(&self) -> Result<(), String> {
        self.quality.validate().map_err(|error| error.to_string())?;
        if let Some(sparkplug) = &self.sparkplug {
            sparkplug.validate()?;
        }
        if let Some(context) = &self.context {
            crate::TopicRoot::new(&context.root).map_err(|e| e.to_string())?;
            context.validate().map_err(|e| e.to_string())?;
            if self
                .keys
                .values()
                .any(|key| Some(key) == context.keys.get("point_identity"))
            {
                return Err(
                    "Context point identity must not shadow an existing value field".into(),
                );
            }
        }
        let defaults = Self::default();
        if self.keys.keys().ne(defaults.keys.keys())
            || self
                .keys
                .values()
                .any(|k| k.is_empty() || k.chars().any(char::is_control))
            || self.keys.values().collect::<BTreeSet<_>>().len() != self.keys.len()
        {
            return Err(
                "Layout keys must define every field once with distinct single-line names".into(),
            );
        }
        for root in [&self.topics.values, &self.topics.meta] {
            crate::TopicRoot::new(root).map_err(|e| e.to_string())?;
        }
        let segments = [
            &self.topics.unmapped,
            &self.topics.raw,
            &self.topics.state,
            &self.topics.recovery,
            &self.topics.equipment,
            &self.topics.status,
        ];
        if self.topics.values == self.topics.meta
            || segments.iter().collect::<BTreeSet<_>>().len() != segments.len()
            || segments.iter().any(|s| {
                s.is_empty() || s.contains(['/', '+', '#', '\0']) || s.chars().any(char::is_control)
            })
        {
            return Err("Layout segments must be nonempty literal topic levels".into());
        }
        Ok(())
    }
    /// The document is validated before use; unknown semantic roles are an implementation defect.
    pub fn key(&self, role: &str) -> &str {
        #[allow(clippy::expect_used, reason = "validated complete role table")]
        self.keys.get(role).expect("declared output role")
    }
}
