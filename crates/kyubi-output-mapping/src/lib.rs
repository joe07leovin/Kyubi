//! Output fit and mapping (docs/designs/output-mapping.md).
//!
//! - **One central schema** ([`Central`]): Kyubi's canonical model, fixed and always present.
//! - **Edge schemas** ([`EdgeSchema`]): every other schema, pack data in one library, usable
//!   inbound or outbound, each a two-way profile to the central schema.
//! - **What an output carries** ([`Target`]): the groups its card accepts and its default edge schema.
//! - **The mapping is the contract** ([`Contract`]): lines from central parts to output fields,
//!   versioned, reviewed, applied and sealed; each batch carries its version.
//! - **Target self-description** ([`Description`]): read from the target where it can describe
//!   itself (information_schema, a REST catalog's classes, a JSON schema).
//! - **Drift** ([`drift`]): checked before each batch; a broken contract pauses only that output.
//! - **Fit** ([`fit`]): takes everything, loses parts, or can't take it.
//! - **What arrived** ([`Arrived`]) and the **schema-only export review** ([`export`]).
//! - **Inbound** ([`Inbound`], [`propose_source`]): a source's names mapped into the central
//!   schema by the same contract, read the other way; a changed shape or a renamed thing waits
//!   unplaced with "contract broken: ...", every other tag keeps flowing.
//!
//! No adapter, field name or limit is in code: the central schema is a shipped file, edge schemas
//! and cards are pack data, limits are `config/output-mapping.toml`.

/// Whether an output's own encoder writes what its edge schema says (hole 47).
pub mod agree;
mod arrived;
mod card;
mod central;
mod contract;
mod describe;
mod drift;
mod edge;
mod export;
mod fit;
mod names;
mod settings;
mod source;
mod view;

pub use arrived::{Arrived, Page};
pub use card::Target;
pub use central::{Central, Group, Part};
pub use contract::{Change, Contract, FormatPin, Line, Proposal, TableLine};
pub use describe::{Description, FieldDesc};
pub use drift::{Break, Gate, Next, drift};
pub use edge::{
    Address, Direction, Discover, EdgeField, EdgeObject, EdgeSchema, EdgeTable, Library,
};
pub use export::{Exported, export};
pub use fit::{Fit, fit};
pub use names::{same_database, taken};
pub use settings::{NameSettings, PreviewSettings, Settings, SourceSettings};
pub use source::{
    Inbound, Placed, Shape, Signed, Sorted, SourceProposal, SourceTag, came_in_name, parts_of,
    propose_source, schema_id,
};
pub use view::{
    Checked, SourceEdit, SourceEditError, contract_view, fit_view, output_view, propose_for,
    shape_of, source_edit, source_proposal, source_tag, source_view, unsigned, with_line,
    with_lines, with_table,
};

/// Why a file, mapping or description was refused, in plain words.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct Refused(pub String);

impl Refused {
    pub(crate) fn new(why: impl Into<String>) -> Self {
        Self(why.into())
    }
}

#[cfg(test)]
mod names_tests;
#[cfg(test)]
mod source_tests;
#[cfg(test)]
mod tests;
