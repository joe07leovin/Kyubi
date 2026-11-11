//! Raw-name fallback for catalogues without adapter-supplied discovery metadata.
use kyubi_context::RawMappingRow;
use kyubi_core::SourceChannel;
use std::collections::BTreeMap;

/// Preserve the complete address when no discovered/approved name was retained.
/// Parsing a protocol's address belongs to its Browse implementation.
pub fn name(channel: &SourceChannel) -> &str {
    channel.address.as_str()
}

/// One catalogue snapshot for mapping, diagnostics and exports.
pub struct Names<'a> {
    names: BTreeMap<(&'a str, &'a str), &'a str>,
}
impl<'a> Names<'a> {
    /// Use original names retained by discovery/export; unknown names still
    /// fall back to the complete address, without interpreting its syntax.
    pub fn from_rows(rows: &'a [RawMappingRow]) -> Self {
        Self {
            names: rows
                .iter()
                .filter(|row| !row.tag_name.is_empty())
                .map(|row| {
                    (
                        (row.device.as_str(), row.address.as_str()),
                        row.tag_name.as_str(),
                    )
                })
                .collect(),
        }
    }
    /// Resolve names once rather than scanning the catalogue for every row.
    pub fn new(channels: &'a [SourceChannel]) -> Self {
        Self {
            names: channels
                .iter()
                .map(|c| ((c.device.as_str(), c.address.as_str()), name(c)))
                .collect(),
        }
    }
    /// Name an exact source, retaining unknown addresses verbatim.
    pub fn at<'b>(&'b self, device: &str, address: &'b str) -> &'b str {
        self.names
            .get(&(device, address))
            .copied()
            .unwrap_or(address)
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
