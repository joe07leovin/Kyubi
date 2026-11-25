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
        // Every rule the whole graph breaks, each on its node when the node is shown.
        let (violations, total) = self.violations_now(&p, usize::MAX)?;
        for node in &mut view.nodes {
            node.violations = violations
                .iter()
                .filter(|v| v.node.id == node.node.id)
                .cloned()
                .collect();
        }
        view.violations_total = total;
        Ok(view)
    }
}

/// Where a rule comes from, as a person reads it: the pack's file name, never a path on the box.
fn source_name(source: &str) -> String {
    std::path::Path::new(source)
        .file_name()
        .map_or_else(|| source.to_owned(), |n| n.to_string_lossy().into_owned())
}

/// A pack's rule strength as the view says it.
fn kind_effect(effect: kyubi_context::mapping_ontology::KindEffect) -> api::KindRuleEffect {
    use kyubi_context::mapping_ontology::KindEffect;
    match effect {
        KindEffect::Must => api::KindRuleEffect::Must,
        KindEffect::Can => api::KindRuleEffect::Can,
        KindEffect::MustNot => api::KindRuleEffect::MustNot,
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
                part_rules: ontology
                    .part_rules()
                    .iter()
                    .filter(|r| ontology.is_a(&term.name, &r.kind))
                    .map(|r| api::KindPartView {
                        effect: kind_effect(r.effect),
                        part: r.part.clone(),
                        sentence: r.sentence.clone(),
                        kind: r.kind.clone(),
                        source: source_name(&r.source),
                        draft: r.draft,
                    })
                    .collect(),
                relation_rules: ontology
                    .relation_rules()
                    .iter()
                    .filter(|r| ontology.is_a(&term.name, &r.kind))
                    .map(|r| api::KindRelationView {
                        effect: kind_effect(r.effect),
                        relation: r.relation.clone(),
                        word: p
                            .context
                            .links()
                            .get(&r.relation)
                            .map_or_else(|| r.relation.clone(), |k| k.forward.clone()),
                        target: r.target.clone(),
                        sentence: r.sentence.clone(),
                        kind: r.kind.clone(),
                        source: source_name(&r.source),
                        draft: r.draft,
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
                violations: Vec::new(),
            });
        }
    }
    api::ModelGraphView {
        nodes_not_shown: total.saturating_sub(nodes.len() as u64),
        nodes,
        links: Vec::new(),
        violations_total: 0,
    }
}

/// The knowledge graph as the conformance check reads it, from a model tree.
pub(super) struct Knowledge {
    nodes: Vec<kyubi_context::conformance::Node>,
    links: Vec<kyubi_context::conformance::Link>,
    /// Each node as the screens show it.
    shown: std::collections::HashMap<api::Name, api::PlantNode>,
    /// Each node's path, the identity a relation and an exception are kept by.
    paths: super::Paths,
}

/// The graph of a model tree (the places and machines; a signal is a measure of its machine)
/// and the confirmed relations between its nodes. Only `machines` are judged by their kind (a
/// signal node can carry its machine's kind; it is not a machine).
pub(super) fn knowledge(
    machines: &std::collections::HashSet<api::Name>,
    tree: &std::collections::HashMap<Option<api::Name>, Vec<api::PlantNode>>,
    paths: &super::Paths,
    bindings: &std::collections::HashMap<api::Name, Vec<usize>>,
    rows: &[kyubi_context::mapping_rules::RawMappingRow],
    confirmed: &[kyubi_context::context_mapping::ConfirmedLink],
) -> Knowledge {
    let mut nodes = Vec::new();
    let mut shown = std::collections::HashMap::new();
    for (parent, children) in tree {
        for child in children.iter().filter(|c| c.level.is_some()) {
            let measures = bindings
                .get(&child.id)
                .into_iter()
                .flatten()
                .filter_map(|i| rows.get(*i))
                .map(|row| {
                    if row.signal_property.is_empty() {
                        row.signal.to_lowercase()
                    } else {
                        row.signal_property.to_lowercase()
                    }
                })
                .filter(|m| !m.is_empty())
                .collect();
            nodes.push(kyubi_context::conformance::Node {
                id: child.id.as_str().to_owned(),
                kind: child.class.clone().filter(|_| machines.contains(&child.id)),
                parent: parent.as_ref().map(|p| p.as_str().to_owned()),
                measures,
            });
            shown.insert(child.id.clone(), child.clone());
        }
    }
    // A stable order: the same graph always checks (and answers) the same way.
    nodes.sort_by(|a, b| a.id.cmp(&b.id));
    let by_path: std::collections::HashMap<&Vec<(String, String)>, &api::Name> =
        paths.iter().map(|(id, path)| (path, id)).collect();
    let links = confirmed
        .iter()
        .filter_map(|l| {
            Some(kyubi_context::conformance::Link {
                from: by_path.get(&l.from)?.as_str().to_owned(),
                relation: l.relation.clone(),
                to: by_path.get(&l.to)?.as_str().to_owned(),
            })
        })
        .collect();
    Knowledge {
        nodes,
        links,
        shown,
        paths: paths.clone(),
    }
}

