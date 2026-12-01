//! One integration-test executable for this crate: every file under tests/it/ is a module,
//! so the crate links its tests once. A test file is added by declaring it here.
#[path = "it/capabilities.rs"]
mod capabilities;
#[path = "it/context_links.rs"]
mod context_links;
#[path = "it/context_tables.rs"]
mod context_tables;
#[path = "it/credential_metadata.rs"]
mod credential_metadata;
#[path = "it/current_tables.rs"]
mod current_tables;
#[path = "it/edge_agrees.rs"]
mod edge_agrees;
#[path = "it/layout_choice.rs"]
mod layout_choice;
#[path = "it/named_tables.rs"]
mod named_tables;
#[path = "it/site_mapping.rs"]
mod site_mapping;
