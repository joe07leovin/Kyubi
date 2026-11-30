//! Custom schemas on the engine API: the site's schemas, a schema's names (each with its one
//! signal), one signal in every schema, and the change that adds, edits or removes a schema.
use crate::{Digest, Page, SignalRef};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SchemaSummary {
    pub id: String,
    /// What people call it.
    pub title: String,
    /// The name template, `{field}` slots over the model.
    pub template: String,
    /// Confirmed signals it names; None when it cannot name them all.
    pub signals: Option<u64>,
    /// The outputs that send in it.
    pub outputs: Vec<String>,
    /// Why it cannot name every signal, when it cannot.
    pub problem: Option<String>,
}

/// The site's schemas, with the digest a change must be made on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SchemasView {
    /// Digest of the schemas folder and settings this was read from.
    pub view: Digest,
    /// The schemas, by id.
    pub items: Vec<SchemaSummary>,
}

/// One name of a schema and the one signal it means.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SchemaName {
    pub name: String,
    pub signal: SignalRef,
}

/// A schema and a page of its names, in name order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SchemaNamesView {
    pub schema: SchemaSummary,
    /// Its schema file, as text.
    pub text: String,
    pub page: Page<SchemaName>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignalName {
    pub schema: String,
    /// The name; None when the schema cannot name it.
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignalNamesView {
    pub signal: SignalRef,
    pub names: Vec<SignalName>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "change", rename_all = "snake_case", deny_unknown_fields)]
pub enum SchemaChange {
    /// Add it, or replace it: the schema file's text (typed, uploaded or drafted by Ask).
    Put {
        /// The schema file, TOML.
        text: String,
    },
    /// Remove it; refused while an output sends in it.
    Remove {},
}

/// A change to one schema, made on the view it was read from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SchemaChangeRequest {
    /// The schema (`id`) and the schemas view's digest; a stale view is refused.
    pub candidate: crate::Artifact,
    pub change: SchemaChange,
}

/// A schema drafted from a sentence: never kept by itself; a person saves it through the
/// schema change (put) like a typed one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SchemaDraftView {
    pub sentence: String,
    /// Drafting, ready (checked) or failed (`problem` says why).
    pub state: crate::AskState,
    /// The checked schema file's text, when ready.
    pub text: Option<String>,
    pub provider: Option<String>,
    /// Time since the sentence was asked.
    pub elapsed_ms: u64,
    /// Why there is no checked draft.
    pub problem: Option<String>,
}
