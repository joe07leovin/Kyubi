//! Adapter-declared setup models shared by terminal, CLI and future web clients.
//! Declarations confer no network, credential or activation permission.

/// Setup declaration, draft, or settings-owner failure.
#[derive(thiserror::Error)]
pub enum SetupError {
    /// The setup declaration is invalid.
    #[error("{0}")]
    Declaration(&'static str),
    /// The draft has a foreign identity or an incorrect field set.
    #[error("Unknown adapter or missing/unknown setting; reload its declaration")]
    Draft,
    /// A field is missing or violates its declared constraint; no value is echoed.
    #[error("{label}: {reason}")]
    Field {
        /// Declared human-readable field label.
        label: String,
        /// Fixed validation cause.
        reason: &'static str,
    },
    /// A settings owner refused an operation with its existing diagnostic.
    #[error("{0}")]
    Refused(String),
    /// An owner operation failed with an underlying error.
    #[error("{message}")]
    Failed {
        /// Existing operator-facing diagnostic.
        message: String,
        /// Original failure retained for error traversal.
        #[source]
        source: kyubi_core::AdapterError,
    },
}

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Version of the setup descriptor, independent of a transport or plugin ABI.
pub const DECLARATION_VERSION: u32 = 1;

/// A serializable adapter-owned form, not permission to install or execute code.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetupDeclaration {
    /// Exact descriptor format version.
    pub format_version: u32,
    /// Independently identified implementation and its requirements.
    pub adapter: SetupAdapter,
}
impl SetupDeclaration {
    /// Refuse unsupported versions before rendering settings.
    ///
    /// # Errors
    /// The declaration version is unsupported.
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.format_version != DECLARATION_VERSION {
            return Err("Unsupported adapter declaration version");
        }
        self.adapter.validate()
    }
}

/// Generic setting types. Protocol constraints remain the adapter's responsibility.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum SetupValueKind {
    /// Bounded single-line text, with adapter-owned semantic validation.
    #[default]
    Text,
    /// Absolute base URI without user information, query or fragment.
    /// Scheme, reachability, identity and trust checks remain adapter-owned.
    Endpoint,
    /// A whole non-negative value with declared inclusive bounds and units.
    Unsigned {
        /// Inclusive lower bound.
        min: u64,
        /// Inclusive upper bound.
        max: u64,
        /// Declared measurement unit shown with the bounds.
        unit: String,
    },
    /// A finite decimal value with declared inclusive bounds and units.
    Decimal {
        /// Inclusive finite lower bound.
        min: f64,
        /// Inclusive finite upper bound.
        max: f64,
        /// Declared measurement unit shown with the bounds.
        unit: String,
    },
    /// An explicit on/off value.
    Boolean,
    /// Machine values and independent readable labels.
    Choice {
        /// Nonempty options with unique machine values.
        options: Vec<SetupOption>,
    },
    /// A JSON list with explicit element shape and duplicate policy, independent of prose/defaults.
    List {
        /// Every entry has this JSON shape; strings are single-line text.
        element: ListElement,
        /// Whether duplicate entries are refused.
        unique: bool,
    },
    /// Opaque provider:name reference; never the credential itself.
    Reference,
}
/// The shape of one list entry; object members remain adapter-owned.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ListElement {
    /// One single-line UTF-8 string, never a coerced number or object.
    String,
    /// One JSON object, never a scalar, null or nested array.
    Object,
}

/// One selectable value; labels are independent of the stored machine value.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetupOption {
    /// Stable machine value.
    pub value: String,
    /// Operator-facing meaning.
    pub label: String,
}

