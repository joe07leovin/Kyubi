//! The plant-facing mapping of a channel: ISA-95 path, unit of measure, range and ISA-88 batch
//! role (ADR 0009). Context only: it is never sealed or hashed, and `ChannelId` stays the identity.

use std::fmt;

use crate::channel::{ChannelAddress, DeviceId};
use crate::error::ValueError;

/// One part of an ISA-95 path: lowercase `[a-z0-9-]`, 1 to 64 bytes, no leading or trailing `-`.
///
/// Portable canonical path segments (ADR 0006).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Isa95Segment(String);

impl Isa95Segment {
    /// The longest accepted segment, in bytes.
    pub const MAX_LEN: usize = 64;

    /// Creates a segment. Fails unless `value` follows the format above.
    pub fn new(value: impl Into<String>) -> Result<Self, ValueError> {
        let value = value.into();
        let valid = (1..=Self::MAX_LEN).contains(&value.len())
            && value
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            && !value.starts_with('-')
            && !value.ends_with('-');
        if valid {
            Ok(Self(value))
        } else {
            Err(ValueError::InvalidSegment { value })
        }
    }

    /// Returns the segment as a string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Isa95Segment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The ISA-95 path of a signal: `enterprise/site/area/unit/equipment/signal`.
///
/// The enterprise is set once per edge; the other five parts come from the mapping row.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Isa95Path {
    enterprise: Isa95Segment,
    site: Isa95Segment,
    area: Isa95Segment,
    unit: Isa95Segment,
    equipment: Isa95Segment,
    signal: Isa95Segment,
}

impl Isa95Path {
    /// Builds a path from its six parts, which are already valid segments.
    pub fn new(
        enterprise: Isa95Segment,
        site: Isa95Segment,
        area: Isa95Segment,
        unit: Isa95Segment,
        equipment: Isa95Segment,
        signal: Isa95Segment,
    ) -> Self {
        Self {
            enterprise,
            site,
            area,
            unit,
            equipment,
            signal,
        }
    }

    /// The enterprise, set once per edge.
    pub fn enterprise(&self) -> &Isa95Segment {
        &self.enterprise
    }

    /// The site.
    pub fn site(&self) -> &Isa95Segment {
        &self.site
    }

    /// The area.
    pub fn area(&self) -> &Isa95Segment {
        &self.area
    }

    /// The unit (work unit); batch roles describe it.
    pub fn unit(&self) -> &Isa95Segment {
        &self.unit
    }

    /// The equipment.
    pub fn equipment(&self) -> &Isa95Segment {
        &self.equipment
    }

    /// The signal's name on the equipment.
    pub fn signal(&self) -> &Isa95Segment {
        &self.signal
    }
}

impl fmt::Display for Isa95Path {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}/{}/{}/{}/{}/{}",
            self.enterprise, self.site, self.area, self.unit, self.equipment, self.signal
        )
    }
}

/// The ISA-88 role a tag plays for its unit. Empty in the CSV means [`BatchRole::None`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum BatchRole {
    /// Not a batch tag.
    None,
    /// The current batch id.
    BatchId,
    /// The current recipe.
    Recipe,
    /// The current procedure.
    Procedure,
    /// The current unit procedure.
    UnitProcedure,
    /// The current operation.
    Operation,
    /// The current phase.
    Phase,
}

impl BatchRole {
    /// The CSV name of the role.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::BatchId => "batch_id",
            Self::Recipe => "recipe",
            Self::Procedure => "procedure",
            Self::UnitProcedure => "unit_procedure",
            Self::Operation => "operation",
            Self::Phase => "phase",
        }
    }

    /// Parses a CSV name; the empty string is [`BatchRole::None`]. Returns `None` if unknown.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "" | "none" => Some(Self::None),
            "batch_id" => Some(Self::BatchId),
            "recipe" => Some(Self::Recipe),
            "procedure" => Some(Self::Procedure),
            "unit_procedure" => Some(Self::UnitProcedure),
            "operation" => Some(Self::Operation),
            "phase" => Some(Self::Phase),
            _ => None,
        }
    }
}

