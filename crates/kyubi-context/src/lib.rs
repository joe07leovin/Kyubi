//! Context schema and mapping behavior, driven by injected data packs.
use kyubi_core::*;
/// Naming from how values behave.
pub mod behaviour;
mod language_fold;
pub use language_fold::{Fold, ScriptMixes, fold, folds_to_nothing};
pub mod kind_proposals;
pub mod mapping;
pub mod mapping_asset;
pub mod mapping_confidence;
pub mod mapping_diff;
pub mod mapping_equipment;
pub mod mapping_evidence;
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
/// When a label came into force, as a sealed record.
pub mod label_record;
/// A group of tag names confirmed in one step, as a sealed record.
pub mod names_confirmed;
/// Custom schema versions as sealed records.
pub mod schema_record;

/// The owners of this crate's record kinds, for a reader built by the composition root.
pub fn owners() -> Vec<Box<dyn kyubi_core::KindOwner>> {
    vec![
        kyubi_core::kinds::owner::<schema_record::SchemaDefinition>(),
        kyubi_core::kinds::owner::<names_confirmed::NamesConfirmed>(),
        kyubi_core::kinds::owner::<label_record::LabelInForce>(),
    ]
}

pub mod mapping_export;

#[cfg(test)]
extern crate self as kyubi_context;
#[cfg(test)]
#[path = "../tests/support/schema.rs"]
pub(crate) mod test_schema;

mod dictionary_ids;
pub mod dictionary_pack;
pub mod pack_files;
pub mod source_names;

pub mod engineering;
/// Declared context projections.
pub mod shape;

/// Dictionary relationships applied to declared shapes.
pub mod shape_rules;
pub mod site_template;
