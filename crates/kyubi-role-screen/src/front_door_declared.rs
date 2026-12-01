//! Declared items in the plant tree (docs/designs/declared-items.md): the model is everything
//! a source declared plus everything the tags map to. This is where the two meet. The document
//! engine asks the model where an item sits and which concept its type word names; the tree is
//! given the open declarations as identities, places and types. Nothing here knows what kind
//! of source declared an item.
use super::{Ports, Prepared, node_id};
use crate::front_door_documents::Said;
use kyubi_base::model_show::{Declared, Node, Presence};
use kyubi_context::dictionary_pack::{ConceptGroup, Dictionary};
use kyubi_documents::declared::{Declaration, Placing};
use kyubi_engine_api as api;
use sha2::{Digest as _, Sha256};
use std::collections::{BTreeMap, HashMap};

/// The model's answers to the document engine, from the prepared mapping and its packs.
struct ModelPlacing<'a>(&'a Prepared);

impl Placing for ModelPlacing<'_> {
    fn place(&self, group: &str, item: &str) -> Result<Vec<(String, String)>, String> {
        self.0
            .context
            .declared_place(&self.0.shared, group, item)
            .map(|levels| levels.into_iter().map(|l| (l.id, l.segment)).collect())
            .map_err(|refused| refused.to_string())
    }

    fn concept(&self, reader: &str, word: &str) -> Option<u32> {
        let (id, group) = self
            .0
            .dictionary
            .as_deref()?
            .concept_named_by(reader, word)?;
        (group == ConceptGroup::EquipmentClass).then(|| id.get())
    }

    fn measured(&self, owner: &str) -> bool {
        self.0.measured.contains(owner)
    }
}

/// What every mapped thing of the plant shares from the top: the levels with one value.
pub(super) fn shared(nodes: &BTreeMap<String, Node>) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut at = nodes;
    while at.len() == 1
        && let Some(node) = at.values().next()
    {
        out.insert(node.level.0.clone(), node.level.1.clone());
        at = &node.children;
    }
    out
}

/// The open declarations as the tree takes them: a type is the dictionary's own name for the
/// concept number the declaration holds, when the selected dictionary still has that number.
pub(super) fn for_model(
    declarations: &[Declaration],
    dictionary: Option<&Dictionary>,
) -> Vec<Declared> {
    declarations
        .iter()
        .map(|declaration| Declared {
            id: declaration.id.clone(),
            place: declaration.place.clone(),
            class: declaration
                .concept
                .and_then(|concept| dictionary?.equipment_class(concept))
                .map(str::to_owned),
        })
        .collect()
}

/// The mapped machines that items of confirmed documents were matched to, as the tree takes
/// them: such a machine is named by a source as much as a declared one is. A link to a
/// machine that is not in the mapped tree names nothing.
pub(super) fn matched(nodes: &BTreeMap<String, Node>, links: &[(String, String)]) -> Vec<Declared> {
    if links.is_empty() {
        return Vec::new();
    }
    fn walk(
        nodes: &BTreeMap<String, Node>,
        at: &mut Vec<(String, String)>,
        out: &mut HashMap<String, Vec<(String, String)>>,
    ) {
        for node in nodes.values() {
            at.push(node.level.clone());
            out.insert(kyubi_documents::declared::owner(at), at.clone());
            walk(&node.children, at, out);
            at.pop();
        }
    }
    let mut places = HashMap::new();
    walk(nodes, &mut Vec::new(), &mut places);
    links
        .iter()
        .filter_map(|(id, machine)| {
            Some(Declared {
                id: id.clone(),
                place: places.get(machine)?.clone(),
                class: None,
            })
        })
        .collect()
}

/// What the confirmed documents say exists, as one digest: a view made on one set is refused
/// on another.
pub(super) fn digest(said: &Said) -> [u8; 32] {
    let mut hash = Sha256::new();
    let mut text = |part: &str| {
        hash.update((part.len() as u64).to_be_bytes());
        hash.update(part.as_bytes());
    };
    for declaration in &said.declared {
        text(&declaration.id);
        text(&declaration.version);
        text(&declaration.concept.unwrap_or(0).to_string());
        for (level, segment) in &declaration.place {
            text(level);
            text(segment);
        }
    }
    for (id, machine) in &said.matched {
        text(id);
        text(machine);
    }
    hash.finalize().into()
}

/// How each node of the tree is known, by the screens' node identity.
pub(super) fn presence(
    path: &str,
    nodes: &BTreeMap<String, Node>,
    out: &mut HashMap<api::Name, api::Presence>,
) -> Result<(), api::Error> {
    for (key, node) in nodes {
        let here = format!("{path}/{key}");
        out.insert(
            node_id(&here)?,
            match node.presence() {
                Presence::Measured => api::Presence::Measured,
                Presence::DeclaredOnly => api::Presence::DeclaredOnly,
                Presence::Undeclared => api::Presence::Undeclared,
            },
        );
        presence(&here, &node.children, out)?;
    }
    Ok(())
}

impl Ports {
    /// Seal a person's decision on a document version, then bring the declared items in line
    /// with it: confirming declares the items no machine was matched to, withdrawing closes
    /// what the version had declared.
    pub(super) fn decide_document(
        &self,
        version: &str,
        confirmed: bool,
        by: &str,
        view: api::Digest,
        at_ms: i64,
    ) -> Result<(), api::Error> {
        self.documents
            .decide(version, confirmed, by, view, at_ms, &self.filing_targets())?;
        self.declare_items(by, at_ms)?;
        if confirmed {
            // The owner (2026-11-29): confirming a drawing approves what it draws, its pipes
            // included; each is still the person's own sealed claim and can be removed alone.
            self.approve_drawn_links(version, by, at_ms)?;
        }
        Ok(())
    }

    /// Bring the declared items in line with the confirmed documents. Without a model to
    /// place them in, nothing is declared now; the next decision does it.
    pub(super) fn declare_items(&self, by: &str, at_ms: i64) -> Result<(), api::Error> {
        let Ok(p) = self.prepared() else {
            tracing::warn!("no model is prepared: the documents' items are not declared yet");
            return Ok(());
        };
        self.documents.declare(&ModelPlacing(&p), by, at_ms)
    }
}
