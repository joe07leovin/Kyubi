//! Capability segregation: possession of Look grants no mutation method.
//! Futures must yield rather than block the caller thread. Cancelling a call
//! cannot cancel already accepted engine-owned work or its audit ownership.
use crate::*;
use async_trait::async_trait;
use kyubi_command_contract::command::CommandRequest;

/// Observational engine access. It must not start workers, append records, resolve
/// credentials, alter cursors or cancel jobs. Apply the supplied response budget.
///
/// ```compile_fail
/// fn read_only(port: &dyn kyubi_engine_api::Look) {
///     // This capability has no mutation method.
///     port.apply();
/// }
/// ```
#[async_trait]
pub trait Look: Send + Sync {
    /// Observe an existing engine view with the caller's identity.
    async fn look(
        &self,
        caller: &Caller,
        query: LookQuery,
        budget: ReadBudget,
    ) -> Result<LookReply, Error>;
}
macro_rules! change_port {
    ($name:ident,$request:ty,$doc:literal $(,$view:ty)?) => {
        #[doc=$doc]
        #[async_trait]
        pub trait $name: Send + Sync {
            $(
                /// Inspect only this group's public, credential-redacted resources.
                async fn inspect(&self,caller:&Caller,resource:$view,budget:ReadBudget)->Result<Page<Artifact>,Error>;
            )?

            /// Review exact intent; engine owns caller/group binding, digest and expiry.
            async fn review(&self, caller: &Caller, change: $request) -> Result<ReviewResult, Error>;
            /// Atomically revalidate and consume the review and required approvals.
            /// Unknown/foreign/expired digests must be refused without a change.
            /// Work and its progress are owned by the engine before returning a handle.
            async fn apply(&self, caller: &Caller, reviewed: Apply) -> Result<JobHandle, Error>;
        }
    };
}
change_port!(
    Run,
    RunChange,
    "Runtime lifecycle changes, separate from every other group."
);
change_port!(
    SetUp,
    SetupChange,
    "Connection, installation, settings and certificate proposals.",
    SetupResource
);
change_port!(
    Context,
    ContextChange,
    "Names, mapping and model proposals; no embedded vocabulary.",
    ContextResource
);
change_port!(
    Act,
    CommandRequest,
    "Commands only through the existing command coordinator/gateway. Review is NOT approval. Apply MUST verify the existing signed policy or independent signers, current state, expiry, limits and readback rules; uncertain commands are never resent. No native driver is exposed."
);
change_port!(
    Writes,
    WriteChangeRequest,
    "Ask for, approve or refuse a write. The change hands the command to the write gateway, which checks every limit, seals the outcome and sends at most once."
);
change_port!(
    MoveData,
    MoveChange,
    "Reviewed export/import/verify jobs; existing logs stay engine-owned."
);
change_port!(
    Schemas,
    SchemaChangeRequest,
    "Schema changes (add, edit, upload, remove), each on the schemas view it was made on."
);
change_port!(
    Rules,
    RuleChangeRequest,
    "Rule changes (pause, resume, send, discard, restore, offer), each on the view it was made on; the person who asked for a version cannot approve it alone."
);
change_port!(
    Learning,
    LearningChangeRequest,
    "Learning changes (train a pack, approve or refuse a model version), each on the learning view it was made on; a model is used by rules only once approved."
);
change_port!(
    AskSetup,
    AskSetupChange,
    "Choosing Ask's provider, on the setup view it was made on; a key goes to the secret store only."
);
change_port!(
    Packages,
    PackagesChange,
    "Installing packages that came with the program, on the packages view they were chosen on; each through the same pinned, reviewed install as every package, as a job with one result per package."
);
/// Bounded text uploads, kept by their SHA-256 in one engine-owned folder with an entry each
/// (who, when, name, digest, size, type) for the document store to take over.
#[async_trait]
pub trait AskUploads: Send + Sync {
    /// Keep one upload after its access record is sealed.
    async fn upload(&self, caller: &Caller, upload: Upload) -> Result<UploadView, Error>;
}
/// Drafting a schema from a sentence; the draft is checked against the model but kept only
/// when a person saves it through the schema change.
#[async_trait]
pub trait AskSchemas: Send + Sync {
    /// Start drafting; the handle is the caller's alone.
    async fn start(&self, caller: &Caller, sentence: AskSentence) -> Result<JobHandle, Error>;
    /// The draft as it stands.
    async fn draft(&self, caller: &Caller, job: &JobHandle) -> Result<SchemaDraftView, Error>;
}
/// Drafting one set-up field's value from a sentence (a field its package declares draftable).
/// The draft is only shown: a person uses it, and the package checks it like a typed value.
#[async_trait]
pub trait AskField: Send + Sync {
    /// Start drafting; the handle is the caller's alone.
    async fn start(&self, caller: &Caller, ask: FieldAsk) -> Result<JobHandle, Error>;
    /// The draft as it stands (its text is the drafted value).
    async fn draft(&self, caller: &Caller, job: &JobHandle) -> Result<SchemaDraftView, Error>;
}
/// The one upload flow for documents (Ask, Model › From drawings, a machine's page,
/// drag-and-drop): the bytes go into the document store; filing is proposed on the document
/// and confirmed through the context review and apply.
#[async_trait]
pub trait Uploads: Send + Sync {
    /// Take one file.
    async fn upload(
        &self,
        caller: &Caller,
        file: DocumentUpload,
    ) -> Result<DocumentUploaded, Error>;
}
/// Shared progress belongs to the engine, not an HTTP connection/session.
#[async_trait]
pub trait Jobs: Send + Sync {
    /// Enforce caller ownership; foreign handles return NotFound.
    async fn progress(&self, caller: &Caller, job: &JobHandle) -> Result<Progress, Error>;
}
/// Immediate, bounded handoff to the engine's audit owner. No disk I/O or waiting
/// may happen in this call. Refuse with AuditUnavailable if it cannot be accepted;
/// the door then fails closed. Engine change implementations must seal accepted
/// change audit/intent before acting. The engine never waits for the door.
pub trait AuditSink: Send + Sync {
    /// Hand off one token/body-free audit entry, without a door buffer.
    fn record(&self, event: Audit) -> Result<(), Error>;
}
/// Drafting a rule from a person's sentence (Ask). A draft never runs: it is shown as cards
/// while the answer streams in, then checked, then kept for approval or discarded.
#[async_trait::async_trait]
pub trait AskRules: Send + Sync {
    /// Start drafting; the handle is the caller's alone.
    async fn start(&self, caller: &Caller, sentence: AskSentence) -> Result<JobHandle, Error>;
    /// The draft as it stands: cards so far, then the checked draft or why there is none.
    async fn draft(&self, caller: &Caller, job: &JobHandle) -> Result<AskDraftView, Error>;
    /// Keep a checked draft for approval (it does not run); a draft still being made, failed
    /// or already kept is refused.
    async fn keep(&self, caller: &Caller, job: &JobHandle) -> Result<AskDraftView, Error>;
}
