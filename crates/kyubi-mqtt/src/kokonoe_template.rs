//! The Sparkplug session's template settings (shape `templates`): whether things are published
//! as instances of their kind's Template, how rebirths are paced and the broker's packet budget
//! for a birth. What the template model is (which context types and attributes hold a thing, its
//! kind, a member and its measure, the engineering properties and the birth metric of a point
//! with no record yet) is the output's format, built by the CLR writer
//! (`kyubi_clr::output::TemplateModel`, context/formats/sparkplug-b.toml `[templates]`); the
//! session only converts it to the codec ([`crate::sparkplug_templates`]). An empty or absent
//! context gives no templates: every metric stays flat.

use kyubi_clr::output::TemplateRefused;

/// The largest MQTT remaining length (MQTT 3.1.1 section 2.2.3).
const MQTT_MAX_PACKET: u64 = 268_435_455;

/// The bytes a PUBLISH adds around its topic and payload at QoS 1: fixed
/// header (1), remaining length (up to 4), topic length (2), packet id (2).
pub const PUBLISH_OVERHEAD: usize = 9;

/// How the Sparkplug face lays out devices.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    /// One flat metric per signal (the original layout, byte-identical).
    #[default]
    Flat,
    /// One Template definition per kind, one instance per thing.
    Templates,
}

/// The `[sparkplug]` section of the publication layout: the session's own settings.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TemplateLayout {
    /// `flat` (default) or `templates`.
    #[serde(default)]
    pub shape: Shape,
    /// After a model change, wait this long for more before one rebirth (ms).
    pub rebirth_pace_ms: u64,
    /// The broker's packet limit; a birth packet larger than this is refused
    /// at layout time. With templates on it is also the transport's packet
    /// budget (bytes).
    pub max_birth_bytes: u64,
    /// Host rebirth requests kept in the record beside the position.
    pub rebirth_requests_kept: u64,
}

impl TemplateLayout {
    /// Checks the section itself: nonzero limits within the MQTT packet maximum.
    ///
    /// # Errors
    /// The first unusable value, by name.
    pub fn validate(&self) -> Result<(), String> {
        if self.max_birth_bytes == 0 || self.rebirth_requests_kept == 0 {
            return Err("Sparkplug layout limits must be above zero".into());
        }
        if self.max_birth_bytes > MQTT_MAX_PACKET {
            return Err(format!(
                "Sparkplug max_birth_bytes exceeds the MQTT packet maximum {MQTT_MAX_PACKET}"
            ));
        }
        Ok(())
    }

    pub fn shipped() -> Self {
        #[expect(
            clippy::expect_used,
            reason = "shipped layout validated by package tests"
        )]
        crate::layout::Layout::default()
            .sparkplug
            .expect("shipped layout has a sparkplug section")
    }

    pub fn templates(&self) -> bool {
        self.shape == Shape::Templates
    }
}

/// Why a context model cannot be published as templates.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TemplateError {
    /// The format's template form refuses the model (a name, a member count, two kinds, two
    /// members or two datatypes), in the form's own words.
    #[error(transparent)]
    Refused(#[from] TemplateRefused),
    /// A birth larger than the broker accepts.
    #[error("Sparkplug {message} for kind {kind:?} is {bytes} bytes; the broker limit is {limit}")]
    BirthTooLarge {
        /// `NBIRTH` or `DBIRTH <device>`.
        message: String,
        /// The kind it carries (the largest one for NBIRTH).
        kind: String,
        bytes: usize,
        limit: u64,
    },
    /// The writer gives no template form (the format writes none), or one this codec does not
    /// write.
    #[error("the Sparkplug templates are not written: {0}")]
    Unwritten(String),
}