impl fmt::Display for BatchRole {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

pub use kyubi_core::{EngineeringRange, UnitOfMeasure};

/// What the plant calls one channel. Identified by its device and address, as in `channels.toml`.
#[derive(Debug, Clone, PartialEq)]
pub struct ChannelMapping {
    /// The device's id in `channels.toml`.
    pub device: DeviceId,
    /// The channel's address, as in `channels.toml`.
    pub address: ChannelAddress,
    /// The ISA-95 path; `None` when ISA-95 is not one of the edge's standards.
    pub path: Option<kyubi_core::context::ResolvedContext>,
    /// The original name before it was turned into segments, kept for display.
    pub display_name: Option<String>,
    /// The unit of measure, free text.
    pub uom: Option<UnitOfMeasure>,
    /// The UCUM code of the unit, when given; checked by the import rules.
    pub uom_ucum: Option<String>,
    /// The engineering range.
    pub range: Option<EngineeringRange>,
    /// The ISA-88 role this tag plays for its unit.
    pub batch_role: String,
}

impl ChannelMapping {
    /// The Kokonoe topic of this channel (ADR 0006, 0009): the ISA-95 path when there is one, else
    /// `edge/device/tag`, using an adapter-supplied name or the whole raw address.
    pub fn topic(&self, edge: &crate::log::EdgeId, tag_name: Option<&str>) -> String {
        if let Some(path) = &self.path {
            return path.to_string();
        }
        let address = self.address.as_str();
        let name = tag_name.filter(|name| !name.is_empty()).unwrap_or(address);
        let tag = crate::mapping_suggest::suggest_segment(name).unwrap_or_else(|| "tag".to_owned());
        format!("{}/{}/{}", edge.as_str(), self.device.as_str(), tag)
    }
}

// Boundary for the existing naming suggester; publishers consume only the resolved projection.
impl From<Isa95Path> for kyubi_core::context::ResolvedContext {
    fn from(path: Isa95Path) -> Self {
        use kyubi_core::context::{Level, Path};
        let topic = path.to_string();
        let owner = format!(
            "{}/{}/{}/{}/{}",
            path.enterprise, path.site, path.area, path.unit, path.equipment
        );
        let name = path.signal.to_string();
        Self {
            path: Path::Levels(
                [
                    ("enterprise", path.enterprise),
                    ("site", path.site),
                    ("area", path.area),
                    ("unit", path.unit),
                    ("equipment", path.equipment),
                    ("signal", path.signal),
                ]
                .into_iter()
                .map(|(id, segment)| Level {
                    id: id.into(),
                    segment: segment.to_string(),
                })
                .collect(),
            ),
            topic,
            owner: Some(owner),
            name: Some(name),
            role: None,
            edition: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(s: &str) -> Isa95Segment {
        Isa95Segment::new(s).unwrap()
    }

    #[test]
    fn segment_accepts_the_format() {
        for ok in ["a", "u200", "tk-201", "0", &"a".repeat(64)] {
            assert!(Isa95Segment::new(ok).is_ok(), "{ok}");
        }
    }

    #[test]
    fn segment_rejects_everything_else() {
        for bad in [
            "", "-a", "a-", "TK201", "tk 201", "a/b", "a+", "#", "$sys", "ä", "a.b",
        ] {
            assert!(Isa95Segment::new(bad).is_err(), "{bad}");
        }
        assert!(Isa95Segment::new("a".repeat(65)).is_err());
    }

    #[test]
    fn path_displays_as_a_topic() {
        let p = Isa95Path::new(
            seg("gis"),
            seg("pbg"),
            seg("salts"),
            seg("u200"),
            seg("tk-201"),
            seg("level"),
        );
        assert_eq!(p.to_string(), "gis/pbg/salts/u200/tk-201/level");
        assert_eq!(p.unit().as_str(), "u200");
    }

    #[test]
    fn batch_role_round_trips_and_empty_is_none() {
        for role in [
            BatchRole::None,
            BatchRole::BatchId,
            BatchRole::Recipe,
            BatchRole::Procedure,
            BatchRole::UnitProcedure,
            BatchRole::Operation,
            BatchRole::Phase,
        ] {
            assert_eq!(BatchRole::parse(role.as_str()), Some(role));
        }
        assert_eq!(BatchRole::parse(""), Some(BatchRole::None));
        assert_eq!(BatchRole::parse("Phase"), None);
    }

    #[test]
    fn range_rejects_inverted_and_non_finite() {
        assert!(EngineeringRange::new(0.0, 10.0).is_ok());
        assert!(EngineeringRange::new(5.0, 5.0).is_ok());
        assert!(EngineeringRange::new(50.0, 10.0).is_err());
        assert!(EngineeringRange::new(f64::NAN, 1.0).is_err());
        assert!(EngineeringRange::new(0.0, f64::INFINITY).is_err());
    }

    #[test]
    fn uom_is_one_to_32_characters() {
        assert!(UnitOfMeasure::new("m3/h").is_ok());
        assert!(UnitOfMeasure::new("°C").is_ok());
        assert!(UnitOfMeasure::new("").is_err());
        assert!(UnitOfMeasure::new("x".repeat(33)).is_err());
        assert!(UnitOfMeasure::new("x".repeat(32)).is_ok());
    }
}
