//! Engineering-export profiles adapt the shared XML graph projection into reviewable findings.
//! Source fields and class/link mappings are data; no vendor SDK, schema library or code runs.
use crate::{Finding, Refused, Settings, Sure, refused};
use kyubi_names::xml::graph::{self, Connection, Graph, Object};
use serde::{Deserialize, Serialize};
use std::{borrow::Cow, collections::BTreeMap, num::NonZeroUsize};

/// One explicitly reviewed source-to-schema relationship mapping.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Relationship {
    /// Optional exact source edge class.
    pub class: Option<String>,
    /// Optional exact first object class.
    pub first_class: Option<String>,
    /// Optional exact second object class.
    pub second_class: Option<String>,
    /// Optional exact first interface class.
    pub first_interface: Option<String>,
    /// Optional exact second interface class.
    pub second_interface: Option<String>,
    /// Link id from the site's schema pack; the consumer validates it against the active pack.
    pub relationship: String,
    /// Explicit direction relative to the source's first/second references.
    pub reverse: bool,
}
/// One source edition plus the site's semantic mappings.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    /// Public documentation for the source representation.
    pub source: String,
    /// Opaque extraction fields and exact reference forms.
    pub graph: graph::Profile,
    /// Source class to model kind. Empty means no kind is guessed.
    #[serde(default)]
    pub classes: BTreeMap<String, String>,
    /// Exact semantic rules. Empty retains connectivity without inventing direction or kind.
    #[serde(default)]
    pub relationships: Vec<Relationship>,
    /// Confidence of a literal source label as a candidate, never a confirmed tag.
    pub label_confidence: Sure,
    /// Confidence of a profile-mapped kind proposal.
    pub class_confidence: Sure,
    /// Confidence of an explicit source connection.
    pub connection_confidence: Sure,
}
/// Installed format editions; a site's documents settings may replace them, including empty.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Profiles {
    /// An unambiguous set of source editions.
    pub profile: Vec<Profile>,
}
impl Profiles {
    /// Shipped source layouts, without a vendor SDK or assumed plant semantics.
    pub fn shipped() -> Result<Self, Refused> {
        toml::from_str(include_str!("../../../config/engineering-exports.toml"))
            .map_err(|e| refused(e.to_string()))
    }
}
fn profiles(settings: &Settings) -> Result<Cow<'_, Profiles>, Refused> {
    match &settings.engineering {
        Some(p) => Ok(Cow::Borrowed(p)),
        None => Ok(Cow::Owned(Profiles::shipped()?)),
    }
}
fn limit(n: usize) -> Result<NonZeroUsize, Refused> {
    NonZeroUsize::new(n)
        .ok_or_else(|| refused("engineering extraction needs positive document/XML bounds"))
}
fn limits(s: &Settings) -> Result<kyubi_names::Limits, Refused> {
    Ok(kyubi_names::Limits {
        document_bytes: limit(s.document_bytes)?,
        rows: limit(s.xml_nodes)?,
        xml_depth: limit(s.xml_depth)?,
        xml_nodes: limit(s.xml_nodes)?,
        runtime_threads: NonZeroUsize::MIN,
    })
}
/// Content recognition through the selected profiles, not filename/vendor checks.
pub fn recognizes(bytes: &[u8], settings: &Settings) -> bool {
    if bytes.len() > settings.document_bytes {
        return false;
    }
    let Ok(text) = std::str::from_utf8(bytes) else {
        return false;
    };
    let Ok(profiles) = profiles(settings) else {
        return false;
    };
    let Some(root) = crate::plc::root_name(text.trim_start_matches('\u{feff}')) else {
        return false;
    };
    profiles.profile.iter().any(|p| p.graph.root == root)
}
fn matches(expected: &Option<String>, actual: Option<&String>) -> bool {
    expected.as_ref().is_none_or(|e| actual == Some(e))
}
fn rule_matches(rule: &Relationship, edge: &Connection, first: &Object, second: &Object) -> bool {
    matches(&rule.class, edge.class.as_ref())
        && matches(&rule.first_class, first.class.as_ref())
        && matches(&rule.second_class, second.class.as_ref())
        && matches(&rule.first_interface, edge.first_class.as_ref())
        && matches(&rule.second_interface, edge.second_class.as_ref())
}
fn validate(profile: &Profile, s: &Settings) -> Result<(), Refused> {
    if profile.classes.len() > s.findings || profile.relationships.len() > s.findings {
        return Err(refused("engineering profile exceeds findings"));
    }
    if profile
        .classes
        .iter()
        .any(|(from, to)| from.is_empty() || to.is_empty())
    {
        return Err(refused(
            "engineering class mappings name a source class and a model kind",
        ));
    }
    for rule in &profile.relationships {
        if rule.relationship.is_empty()
            || rule.relationship.contains(':')
            || rule.relationship.chars().any(char::is_control)
            || !(rule.class.is_some()
                || rule.first_class.is_some() && rule.second_class.is_some()
                || rule.first_interface.is_some() && rule.second_interface.is_some())
        {
            return Err(refused(
                "engineering relationships need a schema link id and explicit source semantics",
            ));
        }
    }
    Ok(())
}
fn finding(
    kind: &str,
    subject: &Object,
    value: String,
    place: &[usize],
    sure: Sure,
    profile: &str,
) -> Finding {
    Finding {
        relationship: None,
        item: Some(subject.id.clone()),
        other_item: None,
        status: subject.status.clone(),
        frame: None,
        position: None,
        kind: kind.into(),
        subject: subject.label.clone().unwrap_or_else(|| subject.id.clone()),
        value,
        page: 0,
        place: place
            .iter()
            .map(usize::to_string)
            .collect::<Vec<_>>()
            .join("/"),
        sure,
        how: format!("engineering:{profile}"),
    }
}
fn push(out: &mut Vec<Finding>, finding: Finding, s: &Settings) -> Result<(), Refused> {
    if out.len() >= s.findings {
        return Err(refused("engineering evidence exceeds findings"));
    }
    out.push(finding);
    Ok(())
}
fn findings(graph: Graph, profile: &Profile, s: &Settings) -> Result<Vec<Finding>, Refused> {
    let mut out = vec![];
    let objects: BTreeMap<_, _> = graph.objects.iter().map(|n| (n.id.as_str(), n)).collect();
    for object in &graph.objects {
        let mapped = object.class.as_ref().and_then(|c| profile.classes.get(c));
        if let Some(kind) = mapped {
            push(
                &mut out,
                finding(
                    "machine",
                    object,
                    kind.clone(),
                    &object.place,
                    profile.class_confidence.clone(),
                    &graph.profile,
                ),
                s,
            )?;
        }
        if object.label.is_some() || mapped.is_none() {
            let kind = if object.label.is_some() {
                "tag"
            } else {
                "annotation"
            };
            push(
                &mut out,
                finding(
                    kind,
                    object,
                    object.class.clone().unwrap_or_default(),
                    &object.place,
                    profile.label_confidence.clone(),
                    &graph.profile,
                ),
                s,
            )?;
        }
    }
    for edge in &graph.connections {
        let first = objects[edge.first.as_str()];
        let second = objects[edge.second.as_str()];
        let mut matching = profile
            .relationships
            .iter()
            .filter(|r| rule_matches(r, edge, first, second));
        let rule = matching.next();
        if matching.next().is_some() {
            return Err(refused("engineering relationship mapping is ambiguous"));
        }
        let (from, to) = if rule.is_some_and(|r| r.reverse) {
            (second, first)
        } else {
            (first, second)
        };
        if rule.is_some() && from.id == to.id {
            return Err(refused(
                "a model relationship cannot join an item to itself",
            ));
        }
        let mut f = finding(
            "connection",
            from,
            to.label.clone().unwrap_or_else(|| to.id.clone()),
            &edge.place,
            profile.connection_confidence.clone(),
            &graph.profile,
        );
        f.other_item = Some(to.id.clone());
        f.status = edge.status.clone();
        f.relationship = rule.map(|r| r.relationship.clone());
        push(&mut out, f, s)?;
    }
    Ok(out)
}
/// Read a supported XML export as evidence only, with no changes to the model.
///
/// # Errors
/// Unsupported/malformed/oversized input, unknown or ambiguous references, policy overflow,
/// ambiguous semantic mapping or invalid configuration. The whole read is refused, never truncated.
pub fn read(bytes: &[u8], settings: &Settings) -> Result<Vec<Finding>, Refused> {
    if bytes.len() > settings.document_bytes {
        return Err(refused("engineering export exceeds document_bytes"));
    }
    let profiles = profiles(settings)?;
    if profiles.profile.len() > settings.findings {
        return Err(refused("engineering profiles exceed findings"));
    }
    let mut ids = std::collections::BTreeSet::new();
    if profiles.profile.iter().any(|p| !ids.insert(&p.graph.id)) {
        return Err(refused("engineering profile ids must be unique"));
    }
    if profiles.profile.is_empty() {
        return Ok(vec![]);
    }
    for p in &profiles.profile {
        validate(p, settings)?;
    }
    let text = std::str::from_utf8(bytes).map_err(|_| refused("engineering XML is UTF-8"))?;
    let shapes: Vec<_> = profiles.profile.iter().map(|p| p.graph.clone()).collect();
    let graph = graph::read(
        text.trim_start_matches('\u{feff}'),
        &shapes,
        limits(settings)?,
    )
    .map_err(|e| refused(format!("engineering export refused: {e:?}")))?
    .ok_or_else(|| {
        refused("no engineering export profile accepts this root, namespace and edition")
    })?;
    let profile = profiles
        .profile
        .iter()
        .find(|p| p.graph.id == graph.profile)
        .ok_or_else(|| refused("engineering profile is unavailable"))?;
    findings(graph, profile, settings)
}
/// Existing sandbox protocol task id.
pub const CONFINED_TASK: &str = "read-engineering-export";
/// Capture the site's exact bounds/profile alongside the untrusted bytes.
pub fn confined_input(settings: &Settings, bytes: &[u8]) -> Vec<u8> {
    crate::confined::input(settings, bytes)
}
/// Read within the existing sandbox, preserving complete findings.
///
/// # Errors
/// Invalid request or refused export.
pub fn confined_read(input: &[u8]) -> Result<Vec<u8>, String> {
    let (settings, bytes) = crate::confined::request(input)?;
    serde_json::to_vec(&read(bytes, &settings).map_err(|e| e.0)?).map_err(|e| e.to_string())
}
/// Decode the bounded sandbox answer; the caller rechecks its findings bound.
///
/// # Errors
/// Malformed answer, never a partially accepted graph.
pub fn confined_findings(answer: &[u8]) -> Result<Vec<Finding>, Refused> {
    serde_json::from_slice(answer).map_err(|e| refused(e.to_string()))
}

#[cfg(test)]
mod tests;
