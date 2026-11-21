//! Segregated package capabilities. Factories are shared; sessions are owned.
//! These ports do not launch processes, interpret addresses or own stored records.

/// Invalid neutral discovery metadata.
#[derive(Debug, thiserror::Error)]
pub enum DiscoveryError {
    /// Invalid source address.
    #[error("Invalid discovery address")]
    Address(#[source] kyubi_core::ValueError),
    /// Unknown payload representation.
    #[error("Invalid discovery encoding")]
    Encoding,
    /// Invalid unit metadata.
    #[error("Invalid discovery unit")]
    Unit(#[source] kyubi_core::ValueError),
    /// Invalid engineering range.
    #[error("Invalid discovery range")]
    Range(#[source] kyubi_core::ValueError),
}

use std::{collections::BTreeMap, sync::Arc};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::{
    adapter_source::{WireChannel, WireSample},
    connection_setup::{SetupAdapter, SetupDraft, SetupReport, SetupReview},
    installed_sources::{InstalledConnection, RuntimeProfile},
    operations::LinkObserver,
};
use kyubi_core::{ChannelId, RunId, Source, SourceChannel, SourceError, TimestampMs};

/// Captured connection and exact runtime pin; factories never consult a changing
/// runtime catalogue while opening previously reviewed source settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceDefinition {
    /// Exact settings, channels, package pin and host policy.
    pub connection: InstalledConnection,
    /// Captured runtime profile; absent for native package entries.
    pub runtime_profile: Option<RuntimeProfile>,
    /// Captured local preparation policy, independent of adapter/vendor identity.
    pub security: crate::configuration::SecurityPolicy,
}

/// Exact package invocation scope, also usable for local preparation and
/// component validation without fabricating a configured live source.
#[derive(Debug, Clone)]
pub struct PackageInstance {
    /// Stable local resource/state identity.
    pub id: String,
    /// Independently installed package identity and immutable pin.
    pub adapter: String,
    /// Pinned implementation version.
    pub version: String,
    /// Pinned package digest.
    pub digest: String,
    /// Exact reviewed runtime, absent for a native package.
    pub runtime_profile: Option<RuntimeProfile>,
    /// Explicit process-frame and timing policy.
    pub policy: crate::installed_sources::SourcePolicy,
    /// Explicit local preparation policy.
    pub security: crate::configuration::SecurityPolicy,
}
impl SourceDefinition {
    /// Extract invocation ownership without passing selected channels to setup.
    pub fn instance(&self) -> PackageInstance {
        PackageInstance {
            id: self.connection.id.clone(),
            adapter: self.connection.adapter.clone(),
            version: self.connection.version.clone(),
            digest: self.connection.digest.clone(),
            runtime_profile: self.runtime_profile.clone(),
            policy: self.connection.policy.clone(),
            security: self.security,
        }
    }
}

/// Runtime evidence captured by the engine before opening one owned live session.
pub struct SourceContext {
    /// Last verified sealed position for this ownership, never a separate bookmark.
    pub position: Option<kyubi_core::source_position::SourcePosition>,
    /// Host-captured lifecycle provenance; absent for non-worker reference runs.
    pub lifecycle: Option<kyubi_core::source_lifecycle::SourceLifecycle>,
    /// This engine's run identity.
    pub run: RunId,
    /// Verified sealed observations for the selected ownership epoch.
    pub last_seen: BTreeMap<ChannelId, TimestampMs>,
    /// Connection health, independent of changing values.
    pub observer: Arc<dyn LinkObserver>,
    /// Host-owned log scope for source diagnostics; the package cannot supply it.
    pub log: kyubi_core::LogId,
    /// Existing bounded alarm handoff, shared with other collector sources.
    pub alarms: Arc<dyn kyubi_core::AlarmSink>,
}

impl std::fmt::Debug for SourceContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SourceContext")
            .field("position", &self.position)
            .field("lifecycle", &self.lifecycle)
            .field("run", &self.run)
            .field("last_seen", &self.last_seen)
            .field("log", &self.log)
            .finish_non_exhaustive()
    }
}

/// Live-session factory. The engine supplies provenance and retains its WAL.
pub trait SourceFactory: Send + Sync {
    /// Create a fresh mutable session; this does not open a device connection.
    ///
    /// # Errors
    /// The captured definition cannot create a source session.
    fn source(
        &self,
        definition: &SourceDefinition,
        context: SourceContext,
    ) -> Result<Box<dyn Source>, SourceError>;
}

