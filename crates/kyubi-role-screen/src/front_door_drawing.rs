//! Model › From drawings: a kept document drawn as a diagram (docs/designs/drawing-engine.md).
//! This only says what to draw: the document's items, the ties whose own word the dictionary
//! names as a kind of link, and each item's symbol from the dictionary's representation pack.
//! Where things sit and how ties run is the drawing engine's decision.
use super::Ports;
use kyubi_context::dictionary_pack::{ConceptGroup, Dictionary};
use kyubi_engine_api as api;
use serde::Deserialize;
use std::collections::BTreeMap;

const SHIPPED: &str = include_str!("../../../config/drawing-preview.toml");

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Preview {
    settings: kyubi_drawing::Settings,
    drawing: Drawing,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Drawing {
    arrangement: kyubi_drawing::Arrangement,
    items: usize,
    ties: usize,
}

/// The representation pack's symbols: which kinds have one, and the cleared images.
#[derive(Deserialize)]
struct Pack {
    kinds: BTreeMap<String, PackKind>,
    symbols: BTreeMap<String, PackSymbol>,
    policy: PackPolicy,
}
#[derive(Deserialize)]
struct PackKind {
    symbol: Option<String>,
}
#[derive(Deserialize)]
struct PackSymbol {
    status: String,
    licence: String,
    sha256: String,
    uri: String,
}
#[derive(Deserialize)]
struct PackPolicy {
    allowed_symbol_states: Vec<String>,
    fallback_symbol: Option<String>,
}

impl Pack {
    fn image(&self, id: &str) -> Option<String> {
        let symbol = self.symbols.get(id)?;
        (self.policy.allowed_symbol_states.contains(&symbol.status)
            && !symbol.licence.trim().is_empty()
            && symbol.sha256.len() == 64
            && symbol.uri.starts_with("data:image/svg+xml;base64,"))
        .then(|| symbol.uri.clone())
    }

    /// The symbol of a kind: its own, else that of the first kind with a symbol it is a kind of,
    /// else the pack's fallback.
    fn symbol_for(&self, kind: Option<&str>, dictionary: &Dictionary) -> Option<String> {
        let own = kind.and_then(|kind| {
            self.kinds
                .iter()
                .filter_map(|(name, k)| Some((name, k.symbol.as_deref()?)))
                .find(|(name, _)| {
                    name.as_str() == kind || dictionary.ontology.is_a(kind, name.as_str())
                })
                .and_then(|(_, symbol)| self.image(symbol))
        });
        own.or_else(|| self.image(self.policy.fallback_symbol.as_deref()?))
    }
}

fn pack(dictionary: &Dictionary) -> Option<Pack> {
    let folder = dictionary.representation_folder.as_ref()?;
    let bytes = kyubi_fs::read_bounded(
        &folder.join("pack.json"),
        std::num::NonZeroUsize::new(16 << 20)?,
    )
    .ok()?;
    serde_json::from_slice(&bytes).ok()
}

impl Ports {
    pub(super) fn document_drawing(
        &self,
        version: &str,
    ) -> Result<api::DocumentDrawingView, api::Error> {
        let preview: Preview = toml::from_str(SHIPPED).map_err(|e| {
            tracing::warn!("the drawing settings cannot be read: {e}");
            api::Error::Unavailable
        })?;
        let findings = self.documents.findings(version)?;
        let prepared = self.prepared().ok();
        let dictionary = prepared.as_ref().and_then(|p| p.dictionary.as_deref());
        let symbols = dictionary.and_then(pack);
        // The items: every source identifier a statement is about on its own, named by the
        // first statement about it, of the kind its own word names in the dictionary.
        let mut order: Vec<&str> = Vec::new();
        let mut names: BTreeMap<&str, &str> = BTreeMap::new();
        let mut own_names: BTreeMap<&str, &str> = BTreeMap::new();
        let mut kinds: BTreeMap<&str, String> = BTreeMap::new();
        for f in &findings {
            let (Some(item), None) = (f.item.as_deref(), f.other_item.as_deref()) else {
                continue;
            };
            if !names.contains_key(item) {
                order.push(item);
                names.insert(item, f.subject.as_str());
            }
            if let Some(name) = f.name.as_deref() {
                own_names.entry(item).or_insert(name);
            }
            if let Some(d) = dictionary
                && !kinds.contains_key(item)
                && let Some((id, ConceptGroup::EquipmentClass)) =
                    d.concept_named_by(&f.how, &f.value)
                && let Some((_, name)) = d.concept_ids.name(id)
            {
                kinds.insert(item, name.to_owned());
            }
        }
        // The ties Kyubi understood: the ones whose own word the dictionary names as a link.
        let mut ties: Vec<(&str, &str, String)> = Vec::new();
        for f in &findings {
            let (Some(from), Some(to), Some(word), Some(d)) = (
                f.item.as_deref(),
                f.other_item.as_deref(),
                f.relation.as_deref(),
                dictionary,
            ) else {
                continue;
            };
            if let Some((id, ConceptGroup::LinkKind)) = d.concept_named_by(&f.how, word)
                && names.contains_key(from)
                && names.contains_key(to)
                && !ties.iter().any(|(a, b, _)| *a == from && *b == to)
            {
                let link = d
                    .base_wording(id)
                    .map(|w| w.label.clone())
                    .unwrap_or_default();
                ties.push((from, to, link));
            }
        }
        let left_out = order.len().saturating_sub(preview.drawing.items)
            + ties.len().saturating_sub(preview.drawing.ties);
        order.truncate(preview.drawing.items);
        ties.truncate(preview.drawing.ties);
        ties.retain(|(from, to, _)| order.contains(from) && order.contains(to));
        let things: Vec<_> = order
            .iter()
            .map(|id| kyubi_drawing::Thing { id, placed: None })
            .collect();
        let engine_ties: Vec<_> = ties
            .iter()
            .map(|(from, to, _)| kyubi_drawing::Tie { from, to })
            .collect();
        let settings = preview.settings;
        let drawn =
            kyubi_drawing::arrange_as(preview.drawing.arrangement, &things, &engine_ties, settings)
                .map_err(|why| {
                    tracing::warn!("a document cannot be drawn: {why}");
                    api::Error::Unavailable
                })?;
        let nodes: Vec<api::DrawingNodeView> = drawn
            .nodes
            .iter()
            .map(|node| {
                let kind = kinds.get(node.id).cloned();
                // What the item is, in the dictionary's words ("Centrifugal pump").
                let said = kind.as_deref().and_then(|name| {
                    let d = dictionary?;
                    let id = d.concept_ids.id(ConceptGroup::EquipmentClass, name)?;
                    d.base_wording(id).map(|w| w.label.clone())
                });
                let tag = names.get(node.id).copied().unwrap_or(node.id).to_owned();
                // The item's own name first; a drawing that gives none shows what the item is,
                // never a bare tag; the tag sits under it.
                let name = own_names
                    .get(node.id)
                    .map(|n| (*n).to_owned())
                    .or_else(|| said.clone())
                    .unwrap_or_else(|| tag.clone());
                api::DrawingNodeView {
                    item: node.id.to_owned(),
                    tag: (name != tag).then_some(tag),
                    name,
                    x: node.x,
                    y: node.y,
                    symbol: symbols.as_ref().and_then(|pack| {
                        dictionary.and_then(|d| pack.symbol_for(kind.as_deref(), d))
                    }),
                    kind: said.or(kind),
                }
            })
            .collect();
        let width = nodes.iter().map(|n| n.x).max().unwrap_or(0)
            + settings.node_width.max(settings.label_width)
            + settings.margin;
        let height = nodes.iter().map(|n| n.y).max().unwrap_or(0)
            + settings.node_height
            + settings.label
            + settings.margin;
        Ok(api::DocumentDrawingView {
            width,
            height,
            node_width: settings.node_width,
            node_height: settings.node_height,
            ties: drawn
                .paths
                .iter()
                .map(|path| {
                    let (from, to, link) = &ties[path.tie];
                    api::DrawingTieView {
                        from: (*from).to_owned(),
                        to: (*to).to_owned(),
                        link: link.clone(),
                        points: path.points.clone(),
                    }
                })
                .collect(),
            nodes,
            left_out: u64::try_from(left_out).unwrap_or(u64::MAX),
        })
    }
}
