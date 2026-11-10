//! MQTT adapter for Kokonoe's `KokonoeTransport` port (ADR 0014, ADR 0018).
//!
//! M6 step 1: an ordered broker failover list, connect over plain TCP or
//! TLS per broker, using `rumqttc`. Step 4: QoS 1 publish with packet-id to
//! token correlation, and the publisher ([`KokonoePublisher`], the first
//! `Sink`) with its atomically replaced position file. Step 5: compacted
//! view and retain rule, birth, will and `_status`, failover after N
//! consecutive failures; the port shape is final. Step 7: Sparkplug B
//! ([`SparkplugPublisher`], its own connection, position and bdSeq file;
//! `prost` types in [`sparkplug_proto`]). Step 8: credentials, start-up
//! rename clears, clean-shutdown offline publishes, and the face runners
//! ([`run_json_face`], [`run_sparkplug_face`]) that `kyubi run` spawns.

mod builder;
mod settings;
pub use settings::LegacyMqttSettings;
pub use settings::{DEFAULT_SETTINGS, MqttSettings, MqttSettingsOwner, SETTINGS_DECLARATION};
mod position;
mod publisher;
mod runner;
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
pub use runner::{
    FaceReport, FaceTiming, JsonStart, StateSizes, run_json_face, run_sparkplug_face,
};
pub use sparkplug::{BdSeqFile, SparkplugPublisher};
pub use transport::MqttKokonoeTransport;
