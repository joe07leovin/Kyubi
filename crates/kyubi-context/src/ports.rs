//! Ports for mapping presentation and reviewed workspace edits.
use kyubi_core::*;

/// Serialises draft rows to CSV bytes (ADR 0019).
///
/// Defined as a port so `kyubi-tui` never imports `kyubi-mapping-csv`.
/// The TUI calls this to get bytes for both the file write (atomic rename) and the applier.
pub trait DraftSave: Send {
    /// Materialize and serialize a session once using the existing CSV writer.
    /// The result binds current statuses, saved/stored bytes, diff and approvals.
    fn serialize(
        &self,
        session: &crate::mapping_review::ReviewSession,
    ) -> Result<crate::mapping_review::SerializedReview, String>;
}

/// Composition boundary for the connection-first workspace. Network discovery
/// runs outside the TUI thread; poll never blocks and cancellation is immediate.
pub trait WorkspaceIo: Send {
    /// Begin loading desired numeric settings without blocking rendering.
    fn start_settings(
        &mut self,
        _edit: Option<kyubi_adapter_contract::configuration::SettingsEdit>,
    ) -> Result<(), String> {
        Err("Settings unavailable".into())
    }
    /// Poll a configuration read or explicitly approved save.
    fn poll_settings(
        &mut self,
    ) -> Option<Result<kyubi_adapter_contract::configuration::SettingsView, String>> {
        None
    }

