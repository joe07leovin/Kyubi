//! Neutral discovery projection used by mapping clients. Source hints are never
//! approval of an asset, hierarchy, ontology or collection change.
use crate::adapter_capabilities::{BrowseIssue, DiscoveredChannel, DiscoveryError};
use kyubi_core::{ChannelAddress, EngineeringRange, PayloadEncoding, UnitOfMeasure};

/// One addressable resource and its independently supplied name/path hints.
#[derive(Debug, Clone)]
pub struct BrowseVariable {
    /// Optional exact source-authored metadata carried through Browse.
    pub names: Option<crate::adapter_capabilities::SourceNames>,
    /// Exact adapter-canonical address; clients never parse its native syntax.
    pub node: String,
    /// Original source name; use the complete address when absent.
    pub name: String,
    /// Original display label, distinct from contextual mapping.
    pub display_name: String,
    /// Source browse folders, without inferring a company hierarchy.
    pub path: Vec<String>,
    /// Optional unapproved source type hint.
    pub parent_type: Option<String>,
    /// Lossless representation declared by the adapter.
    pub suggested: PayloadEncoding,
}
/// Normalized measurement metadata, separate from a mapping decision.
#[derive(Debug, Clone)]
pub struct EngineeringProperties {
    /// Original engineering unit, if supplied and valid.
    pub unit: Option<UnitOfMeasure>,
    /// Original finite range, if supplied and valid.
    pub range: Option<EngineeringRange>,
}
/// Captured discovery evidence; absence can prove removal only when complete.
#[derive(Debug, Clone)]
pub struct BrowseSnapshot {
    /// Source-defined scope label, or the connection identity.
    pub root: String,
    /// Addressable readable resources.
    pub variables: Vec<BrowseVariable>,
    /// Resources counted by this projection, not an inferred device tag total.
    pub nodes_found: usize,
    /// Reasons the snapshot cannot attest complete coverage.
    pub limits_reached: Vec<String>,
    /// Explicit omitted resources/reasons; these are never fabricated readings.
    pub skipped: Vec<BrowseIssue>,
}
impl BrowseVariable {
    /// Convert validated portable metadata without interpreting protocol keys.
    ///
    /// # Errors
    /// The discovered address, encoding, unit or engineering range is invalid.
    pub fn from_discovered(
        named: DiscoveredChannel,
    ) -> Result<(Self, EngineeringProperties), DiscoveryError> {
        named.hints.validate()?;
        let address =
            ChannelAddress::new(&named.channel.address).map_err(DiscoveryError::Address)?;
        let suggested =
            PayloadEncoding::from_name(&named.channel.encoding).ok_or(DiscoveryError::Encoding)?;
        let unit = named
            .hints
            .unit
            .map(UnitOfMeasure::new)
            .transpose()
            .map_err(DiscoveryError::Unit)?;
        let range = named
            .hints
            .range
            .map(|[min, max]| EngineeringRange::new(min, max))
            .transpose()
            .map_err(DiscoveryError::Range)?;
        Ok((
            Self {
                names: named.hints.names,
                name: if named.name.is_empty() {
                    address.to_string()
                } else {
                    named.name
                },
                display_name: if named.display_name.is_empty() {
                    named
                        .path
                        .last()
                        .cloned()
                        .unwrap_or_else(|| address.to_string())
                } else {
                    named.display_name
                },
                node: address.to_string(),
                path: named.path,
                parent_type: named.hints.parent_type,
                suggested,
            },
            EngineeringProperties { unit, range },
        ))
    }
}
