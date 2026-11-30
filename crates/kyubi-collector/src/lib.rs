//! The collector engine as a library (refactor R1): the run loop and its workers, operations,
//! metrics and state, with the configuration and log readers they use. It takes its log, clock,
//! secret store, record owners and report from outside (`engine_ports`); the program wires it.

/// Adapter names as a site sees them.
pub mod adapter_names;
/// Installed adapters and their registered settings.
pub mod adapter_settings;
/// Records and files encrypted at rest with the site's keys.
pub mod at_rest;
/// What the value profiler says about each tag.
pub mod behaviour;
/// The configured sources and their channels.
pub mod channels;
/// The relations people confirmed between machines, folded into the sealed context.
pub mod context_links;
/// The definitions log: the rules' and outputs' definitions, sealed beside the state.
pub mod definitions_log;
/// The folders a deployed program finds its shipped packs in.
pub mod deploy_folder;
/// One bounded browse of a source (the names reader and the mapping export).
pub mod discovery;
/// What the engine takes from outside (refactor R1).
pub mod engine_ports;
/// Safe file writes and the destination lock, shared by the engine and the commands.
pub mod files;
/// Kokonoe publishing settings.
pub(crate) mod kokonoe_config;
/// When each label took effect, sealed in the definitions log.
pub mod labels_in_force;
/// Language decisions projected onto dictionary concepts.
pub mod language_words;
/// The learning log: what the learning engine was told, sealed beside the state.
pub mod learning_log;
/// Reading the logs: names, latest values and the lines a viewer shows.
pub mod log_view;
/// The stored mapping and its files.
pub mod mapping_bundle;
/// Committing a mapping change under the destination lock.
pub mod mapping_commit;
/// The history of mapping changes and their approvals.
pub mod mapping_history;
/// Watched names folders and imported names.
pub mod names;
/// The selected ontology packs.
pub mod ontology;
/// The operations record of a run (backends, storage, status).
pub mod operations;
/// Run metrics.
pub mod ops_metrics;
/// Reading checked as a whole, each output alone: one output never stops another's change.
pub mod output_checks;
pub mod output_contracts;
/// The output schemas a site's packages are given, from the confirmed mapping.
pub mod output_schemas;
/// The run loop: opens the log, starts the sources and seals until stopped.
pub mod run;
/// Alarms raised during a run.
pub mod run_alarms;
/// Backfill of gaps from sources that keep history.
pub(crate) mod run_backfill;
/// Business submissions sealed during a run.
pub(crate) mod run_business;
/// The free-space reserve around the sealing loop (hole 57).
pub(crate) mod run_disk;
/// History reads for gap recovery.
pub(crate) mod run_history;
/// Delivery to Kokonoe from the sealed log.
pub mod run_kokonoe;
/// Gap recovery planning and records.
pub(crate) mod run_recovery;
/// Reloading the set-up while running.
pub mod run_reload;
/// The source workers.
pub(crate) mod run_sources;
/// Site-wide settings files.
pub(crate) mod schema_settings;
/// The site settings.
pub mod settings;
/// Signed wording storage and dictionary activation.
pub mod site_language;
pub(crate) mod site_settings;
pub mod site_vocabulary;
pub mod source_contracts;
pub(crate) mod source_positions;
/// The state folder beside the configuration.
pub mod state;
/// The collection workspace: configured sources and their edits.
pub mod workspace;

#[cfg(test)]
#[path = "../../../testdata/credential_provider.rs"]
mod credential_tests;

#[cfg(test)]
#[path = "../../kyubi-base/tests/support/context_fixture.rs"]
mod context_fixture;

#[cfg(test)]
#[path = "../../kyubi-context/tests/support/schema.rs"]
mod schema_fixture;

/// Captured report-by-exception policy and durable input accounting.
pub(crate) mod reporting;