/// One setting requested by an installed adapter. Secret values are never input
/// here: credentials are references resolved by the host outside presentation.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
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
    /// Generic type; absent in older internal descriptors means bounded text.
    #[serde(default)]
    pub kind: SetupValueKind,
    /// A provided default; absence requires operator input where required.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    /// How a running package takes a change to this field; absent means only a
    /// new process takes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub apply: Option<SettingsApply>,
    /// Kyubi may draft this value from a person's sentence (Ask): what the value is, for the
    /// drafting model. The draft is only shown; a person uses it, and the package checks it
    /// like a typed value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft: Option<String>,
    /// Shown first where a person sets the connection up (what it reaches, who it is, what it
    /// reads); the rest fold under Advanced with their defaults. Absent: see [`Self::is_essential`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub essential: Option<bool>,
}
impl SetupField {
    /// Whether the field is shown first: as the package marks it, else when a person must give
    /// it (required, no default).
    pub fn is_essential(&self) -> bool {
        self.essential
            .unwrap_or(self.required && self.default.is_none())
    }
}
/// How a running package takes one field's new value, never by a restart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingsApply {
    /// The next decision uses the new value.
    Live,
    /// Drain, reconnect on the same process, resume; nothing admitted is lost.
    Reconnect,
}
impl SetupAdapter {
    /// The same declaration with every field's "shown first" settled (the package's mark, else
    /// the rule), as the screens receive it: the rule is applied in one place.
    pub fn with_essentials(mut self) -> Self {
        for field in &mut self.fields {
            field.essential = Some(field.is_essential());
        }
        self
    }
}
impl SetupAdapter {
    /// What applying `next` over `current` needs: `Ok(None)` when nothing
    /// changed, `Ok(Some(Live))` when every changed field is live,
    /// `Ok(Some(Reconnect))` when any is reconnect.
    ///
    /// # Errors
    /// A changed field declares no live apply (it is named), or `next` fails
    /// the declared validation.
    pub fn apply_change(
        &self,
        current: &SetupDraft,
        next: &SetupDraft,
    ) -> Result<Option<SettingsApply>, String> {
        self.validate_draft_details(next)
            .map_err(|error| error.to_string())?;
        let mut needed = None;
        for field in &self.fields {
            if current.values.get(&field.id) == next.values.get(&field.id) {
                continue;
            }
            match field.apply {
                Some(SettingsApply::Live) => {
                    needed.get_or_insert(SettingsApply::Live);
                }
                Some(SettingsApply::Reconnect) => needed = Some(SettingsApply::Reconnect),
                None => {
                    return Err(format!(
                        "{} cannot change while running; it declares no live apply",
                        field.label
                    ));
                }
            }
        }
        Ok(needed)
    }
}
/// Installed adapter's setup schema. Only working host registrations are listed.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetupAdapter {
    /// Existing settings that name the device; empty requires an explicit policy override.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub device_identity: Vec<crate::device_identity::Part>,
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
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetupAction {
    /// Adapter-owned action identifier forwarded unchanged by the host.
    pub id: String,
    /// Operator-facing action name.
    pub label: String,
    /// Optional portable intent for a standard CLI entry point. The adapter
    /// still owns the action identifier, protocol behaviour and validation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intent: Option<SetupIntent>,
}
/// Standard local preparation intentions, never a source-write permission.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SetupIntent {
    /// Create a new local client identity, refusing an existing identity.
    CreateIdentity,
    /// Explicitly replace a local client identity after independent review.
    ReplaceIdentity,
}
/// Exact proposed settings. No executable configuration or credential values.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetupDraft {
    /// Installed adapter identity.
    pub adapter: String,
    /// Settings keyed by machine identity, never by display order.
    #[serde(deserialize_with = "unique_settings_values")]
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
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetupReport {
    /// Short outcome description.
    pub summary: String,
    /// Readable labelled details; never credentials or raw payloads.
    pub details: Vec<(String, String)>,
}
/// Host-generated review binding the exact settings and current workspace.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetupReview {
    /// Opaque compare-and-swap binding; presentation must not recreate it.
    pub digest: String,
    /// Structured proposed changes and honest activation scope.
    pub report: SetupReport,
}
impl SetupAdapter {
    /// Validate declarations before presenting editable fields.
    ///
    /// # Errors
    /// The setup identity, fields, actions or device identity declaration is invalid.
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
            || self.label.chars().any(char::is_control)
            || self
                .description
                .chars()
                .any(|ch| ch.is_control() && ch != '\n')
            || self.fields.is_empty()
            || self.fields.iter().any(|field| {
                !identifier(&field.id)
                    || field.label.trim().is_empty()
                    || !names.insert(&field.id)
                    || field.validate_declaration().is_err()
            })
            || self.actions.iter().any(|action| {
                !identifier(&action.id)
                    || action.label.trim().is_empty()
                    || action.label.chars().any(char::is_control)
                    || !actions.insert(&action.id)
            })
        {
            return Err("Invalid adapter setup declaration");
        }
        crate::device_identity::validate(&self.device_identity, &self.fields)?;
        Ok(())
    }
    /// Local required/byte checks. Host adapters still validate types/policy.
    ///
    /// # Errors
    /// The draft names another adapter, contains unknown fields, or violates a field constraint.
    pub fn validate_draft(&self, draft: &SetupDraft) -> Result<(), &'static str> {
        self.validate_draft_details(draft).map_err(
            |_| "Complete the required settings within their declared types and input limits",
        )
    }
    /// Validate every declared value with actionable, value-redacted field context.
    ///
    /// # Errors
    /// The declaration or draft is invalid; field failures retain their declared label.
    pub fn validate_draft_details(&self, draft: &SetupDraft) -> Result<(), SetupError> {
        self.validate().map_err(SetupError::Declaration)?;
        if draft.adapter != self.id || draft.values.len() != self.fields.len() {
            return Err(SetupError::Draft);
        }
        for field in &self.fields {
            let value = draft
                .values
                .get(&field.id)
                .ok_or_else(|| SetupError::Field {
                    label: field.label.clone(),
                    reason: "setting is missing",
                })?;
            field
                .validate_value(value)
                .map_err(|reason| SetupError::Field {
                    label: field.label.clone(),
                    reason,
                })?;
        }
        Ok(())
    }
    /// Start a fresh form from explicitly declared defaults, without activating it.
    ///
    /// # Errors
    /// The setup declaration is invalid.
    pub fn initial_draft(&self) -> Result<SetupDraft, &'static str> {
        self.validate()?;
        Ok(SetupDraft {
            adapter: self.id.clone(),
            values: self
                .fields
                .iter()
                .map(|field| (field.id.clone(), field.default.clone().unwrap_or_default()))
                .collect(),
        })
    }
}

