//! Adapter-declared setup models shared by terminal, CLI and future web clients.
//! Declarations confer no network, credential or activation permission.
use std::collections::BTreeMap;

/// One setting requested by an installed adapter. Secret values are never input
/// here: credentials are references resolved by the host outside presentation.
#[derive(Debug, Clone)]
pub struct SetupField {
    /// Stable machine identifier, independent of the display label.
    pub id: String,
    /// Operator-facing setting name.
    pub label: String,
    /// Instructions, including required reference semantics.
    pub help: String,
    /// Whether an empty value is invalid.
    pub required: bool,
    /// Explicit input byte limit supplied by the adapter declaration.
    pub max_bytes: std::num::NonZeroUsize,
}
/// Installed adapter's setup schema. Only working host registrations are listed.
#[derive(Debug, Clone)]
pub struct SetupAdapter {
    /// Stable dispatch identity, not a protocol enum owned by the UI.
    pub id: String,
    /// Human-readable adapter name.
    pub label: String,
    /// Actual supported scope and limitations.
    pub description: String,
    /// Ordered settings displayed by the shared form.
    pub fields: Vec<SetupField>,
    /// Explicit host-reviewed setup operations; the renderer does not dispatch vendors.
    pub actions: Vec<SetupAction>,
}
/// Adapter-declared local preparation or trust-review operation.
#[derive(Debug, Clone)]
pub struct SetupAction {
    /// Stable host dispatch identifier.
    pub id: String,
    /// Operator-facing action name.
    pub label: String,
}
/// Exact proposed settings. No executable configuration or credential values.
#[derive(Clone, PartialEq, Eq)]
pub struct SetupDraft {
    /// Installed adapter identity.
    pub adapter: String,
    /// Settings keyed by machine identity, never by display order.
    pub values: BTreeMap<String, String>,
}
impl std::fmt::Debug for SetupDraft {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SetupDraft")
            .field("adapter", &self.adapter)
            .finish_non_exhaustive()
    }
}
/// Structured result: render labelled rows rather than raw configuration/JSON.
#[derive(Debug, Clone)]
pub struct SetupReport {
    /// Short outcome description.
    pub summary: String,
    /// Readable labelled details; never credentials or raw payloads.
    pub details: Vec<(String, String)>,
}
/// Host-generated review binding the exact settings and current workspace.
#[derive(Debug, Clone)]
pub struct SetupReview {
    /// Opaque compare-and-swap binding; presentation must not recreate it.
    pub digest: String,
    /// Structured proposed changes and honest activation scope.
    pub report: SetupReport,
}
impl SetupAdapter {
    /// Validate declarations before presenting editable fields.
    pub fn validate(&self) -> Result<(), &'static str> {
        fn identifier(value: &str) -> bool {
            !value.is_empty()
                && value
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        }
        let mut names = std::collections::BTreeSet::new();
        let mut actions = std::collections::BTreeSet::new();
        if !identifier(&self.id)
            || self.label.trim().is_empty()
            || self.fields.is_empty()
            || self.fields.iter().any(|field| {
                !identifier(&field.id) || field.label.trim().is_empty() || !names.insert(&field.id)
            })
            || self.actions.iter().any(|action| {
                !identifier(&action.id)
                    || action.label.trim().is_empty()
                    || !actions.insert(&action.id)
            })
        {
            return Err("Invalid adapter setup declaration");
        }
        Ok(())
    }
    /// Local required/byte checks. Host adapters still validate types/policy.
    pub fn validate_draft(&self, draft: &SetupDraft) -> Result<(), &'static str> {
        self.validate()?;
        if draft.adapter != self.id
            || draft.values.len() != self.fields.len()
            || self.fields.iter().any(|field| {
                draft.values.get(&field.id).is_none_or(|value| {
                    (field.required && value.trim().is_empty())
                        || value.len() > field.max_bytes.get()
                        || value.chars().any(char::is_control)
                })
            })
        {
            return Err("Complete the required settings within their input limits");
        }
        Ok(())
    }
}