    /// Installed setup registrations; no vendor dispatch is owned by the UI.
    fn setup_adapters(
        &self,
    ) -> Result<Vec<kyubi_adapter_contract::connection_setup::SetupAdapter>, String> {
        Ok(Vec::new())
    }
    /// Registered component policy owners; this does not advertise installed ingress packages.
    fn component_settings(
        &self,
    ) -> Result<Vec<kyubi_adapter_contract::connection_setup::SetupAdapter>, String> {
        Ok(Vec::new())
    }
    /// Open the captured current policy through its declared owner.
    fn edit_component_settings(
        &mut self,
        _owner: &str,
    ) -> Result<kyubi_adapter_contract::connection_setup::SettingsEditor, String> {
        Err("Component settings are unavailable in this workspace".into())
    }
    /// Take a preloaded, inactive settings-file candidate once. No test/approval is implied.
    fn take_setup_draft(&mut self) -> Option<kyubi_adapter_contract::connection_setup::SetupDraft> {
        None
    }
    /// Start a new setup session, clearing any prior existing-connection target.
    fn reset_setup(&mut self) -> Result<(), String> {
        Ok(())
    }
    /// Existing connection settings and immutable field IDs, supplied by its owner.
    /// The host must enforce those immutable values independently of presentation.
    fn edit_connection_settings(
        &mut self,
        _connection: &crate::DeviceId,
    ) -> Result<
        (
            kyubi_adapter_contract::connection_setup::SetupDraft,
            Vec<String>,
        ),
        String,
    > {
        Err("Settings editing is unavailable for this connection".into())
    }
    /// Open settings for a stable source identity. Unsupported owners fail visibly.
    fn edit_source_settings(
        &mut self,
        _source: &crate::mapping_workspace::SignalKey,
    ) -> Result<kyubi_adapter_contract::connection_setup::SettingsEditor, String> {
        Err("Source settings are unavailable for this adapter".into())
    }
    /// Begin a bounded, read-only test of these exact settings.
    fn start_setup_test(
        &mut self,
        _draft: &kyubi_adapter_contract::connection_setup::SetupDraft,
    ) -> Result<(), String> {
        Err("Adapter setup test unavailable".into())
    }
    /// Nonblocking test completion with structured, redacted details.
    fn poll_setup_test(
        &mut self,
    ) -> Option<Result<kyubi_adapter_contract::connection_setup::SetupReport, String>> {
        None
    }
    /// Review only successfully tested settings, binding the current workspace.
    fn review_setup_action(
        &self,
        _draft: &kyubi_adapter_contract::connection_setup::SetupDraft,
        _action: &str,
    ) -> Result<kyubi_adapter_contract::connection_setup::SetupReview, String> {
        Err("Adapter preparation unavailable".into())
    }
    /// Execute only the exact explicitly reviewed local setup action.
    fn start_setup_action(
        &mut self,
        _draft: &kyubi_adapter_contract::connection_setup::SetupDraft,
        _action: &str,
        _digest: &str,
    ) -> Result<(), String> {
        Err("Adapter preparation unavailable".into())
    }
    /// Poll local preparation independently of read-only connection testing.
    fn poll_setup_action(
        &mut self,
    ) -> Option<Result<kyubi_adapter_contract::connection_setup::SetupReport, String>> {
        None
    }
    /// An explicitly approved local mutation must settle before normal UI quit.
    fn setup_action_busy(&self) -> bool {
        false
    }
    /// Review only successfully tested settings, binding the current workspace.
    fn review_setup(
        &mut self,
        _draft: &kyubi_adapter_contract::connection_setup::SetupDraft,
    ) -> Result<kyubi_adapter_contract::connection_setup::SetupReview, String> {
        Err("Adapter setup review unavailable".into())
    }
    /// Confirm the exact reviewed settings; host rechecks revision and policy.
    fn confirm_setup(
        &mut self,
        _draft: &kyubi_adapter_contract::connection_setup::SetupDraft,
        _digest: &str,
    ) -> Result<String, String> {
        Err("Adapter setup confirmation unavailable".into())
    }
    /// Configured storage paths, available without a filesystem probe.
    fn storage_paths(&self) -> Option<WorkspaceStoragePaths> {
        None
    }
    /// Start a read-only check of the configured WAL filesystem.
    fn start_storage_check(&mut self) -> Result<(), String> {
        Err("Storage check unavailable".into())
    }
    /// Poll without blocking the terminal.
    fn poll_storage_check(&mut self) -> Option<Result<String, String>> {
        None
    }
    /// Start a read-only preview for a proposed source connection.
    fn start_connection_preview(&mut self, _draft: &ConnectionPreviewDraft) -> Result<(), String> {
        Err("Connection preview unavailable".into())
    }
    /// Poll the preview worker without blocking the terminal.
    fn poll_connection_preview(&mut self) -> Option<Result<String, String>> {
        None
    }
    /// Start the workspace's configured read-only business preview.
    fn start_business_preview(&mut self) -> Result<(), String> {
        Err("Business preview unavailable".into())
    }
    /// Poll the business adapter worker without blocking.
    fn poll_business_preview(&mut self) -> Option<Result<String, String>> {
        None
    }
    /// Describe the exact previously previewed delivery configuration.
    fn review_business_delivery(&self) -> Result<String, String> {
        Err("Business delivery is unavailable".into())
    }
    /// Start a single explicitly confirmed read-only traversal.
    fn start_business_delivery(&mut self) -> Result<(), String> {
        Err("Business delivery is unavailable".into())
    }
    /// Poll delivery without blocking the terminal.
    fn poll_business_delivery(&mut self) -> Option<Result<String, String>> {
        None
    }
    /// Save the exact successfully tested connection as a separate proposal.
    fn save_connection_proposal(
        &mut self,
        _draft: &ConnectionPreviewDraft,
    ) -> Result<String, String> {
        Err("Connection proposal saving unavailable".into())
    }
    /// Review the saved proposal against the current workspace.
    fn review_first_connection(
        &self,
        _draft: &ConnectionPreviewDraft,
    ) -> Result<ConnectionReview, String> {
        Err("Connection review unavailable".into())
    }
    /// Confirm the exact reviewed first connection.
    fn confirm_first_connection(
        &mut self,
        _draft: &ConnectionPreviewDraft,
        _digest: &str,
    ) -> Result<String, String> {
        Err("Connection confirmation unavailable".into())
    }
    /// Configured connections; adding/editing credentials remains in config.
    fn connections(&self) -> Vec<crate::mapping_workspace::WorkspaceConnection>;
    /// Resume a retained draft without rebasing its captured bases.
    fn resume(&mut self) -> Result<Option<crate::mapping_workspace::WorkspaceLoad>, String>;
    /// Begin one bounded discovery worker; refresh preserves pending edits.
    fn browse(
        &mut self,
        device: &crate::DeviceId,
        draft: Option<crate::mapping_workspace::MappingWorkspace>,
    ) -> Result<(), String>;
    /// Nonblocking completion, at most one bounded result per discovery.
    fn poll(&mut self) -> Option<Result<crate::mapping_workspace::WorkspaceLoad, String>>;
    /// Cancel current discovery; late completions must be discarded.
    fn cancel(&mut self);
    /// Read the applied model or ontology without changing the workspace.
    fn reference(&self, _kind: WorkspaceReferenceKind) -> Result<WorkspaceReference, String> {
        Err("workspace reference is unavailable".into())
    }
    /// Saved reviewed equipment patterns available in this workspace.
    fn templates(&self) -> Result<Vec<String>, String> {
        Ok(Vec::new())
    }
    /// Capture only reviewed Yes roles; this persists a pattern, not a mapping.
    fn capture_template(
        &mut self,
        _draft: &crate::mapping_workspace::MappingWorkspace,
        _source: &crate::mapping_workspace::SignalKey,
        _name: &str,
    ) -> Result<(), String> {
        Err("equipment templates are unavailable".into())
    }
    /// Build an inspectable target proposal without approving or collecting it.
    fn propose_template(
        &self,
        _draft: &crate::mapping_workspace::MappingWorkspace,
        _target: &crate::mapping_workspace::SignalKey,
        _name: &str,
    ) -> Result<crate::mapping_template::TemplateProposal, String> {
        Err("equipment templates are unavailable".into())
    }
    /// Atomically save the retained draft, checking external modifications.
    fn save(&mut self, draft: &crate::mapping_workspace::MappingWorkspace) -> Result<(), String>;
    /// Validate and preview the whole workspace, including hidden rows.
    fn preview(&self, draft: &crate::mapping_workspace::MappingWorkspace)
    -> Result<String, String>;
    /// Apply via the existing combined revision transaction; require restart.
    fn apply(
        &mut self,
        draft: &crate::mapping_workspace::MappingWorkspace,
    ) -> Result<crate::mapping_workspace::WorkspaceLoad, String>;
}

