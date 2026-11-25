//! Every MQTT wire language translates into Kyubi's one model through the shared
//! translation port. Text and JSON languages are profile files run by the shared
//! interpreter; binary or grammar languages are decoder modules named by a file.
//! A reader is the per-connection state over a language: stateless for profiles,
//! birth/alias/sequence state for Sparkplug B.
use kyubi_clr::{
    Limits,
    profile::{Language, Model, Profile, Wire},
};
use kyubi_core::GapCause;
use std::sync::Arc;

/// Status bit: the value arrived before any birth named its metric.
pub const STATUS_NO_BIRTH: u32 = 1;
/// Status bit: the source marked the value historical (late, backfill data).
pub const STATUS_HISTORICAL: u32 = 1 << 1;

/// Names the source already has, offered to the context as source-authored names.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub struct Names {
    /// The source's own name for the point.
    pub name: String,
    /// The source's kind hint (a template name), never an approved class.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// Engineering unit text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    /// Engineering range, lower bound.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub low: Option<f64>,
    /// Engineering range, upper bound.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub high: Option<f64>,
    /// Free text description.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub documentation: Option<String>,
    /// The source's datatype word.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub datatype: Option<String>,
}

/// One value in Kyubi's model plus what the language knew about it.
#[derive(Clone, Debug)]
pub struct Point {
    /// Value model record; `key` is the stable channel address.
    pub model: Model,
    /// `STATUS_*` bits.
    pub status: u32,
    /// Source-authored names, when the language carries them.
    pub names: Option<Names>,
    /// The topic the value came in on, when it differs from the message being read (a message
    /// held for its birth and read when the birth arrives).
    pub topic: Option<String>,
}

/// Which channels a declared gap covers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scope {
    /// Every channel of this source.
    All,
    /// Channels whose address starts with this prefix (an edge node or device).
    Under(String),
}
impl Scope {
    /// Whether `address` is covered.
    pub fn covers(&self, address: &str) -> bool {
        match self {
            Self::All => true,
            Self::Under(prefix) => address.starts_with(prefix.as_str()),
        }
    }
}

/// What one message (or a lost connection) meant.
#[derive(Clone, Debug)]
pub enum Out {
    /// A value for one channel.
    Reading(Box<Point>),
    /// A declared gap; `reason` is a fixed word, never source text.
    Gap {
        /// Covered channels.
        scope: Scope,
        /// Canonical cause.
        cause: GapCause,
        /// Fixed reason word.
        reason: &'static str,
    },
    /// A departure from the language's specification, counted per node.
    Departure {
        /// The edge node or topic family it belongs to.
        node: String,
        /// Fixed departure word.
        kind: &'static str,
    },
    /// A message refused as malformed, hostile or oversized; counted, never a crash.
    Refused(&'static str),
}

/// Per-connection decoding state over one language.
pub trait Reader: Send {
    /// Translate one received message, in order.
    fn accept(&mut self, topic: &str, payload: &[u8], out: &mut Vec<Out>);
    /// The broker connection was lost: what that means for this language.
    fn disconnected(&mut self, out: &mut Vec<Out>) {
        out.push(Out::Gap {
            scope: Scope::All,
            cause: GapCause::Disconnected,
            reason: "broker_disconnected",
        });
    }
    /// Departure counters, per node then kind.
    fn departures(&self) -> Vec<(String, &'static str, u64)> {
        Vec::new()
    }
    /// Messages held raw because they name their values only by alias and the birth that
    /// describes them has not arrived, per node; read once the birth arrives.
    fn waiting_for_birth(&self) -> Vec<(String, u64)> {
        Vec::new()
    }
}

/// A profile language read statelessly, record by record.
#[derive(Debug)]
pub struct Stateless(pub Arc<dyn Language>);
impl Reader for Stateless {
    fn accept(&mut self, topic: &str, payload: &[u8], out: &mut Vec<Out>) {
        match self.0.decode_all(&Wire {
            path: topic.to_owned(),
            bytes: payload.to_vec(),
        }) {
            Ok(models) => out.extend(models.into_iter().map(|model| {
                Out::Reading(Box::new(Point {
                    topic: None,
                    model,
                    status: 0,
                    names: None,
                }))
            })),
            Err(error) => out.push(Out::Refused(refusal(&error))),
        }
    }
}

/// Fixed refusal word for a translation error; source text never leaves the package.
pub fn refusal(error: &kyubi_clr::Error) -> &'static str {
    use kyubi_clr::Error as E;
    match error {
        E::Budget(_) => "over_budget",
        E::Json(_) | E::Csv(_) => "malformed",
        E::Wire(_) => "not_in_language",
        E::Direction => "direction",
        _ => "refused",
    }
}

