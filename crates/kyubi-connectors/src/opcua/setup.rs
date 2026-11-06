//! Native adapter interpretation of declared discovery settings.
use super::config::OpcUaDeviceBuilder;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, num::NonZeroU32};

/// Reviewed discovery options. Missing historical options retain legacy defaults.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetupBrowse {
    /// Discovery starting address, validated by the adapter's node parser.
    pub root: String,
    /// Maximum levels below the root.
    pub max_depth: NonZeroU32,
    /// Maximum nodes visited.
    pub max_nodes: NonZeroU32,
}
impl SetupBrowse {
    /// Decode only adapter-owned keys; never log submitted values on failure.
    pub fn from_settings(settings: &BTreeMap<String, String>) -> Result<Self, String> {
        if settings.keys().any(|key| {
            !matches!(
                key.as_str(),
                "browse_root" | "browse_max_depth" | "browse_max_nodes"
            )
        }) {
            return Err("Unknown OPC UA adapter setting".into());
        }
        let (root, depth, nodes) = super::config::setup_browse_defaults();
        let number = |key: &str, default| {
            settings.get(key).map_or(Ok(default), |value| {
                value
                    .parse::<NonZeroU32>()
                    .map_err(|_| format!("Invalid {key}: use a positive 32-bit integer"))
            })
        };
        let value = Self {
            root: settings.get("browse_root").cloned().unwrap_or(root),
            max_depth: number(
                "browse_max_depth",
                NonZeroU32::new(depth).ok_or("Invalid adapter depth default")?,
            )?,
            max_nodes: number(
                "browse_max_nodes",
                NonZeroU32::new(nodes).ok_or("Invalid adapter node default")?,
            )?,
        };
        value.validate()?;
        Ok(value)
    }
    /// Adapter syntax check, shared by preview and persistence boundaries.
    pub fn validate(&self) -> Result<(), String> {
        self.root
            .parse::<super::NodeAddress>()
            .map(|_| ())
            .map_err(|_| "Invalid browse root: enter an OPC UA node address".into())
    }
    /// Apply the exact reviewed options before the existing device validator runs.
    pub fn apply(&self, builder: OpcUaDeviceBuilder) -> OpcUaDeviceBuilder {
        builder
            .browse_root(&self.root)
            .browse_limits(self.max_depth.get(), self.max_nodes.get())
    }
    /// Labelled details used in operator review, with no transport representation.
    pub fn summary(&self) -> String {
        format!(
            "Browse root: {}; depth: {} levels; node limit: {} nodes",
            self.root, self.max_depth, self.max_nodes
        )
    }
}
