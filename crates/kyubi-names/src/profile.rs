//! Data-driven XML extraction. Profiles own element names, addressing syntax,
//! versions and documentation references; this mechanism holds no vendor facts.
use crate::{
    Extracted, Limits, point,
    xml::{self, Node},
};
use kyubi_adapter_contract::{
    adapter_capabilities::{BrowseIssue, SourceNames},
    adapter_source::SourceFailure,
};
use serde::Deserialize;
use std::collections::BTreeMap;
/// A literal field selection, never an executable expression.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Value {
    /// Same-namespace child path; empty selects the entry itself.
    #[serde(default)]
    pub path: Vec<String>,
    /// Select the first same-namespace child after walking the path.
    #[serde(default)]
    pub first_child: bool,
    /// Attribute to read; omitted means descendant text in source order.
    pub attribute: Option<String>,
    /// Use the selected element's local name when its attribute is absent.
    #[serde(default)]
    pub fallback_element: bool,
    /// Exact attributes required on the selected element.
    #[serde(default)]
    pub attributes: BTreeMap<String, String>,
}
impl Value {
    fn read(&self, entry: &Node) -> Option<String> {
        let mut node = entry;
        for (index, name) in self.path.iter().enumerate() {
            node = node.children.iter().find(|n| {
                n.local() == name
                    && n.namespace == node.namespace
                    && (index + 1 != self.path.len()
                        || self.attributes.iter().all(|(k, v)| n.attr(k) == Some(v)))
            })?;
        }
        if self.first_child {
            node = node
                .children
                .iter()
                .find(|n| n.namespace == node.namespace)?;
        }
        if !self
            .attributes
            .iter()
            .all(|(key, value)| node.attr(key) == Some(value))
        {
            return None;
        }
        let text = if let Some(attribute) = &self.attribute {
            node.attr(attribute)
                .map(str::to_owned)
                .or_else(|| self.fallback_element.then(|| node.local().to_owned()))
        } else {
            Some(node.content())
        };
        text.filter(|s| !s.is_empty())
    }
}
/// One versioned XML layout. A new layout is data beside its reader, not a new
/// parser or a special case in the host.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Xml {
    /// Public layout references, retained with the profile.
    pub references: Vec<String>,
    /// Exact root local name and namespace (absent means unqualified).
    pub root: String,
    /// Namespace shared by declarations; absent means unqualified.
    pub namespace: Option<String>,
    /// Exact version attributes required at the root.
    #[serde(default)]
    pub root_attributes: BTreeMap<String, String>,
    /// Declaration element local name.
    pub entry: String,
    /// Declaration parent local names; no match means no extraction.
    pub parents: Vec<String>,
    /// Traversable container names; empty permits all same-namespace nodes.
    #[serde(default)]
    pub containers: Vec<String>,
    /// Opaque extension subtrees that must never be interpreted.
    #[serde(default)]
    pub excluded: Vec<String>,
    /// Elements whose attribute names the containing program/screen.
    #[serde(default)]
    pub origin_elements: Vec<String>,
    /// Attribute required on an origin element.
    pub origin_attribute: Option<String>,
    /// Source name attribute.
    pub name_attribute: String,
    /// Exact source address attribute.
    pub address_attribute: String,
    /// Optional scoped address with only {origin} and {address} substitutions.
    pub scoped_address: Option<String>,
    /// Explicit omission message for an unassigned declaration.
    pub missing_address_reason: String,
    /// Optional literal metadata fields.
    pub comment: Option<Value>,
    /// Optional source type selection.
    pub data_type: Option<Value>,
    /// Optional engineering-unit selection.
    pub unit: Option<Value>,
    /// Optional scaling text selection; never executed.
    pub scaling: Option<Value>,
    /// Optional explicit source classification selection.
    pub sort: Option<Value>,
}
/// Extract with one profile, with bounded XML parsing and no I/O or inference.
pub fn extract(text: &str, profile: Xml, limits: Limits) -> Result<Extracted, SourceFailure> {
    if profile.references.is_empty()
        || profile.parents.is_empty()
        || profile.root.is_empty()
        || profile.entry.is_empty()
        || profile.scoped_address.as_ref().is_some_and(|s| {
            s.replace("{origin}", "")
                .replace("{address}", "")
                .contains(['{', '}'])
        })
    {
        return Err(SourceFailure::Configuration);
    }
    let root = xml::document(text, limits)?;
    if root.local() != profile.root
        || root.namespace != profile.namespace
        || !profile
            .root_attributes
            .iter()
            .all(|(k, v)| root.attr(k) == Some(v))
    {
        return Err(SourceFailure::MalformedDocument);
    }
    fn walk(
        node: &Node,
        parent: Option<&str>,
        origin: Option<&str>,
        p: &Xml,
        limits: Limits,
        out: &mut Extracted,
    ) -> Result<(), SourceFailure> {
        if node.namespace != p.namespace || p.excluded.iter().any(|n| n == node.local()) {
            return Ok(());
        }
        let origin = if p.origin_elements.iter().any(|n| n == node.local()) {
            Some(
                node.attr(
                    p.origin_attribute
                        .as_deref()
                        .ok_or(SourceFailure::Configuration)?,
                )
                .filter(|s| !s.is_empty())
                .ok_or(SourceFailure::MalformedDocument)?,
            )
        } else {
            origin
        };
        if node.local() == p.entry
            && parent.is_some_and(|parent| p.parents.iter().any(|n| n == parent))
        {
            if out.points.len() + out.issues.len() >= limits.rows.get() {
                return Err(SourceFailure::Budget);
            }
            let name = node
                .attr(&p.name_attribute)
                .ok_or(SourceFailure::MalformedDocument)?
                .to_owned();
            if let Some(address) = node.attr(&p.address_attribute).filter(|s| !s.is_empty()) {
                let address =
                    if let (Some(origin), Some(format)) = (origin, p.scoped_address.as_ref()) {
                        format
                            .replace("{origin}", origin)
                            .replace("{address}", address)
                    } else {
                        address.to_owned()
                    };
                let read = |field: &Option<Value>| field.as_ref().and_then(|v| v.read(node));
                out.points.push(point(
                    address,
                    name,
                    SourceNames {
                        comment: read(&p.comment),
                        data_type: read(&p.data_type),
                        unit: read(&p.unit),
                        scaling: read(&p.scaling),
                        sort: read(&p.sort),
                        origin: origin.map(str::to_owned),
                    },
                )?);
            } else {
                out.issues.push(BrowseIssue {
                    resource: name,
                    address: None,
                    reason: p.missing_address_reason.clone(),
                });
            }
        }
        for child in &node.children {
            if p.containers.is_empty() || p.containers.iter().any(|n| n == child.local()) {
                walk(child, Some(node.local()), origin, p, limits, out)?;
            }
        }
        Ok(())
    }
    let mut out = Extracted::default();
    walk(&root, None, None, &profile, limits, &mut out)?;
    Ok(out)
}
