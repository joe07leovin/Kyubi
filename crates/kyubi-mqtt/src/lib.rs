//! Installed Kokonoe MQTT JSON and Sparkplug B publishing packages.
//!
//! [`package::Package`] owns protocol lifecycle and bounded restart evidence.
//! The package executable supplies [`MqttKokonoeTransport`]; the collector
//! communicates only through the shared sealed-delivery process contract.

mod builder;
mod settings;
pub use settings::LegacyMqttSettings;
pub use settings::{DEFAULT_SETTINGS, MqttSettings, MqttSettingsOwner, SETTINGS_DECLARATION};
mod position;
mod publisher;
mod sparkplug;
pub mod sparkplug_proto;
mod transport;

pub use builder::DEFAULT_FAILOVER_AFTER;
pub use builder::{Credentials, MqttKokonoeTransportBuilder, TlsOptions};
pub use position::{PositionFile, PositionLoad};
pub use publisher::{
    KokonoeEncoder, KokonoePublisher, MAX_ACK_TIMEOUT, MAX_WINDOW, MIN_ACK_TIMEOUT,
    OutgoingMessage, PublisherConfig, PublisherConfigError,
};
pub use sparkplug::{BdSeqFile, RebirthRequest, RebirthRequests, SparkplugPublisher};
pub use transport::MqttKokonoeTransport;

pub mod kokonoe_payload;
pub mod kokonoe_projection;
pub mod kokonoe_sparkplug;
pub mod kokonoe_template;
pub mod kokonoe_topic;
pub mod kokonoe_transport;
pub mod kokonoe_view;
pub use kokonoe_payload::{
    KokonoeMessage, Latest, MappingVersion, MessageKind, Origin, PayloadContext, replaces_latest,
    status_json,
};
pub use kokonoe_projection::{KokonoeProjection, Projected, Projection};
pub use kokonoe_sparkplug::{
    BdSeq, MetricDef, SparkplugError, SparkplugFace, SparkplugId, SparkplugMap, SparkplugMessage,
    SparkplugPoint,
};
pub use kokonoe_topic::{PointPath, Topic, TopicError, TopicMap, TopicRoot, TopicTree};
pub use kokonoe_transport::{BrokerAddr, PublishToken};
pub use kokonoe_view::{CompactedView, ViewEntry};
mod port;
pub use port::{KokonoeTransport, KokonoeTransportError};

/// Installed delivery package lifecycle and declarations.
pub mod package;

mod cache;

mod selection;

#[cfg(test)]
#[path = "../../kyubi-context/tests/support/schema.rs"]
mod schema_fixture;

pub mod layout;

/// Read-only source role over the same connection and codec code.
pub mod source;
