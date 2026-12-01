//! One integration-test executable for this crate: every file under tests/it/ is a module,
//! so the crate links its tests once. A test file is added by declaring it here.
#[path = "it/architecture.rs"]
mod architecture;
#[path = "it/browse.rs"]
mod browse;
#[path = "it/certificate_subject.rs"]
mod certificate_subject;
#[path = "it/history_probe.rs"]
mod history_probe;
#[path = "it/opc_plc.rs"]
mod opc_plc;
#[path = "it/opcua_config.rs"]
mod opcua_config;
#[path = "it/opcua_golden.rs"]
mod opcua_golden;
#[path = "../../../connectors/java-plc4x/tests/host.rs"]
mod package_driver_host;
#[path = "it/read_only.rs"]
mod read_only;
#[path = "it/read_only_session.rs"]
mod read_only_session;
#[path = "it/reconnect.rs"]
mod reconnect;
#[path = "it/runtime_documents.rs"]
mod runtime_documents;
#[path = "it/sdk_limits.rs"]
mod sdk_limits;
#[path = "it/security.rs"]
mod security;
#[path = "it/setup_browse.rs"]
mod setup_browse;
#[path = "it/subscribe.rs"]
mod subscribe;
#[path = "support/mod.rs"]
mod support;
