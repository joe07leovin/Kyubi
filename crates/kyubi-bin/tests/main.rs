//! One integration-test executable for this crate: every file under tests/it/ is a module,
//! so the crate links its tests once. A test file is added by declaring it here.
#[path = "it/adapter_packages.rs"]
mod adapter_packages;
#[path = "it/command_audit.rs"]
mod command_audit;
#[path = "it/config_workspace_snapshot.rs"]
mod config_workspace_snapshot;
#[path = "it/confined_plc.rs"]
mod confined_plc;
#[path = "it/confined_registers.rs"]
mod confined_registers;
#[path = "it/confined_workbook.rs"]
mod confined_workbook;
#[path = "it/context_schema.rs"]
mod context_schema;
#[path = "it/dictionary_packs.rs"]
mod dictionary_packs;
#[path = "it/first_run_cli.rs"]
mod first_run_cli;
#[path = "it/generate.rs"]
mod generate;
#[path = "it/naming_packs.rs"]
mod naming_packs;
#[path = "it/no_subcommand.rs"]
mod no_subcommand;
#[path = "it/old_site_delivery.rs"]
mod old_site_delivery;
#[path = "it/open_records.rs"]
mod open_records;
#[path = "it/output_agrees.rs"]
mod output_agrees;
#[path = "it/parquet_export.rs"]
mod parquet_export;
#[path = "it/pilot_walk.rs"]
mod pilot_walk;
#[path = "support/runtime_probe.rs"]
mod probe_support;
#[path = "it/profiles.rs"]
mod profiles;
#[path = "it/read_only.rs"]
mod read_only;
#[path = "it/runtime_probe.rs"]
mod runtime_probe;
#[path = "../../kyubi-context/tests/support/schema.rs"]
mod schema_fixture;
#[path = "it/styling.rs"]
mod styling;
#[path = "it/update_cli.rs"]
mod update_cli;
#[path = "it/update_download.rs"]
mod update_download;
#[path = "it/wal_command_audit.rs"]
mod wal_command_audit;
#[path = "it/wal_frame_versions.rs"]
mod wal_frame_versions;
#[path = "it/wal_rules_logs.rs"]
mod wal_rules_logs;
#[path = "it/workspace_cli.rs"]
mod workspace_cli;
