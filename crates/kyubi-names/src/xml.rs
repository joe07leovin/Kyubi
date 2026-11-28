//! Bounded XML mechanism shared by reader adapters. Names and attributes are
//! opaque here. No DTD, external entities, filesystem or network resolution.
pub mod graph;

use crate::Limits;
use kyubi_adapter_contract::adapter_source::SourceFailure;
use quick_xml::{Reader, events::Event};
use std::collections::BTreeMap;
/// Literal XML element, with uninterpreted attributes and original text.
pub struct Node {
    /// Resolved namespace URI; None is genuinely unqualified.
    pub namespace: Option<String>,
    /// Qualified element name.
    pub name: String,
    /// Exact decoded attributes; duplicate keys are rejected.
    pub attributes: BTreeMap<String, String>,
    /// Direct text/CDATA, without executing source expressions.
    pub text: String,
    /// Child elements in source order.
    pub children: Vec<Node>,
}
impl Node {
    /// Namespace prefix removal only, never vendor normalization.
    pub fn local(&self) -> &str {
        self.name.rsplit(':').next().unwrap_or(&self.name)
    }
    /// Optional literal attribute.
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attributes.get(name).map(String::as_str)
    }
    /// First immediate child by local element name, for adapter-owned layouts.
    pub fn child(&self, name: &str) -> Option<&Self> {
        self.children
            .iter()
            .find(|c| c.local() == name && c.namespace == self.namespace)
    }
    /// Exact text in document order for a documentation subtree.
    pub fn content(&self) -> String {
        self.text.clone()
    }
}
/// Parse only the explicitly supported UTF-8 XML representation under policy.
pub fn document(text: &str, limits: Limits) -> Result<Node, SourceFailure> {
    if text.len() > limits.document_bytes.get() {
        return Err(SourceFailure::Budget);
    }
    let mut reader = Reader::from_str(text);
    reader.config_mut().expand_empty_elements = true;
    let mut stack: Vec<Node> = Vec::new();
    let mut root = None;
    let mut count = 0usize;
    loop {
        match reader
            .read_event()
            .map_err(|_| SourceFailure::MalformedDocument)?
        {
            Event::Start(start) | Event::Empty(start) => {
                // Empty elements are handled by quick-xml's expansion mode below.
                count += 1;
                if count > limits.xml_nodes.get() || stack.len() >= limits.xml_depth.get() {
                    return Err(SourceFailure::Budget);
                }
                let mut attributes = BTreeMap::new();
                for attribute in start.attributes() {
                    let a = attribute.map_err(|_| SourceFailure::MalformedDocument)?;
                    let key = a.key.as_ref().to_owned();
                    let value = a
                        .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                        .map_err(|_| SourceFailure::MalformedDocument)?
                        .into_owned();
                    if attributes.insert(key, value).is_some() {
                        return Err(SourceFailure::MalformedDocument);
                    }
                }
                let name = start.name().as_ref().to_owned();
                let prefix = name.split_once(':').map(|(p, _)| p);
                let key = prefix.map_or_else(|| "xmlns".to_owned(), |p| format!("xmlns:{p}"));
                let namespace = attributes
                    .get(&key)
                    .cloned()
                    .or_else(|| {
                        stack
                            .iter()
                            .rev()
                            .find_map(|n| n.attributes.get(&key).cloned())
                    })
                    .filter(|s| !s.is_empty());
                if prefix.is_some() && namespace.is_none() {
                    return Err(SourceFailure::MalformedDocument);
                }
                stack.push(Node {
                    name,
                    namespace,
                    attributes,
                    text: String::new(),
                    children: vec![],
                });
            }
            Event::End(_) => {
                let node = stack.pop().ok_or(SourceFailure::MalformedDocument)?;
                if let Some(parent) = stack.last_mut() {
                    parent.text.push_str(&node.text);
                    parent.children.push(node);
                } else if root.replace(node).is_some() {
                    return Err(SourceFailure::MalformedDocument);
                }
            }
            Event::GeneralRef(reference) => {
                let text = reference.as_ref();
                let entity = format!("&{text};");
                let decoded = quick_xml::escape::unescape(&entity)
                    .map_err(|_| SourceFailure::MalformedDocument)?;
                stack
                    .last_mut()
                    .ok_or(SourceFailure::MalformedDocument)?
                    .text
                    .push_str(&decoded);
            }
            Event::Text(t) => {
                let text = t.as_ref();
                let decoded = quick_xml::escape::unescape(text)
                    .map_err(|_| SourceFailure::MalformedDocument)?;
                if let Some(n) = stack.last_mut() {
                    n.text.push_str(&decoded);
                } else if !decoded.trim().is_empty() {
                    return Err(SourceFailure::MalformedDocument);
                }
            }
            Event::CData(t) => stack
                .last_mut()
                .ok_or(SourceFailure::MalformedDocument)?
                .text
                .push_str(t.as_ref()),
            Event::DocType(_) => return Err(SourceFailure::MalformedDocument),
            Event::Decl(decl) => {
                if decl
                    .version()
                    .map_err(|_| SourceFailure::MalformedDocument)?
                    .as_ref()
                    != "1.0"
                    || decl
                        .encoding()
                        .transpose()
                        .map_err(|_| SourceFailure::MalformedDocument)?
                        .is_some_and(|e| !e.eq_ignore_ascii_case("utf-8"))
                {
                    return Err(SourceFailure::MalformedDocument);
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if !stack.is_empty() {
        return Err(SourceFailure::MalformedDocument);
    }
    root.ok_or(SourceFailure::MalformedDocument)
}