/// Adapter-supplied discovery metadata, independent of exact channel identity.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiscoveredChannel {
    /// Exact selected-address representation.
    pub channel: WireChannel,
    /// Adapter's source name. Empty means use the complete address.
    pub name: String,
    /// Human browse label; distinct from the source name.
    pub display_name: String,
    /// Adapter-supplied folder/browse path, without inferring an asset hierarchy.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub path: Vec<String>,
    /// Labelled source metadata; core never interprets vendor keys or auto-approves meaning.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub properties: BTreeMap<String, String>,
    /// Optional normalized measurement hints. These remain unapproved source
    /// metadata; an operator must still approve contextual mappings.
    #[serde(default, skip_serializing_if = "DiscoveryHints::is_empty")]
    pub hints: DiscoveryHints,
}

/// Optional source-supplied hints understood independently of vendor attributes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiscoveryHints {
    /// Literal source labels, not inferred context or permission to activate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub names: Option<SourceNames>,
    /// Source's declared equipment/type hint, never an approved ontology class.
    pub parent_type: Option<String>,
    /// Original engineering unit text, interpreted by the existing unit model.
    pub unit: Option<String>,
    /// Inclusive finite engineering range, ordered lower then upper.
    #[serde(default, deserialize_with = "deserialize_range")]
    pub range: Option<[f64; 2]>,
}

// Internally tagged envelopes buffer fields through Serde's Content. With
// serde_json/arbitrary_precision enabled by another consumer, floating numbers
// in that buffer use Number's representation rather than a primitive f64.
// Decode numbers through their own visitor; the public type and wire stay fixed.
fn deserialize_range<'de, D>(deserializer: D) -> Result<Option<[f64; 2]>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let range = Option::<[serde_json::Number; 2]>::deserialize(deserializer)?;
    range
        .map(|[min, max]| {
            let finite = |number: serde_json::Number| {
                number
                    .as_f64()
                    .filter(|value| value.is_finite())
                    .ok_or_else(|| serde::de::Error::custom("Invalid discovery range number"))
            };
            Ok([finite(min)?, finite(max)?])
        })
        .transpose()
}
impl DiscoveryHints {
    /// Empty hints add no wire fields for adapters that cannot provide them.
    pub fn is_empty(&self) -> bool {
        self.names.is_none()
            && self.parent_type.is_none()
            && self.unit.is_none()
            && self.range.is_none()
    }
    /// Refuse malformed generic metadata; protocol interpretation stays adapter-owned.
    ///
    /// # Errors
    /// The unit or engineering range is invalid.
    pub fn validate(&self) -> Result<(), DiscoveryError> {
        if let Some(unit) = &self.unit {
            kyubi_core::UnitOfMeasure::new(unit.clone()).map_err(DiscoveryError::Unit)?;
        }
        if let Some([min, max]) = self.range {
            kyubi_core::EngineeringRange::new(min, max).map_err(DiscoveryError::Range)?;
        }
        Ok(())
    }
}
/// Source-authored metadata. Absence stays absent; no semantics are inferred.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SourceNames {
    /// Exact comment or documentation text.
    pub comment: Option<String>,
    /// Exact declared source type, without converting it into an ontology kind.
    pub data_type: Option<String>,
    /// Source unit text, including unfamiliar units.
    pub unit: Option<String>,
    /// Exact source scaling expression, never executed.
    pub scaling: Option<String>,
    /// Explicit source classification only; access permissions are not a sort.
    pub sort: Option<String>,
    /// Program block or screen that supplies the label.
    pub origin: Option<String>,
}

/// A resource omitted from readable channels, without fabricating a channel or
/// asking the engine to interpret native status codes/address syntax.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BrowseIssue {
    /// Exact resource label supplied by the adapter, even if not addressable.
    pub resource: String,
    /// Canonical address only when the adapter can identify a resource to map.
    pub address: Option<String>,
    /// Adapter-rendered reason, retained as evidence rather than a host enum.
    pub reason: String,
}

/// One bounded discovery page; cursors belong exclusively to the adapter.
#[derive(Debug)]
pub struct BrowsePage {
    /// Device-scoped admitted channels and their independently supplied names.
    pub channels: Vec<(SourceChannel, DiscoveredChannel)>,
    /// Resources that could not be listed/read, within the same page budgets.
    pub issues: Vec<BrowseIssue>,
    /// None finishes this traversal.
    pub next: Option<String>,
    /// True only when the traversal ended without an adapter/server discovery limit.
    pub complete: bool,
}

/// An owned discovery session; it shares no mutable live session.
#[async_trait]
pub trait Browse: Send {
    /// Fetch one page using the captured admission limits.
    ///
    /// # Errors
    /// The cursor or response is invalid, or the discovery session fails.
    async fn page(&mut self, cursor: Option<String>) -> Result<BrowsePage, SourceError>;
    /// Explicitly release the session, propagating close failures.
    ///
    /// # Errors
    /// The adapter cannot close the session cleanly.
    async fn close(&mut self) -> Result<(), SourceError>;
}

