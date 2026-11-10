//! The OPC UA source (ADR 0008, 0011).
//!
//! Built step by step in milestone M2. So far: configuration, node
//! addresses by namespace URI, mapping values to readings, the
//! read-only session, browsing, subscriptions, and the source itself
//! (reconnects, gaps, the stall watchdog, shutdown).

mod backfill;
mod backfill_hub;
mod backoff;
mod browse;
mod certificate;
mod certificate_subject;
pub use certificate_subject::CertificateSubject;
mod security_profile;
mod setup;
mod source_setup;
pub use security_profile::OpcUaCertificateProfile;
pub use setup::{SetupBrowse, SetupOptions, SetupTuning};
pub use source_setup::{SOURCE_SETUP_DECLARATION, SourceReadSettings};
mod config;
mod history;
mod history_pages;
mod owned_session;
pub mod package;
mod package_browse;
mod package_history;
mod package_live;
mod package_settings;
pub use package_browse::PackageBrowse;
pub use package_history::PackageHistory;
mod history_policy;
pub use history_policy::HistoryReadPolicy;
mod sdk_limits;
pub use sdk_limits::SdkLimits;
mod read_limits;
pub use read_limits::ReadLimits;
mod history_support;
mod insecure;
mod mapping;
mod node;
mod properties;
mod queue;
mod session;
mod source;
mod subscription;
mod transport;

pub use backfill::{
    BackfillChannel, BackfillJob, BackfillOutput, BackfillSettings, BackfillWorker, HistoryReader,
    HistorySupportLookup, LiveLoad, StoredReadings,
};
pub use backfill_hub::BackfillHub;
pub use browse::{
    BrowseError, BrowseOptions, BrowseReport, BrowsedVariable, LimitReached, SkipReason, Skipped,
    ValueRank, browse,
};
pub use certificate::{
    CertificateError, ClientCertificate, DEFAULT_VALIDITY_DAYS, EXPIRY_WARNING,
    ServerCertificateDetails, application_uri, create_client_certificate,
    inspect_server_certificate, read_client_certificate,
};
pub use config::{
    Browse, ConfigError, ConfigWarning, DELIVERY_QUEUE_FLOOR, DELIVERY_QUEUE_MARGIN,
    DeliveryQueuePolicy, DeliveryQueueSize, EndpointUrl, Identity, InsecureAcknowledged, Jitter,
    MAX_KEEP_ALIVE_COUNT, MIN_DEAD_SESSION_MS, MIN_LIFETIME_COUNT, OpcUaChannel, OpcUaConfig,
    OpcUaDevice, OpcUaDeviceBuilder, OpcUaSection, PasswordSource, Policy, PolicyChoice, Problem,
    QUEUE_SIZE_CAP, QueueSizeOrigin, Reconnect, Security, Timeouts, delivery_queue_minimum,
    queue_size_for, values_per_publish,
};
pub use history::{HistoryEnd, HistoryError, RawHistory, RawHistoryQuery};
pub use history_support::{HistoryCapabilities, classify as classify_history_support};
pub use insecure::{StaleFolders, remove_stale_insecure_folders};
pub use mapping::{Mapped, MappingError, Received, map_data_value};
pub use node::{
    Identifier, Namespace, Namespaces, NodeAddress, NodeAddressError, STANDARD_NAMESPACE_URI,
    UnaddressableNode, UnknownNamespace,
};
pub use properties::{EngineeringProperties, read_properties};
pub use queue::OverflowCounters;
pub use session::{
    HistoryHandle, MonitoredItemId, ReadOnlySession, SessionError, SessionEvents, SubscriptionId,
    SubscriptionSettings, verify_server_certificate,
};
pub use source::OpcUaSource;
pub use subscription::{DeviceSubscription, RejectedChannel, Rejection};

/// Adapter-owned declaration; the host parses it with its bounded descriptor adapter.
/// This metadata grants neither trust nor permission to activate a connection.
pub const SETUP_DECLARATION: &str =
    include_str!(concat!(env!("OUT_DIR"), "/connection_declaration.toml"));

/// Adapter-owned tag name; the caller retains the complete canonical address.
pub fn tag_name(address: &str) -> &str {
    address.rsplit_once("s=").map_or(address, |(_, name)| name)
}

pub use certificate::client_identity_ready;
mod discovery_projection;
pub use discovery_projection::discovery_projection;

#[cfg(test)]
mod tag_name_tests {
    #[test]
    fn extracts_string_identifier_and_keeps_other_addresses() {
        assert_eq!(super::tag_name("nsu=plant;s=Pump.Speed"), "Pump.Speed");
        assert_eq!(super::tag_name("i=85"), "i=85");
    }
}