impl SetupField {
    /// Validate the declaration and any provided default before exposing a form.
    ///
    /// # Errors
    /// The label, bounds or choice declaration is invalid.
    pub fn validate_declaration(&self) -> Result<(), &'static str> {
        if self.label.chars().any(char::is_control)
            || self.help.chars().any(|ch| ch.is_control() && ch != '\n')
            || self.draft.as_ref().is_some_and(|d| {
                d.trim().is_empty() || d.chars().any(|ch| ch.is_control() && ch != '\n')
            })
        {
            return Err("Invalid setting label");
        }
        match &self.kind {
            SetupValueKind::Unsigned { min, max, unit }
                if min > max || unit.trim().is_empty() || unit.chars().any(char::is_control) =>
            {
                return Err("Invalid whole-number bounds or units");
            }
            SetupValueKind::Decimal { min, max, unit }
                if !min.is_finite()
                    || !max.is_finite()
                    || min > max
                    || unit.trim().is_empty()
                    || unit.chars().any(char::is_control) =>
            {
                return Err("Invalid decimal bounds or units");
            }
            SetupValueKind::Choice { options } => {
                let mut values = std::collections::BTreeSet::new();
                if options.is_empty()
                    || options.iter().any(|option| {
                        option.value.trim().is_empty()
                            || option.value.chars().any(char::is_control)
                            || option.value.len() > self.max_bytes.get()
                            || option.label.trim().is_empty()
                            || option.label.chars().any(char::is_control)
                            || !values.insert(&option.value)
                    })
                {
                    return Err("Invalid or duplicate setting choices");
                }
            }
            _ => {}
        }
        if let Some(value) = &self.default {
            self.validate_value(value)?;
        }
        Ok(())
    }
    /// Shared file/UI checks; error messages never contain the submitted value.
    ///
    /// # Errors
    /// The input exceeds its byte limit, is missing when required, contains controls, or fails its declared type, range or choices.
    pub fn validate_value(&self, value: &str) -> Result<(), &'static str> {
        if value.len() > self.max_bytes.get()
            || (!matches!(self.kind, SetupValueKind::List { .. })
                && value.chars().any(char::is_control))
        {
            return Err("Value exceeds the input byte limit or contains control characters");
        }
        if value.trim().is_empty() {
            return if self.required {
                Err("A value is required")
            } else {
                Ok(())
            };
        }
        let valid = match &self.kind {
            SetupValueKind::Text => true,
            SetupValueKind::Endpoint => value.split_once("://").is_some_and(|(scheme, rest)| {
                let authority = rest.split('/').next().unwrap_or_default();
                scheme.starts_with(|ch: char| ch.is_ascii_alphabetic())
                    && scheme
                        .bytes()
                        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'+' | b'-' | b'.'))
                    && !authority.is_empty()
                    && !authority.contains('@')
                    && !value.contains(['?', '#'])
                    && !value.chars().any(char::is_whitespace)
            }),
            SetupValueKind::Unsigned { min, max, .. } => value
                .parse::<u64>()
                .is_ok_and(|number| (*min..=*max).contains(&number)),
            SetupValueKind::Decimal { min, max, .. } => value
                .parse::<f64>()
                .is_ok_and(|number| number.is_finite() && (*min..=*max).contains(&number)),
            SetupValueKind::Boolean => matches!(value, "true" | "false"),
            SetupValueKind::Choice { options } => {
                options.iter().any(|option| option.value == value)
            }
            SetupValueKind::List { element, unique } => {
                serde_json::from_str::<Vec<serde_json::Value>>(value).is_ok_and(|entries| {
                    let mut seen = std::collections::BTreeSet::new();
                    entries.iter().all(|entry| {
                        let shape = match element {
                            ListElement::String => entry
                                .as_str()
                                .is_some_and(|text| !text.chars().any(char::is_control)),
                            ListElement::Object => entry.is_object(),
                        };
                        shape && (!unique || seen.insert(entry.to_string()))
                    })
                })
            }
            SetupValueKind::Reference => kyubi_credentials::reference_parts(value).is_ok(),
        };
        if valid {
            Ok(())
        } else {
            Err("Value does not match the declared type, range or choices")
        }
    }
    /// Readable constraints for a shared form; no protocol interpretation.
    pub fn constraints(&self) -> String {
        match &self.kind {
            SetupValueKind::Text => format!("Text; at most {} bytes", self.max_bytes),
            SetupValueKind::Endpoint => {
                "Base endpoint URI; use credential references, never inline credentials".into()
            }
            SetupValueKind::Unsigned { min, max, unit } => {
                format!("Whole number: {min}–{max} {unit}")
            }
            SetupValueKind::Decimal { min, max, unit } => {
                format!("Finite number: {min}–{max} {unit}")
            }
            SetupValueKind::Boolean => "On/off; Left/Right changes the selection".into(),
            SetupValueKind::Choice { .. } => "Left/Right chooses a declared option".into(),
            SetupValueKind::List { element, unique } => format!(
                "List of {}; {}at most {} bytes",
                match element {
                    ListElement::String => "text entries",
                    ListElement::Object => "objects",
                },
                if *unique {
                    "no duplicate entries; "
                } else {
                    ""
                },
                self.max_bytes
            ),
            SetupValueKind::Reference => {
                "Credential reference: provider:name; never enter a password or token".into()
            }
        }
    }
    /// Cycle declared options without knowing an adapter or vendor name.
    pub fn cycle(&self, current: &str, forward: bool) -> Option<String> {
        let options: Vec<&str> = match &self.kind {
            SetupValueKind::Boolean => vec!["false", "true"],
            SetupValueKind::Choice { options } => {
                options.iter().map(|option| option.value.as_str()).collect()
            }
            _ => return None,
        };
        if options.is_empty() {
            return None;
        }
        let at = options.iter().position(|value| *value == current);
        let next = match (at, forward) {
            (Some(at), true) => (at + 1) % options.len(),
            (Some(at), false) => at.checked_sub(1).unwrap_or(options.len() - 1),
            (None, true) => 0,
            (None, false) => options.len() - 1,
        };
        Some(options[next].to_owned())
    }
    /// Display human option labels while retaining exact machine values in drafts.
    pub fn display_value(&self, value: &str) -> String {
        match &self.kind {
            SetupValueKind::Boolean if value == "true" => "On".into(),
            SetupValueKind::Boolean if value == "false" => "Off".into(),
            SetupValueKind::Choice { options } => options
                .iter()
                .find(|option| option.value == value)
                .map_or_else(|| value.to_owned(), |option| option.label.clone()),
            _ => value.to_owned(),
        }
    }
}