/// The confirmed model's machines.
fn machines_of(p: &Prepared) -> std::collections::HashSet<api::Name> {
    p.machines.iter().map(|m| m.node.id.clone()).collect()
}

/// A breach's stable code, as the view names it.
fn breach_code(breach: &kyubi_context::conformance::Breach) -> &'static str {
    use kyubi_context::conformance::Breach::*;
    match breach {
        ForbiddenPart => "forbidden_part",
        MissingPart => "missing_part",
        MissingMeasure => "missing_measure",
        ForbiddenMeasure => "forbidden_measure",
        RelationForbidden => "relation_forbidden",
        RelationNotAllowed => "relation_not_allowed",
        MissingRelation => "missing_relation",
    }
}

/// The key an exception is sealed under: the node's path, the rule, the other node's path.
fn exception_key(k: &Knowledge, node: &str, rule: &str, other: Option<&str>) -> Option<String> {
    let path = |id: &str| {
        api::Name::new(id)
            .ok()
            .and_then(|n| k.paths.get(&n))
            .map(|p| super::links::key(p))
    };
    Some(format!(
        "{}\t{rule}\t{}",
        path(node)?,
        other.and_then(path).unwrap_or_default()
    ))
}

impl Knowledge {
    fn view(&self, v: &kyubi_context::conformance::Violation) -> Option<api::ViolationView> {
        let node = self.shown.get(&api::Name::new(&v.node).ok()?)?.clone();
        let other = match &v.other {
            Some(id) => Some(self.shown.get(&api::Name::new(id).ok()?)?.clone()),
            None => None,
        };
        Some(api::ViolationView {
            node,
            breach: breach_code(&v.breach).to_owned(),
            other,
            what: v.what.clone(),
            rule: v.rule.clone(),
            source: source_name(&v.source),
            draft: v.draft,
        })
    }
}

impl Ports {
    /// The rules the knowledge graph breaks now, but those people kept as exceptions: the
    /// views at most `limit`, and how many in all.
    pub(super) fn violations_now(
        &self,
        p: &Prepared,
        limit: usize,
    ) -> Result<(Vec<api::ViolationView>, u64), api::Error> {
        let k = knowledge(
            &machines_of(p),
            &p.tree,
            &p.paths,
            &p.bindings,
            &p.rows,
            &self.confirmed_links()?,
        );
        let found = {
            let mut check = self
                .conformance
                .lock()
                .map_err(|_| api::Error::Unavailable)?;
            check.check(&p.ontology, &k.nodes, &k.links, usize::MAX).0
        };
        let kept: BTreeSet<String> = self
            .hub_exceptions()
            .unwrap_or_default()
            .into_iter()
            .collect();
        let open: Vec<_> = found
            .iter()
            .filter(|v| {
                exception_key(&k, &v.node, &v.rule, v.other.as_deref())
                    .is_none_or(|key| !kept.contains(&key))
            })
            .collect();
        let total = open.len() as u64;
        Ok((
            open.into_iter()
                .take(limit)
                .filter_map(|v| k.view(v))
                .collect(),
            total,
        ))
    }

    /// Decisions › the rules the knowledge graph breaks, and the digest an exception is made on.
    pub(super) fn violations_look(
        &self,
        page: NonZeroUsize,
    ) -> Result<api::ViolationsView, api::Error> {
        let p = self.prepared()?;
        let (items, total) = self.violations_now(&p, page.get())?;
        Ok(api::ViolationsView {
            items,
            total,
            digest: self.link_proposals(page)?.digest,
        })
    }

    /// The breaches a person may keep as an exception: is it one the graph has now?
    pub(super) fn is_violation(
        &self,
        node: &api::Name,
        rule: &str,
        other: Option<&api::Name>,
    ) -> Result<bool, api::Error> {
        let p = self.prepared()?;
        let (all, _) = self.violations_now(&p, usize::MAX)?;
        Ok(all.iter().any(|v| {
            &v.node.id == node && v.rule == rule && v.other.as_ref().map(|o| &o.id) == other
        }))
    }

