//! Model › Ontology (docs/designs/v27/types.html): the definitions the site's packs declare
//! (each kind, what it is a kind of, its parts, its rules) and the confirmed model as one graph
//! with the relations people confirmed. Reads: they change nothing. Every word comes from the
//! packs; the program holds no list of kinds, measures or relations.
use super::{Ports, Prepared};
use kyubi_context_contract::context::{ContextResolver as _, ExpectationEffect};
use kyubi_engine_api as api;
use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroUsize;

impl Ports {
    pub(super) fn ontology(&self, page: NonZeroUsize) -> Result<api::OntologyView, api::Error> {
        let p = self.prepared()?;
        let channels =
            kyubi_collector::workspace::load(&self.config).map_err(|_| api::Error::Unavailable)?;
        let mut view = ontology(&p, channels.ontology.as_ref(), page);
        view.acts_on = channels
            .context
            .links()
            .iter()
            .map(|(id, k)| api::LinkKindView {
                id: id.clone(),
                forward: k.forward.clone(),
                back: k.back.clone(),
            })
            .collect();
        Ok(view)
    }

    pub(super) fn model_graph(
        &self,
        budget: NonZeroUsize,
    ) -> Result<api::ModelGraphView, api::Error> {
        let p = self.prepared()?;
        let mut view = model_graph(&p, budget);
        let shown: BTreeSet<&api::Name> = view.nodes.iter().map(|n| &n.node.id).collect();
        let kinds = p.context.links();
        let mut links = Vec::new();
        for link in self.confirmed_links()? {
            let (Some(kind), Some(from), Some(to)) = (
                kinds.get(&link.relation),
                self.node_at(&p, &link.from),
                self.node_at(&p, &link.to),
            ) else {
                continue;
            };
            if shown.contains(&from.id) && shown.contains(&to.id) {
                links.push(api::GraphLinkView {
                    from: from.id,
                    relation: link.relation.clone(),
                    word: kind.forward.clone(),
                    to: to.id,
                });
            }
        }
        view.links = links;
        Ok(view)
    }
}

/// The kinds of the site's dictionary with their structure and rules, parents before their
/// kinds; each with its confirmed machines.
pub(super) fn ontology(
    p: &Prepared,
    dictionary: Option<&kyubi_context::dictionary_pack::Dictionary>,
    page: NonZeroUsize,
) -> api::OntologyView {
    let Some(dictionary) = dictionary else {
        return api::OntologyView {
            pack: String::new(),
            draft: false,
            kinds: Vec::new(),
            kinds_not_shown: 0,
            acts_on: Vec::new(),
        };
    };
    let ontology = &dictionary.ontology;
    let unit = |measure: &str| {
        ontology
            .units()
            .iter()
            .find(|u| u.measures.as_deref() == Some(measure))
            .map(|u| u.display.clone())
            .unwrap_or_default()
    };
    // Parents before their kinds, then by name: the order the graph is drawn in.
    let classes = ontology.classes();
    let depth = |name: &str| {
        let mut depth = 0usize;
        let mut at = classes.iter().find(|t| t.name == name);
        let mut seen = BTreeSet::new();
        while let Some(term) = at.filter(|t| seen.insert(t.name.clone())) {
            match &term.parent {
                Some(parent) => {
                    depth += 1;
                    at = classes.iter().find(|t| &t.name == parent);
                }
                None => break,
            }
        }
        depth
    };
    let mut ordered: Vec<_> = classes.iter().collect();
    ordered.sort_by(|a, b| (depth(&a.name), &a.name).cmp(&(depth(&b.name), &b.name)));
    let mut by_kind: BTreeMap<&str, Vec<&api::MachineView>> = BTreeMap::new();
    for machine in &p.machines {
        if let Some(kind) = machine.kind.as_deref() {
            by_kind.entry(kind).or_default().push(machine);
        }
    }
    let total = ordered.len();
    let kinds = ordered
        .into_iter()
        .take(page.get())
        .map(|term| {
            let machines = by_kind.get(term.name.as_str()).cloned().unwrap_or_default();
            api::KindDefinitionView {
                kind: term.name.clone(),
                description: dictionary
                    .descriptions
                    .get(&term.name)
                    .cloned()
                    .unwrap_or_default(),
                is_a: term.parent.clone(),
                parts: term.parts.clone(),
                rules: p
                    .context
                    .expected(&term.name)
                    .into_iter()
                    .map(|rule| api::DefinitionRuleView {
                        effect: match rule.effect {
                            ExpectationEffect::Required => api::KindRuleEffect::Must,
                            ExpectationEffect::Usual => api::KindRuleEffect::Usual,
                            ExpectationEffect::Allowed => api::KindRuleEffect::Can,
                            ExpectationEffect::Forbidden => api::KindRuleEffect::MustNot,
                        },
                        measures: rule
                            .alternatives
                            .iter()
                            .map(|a| api::MeasureUnitView {
                                measure: a.measure.clone(),
                                unit: unit(&a.measure),
                            })
                            .collect(),
                        sentence: rule.sentence,
                        kind: rule.kind,
                    })
                    .collect(),
                machines_not_shown: machines.len().saturating_sub(page.get()) as u64,
                machines: machines
                    .into_iter()
                    .take(page.get())
                    .map(|m| m.node.clone())
                    .collect(),
            }
        })
        .collect();
    api::OntologyView {
        pack: format!("{} {}", dictionary.id, dictionary.version),
        draft: dictionary.draft,
        kinds,
        kinds_not_shown: total.saturating_sub(page.get()) as u64,
        acts_on: Vec::new(),
    }
}

/// The confirmed model from the top down, breadth first (the site, its places, their machines),
/// at most `budget` nodes; signals are counted on their node, not drawn.
pub(super) fn model_graph(p: &Prepared, budget: NonZeroUsize) -> api::ModelGraphView {
    let mut nodes = Vec::new();
    let mut total = 0u64;
    let mut queue: std::collections::VecDeque<(Option<api::Name>, api::PlantNode)> = p
        .tree
        .get(&None)
        .into_iter()
        .flatten()
        .filter(|n| n.level.is_some())
        .map(|n| (None, n.clone()))
        .collect();
    let mut seen = BTreeSet::new();
    while let Some((parent, node)) = queue.pop_front() {
        if !seen.insert(node.id.clone()) {
            continue;
        }
        total += 1;
        let children = p.tree.get(&Some(node.id.clone()));
        let signals = children
            .into_iter()
            .flatten()
            .filter(|c| c.level.is_none())
            .count() as u64;
        for child in children.into_iter().flatten().filter(|c| c.level.is_some()) {
            queue.push_back((Some(node.id.clone()), child.clone()));
        }
        if nodes.len() < budget.get() {
            nodes.push(api::GraphNodeView {
                node,
                parent,
                signals,
            });
        }
    }
    api::ModelGraphView {
        nodes_not_shown: total.saturating_sub(nodes.len() as u64),
        nodes,
        links: Vec::new(),
    }
}
