//! Composition of adapter-owned names; unknown adapters retain their exact address.
use std::collections::BTreeMap;
use kyubi_core::{SourceChannel, mapping_rules::RawMappingRow};

type Provider = fn(&str) -> &str;
const PROVIDERS: &[(&str, Provider)] = &[("opcua", kyubi_connectors::opcua::tag_name)];

/// Resolve through the registered adapter, with a neutral raw-address fallback.
pub fn name(channel: &SourceChannel) -> &str {
    PROVIDERS.iter().find(|(id, _)| *id == channel.adapter)
        .map_or(channel.address.as_str(), |(_, provider)| provider(channel.address.as_str()))
}

/// One catalogue snapshot for mapping, diagnostics and exports.
pub struct Names<'a> {
    names: BTreeMap<(&'a str, &'a str), &'a str>,
}
impl<'a> Names<'a> {
    /// Resolve names once rather than scanning the catalogue for every row.
    pub fn new(channels: &'a [SourceChannel]) -> Self {
        Self { names: channels.iter().map(|c| ((c.device.as_str(), c.address.as_str()), name(c))).collect() }
    }
    /// Name an exact source, retaining unknown addresses verbatim.
    pub fn at<'b>(&'b self, device: &str, address: &'b str) -> &'b str {
        self.names.get(&(device, address)).copied().unwrap_or(address)
    }
    /// Supply missing adapter metadata without replacing human browse labels.
    pub fn supply(&self, rows: &mut [RawMappingRow]) {
        for row in rows {
            if row.tag_name.is_empty() {
                row.tag_name = self.at(&row.device, &row.address).to_owned();
            }
        }
    }
}