/// Owner-supplied resource settings editor, using the existing test/review actions.
#[derive(Debug, Clone)]
pub struct SettingsEditor {
    /// Declared requirements for this resource context.
    pub adapter: SetupAdapter,
    /// Exact requested settings, without source identity or secrets.
    pub draft: SetupDraft,
    /// Structured, immutable context, accessible in details.
    pub context: SetupReport,
}

/// Activation boundary declared by an existing settings owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsActivation {
    /// The terminal captures appearance again when reopened; collector is unaffected.
    TerminalReopen,
    /// Retain the current runtime snapshot until a collector restart.
    CollectorRestart,
    /// A separately launched owning process must capture the saved revision.
    ExternalProcessRestart,
    /// The host already provides reviewed, audited worker replacement.
    ReviewedWorkerReplacement,
}
impl SettingsActivation {
    /// Honest shared file/form guidance; saving is never activation evidence.
    pub fn notice(self) -> &'static str {
        match self {
            Self::TerminalReopen => {
                "Appearance saved to workspace tui.toml. Reopen Kyubi to activate; the collector and its active configuration are unchanged."
            }
            Self::CollectorRestart => {
                "Save the reviewed revision, then restart the collector to activate these limits. The running collector retains its previous snapshot; saving is not activation proof."
            }
            Self::ExternalProcessRestart => {
                "Save the reviewed revision, then restart the owning external process with this workspace selected. Collector activation does not attest external activation; inspect that process before issuing commands."
            }
            Self::ReviewedWorkerReplacement => {
                "Runtime validates the saved revision before replacing affected workers; inspect activation status. Saving alone is not activation proof."
            }
        }
    }
}
/// Owner of component settings. It transforms captured documents, never performs
/// storage or network I/O. The host owns revision, audit, budgets and supervision.
pub trait ConfigurationSettingsOwner: Send + Sync {
    /// Safe default for new owners: a running collector keeps its captured policy.
    fn activation(&self) -> SettingsActivation {
        SettingsActivation::CollectorRestart
    }
    /// Declared requirements for this independently identified implementation.
    ///
    /// # Errors
    /// The package cannot provide a valid setup declaration.
    fn declaration(&self) -> Result<SetupAdapter, SetupError>;
    /// Read requested values from the captured effective configuration.
    ///
    /// # Errors
    /// The saved configuration cannot be decoded into this package's settings.
    fn read(&self, configuration: &str) -> Result<SetupDraft, SetupError>;
    /// Overlay only owned settings in memory; the original file stays unchanged.
    ///
    /// # Errors
    /// The configuration or requested draft is invalid or cannot be encoded.
    fn overlay(&self, configuration: &str, requested: &SetupDraft) -> Result<String, SetupError>;
    /// Restore a previously retained override. Owners may explicitly migrate old
    /// shapes in memory; fresh operator requests must still use strict overlay.
    ///
    /// # Errors
    /// The retained draft cannot be overlaid on the saved configuration.
    fn restore_saved(
        &self,
        configuration: &str,
        retained: &SetupDraft,
    ) -> Result<String, SetupError> {
        self.overlay(configuration, retained)
    }
    /// Labelled before/after review, using the same declared field validation.
    ///
    /// # Errors
    /// The declaration cannot be loaded or either draft fails declared field validation.
    fn changes(&self, before: &SetupDraft, after: &SetupDraft) -> Result<String, SetupError> {
        let schema = self.declaration()?;
        schema.validate_draft_details(before)?;
        schema.validate_draft_details(after)?;
        let mut lines = Vec::new();
        for field in &schema.fields {
            let prior = before.values.get(&field.id).map_or("", String::as_str);
            let next = after.values.get(&field.id).map_or("", String::as_str);
            if prior != next {
                let unit = match &field.kind {
                    SetupValueKind::Unsigned { unit, .. }
                    | SetupValueKind::Decimal { unit, .. } => unit.as_str(),
                    _ => "",
                };
                lines.push(
                    format!(
                        "{}: {} → {} {}",
                        field.label,
                        field.display_value(prior),
                        field.display_value(next),
                        unit
                    )
                    .trim_end()
                    .to_owned(),
                );
            }
        }
        Ok(lines.join("\n"))
    }
}