/// Discovery consumers need only this factory capability.
#[async_trait]
pub trait BrowseFactory: Send + Sync {
    /// Open an independent discovery session, with no selected live intake.
    ///
    /// # Errors
    /// The captured definition cannot open an independent discovery session.
    async fn browse(&self, definition: &SourceDefinition) -> Result<Box<dyn Browse>, SourceError>;
}

/// A half-open historical request, bounded in values by the captured source policy.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HistoryQuery {
    /// One exact selected channel.
    pub channel: WireChannel,
    /// Included source-time millisecond.
    pub start_ms: i64,
    /// Excluded source-time millisecond.
    pub end_ms: i64,
    /// Adapter-owned continuation from the preceding page.
    pub cursor: Option<String>,
}

/// Historical eligibility is explicit; empty data alone never closes a gap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HistoryEligibility {
    /// Adapter checked the selected resource and can read its history.
    Supported,
    /// Adapter checked the selected resource and cannot read its history.
    Unsupported,
    /// Eligibility could not be established; the engine must leave the gap open.
    Unknown,
}

/// A bounded history response. The engine seals values before recovery evidence.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HistoryPage {
    /// Checked eligibility of this request's resource.
    pub eligibility: HistoryEligibility,
    /// Exact original values, not host-coerced scalars.
    pub samples: Vec<WireSample>,
    /// None ends this request's traversal.
    pub next: Option<String>,
    /// Whether the adapter attests that the requested span is fully covered.
    pub complete: bool,
}

/// Owned historical session; it never reads or writes the engine's WAL.
#[async_trait]
pub trait History: Send {
    /// Read a single bounded page of the requested half-open span.
    ///
    /// # Errors
    /// The query or returned history is invalid, or the history session fails.
    async fn read(&mut self, query: HistoryQuery) -> Result<HistoryPage, SourceError>;
    /// Explicitly release this independent session.
    ///
    /// # Errors
    /// The adapter cannot close the session cleanly.
    async fn close(&mut self) -> Result<(), SourceError>;
}

/// Recovery depends on historical access, never a concrete driver.
#[async_trait]
pub trait HistoryFactory: Send + Sync {
    /// Open a separate historical session for this captured configuration.
    ///
    /// # Errors
    /// The captured definition cannot open an independent history session.
    async fn history(&self, definition: &SourceDefinition)
    -> Result<Box<dyn History>, SourceError>;
}

/// Review context supplied by the engine, not fabricated by the package.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetupContext {
    /// Stable connection identity.
    pub connection: String,
    /// Actor requesting the action.
    pub actor: String,
    /// Exact configuration/revision digest bound to the review.
    pub configuration: String,
    /// Host observation time, milliseconds since the Unix epoch.
    pub now_ms: i64,
}

/// An owned settings/preparation session, isolated from live collection.
#[async_trait]
pub trait Setup: Send {
    /// Declared fields and actions; declarations alone grant no trust or activation.
    fn declaration(&self) -> &SetupAdapter;
    /// Optional independently declared read options for a selected channel.
    fn channel_declaration(&self) -> Option<&SetupAdapter>;
    /// Perform the adapter's read-only validation/test of these settings.
    ///
    /// # Errors
    /// The settings are invalid or the adapter cannot validate them.
    async fn validate(&mut self, settings: SetupDraft) -> Result<SetupReport, SourceError>;
    /// Review an exact declared preparation action without executing it.
    ///
    /// # Errors
    /// The action or settings are invalid or preparation review fails.
    async fn review(
        &mut self,
        settings: SetupDraft,
        action: String,
        context: SetupContext,
    ) -> Result<SetupReview, SourceError>;
    /// Execute only the independently confirmed review, with its original context.
    ///
    /// # Errors
    /// The review binding is invalid or the confirmed preparation action fails.
    async fn confirm(
        &mut self,
        settings: SetupDraft,
        action: String,
        context: SetupContext,
        digest: String,
    ) -> Result<SetupReport, SourceError>;
    /// Explicitly release this independent session.
    ///
    /// # Errors
    /// The adapter cannot close the session cleanly.
    async fn close(&mut self) -> Result<(), SourceError>;
}

/// Settings consumers only need the package setup factory.
#[async_trait]
pub trait SetupFactory: Send + Sync {
    /// Open a preparation session without connecting or granting trust.
    ///
    /// # Errors
    /// The captured package cannot open a preparation session.
    async fn setup(&self, instance: &PackageInstance) -> Result<Box<dyn Setup>, SourceError>;
}