/// Why a workbook file could not be read or written, in the format's own words.
pub type WorkbookError = Box<dyn std::error::Error + Send + Sync>;

/// A mapping file format beyond the CSV the base reads itself: the base asks for one by file
/// extension, and an installed role supplies it. With none installed, the base says which role
/// the file needs.
pub trait WorkbookFormat: Send + Sync {
    /// The file extension it reads and writes, without the dot (`xlsx`).
    fn extension(&self) -> &str;
    /// Read a workbook's rows, rules and workspace context.
    ///
    /// # Errors
    /// The bytes are not such a workbook, or a cell breaks the schema.
    fn read(
        &self,
        schema: &crate::mapping_schema::MappingSchema,
        bytes: &[u8],
    ) -> Result<crate::mapping_workbook::WorkbookData, WorkbookError>;
    /// Write a workbook with the allowed words behind its drop-downs.
    ///
    /// # Errors
    /// The data cannot be laid out within the presentation limits.
    fn write(
        &self,
        schema: &crate::mapping_schema::MappingSchema,
        data: &crate::mapping_workbook::WorkbookData,
        allowed: &crate::mapping_workbook::AllowedValues,
        policy: kyubi_adapter_contract::configuration::PresentationPolicy,
    ) -> Result<Vec<u8>, WorkbookError>;
}
