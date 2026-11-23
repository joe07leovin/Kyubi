//! Ask the data: questions over the read sides as one read-only SQL query (`/v1/data/*`).
use crate::{Caller, Digest, Error, JobHandle, ReadBudget};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};

/// One column of a data view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DataColumnView {
    /// Its name in SQL.
    pub name: String,
    /// text, integer or real.
    #[serde(rename = "type")]
    pub kind: String,
    /// What it is.
    pub description: String,
}

/// One view a query may read: a read side as a table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DataTableView {
    /// Its name in SQL.
    pub name: String,
    /// What a row is.
    pub description: String,
    /// Its columns.
    pub columns: Vec<DataColumnView>,
}

/// The views a query may read, and how far one may go.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DataViewsView {
    /// The views.
    pub views: Vec<DataTableView>,
    /// Most rows in an answer.
    pub answer_rows: u64,
    /// Most bytes of an answer.
    pub answer_bytes: u64,
    /// Longest a query may run.
    pub time_ms: u64,
    /// Most rows filled into one view.
    pub view_rows: u64,
}

/// A query to run: one SELECT over the views.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DataQueryRequest {
    /// The query text.
    pub sql: String,
}

/// Where a query is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DataQueryState {
    /// Filling the views or running.
    Running,
    /// Answered.
    Ready,
    /// Not run, or stopped; `refused` says why.
    Refused,
}

/// One value of an answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum DataValue {
    /// No value.
    Null,
    /// A whole number.
    Integer(i64),
    /// A number.
    Real(f64),
    /// Text.
    Text(String),
}

/// How one view a query read was filled.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DataFilledView {
    /// The view.
    pub view: String,
    /// Rows filled.
    pub rows: u64,
    /// False when the read side had more rows than were filled.
    pub complete: bool,
}

/// A query and its answer as it stands.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DataAnswerView {
    /// The query as run.
    pub sql: String,
    /// The SHA-256 of the query text: the access record names it.
    pub digest: Digest,
    /// Running, ready or refused.
    pub state: DataQueryState,
    /// Why it was not run or did not finish.
    pub refused: Option<String>,
    /// Column names.
    pub columns: Vec<String>,
    /// Rows: numbers, text or null.
    pub rows: Vec<Vec<DataValue>>,
    /// `rows` or `bytes` when the answer stops at a limit.
    pub truncated: Option<String>,
    /// How each view it read was filled.
    pub views: Vec<DataFilledView>,
    /// Time since it was asked.
    pub elapsed_ms: u64,
}

/// Questions over the read sides as one read-only SQL query; the same checker for every caller.
#[async_trait]
pub trait DataQuery: Send + Sync {
    /// The views and limits.
    async fn views(&self, caller: &Caller) -> Result<DataViewsView, Error>;
    /// Record the query (who, and its text by digest), then check and run it as engine-owned
    /// work reading the views with the caller's own rights and `budget`.
    async fn run(
        &self,
        caller: &Caller,
        query: DataQueryRequest,
        budget: ReadBudget,
    ) -> Result<JobHandle, Error>;
    /// The answer as it stands; another caller's is not found.
    async fn answer(&self, caller: &Caller, job: &JobHandle) -> Result<DataAnswerView, Error>;
}

/// Drafting a query from a sentence (Ask). The model sees the views' words, never a row; the
/// draft is checked like a typed query and only shown.
#[async_trait]
pub trait AskData: Send + Sync {
    /// Start drafting; the handle is the caller's alone.
    async fn start(
        &self,
        caller: &Caller,
        sentence: crate::AskSentence,
    ) -> Result<JobHandle, Error>;
    /// The draft as it stands (its text is the drafted query).
    async fn draft(
        &self,
        caller: &Caller,
        job: &JobHandle,
    ) -> Result<crate::SchemaDraftView, Error>;
}
