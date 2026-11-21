//! Resolved channel context. Hierarchy and role semantics belong to injected packs.
use crate::{ChannelAddress, DeviceId};

pub use kyubi_core::{EngineeringRange, UnitOfMeasure};

/// What the plant calls one channel. Identified by its device and address, as in `channels.toml`.
#[derive(Debug, Clone, PartialEq)]
pub struct ChannelMapping {
    /// The device's id in `channels.toml`.
    pub device: DeviceId,
    /// The channel's address, as in `channels.toml`.
    pub address: ChannelAddress,
    /// Resolved context; absence retains the exact source address.
    pub path: Option<kyubi_context_contract::context::ResolvedContext>,
    /// The original name before it was turned into segments, kept for display.
    pub display_name: Option<String>,
    /// The unit of measure, free text.
    pub uom: Option<UnitOfMeasure>,
    /// The UCUM code of the unit, when given; checked by the import rules.
    pub uom_ucum: Option<String>,
    /// The engineering range.
    pub range: Option<EngineeringRange>,
    /// The confirmed measure from the selected dictionary, when one is known.
    pub measure: Option<String>,
}

impl ChannelMapping {
    /// Resolved publication path, with the exact source address as fallback.
    pub fn topic(&self, _edge: &crate::EdgeId, _tag_name: Option<&str>) -> String {
        self.path
            .as_ref()
            .map_or_else(|| self.address.to_string(), ToString::to_string)
    }
}
