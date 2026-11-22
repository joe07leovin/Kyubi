//! Vendor-neutral read plans and decoded pages. No HTTP request is sent here.
use crate::{Submission, json::encode_bounded};
use kyubi_adapter_contract::submission::{DeliveryKey, IdentityPart};
use kyubi_business::business::PageGate;
use kyubi_core::Hash32;
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::BTreeSet,
    num::{NonZeroU8, NonZeroUsize},
};

/// Fixed diagnostics without paths, payloads or secret values.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ResultError {
    /// Invalid/unknown result fields.
    #[error("invalid plugin read result")]
    Document,
    /// Resource budgets exceeded.
    #[error("plugin read result budget exceeded")]
    Budget,
    /// Path segments or query names are ambiguous/invalid.
    #[error("invalid plugin read path")]
    Path,
    /// A page attempts to submit another source/profile.
    #[error("plugin page source binding mismatch")]
    Binding,
    /// Invalid business submission or conflicting page identity.
    #[error("invalid plugin page submission")]
    Submission,
}
/// Deployment limits for one read plan.
#[derive(Clone, Copy, serde::Deserialize)]
pub struct PlanLimits {
    /// Maximum separately encoded URL path segments.
    pub path_segments: NonZeroU8,
    /// Maximum distinct query parameters.
    pub query_parameters: NonZeroUsize,
    /// Maximum bytes per query value.
    pub query_value_bytes: NonZeroUsize,
}
/// Read-safe request methods, a closed set. POST carries a query in its body
/// (a query language in the request); it reads and never writes by itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReadMethod {
    /// Path and query only.
    #[default]
    Get,
    /// Path and query plus a body the profile declares.
    Post,
}
/// A relative read plan. No full URL, headers or credentials can be supplied.
/// The HTTP host still validates base origin, permitted resource paths,
/// credential scope and whether the profile declares a body-carrying read,
/// and encodes each path/query component separately.
#[derive(Debug)]
pub struct ReadPlan {
    /// Validated path segments, never an already joined/escaped URL.
    pub path: Vec<IdentityPart>,
    /// Distinct query names and exact values.
    pub query: Vec<(IdentityPart, String)>,
    /// GET unless the plan states POST; POST always carries a body.
    pub method: ReadMethod,
    /// Exact body bytes of a POST read; sent only when the profile declares it.
    pub body: Option<Vec<u8>>,
}
impl ReadPlan {
    /// A GET plan from already validated parts.
    pub fn get(path: Vec<IdentityPart>, query: Vec<(IdentityPart, String)>) -> Self {
        Self {
            path,
            query,
            method: ReadMethod::Get,
            body: None,
        }
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WirePlan {
    path: Vec<String>,
    query: Vec<WireQuery>,
    #[serde(default)]
    method: ReadMethod,
    #[serde(default)]
    body: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WireQuery {
    name: String,
    value: String,
}
impl ReadPlan {
    /// Validates the result of plan_read. This confers no network permission.
    pub fn decode(value: Value, limits: PlanLimits) -> Result<Self, ResultError> {
        let wire: WirePlan = serde_json::from_value(value).map_err(|_| ResultError::Document)?;
        if wire.path.is_empty()
            || wire.path.len() > usize::from(limits.path_segments.get())
            || wire.query.len() > limits.query_parameters.get()
        {
            return Err(ResultError::Budget);
        }
        let mut path = Vec::with_capacity(wire.path.len());
        for segment in wire.path {
            // Encoding remains the HTTP host's job; disallow pre-escaped paths
            // and separators to avoid double-decoding/traversal interpretations.
            if matches!(segment.as_str(), "." | "..")
                || segment.contains(['/', '\\', '%', '?', '#', ':'])
            {
                return Err(ResultError::Path);
            }
            path.push(IdentityPart::new(segment).map_err(|_| ResultError::Path)?);
        }
        let mut names = BTreeSet::new();
        let mut query = Vec::with_capacity(wire.query.len());
        for field in wire.query {
            if field.value.len() > limits.query_value_bytes.get() {
                return Err(ResultError::Budget);
            }
            if field.value.chars().any(char::is_control) || !names.insert(field.name.clone()) {
                return Err(ResultError::Path);
            }
            query.push((
                IdentityPart::new(field.name).map_err(|_| ResultError::Path)?,
                field.value,
            ));
        }
        // A body travels with POST only, and POST always carries one.
        if (wire.method == ReadMethod::Post) != wire.body.is_some() {
            return Err(ResultError::Document);
        }
        Ok(Self {
            path,
            query,
            method: wire.method,
            body: wire.body.map(String::into_bytes),
        })
    }
}
/// Trusted configured source binding; plugins cannot select another dataset.
pub struct PageBinding {
    /// Dataset namespace.
    pub scope: IdentityPart,
    /// Connection instance.
    pub instance: IdentityPart,
    /// Selected resource kind.
    pub entity_kind: IdentityPart,
    /// Exact active connector profile.
    pub config_digest: Hash32,
}
/// Deployment bounds for one decoded page.
#[derive(Clone, Copy, serde::Deserialize)]
pub struct PageLimits {
    /// Maximum entries, also subject to the shared core page gate.
    pub entities: NonZeroUsize,
    /// Maximum aggregate source payload bytes, capped by business payload limit.
    pub payload_bytes: NonZeroUsize,
    /// Maximum opaque continuation bytes.
    pub continuation_bytes: NonZeroUsize,
    /// Deepest JSON nesting a record may have when it is re-encoded canonically.
    #[serde(default = "json_depth")]
    pub json_depth: usize,
}

/// Today's default: JSON nesting for canonical re-encoding.
fn json_depth() -> usize {
    128
}
/// Validated data only. No receipt or checkpoint advancement is implied.
pub struct DecodedPage {
    /// Existing business submissions with exact source payload bytes preserved.
    pub submissions: Vec<Submission>,
    /// Opaque next-page token, interpreted only by its vendor plugin.
    pub next_token: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WirePage {
    submissions: Vec<Value>,
    next_token: Option<String>,
}
impl DecodedPage {
    /// Validates source binding, submission hashes, aggregate bytes and shared
    /// page conflict rules. An empty authenticated page may be healthy idle.
    pub fn decode(
        value: Value,
        binding: &PageBinding,
        limits: PageLimits,
    ) -> Result<Self, ResultError> {
        let wire: WirePage = serde_json::from_value(value).map_err(|_| ResultError::Document)?;
        if wire.submissions.len() > limits.entities.get() {
            return Err(ResultError::Budget);
        }
        if wire.next_token.as_ref().is_some_and(|token| {
            token.is_empty()
                || token.len() > limits.continuation_bytes.get()
                || token.chars().any(char::is_control)
        }) {
            return Err(ResultError::Budget);
        }
        let mut bytes = 0_usize;
        let budget = limits
            .payload_bytes
            .get()
            .min(kyubi_adapter_contract::submission::MAX_PAYLOAD_BYTES);
        let mut submissions = Vec::with_capacity(wire.submissions.len());
        for value in wire.submissions {
            let wire =
                encode_bounded(&value, crate::MAX_BODY_BYTES).map_err(|_| ResultError::Budget)?;
            let submission = crate::decode(&wire).map_err(|_| ResultError::Submission)?;
            if submission.identity.scope != binding.scope
                || submission.identity.instance != binding.instance
                || submission.identity.entity_kind != binding.entity_kind
                || submission.config_digest != binding.config_digest
            {
                return Err(ResultError::Binding);
            }
            bytes = bytes
                .checked_add(submission.payload.len())
                .ok_or(ResultError::Budget)?;
            if bytes > budget {
                return Err(ResultError::Budget);
            }
            submissions.push(submission);
        }
        PageGate::new(submissions.iter().map(|entry| DeliveryKey {
            identity: entry.identity.digest(),
            content: entry.content_digest,
        }))
        .map_err(|error| match error {
            kyubi_business::business::BusinessError::PageTooLarge => ResultError::Budget,
            _ => ResultError::Submission,
        })?;
        Ok(Self {
            submissions,
            next_token: wire.next_token,
        })
    }
}
