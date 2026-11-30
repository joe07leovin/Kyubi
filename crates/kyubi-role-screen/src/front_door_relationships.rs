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
        let mut kinds: Vec<String> = p.machines.iter().filter_map(|m| m.kind.clone()).collect();
        kinds.sort();
        kinds.dedup();
        view.outputs = model_outputs(&channels.installed.connections, &kinds);
        view.kinds = kinds;
        if let Some(site) = &self.vocabulary {
            let limit = page.get().min(self.screens.page_items.get());
            view.evidenced_kinds = site
                .terms("", Some("equipment_classes"), limit)
                .map_err(|_| api::Error::Unavailable)?
                .into_iter()
                .map(|term| term.label)
                .collect();
            if let Some(kind) = &view.machine.class {
                view.broader = site
                    .broader(kind, limit)
                    .map_err(|_| api::Error::Unavailable)?;
            }
        }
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
        broader: Vec::new(),
        evidenced_kinds: Vec::new(),
        kinds: Vec::new(),
        outputs: Vec::new(),
    })
}

/// The SQL outputs' layout data this engine knows by name: the shipped model layout's key and
/// its name templates (the output package owns its layouts; these are data files, read as data).
const LAYOUT_POLICY: &str = include_str!("../../kyubi-sql-sink/layouts/policy.toml");
const MODEL_LAYOUT: &str = include_str!("../../kyubi-sql-sink/layouts/context.toml");

/// A kind as the model layout names its view: lower case, anything else `_`; only plain words
/// get a view (as the SQL output decides).
fn kind_view(template: &str, table: &str, kind: &str) -> Option<String> {
    let plain = !kind.is_empty()
        && kind
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.'));
    let slug: String = kind
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    plain.then(|| template.replace("{table}", table).replace("{kind}", &slug))
}

/// The configured outputs that write the model to SQL (a sink with a `model` setting), and the
/// register and per-kind view names their model tables take, for the model's `kinds`.
pub(super) fn model_outputs(
    connections: &[kyubi_adapter_contract::installed_sources::InstalledConnection],
    kinds: &[String],
) -> Vec<api::ModelOutputView> {
    let policy: Option<toml::Value> = toml::from_str(LAYOUT_POLICY).ok();
    let model_key = policy
        .as_ref()
        .and_then(|p| p.get("tables"))
        .and_then(toml::Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let setting = policy
        .as_ref()
        .and_then(|p| p.get("setting"))
        .and_then(toml::Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let model: Option<toml::Value> = toml::from_str(MODEL_LAYOUT).ok();
    let current = model
        .as_ref()
        .and_then(|m| m.get("derive"))
        .and_then(|d| d.get("current"));
    let register = current
        .and_then(|c| c.get("register"))
        .and_then(toml::Value::as_str);
    let views = current
        .and_then(|c| c.get("kinds"))
        .and_then(|k| k.get("view"))
        .and_then(toml::Value::as_str);
    connections
        .iter()
        .filter(|c| c.resource == kyubi_adapter_contract::adapter::ResourceKind::Sink)
        .filter_map(|c| {
            let layout = c.settings.values.get(&setting)?.clone();
            let table = c.settings.values.get("table").cloned();
            let on_model = !model_key.is_empty() && layout == model_key;
            let base = table.clone().filter(|_| on_model);
            let named = |template: Option<&str>| template.map(str::to_owned).zip(base.clone());
            Some(api::ModelOutputView {
                id: c.id.clone(),
                register: named(register).map(|(t, base)| t.replace("{table}", &base)),
                kind_views: named(views)
                    .map(|(t, base)| {
                        kinds
                            .iter()
                            .filter_map(|k| kind_view(&t, &base, k).map(|v| (k.clone(), v)))
                            .collect()
                    })
                    .unwrap_or_default(),
                table,
                layout,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use kyubi_adapter_contract::adapter::ResourceKind;
    use kyubi_adapter_contract::connection_setup::SetupDraft;
    use kyubi_adapter_contract::installed_sources::InstalledConnection;
    use std::collections::BTreeMap;

    fn connection(
        id: &str,
        resource: ResourceKind,
        values: &[(&str, &str)],
    ) -> InstalledConnection {
        InstalledConnection {
            id: id.into(),
            resource,
            adapter: "native-postgres".into(),
            version: "1.0.0".into(),
            digest: "00".into(),
            runtime: None,
            enabled: true,
            channels: vec![],
            settings: SetupDraft {
                adapter: "native-postgres".into(),
                values: values
                    .iter()
                    .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                    .collect::<BTreeMap<_, _>>(),
            },
            policy: toml::from_str(kyubi_config::installed_sources::DEFAULTS).unwrap(),
        }
    }

    #[test]
    fn an_output_on_the_model_layout_names_its_register_and_a_view_per_kind() {
        let kinds = vec![
            "centrifugal pump".to_owned(),
            "tank".to_owned(),
            "odd'kind".to_owned(),
        ];
        let outputs = model_outputs(
            &[
                connection(
                    "plant-db",
                    ResourceKind::Sink,
                    &[("table", "plant"), ("model", "tables")],
                ),
                connection(
                    "readings-only",
                    ResourceKind::Sink,
                    &[("table", "raw"), ("model", "none")],
                ),
                connection("broker", ResourceKind::Sink, &[("topic", "x")]),
                connection("press", ResourceKind::Signals, &[("model", "tables")]),
            ],
            &kinds,
        );
        assert_eq!(outputs.len(), 2, "only outputs with a model setting");
        let model = &outputs[0];
        assert_eq!(model.register.as_deref(), Some("plant_point_register"));
        assert_eq!(
            model.kind_views,
            [
                (
                    "centrifugal pump".to_owned(),
                    "plant_kind_centrifugal_pump".to_owned()
                ),
                ("tank".to_owned(), "plant_kind_tank".to_owned()),
            ],
            "a kind that is not plain words gets no view, as the output decides"
        );
        // Another layout: its names are the output's own, so none are claimed here.
        assert_eq!(outputs[1].layout, "none");
        assert!(outputs[1].register.is_none() && outputs[1].kind_views.is_empty());
    }
}