    /// Seal a breach a person kept as an exception, with why.
    pub(super) fn keep_exception(
        &self,
        node: &api::Name,
        rule: &str,
        other: Option<&api::Name>,
        why: &str,
        by: &str,
    ) -> Result<(), api::Error> {
        let p = self.prepared()?;
        let k = knowledge(
            &machines_of(&p),
            &p.tree,
            &p.paths,
            &p.bindings,
            &p.rows,
            &[],
        );
        let id = exception_key(&k, node.as_str(), rule, other.map(api::Name::as_str))
            .ok_or(api::Error::NotFound)?;
        self.hub_submit_all(vec![kyubi_context_contract::evidence::Evidence {
            subject: kyubi_context_contract::evidence::Subject {
                kind: kyubi_context_contract::evidence::SubjectKind::Asset,
                id,
            },
            claim: kyubi_context_contract::evidence::ClaimKind::Exception,
            value: "kept".to_owned(),
            source: kyubi_context_contract::evidence::Source::Person,
            weight: 1.0,
            reasons: vec![why.trim().to_owned()],
            at_ms: (self.now)().get(),
            by: Some(by.to_owned()),
        }])
    }

    /// What a pending change would break that the graph does not break now, for its review.
    pub(super) fn breaks_of(
        &self,
        work: &super::Work,
    ) -> Result<Vec<api::ViolationView>, api::Error> {
        let p = self.prepared()?;
        let confirmed = self.confirmed_links()?;
        let now = knowledge(
            &machines_of(&p),
            &p.tree,
            &p.paths,
            &p.bindings,
            &p.rows,
            &confirmed,
        );
        let after = match work {
            super::Work::Link { change, .. } => {
                let added = match change {
                    api::RelationshipChange::ProposeRelationship {
                        from, relation, to, ..
                    } => Some((
                        p.paths.get(from).cloned(),
                        relation.clone(),
                        p.paths.get(to).cloned(),
                    )),
                    api::RelationshipChange::DecideRelationship {
                        proposal,
                        approve: true,
                    } => self
                        .waiting_link(proposal)?
                        .map(|(relation, from, to)| (Some(from), relation, Some(to))),
                    _ => None,
                };
                let Some((Some(from), relation, Some(to))) = added else {
                    return Ok(Vec::new());
                };
                let mut links = confirmed.clone();
                links.push(kyubi_context::context_mapping::ConfirmedLink { relation, from, to });
                knowledge(
                    &machines_of(&p),
                    &p.tree,
                    &p.paths,
                    &p.bindings,
                    &p.rows,
                    &links,
                )
            }
            super::Work::Mapping(draft, _) => {
                let channels = kyubi_collector::workspace::load(&self.config)
                    .map_err(|_| api::Error::Unavailable)?;
                let schema = channels
                    .context
                    .mapping_schema()
                    .map_err(|_| api::Error::Unavailable)?;
                let bytes = std::fs::read(draft).map_err(|_| api::Error::Unavailable)?;
                let rows = kyubi_mapping_csv::read_mapping_with(&schema, &bytes)
                    .map_err(|_| api::Error::InvalidRequest)?;
                let stored = kyubi_base::mapping_view::Stored { rows: rows.clone() };
                let model =
                    kyubi_base::model_show::Model::build(&stored, &p.configured, None, &p.context)
                        .map_err(|_| api::Error::InvalidRequest)?;
                let mut tree = std::collections::HashMap::new();
                let mut paths = std::collections::HashMap::new();
                super::flatten(None, "", &[], &model.nodes, &mut tree, &mut paths)?;
                let mut bindings = std::collections::HashMap::new();
                super::views::bindings("", &model.nodes, &rows, &mut bindings)?;
                let flat: std::collections::HashMap<_, _> = tree
                    .values()
                    .flatten()
                    .map(|n: &api::PlantNode| (n.id.clone(), n.clone()))
                    .collect();
                let mut nodes = std::collections::HashMap::new();
                for (parent, children) in &tree {
                    let parent_node = parent.as_ref().and_then(|id| flat.get(id)).cloned();
                    for node in children {
                        nodes.insert(node.id.clone(), (node.clone(), parent_node.clone()));
                    }
                }
                let machines = super::views::machine_inventory(&nodes, &channels, &bindings, &rows)
                    .into_iter()
                    .map(|m| m.node.id)
                    .collect();
                knowledge(&machines, &tree, &paths, &bindings, &rows, &confirmed)
            }
            _ => return Ok(Vec::new()),
        };
        let fresh = kyubi_context::conformance::Conformance::default;
        let key = |v: &kyubi_context::conformance::Violation| {
            (
                v.node.clone(),
                v.rule.clone(),
                v.other.clone(),
                v.breach.clone(),
            )
        };
        let before: BTreeSet<_> = fresh()
            .check(&p.ontology, &now.nodes, &now.links, usize::MAX)
            .0
            .iter()
            .map(key)
            .collect();
        let (found, _) = fresh().check(&p.ontology, &after.nodes, &after.links, usize::MAX);
        Ok(found
            .iter()
            .filter(|v| !before.contains(&key(v)))
            .take(self.screens.page_items.get())
            .filter_map(|v| after.view(v))
            .collect())
    }
}
