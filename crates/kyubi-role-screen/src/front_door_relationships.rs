//! Model › a machine › Relationships (owner-approved docs/designs/relationships.html): the
//! machine's neighbourhood in the confirmed model, its kind's rules from the packs checked on its
//! own signals, and how a SQL output lays the model out. A read: it changes nothing.
use super::{Ports, Prepared};
use kyubi_context_contract::context::{ContextResolver as _, ExpectationEffect, RelationshipKind};
use kyubi_engine_api as api;
use std::num::NonZeroUsize;

impl Ports {
    pub(super) fn relationships(
        &self,
        machine: &api::Name,
        page: NonZeroUsize,
    ) -> Result<api::RelationshipsView, api::Error> {
        let p = self.prepared()?;
        let channels =
            kyubi_collector::workspace::load(&self.config).map_err(|_| api::Error::Unavailable)?;
        let mut view = relationships(&p, &channels.context, machine, page)?;
        self.links_of(&p, machine, &mut view)?;
        Ok(view)
    }
}

/// The view, from the prepared mapping and the context engine (its packs).
pub(super) fn relationships(
    p: &Prepared,
    context: &kyubi_context::schema_pack::Engine,
    machine: &api::Name,
    page: NonZeroUsize,
) -> Result<api::RelationshipsView, api::Error> {
    let (node, _) = p.nodes.get(machine).ok_or(api::Error::NotFound)?;
    // "part of": the containers, nearest first.
    let mut part_of = Vec::new();
    let mut at = machine.clone();
    while let Some((_, Some(parent))) = p.nodes.get(&at) {
        if part_of.iter().any(|n: &api::PlantNode| n.id == parent.id) {
            break;
        }
        part_of.push(parent.clone());
        at = parent.id.clone();
    }
    // "has part": the nodes it holds that are not signals (a signal has no level).
    let held: Vec<api::PlantNode> = p
        .tree
        .get(&Some(machine.clone()))
        .map(|children| {
            children
                .iter()
                .filter(|c| c.level.is_some())
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    let has_part_not_shown = held.len().saturating_sub(page.get()) as u64;
    let has_part = held.into_iter().take(page.get()).collect();
    // "is a": the kind, then what the packs say it is a kind of.
    let mut is_a = Vec::new();
    let mut kind = node.class.clone();
    while let Some(k) = kind.take() {
        if is_a.contains(&k) {
            break;
        }
        kind = context
            .relationships(&k)
            .into_iter()
            .find(|r| r.relationship == RelationshipKind::Inherits)
            .map(|r| r.target);
        is_a.push(k);
    }
    // The kind's rules, each with this machine's own signals that answer it.
    let rows: Vec<_> = p
        .bindings
        .get(machine)
        .into_iter()
        .flatten()
        .map(|i| &p.rows[*i])
        .collect();
    let rules = node
        .class
        .as_deref()
        .map(|kind| context.expected(kind))
        .unwrap_or_default()
        .into_iter()
        .map(|rule| {
            let found = rows
                .iter()
                .filter(|row| {
                    rule.alternatives.iter().any(|alt| {
                        let measure = if row.signal_property.is_empty() {
                            row.signal.as_str()
                        } else {
                            row.signal_property.as_str()
                        };
                        measure.eq_ignore_ascii_case(&alt.measure)
                            && alt.sort.as_ref().is_none_or(|sort| {
                                let have = row.cell("signal_sort");
                                have.is_empty() || have.eq_ignore_ascii_case(sort)
                            })
                    })
                })
                .map(|row| api::RuleSignal {
                    tag: api::TagRef {
                        device: row.device.clone(),
                        address: row.address.clone(),
                    },
                    name: if row.signal.is_empty() {
                        row.address.clone()
                    } else {
                        row.signal.clone()
                    },
                    unit: (!row.uom.is_empty()).then(|| row.uom.clone()),
                })
                .collect();
            api::KindRuleView {
                effect: match rule.effect {
                    ExpectationEffect::Required => api::KindRuleEffect::Must,
                    ExpectationEffect::Usual => api::KindRuleEffect::Usual,
                    ExpectationEffect::Allowed => api::KindRuleEffect::Can,
                    ExpectationEffect::Forbidden => api::KindRuleEffect::MustNot,
                },
                measures: rule
                    .alternatives
                    .iter()
                    .map(|a| a.measure.clone())
                    .collect(),
                sentence: rule.sentence,
                kind: rule.kind,
                found,
            }
        })
        .collect();
    // The model's entities as a SQL output lays them out (the schema pack's shape).
    let tables = context
        .shape()
        .into_iter()
        .map(|(entity, definition)| api::ModelTableView {
            entity,
            columns: definition.attributes.keys().cloned().collect(),
            references: definition.references.into_iter().collect(),
        })
        .collect();
    Ok(api::RelationshipsView {
        machine: node.clone(),
        schema: context.pack.id.clone(),
        is_a,
        part_of,
        has_part,
        has_part_not_shown,
        links_out: Vec::new(),
        links_in: Vec::new(),
        link_kinds: Vec::new(),
        proposed: Vec::new(),
        rules,
        tables,
    })
}
