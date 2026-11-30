//! Package-owned publication layout, admitted as runtime data.
use std::collections::{BTreeMap, BTreeSet};
/// The publication layout's key in the package's reviewed data inventory.
pub const DOCUMENT: &str = "layout.toml";
/// Complete output spelling table; roles and domain values remain independent.
#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layout {
    /// Topic names, not transport semantics.
    pub topics: kyubi_payload::Topics,
    /// Optional neutral context document spelling for installed publishers.
    pub context: Option<kyubi_sink_context::publication::Layout>,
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
    pub quality: kyubi_presentation::QualityWords,
    /// How a Sparkplug metric carries quality: the Sparkplug language's first quality rule (the
    /// one its reader prefers), read the other way: property name and the Int32 code per class.
    #[serde(skip)]
    pub sparkplug_quality: SparkplugQuality,
}

/// The Sparkplug quality property: its name and the Int32 code each quality class is sent as.
/// Read from the Sparkplug language (context/languages/sparkplug-b.json, shared data), the
/// same table its reader turns codes back into classes with; never a second copy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SparkplugQuality {
    /// The property's name (`Quality`).
    pub property: String,
    /// Class code (good 1, uncertain 2, bad 3) to the code sent.
    pub codes: BTreeMap<u8, i32>,
}
impl Default for SparkplugQuality {
    fn default() -> Self {
        #[allow(
            clippy::expect_used,
            reason = "shipped Sparkplug language validated by package tests"
        )]
        Self::from_language(include_str!("../../../context/languages/sparkplug-b.json"))
            .expect("valid shipped Sparkplug quality rule")
    }
}
impl SparkplugQuality {
    /// The first quality rule of a Sparkplug language whose values are numbers, reversed.
    ///
    /// # Errors
    /// No such rule, a code that is no Int32, or a class without exactly one code.
    pub fn from_language(text: &str) -> Result<Self, String> {
        /// A quality table in the order the file lists it: the first code of a class is the
        /// one sent (a reader may know several codes for one class, all of them legitimate).
        struct Ordered(Vec<(String, u8)>);
        impl<'de> serde::Deserialize<'de> for Ordered {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                struct Visit;
                impl<'de> serde::de::Visitor<'de> for Visit {
                    type Value = Ordered;
                    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                        f.write_str("a table of quality codes to classes")
                    }
                    fn visit_map<A: serde::de::MapAccess<'de>>(
                        self,
                        mut map: A,
                    ) -> Result<Ordered, A::Error> {
                        let mut out = Vec::new();
                        while let Some(entry) = map.next_entry::<String, u8>()? {
                            out.push(entry);
                        }
                        Ok(Ordered(out))
                    }
                }
                d.deserialize_map(Visit)
            }
        }
        #[derive(serde::Deserialize)]
        struct Rule {
            property: String,
            table: Ordered,
        }
        #[derive(serde::Deserialize)]
        struct Language {
            #[serde(default)]
            quality: Vec<Rule>,
        }
        let language: Language =
            serde_json::from_str(text).map_err(|e| format!("Sparkplug language: {e}"))?;
        let rule = language
            .quality
            .into_iter()
            .find(|r| r.table.0.iter().all(|(k, _)| k.parse::<i32>().is_ok()))
            .ok_or("the Sparkplug language has no numeric quality rule")?;
        let mut codes = BTreeMap::new();
        for (code, class) in rule.table.0 {
            let code: i32 = code.parse().map_err(|_| "quality code is no Int32")?;
            codes.entry(class).or_insert(code);
        }
        for class in [
            kyubi_core::QualityClass::Good,
            kyubi_core::QualityClass::Uncertain,
            kyubi_core::QualityClass::Bad,
        ] {
            if !codes.contains_key(&class.code()) {
                return Err(format!("quality class {} has no code", class.code()));
            }
        }
        Ok(Self {
            property: rule.property,
            codes,
        })
    }
    /// The code `class` is sent as.
    #[must_use]
    pub fn code(&self, class: kyubi_core::QualityClass) -> Option<i32> {
        self.codes.get(&class.code()).copied()
    }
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
    /// The package's publication layout: its reviewed runtime document ([`DOCUMENT`], pinned by
    /// the host), else the shipped one. No setting names another document (hole 60: the
    /// `layout` setting is gone; a saved one is carried off as an upgrade revision).
    pub fn reviewed() -> Result<Self, String> {
        let mut layout: Self = kyubi_sink_process::data::toml(
            DOCUMENT,
            include_str!("../../../config/publication-layout.toml"),
        )?;
        layout.quality = kyubi_sink_process::data::toml(
            "quality-words.toml",
            include_str!("../../../config/quality-words.toml"),
        )?;
        layout.sparkplug_quality =
            SparkplugQuality::from_language(&kyubi_sink_process::data::text(
                "sparkplug-b.json",
                include_str!("../../../context/languages/sparkplug-b.json"),
            )?)?;
        // An operator who renames the quality key renames it on every wire, Sparkplug included:
        // their name replaces the language's property name; the codes stay the language's.
        let shipped = Self::default();
        if let Some(renamed) = layout
            .keys
            .get("quality")
            .filter(|key| Some(*key) != shipped.keys.get("quality"))
        {
            layout.sparkplug_quality.property = renamed.clone();
        }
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
