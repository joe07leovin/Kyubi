//! Context schema and mapping behavior, driven by injected data packs.
pub use kyubi_core::*;
/// Naming from how values behave.
pub mod behaviour;
pub mod mapping;
pub mod mapping_asset;
pub mod mapping_confidence;
pub mod mapping_diff;
pub mod mapping_equipment;
pub mod mapping_evidence;
pub mod mapping_history;
pub mod mapping_ontology;
pub mod mapping_prefill;
pub mod mapping_review;
pub mod mapping_revision;
pub mod mapping_rules;
pub mod mapping_schema;
pub mod mapping_suggest;
pub mod mapping_template;
pub mod mapping_workbook;
pub mod mapping_workspace;
pub mod naming_pack;
pub mod ports;
pub use mapping::*;
pub use mapping_rules::{MappingProblem, MappingProblemKind, RawMappingRow};
pub use mapping_schema::{Group, Required};
pub use ports::{DraftSave, WorkspaceIo};
pub mod schema_pack;

pub mod context_mapping;

pub mod custom_schema;

pub mod mapping_export;

#[cfg(test)]
extern crate self as kyubi_context;
#[cfg(test)]
#[path = "../tests/support/schema.rs"]
pub(crate) mod test_schema;

pub mod dictionary_pack;
pub mod pack_files;
pub mod source_names;

pub mod engineering;
/// Declared context projections.
pub mod shape;

/// Dictionary relationships applied to declared shapes.
pub mod shape_rules;