fn unique_settings_values<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<String, String>, D::Error> {
    struct Values;
    impl<'de> serde::de::Visitor<'de> for Values {
        type Value = BTreeMap<String, String>;
        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("unique setting names and string values")
        }
        fn visit_map<M: serde::de::MapAccess<'de>>(
            self,
            mut map: M,
        ) -> Result<Self::Value, M::Error> {
            let mut values = BTreeMap::new();
            while let Some((name, value)) = map.next_entry::<String, String>()? {
                if values.insert(name, value).is_some() {
                    return Err(serde::de::Error::custom(
                        "Duplicate setting names are not allowed",
                    ));
                }
            }
            Ok(values)
        }
    }
    deserializer.deserialize_map(Values)
}

impl From<String> for SetupError {
    fn from(message: String) -> Self {
        Self::Refused(message)
    }
}
impl From<&'static str> for SetupError {
    fn from(message: &'static str) -> Self {
        Self::Declaration(message)
    }
}

// Provider causes remain available through Error::source, but Debug must not
// expose a parser's captured document or credential-bearing input.
impl std::fmt::Debug for SetupError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SetupError")
            .field("message", &self.to_string())
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod settings_value_tests {
    use super::*;
    #[test]
    fn optional_blank_values_are_reviewed_but_missing_machine_keys_are_rejected() {
        struct Owner;
        impl ConfigurationSettingsOwner for Owner {
            fn declaration(&self) -> Result<SetupAdapter, SetupError> {
                serde_json::from_value(serde_json::json!({
                    "id":"optional-owner", "label":"Optional policy", "description":"Test review",
                    "fields":[{"id":"optional", "label":"Optional", "help":"May be omitted", "required":false, "max_bytes":8}], "actions":[]
                })).map_err(|source| SetupError::Failed { message: "Invalid fixture declaration".into(), source: Box::new(source) })
            }
            fn read(&self, _: &str) -> Result<SetupDraft, SetupError> {
                Err(SetupError::Refused("Fixture has no runtime".into()))
            }
            fn overlay(&self, _: &str, _: &SetupDraft) -> Result<String, SetupError> {
                Err(SetupError::Refused("Fixture has no runtime".into()))
            }
        }
        let mut before = SetupDraft {
            adapter: "optional-owner".into(),
            values: BTreeMap::new(),
        };
        assert!(Owner.changes(&before, &before).is_err());
        before.values.insert("optional".into(), String::new());
        assert_eq!(Owner.changes(&before, &before).unwrap(), "");
        let mut after = before.clone();
        after.values.insert("optional".into(), "enabled".into());
        assert!(Owner.changes(&before, &after).unwrap().contains("enabled"));
    }

    #[test]
    fn duplicate_machine_keys_are_rejected_without_echoing_values() {
        let error = serde_json::from_str::<SetupDraft>(
            r#"{"adapter":"test","values":{"a":"sensitive-first","a":"sensitive-second"}}"#,
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("Duplicate setting"));
        assert!(!error.contains("sensitive"));
        let old = SetupDraft {
            adapter: "test".into(),
            values: [("a".into(), "1".into())].into(),
        };
        assert_eq!(
            serde_json::from_slice::<SetupDraft>(&serde_json::to_vec(&old).unwrap()).unwrap(),
            old
        );
    }
}
