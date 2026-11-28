//! Profile-selected graph projection over the existing bounded XML tree.
//! All source names, fields and reference forms are data. No file or network access.
use super::{Node, document};
use crate::Limits;
use kyubi_adapter_contract::adapter_source::SourceFailure;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

type Result<T> = std::result::Result<T, SourceFailure>;

/// A literal attribute or the text of a unique child path.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Field {
    /// Immediate child names, relative to the selected object.
    #[serde(default)]
    pub path: Vec<String>,
    /// None selects text, without evaluating it.
    #[serde(default)]
    pub attribute: Option<String>,
}
impl Field {
    fn get(&self, node: &Node) -> Result<Option<String>> {
        let mut here = node;
        for name in &self.path {
            let mut found = here.children.iter().filter(|n| n.local() == name);
            let Some(next) = found.next() else {
                return Ok(None);
            };
            if next.namespace != node.namespace || found.next().is_some() {
                return Err(SourceFailure::MalformedDocument);
            }
            here = next;
        }
        Ok(match &self.attribute {
            Some(name) => here.attr(name).map(str::to_owned),
            None => Some(here.content()),
        }
        .filter(|s| !s.is_empty()))
    }
}

/// Nodes whose identity comes from a source-authored field.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Objects {
    /// Literal element name in the root's namespace.
    pub element: String,
    /// Required nonempty identifier; duplicates refuse the whole graph.
    pub id: Field,
    /// Optional original label, never substituted for identity.
    pub label: Field,
    /// Optional source class reference, kept opaque.
    pub class: Option<Field>,
    /// Optional original source status.
    pub status: Option<Field>,
}

/// Immediate child interfaces. References name exactly object + separator + interface.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Interfaces {
    /// Literal element name.
    pub element: String,
    /// Optional compound-reference name field.
    pub name: Field,
    /// Optional source interface class.
    pub class: Option<Field>,
    /// Optional explicit interface id, registered as an exact reference alias.
    #[serde(default)]
    pub id: Option<Field>,
    /// Optional compound-reference separator. At least one reference form is declared.
    #[serde(default)]
    pub separator: Option<String>,
}

/// Edges with explicit endpoint references; their ordering is not an inferred direction.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Connections {
    /// Literal element name.
    pub element: String,
    /// Optional original source edge id.
    pub id: Option<Field>,
    /// Exact first endpoint.
    pub first: Field,
    /// Exact second endpoint.
    pub second: Field,
    /// Optional original edge kind, interpreted only by a consumer's profile.
    pub class: Option<Field>,
    /// Optional original status.
    pub status: Option<Field>,
}

/// One format edition, separate from semantic classification or a model schema.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    /// Stable profile id, kept with the extraction.
    pub id: String,
    /// Root local name.
    pub root: String,
    /// Exact root namespace; empty means unqualified.
    pub namespace: String,
    /// Attributes selecting this edition, matched exactly.
    #[serde(default)]
    pub root_attributes: BTreeMap<String, String>,
    /// Source nodes.
    pub objects: Objects,
    /// None means endpoints refer directly to object ids.
    pub interfaces: Option<Interfaces>,
    /// Source edges.
    pub connections: Connections,
    /// Elements the selected format forbids; no external resource is ever opened.
    #[serde(default)]
    pub forbidden: Vec<String>,
}

/// One source object; label and class stay candidates and source evidence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Object {
    /// Source identifier.
    pub id: String,
    /// Literal optional label.
    pub label: Option<String>,
    /// Literal optional class.
    pub class: Option<String>,
    /// Literal optional status.
    pub status: Option<String>,
    /// Child indices from the root, to locate the exact source element.
    pub place: Vec<usize>,
}
/// An explicit endpoint pair; direction and meaning belong to the consuming profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connection {
    /// Optional original id, not a label-based identity.
    pub id: Option<String>,
    /// Exact source object at the first end.
    pub first: String,
    /// Exact source object at the second end.
    pub second: String,
    /// Optional first interface class.
    pub first_class: Option<String>,
    /// Optional second interface class.
    pub second_class: Option<String>,
    /// Literal optional edge class.
    pub class: Option<String>,
    /// Literal optional status.
    pub status: Option<String>,
    /// Exact source element location.
    pub place: Vec<usize>,
}
/// A bounded projection, before any classification or approval.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Graph {
    /// Edition selected from data.
    pub profile: String,
    /// Source order, with exact ids.
    pub objects: Vec<Object>,
    /// Source order, with both endpoints independently resolved.
    pub connections: Vec<Connection>,
}

fn value(field: &Option<Field>, node: &Node) -> Result<Option<String>> {
    field.as_ref().map_or(Ok(None), |field| field.get(node))
}
fn required(field: &Field, node: &Node) -> Result<String> {
    field.get(node)?.ok_or(SourceFailure::MalformedDocument)
}
fn admit(entries: &mut usize, limits: Limits) -> Result<()> {
    if *entries >= limits.rows.get() {
        return Err(SourceFailure::Budget);
    }
    *entries += 1;
    Ok(())
}

