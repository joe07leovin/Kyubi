//! The adapter contract: what a source, sink, write or business package and the host that runs
//! it agree on (declarations, capabilities, sessions, setup, versions, configuration and
//! operations evidence, the delivery position and submitted-entity primitives). Moved from
//! kyubi-core unchanged (core split, 3d); it depends on the core and the credentials leaf.

pub mod adapter;
pub mod adapter_capabilities;
pub mod adapter_scan;
pub mod adapter_sink;
pub mod adapter_source;
/// Package-owned version compatibility, independent of protocol identities.
pub mod adapter_versions;
pub mod adapter_write;
pub mod configuration;
pub mod connection_setup;
/// Package-declared physical device identity from captured settings.
pub mod device_identity;
pub mod discovery;
/// Host pacing and failure controls, independent of installed protocols.
pub mod fault_control;
pub mod inspect;
pub mod installed_sources;
mod kokonoe_position;
pub mod operations;
pub mod runtime_config;
pub mod sample_reading;
/// Identity and delivery primitives of submitted entities, shared by adapters and hosts.
pub mod submission;

pub use kokonoe_position::{
    AckTracker, KokonoePosition, OutOfOrder, POSITION_LEN, POSITION_MAGIC, POSITION_VERSION,
    PositionError,
};

/// The owners of this crate's kinds (the runtime configuration audit), for a reader built by the
/// composition root.
pub fn owners() -> Vec<Box<dyn kyubi_core::KindOwner>> {
    vec![kyubi_core::kinds::owner::<
        runtime_config::RuntimeConfigChange,
    >()]
}
