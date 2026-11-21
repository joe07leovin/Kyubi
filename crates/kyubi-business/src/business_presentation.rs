//! Adapter-declared labels and field projections. Shared readers do not infer
//! entity meaning, module names, record statuses or vendor field names.

/// Failure while validating business presentation.
#[derive(Debug, thiserror::Error)]
pub enum BusinessPresentationError {
    /// Invalid business projection field order.
    #[error("Invalid business projection field order")]
    FieldOrder,
    /// Invalid business resource label or JSON pointer.
    #[error("Invalid business resource label or JSON pointer")]
    ResourceLabel,
    /// Invalid business launch argument.
    #[error("Invalid business launch argument")]
    LaunchArgument,
    /// Unknown business launch placeholder.
    #[error("Unknown business launch placeholder")]
    LaunchPlaceholder,
    /// Business delivery arguments require a preview declaration.
    #[error("Business delivery arguments require a preview declaration")]
    PreviewRequired,
}

use std::collections::BTreeMap;
/// One business resource's operator-facing projection.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Resource {
    /// Human-readable resource label.
    pub label: String,
    /// JSON pointer for the source display identifier, when declared.
    pub identifier: Option<String>,
    /// JSON pointer for a source-reported status, when declared.
    pub status: Option<String>,
    /// Display label to JSON pointer; absent fields are shown as missing.
    #[serde(default)]
    pub fields: BTreeMap<String, String>,
    /// Optional display/summary ordering; omitted fields follow in sorted order.
    #[serde(default)]
    pub order: Vec<String>,
}
/// Fixed reviewed adapter arguments; placeholders carry caller-owned values.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Declaration {
    /// Entity identity to resource presentation; no global entity catalogue.
    pub resources: BTreeMap<String, Resource>,
    /// Preview-only argv appended to the installed entry point.
    pub preview_arguments: Vec<String>,
    /// Read-only traversal/delivery argv appended to the installed entry point.
    pub delivery_arguments: Vec<String>,
    /// Optional local-simulator transport argv, separately selected by the caller.
    pub local_arguments: Vec<String>,
}

/// Business registers its presentation as the `business` section of an adapter declaration.
impl kyubi_core::DeclarationSection for Declaration {
    const NAME: &'static str = "business";

    fn check(&self) -> Result<(), String> {
        self.validate().map_err(|e| e.to_string())
    }
}

impl Declaration {
    /// Reject unusable labels, pointers and argument placeholders before installation.
    ///
    /// # Errors
    /// The field order, labels, JSON pointers, argument placeholders or preview/delivery declarations are invalid.
    pub fn validate(&self) -> Result<(), BusinessPresentationError> {
        let text = |s: &str| !s.trim().is_empty() && !s.chars().any(char::is_control);
        let pointer =
            |s: &str| s.is_empty() || (s.starts_with('/') && !s.chars().any(char::is_control));
        for (entity, resource) in &self.resources {
            if resource
                .order
                .iter()
                .any(|label| !resource.fields.contains_key(label))
                || resource
                    .order
                    .iter()
                    .collect::<std::collections::BTreeSet<_>>()
                    .len()
                    != resource.order.len()
            {
                return Err(BusinessPresentationError::FieldOrder);
            }
            if !text(entity)
                || !text(&resource.label)
                || resource
                    .identifier
                    .iter()
                    .chain(resource.status.iter())
                    .any(|p| !pointer(p))
                || resource
                    .fields
                    .iter()
                    .any(|(label, p)| !text(label) || !pointer(p))
            {
                return Err(BusinessPresentationError::ResourceLabel);
            }
        }
        for arg in self
            .preview_arguments
            .iter()
            .chain(&self.delivery_arguments)
            .chain(&self.local_arguments)
        {
            if !text(arg) {
                return Err(BusinessPresentationError::LaunchArgument);
            }
            if arg.contains('{') || arg.contains('}') {
                match arg.as_str() {
                    "{profile}"
                    | "{profile_digest}"
                    | "{outbox}"
                    | "{ingress}"
                    | "{ingress_token_reference}" => (),
                    _ => return Err(BusinessPresentationError::LaunchPlaceholder),
                }
            }
        }
        if self.preview_arguments.is_empty()
            && (!self.delivery_arguments.is_empty() || !self.local_arguments.is_empty())
        {
            return Err(BusinessPresentationError::PreviewRequired);
        }
        Ok(())
    }
}