/// Read at most one matching edition using the shared XML parser and its limits.
/// Empty profiles return no projection, never inferred names or columns.
///
/// # Errors
/// Malformed/oversized XML, ambiguous edition, duplicate ids/interfaces, dangling edges,
/// foreign-namespace lookalikes, forbidden elements or configured entry overflow.
pub fn read(text: &str, profiles: &[Profile], limits: Limits) -> Result<Option<Graph>> {
    if text.len() > limits.document_bytes.get() || profiles.len() > limits.rows.get() {
        return Err(SourceFailure::Budget);
    }
    if profiles.is_empty() {
        return Ok(None);
    }
    let root = document(text, limits)?;
    let mut found = profiles.iter().filter(|p| {
        p.root == root.local()
            && p.namespace == root.namespace.as_deref().unwrap_or("")
            && p.root_attributes
                .iter()
                .all(|(k, v)| root.attr(k) == Some(v.as_str()))
    });
    let Some(profile) = found.next() else {
        return Ok(None);
    };
    if found.next().is_some()
        || profile.id.is_empty()
        || profile.objects.element.is_empty()
        || profile.connections.element.is_empty()
        || profile.objects.element == profile.connections.element
        || profile.interfaces.as_ref().is_some_and(|p| {
            p.element.is_empty()
                || p.id.is_none() && p.separator.is_none()
                || p.separator.as_ref().is_some_and(String::is_empty)
        })
    {
        return Err(SourceFailure::MalformedDocument);
    }
    let mut graph = Graph {
        profile: profile.id.clone(),
        objects: vec![],
        connections: vec![],
    };
    let mut ids = BTreeSet::new();
    let mut endpoints = BTreeMap::new();
    let mut links = Vec::new();
    let mut pending = vec![(&root, vec![])];
    let mut entries = 0;
    while let Some((node, place)) = pending.pop() {
        let local = node.local();
        if profile.forbidden.iter().any(|n| n == local) {
            return Err(SourceFailure::MalformedDocument);
        }
        if (local == profile.objects.element || local == profile.connections.element)
            && node.namespace != root.namespace
        {
            return Err(SourceFailure::MalformedDocument);
        }
        if local == profile.objects.element {
            admit(&mut entries, limits)?;
            let id = required(&profile.objects.id, node)?;
            if !ids.insert(id.clone()) {
                return Err(SourceFailure::MalformedDocument);
            }
            if let Some(interface) = &profile.interfaces {
                for port in node
                    .children
                    .iter()
                    .filter(|n| n.local() == interface.element)
                {
                    admit(&mut entries, limits)?;
                    if port.namespace != root.namespace {
                        return Err(SourceFailure::MalformedDocument);
                    }
                    let mut aliases = BTreeSet::new();
                    if let Some(field) = &interface.id
                        && let Some(key) = field.get(port)?
                    {
                        if !ids.insert(key.clone()) {
                            return Err(SourceFailure::MalformedDocument);
                        }
                        aliases.insert(key);
                    }
                    if let Some(separator) = &interface.separator
                        && let Some(name) = interface.name.get(port)?
                    {
                        aliases.insert(format!("{id}{separator}{name}"));
                    }
                    if aliases.is_empty() {
                        return Err(SourceFailure::MalformedDocument);
                    }
                    let class = value(&interface.class, port)?;
                    for key in aliases {
                        if key.len() > limits.document_bytes.get() {
                            return Err(SourceFailure::Budget);
                        }
                        if endpoints.insert(key, (id.clone(), class.clone())).is_some() {
                            return Err(SourceFailure::MalformedDocument);
                        }
                    }
                }
            } else if endpoints.insert(id.clone(), (id.clone(), None)).is_some() {
                return Err(SourceFailure::MalformedDocument);
            }
            graph.objects.push(Object {
                id,
                label: profile.objects.label.get(node)?,
                class: value(&profile.objects.class, node)?,
                status: value(&profile.objects.status, node)?,
                place: place.clone(),
            });
        } else if local == profile.connections.element {
            admit(&mut entries, limits)?;
            links.push((node, place.clone()));
        }
        for (index, child) in node.children.iter().enumerate().rev() {
            let mut path = place.clone();
            path.push(index);
            pending.push((child, path));
        }
    }
    for (node, place) in links {
        let a = required(&profile.connections.first, node)?;
        let b = required(&profile.connections.second, node)?;
        let first = endpoints.get(&a).ok_or(SourceFailure::MalformedDocument)?;
        let second = endpoints.get(&b).ok_or(SourceFailure::MalformedDocument)?;
        let id = value(&profile.connections.id, node)?;
        if let Some(id) = &id
            && !ids.insert(id.clone())
        {
            return Err(SourceFailure::MalformedDocument);
        }
        graph.connections.push(Connection {
            id,
            first: first.0.clone(),
            second: second.0.clone(),
            first_class: first.1.clone(),
            second_class: second.1.clone(),
            class: value(&profile.connections.class, node)?,
            status: value(&profile.connections.status, node)?,
            place,
        });
    }
    Ok(Some(graph))
}

#[cfg(test)]
mod tests;