/// A loaded language file.
#[derive(Debug, Clone)]
pub enum Loaded {
    /// Profile file run by the shared interpreter.
    Profile(Arc<Profile>),
    /// Sparkplug B decoder module.
    Sparkplug(Arc<super::sparkplug_in::SparkplugB>),
    /// Line-protocol decoder module.
    Line(Arc<kyubi_clr::influx_line::LineProtocol>),
}

#[derive(serde::Deserialize)]
struct Module {
    decoder: Option<String>,
}

impl Loaded {
    /// Load one reviewed language file: a `decoder` names a module, anything else is a profile.
    /// # Errors
    /// The file is malformed, over its bounds or names an unknown module.
    pub fn load(bytes: &[u8], limits: Limits) -> Result<Self, kyubi_clr::Error> {
        limits.validate()?;
        if bytes.len() > limits.document_bytes {
            return Err(kyubi_clr::Error::Budget("profile bytes"));
        }
        let module: Module = serde_json::from_slice(bytes)?;
        let Some(decoder) = module.decoder else {
            return Ok(Self::Profile(Arc::new(Profile::load(bytes, limits)?)));
        };
        match decoder.as_str() {
            "sparkplug_b" => Ok(Self::Sparkplug(Arc::new(
                super::sparkplug_in::SparkplugB::load(bytes, limits)?,
            ))),
            // The shared line-protocol module. `influx_line` is the spelling the shipped
            // influx-line.json and reviewed files already use; their bytes are pinned into
            // the translation-table digest, so they are not rewritten.
            kyubi_clr::influx_line::NAME | "influx_line" => Ok(Self::Line(Arc::new(
                kyubi_clr::influx_line::LineProtocol::load(bytes, limits)?,
            ))),
            _ => Err(kyubi_clr::Error::Document("unknown decoder module")),
        }
    }
    /// The language behind the shared translation port.
    pub fn language(&self) -> Arc<dyn Language> {
        match self {
            Self::Profile(p) => p.clone(),
            Self::Sparkplug(s) => s.clone(),
            Self::Line(l) => l.clone(),
        }
    }
    /// Fresh per-connection reader.
    pub fn reader(&self) -> Box<dyn Reader> {
        match self {
            Self::Sparkplug(s) => Box::new(super::sparkplug_in::Host::new(s.clone())),
            other => Box::new(Stateless(other.language())),
        }
    }
    /// Refuse subscriptions the language would never read.
    /// # Errors
    /// A filter is the whole broker, or outside the language's namespace.
    pub fn check_filters(&self, filters: &[String]) -> Result<(), &'static str> {
        if filters.is_empty() || filters.iter().any(|f| !rumqttc::valid_filter(f)) {
            return Err("invalid topic filter");
        }
        if filters.iter().any(|f| f == "#" || f.starts_with('$')) {
            return Err("a filter over the whole broker or its system topics is refused");
        }
        match self {
            Self::Sparkplug(_) => super::sparkplug_in::check_filters(filters),
            _ => Ok(()),
        }
    }
}
