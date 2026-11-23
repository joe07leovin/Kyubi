//! Read-only model projection over the active context, with no built-in hierarchy.
use crate::{cli::ModelShowArgs, mapping_view::Stored};
use kyubi_context::{mapping_rules::RawMappingRow, schema_pack::Engine};
use kyubi_context_contract::context::{ContextResolver, Level};
use kyubi_core::{SourceChannel, WorkspaceReference, WorkspaceReferenceEntry};
use serde::Serialize;
use std::{
    collections::{BTreeMap, HashSet},
    io::Write,
    path::Path,
};

/// One level of the plant tree.
#[derive(Default, Serialize)]
pub struct Node {
    /// The level's id from the schema pack and its segment; not part of `model show --json`.
    #[serde(skip)]
    pub level: (String, String),
    /// Exact bound tags in this subtree; shared by the screen projection.
    #[serde(skip)]
    pub bindings: Vec<(String, String)>,
    /// Exact bound tags of this level's own details.
    #[serde(skip)]
    pub detail_bindings: Vec<(String, String)>,
    /// The machine type, when the level is equipment.
    pub class: Option<String>,
    /// The signals at this level, as `model show` prints them.
    pub details: Vec<String>,
    /// The levels below, by segment.
    pub children: BTreeMap<String, Node>,
}
/// The plant tree of the current mapping and the tags left out of it.
#[derive(Default, Serialize)]
pub struct Model {
    /// The top levels, by segment.
    pub nodes: BTreeMap<String, Node>,
    /// Tags answered No.
    pub declined: usize,
    /// Tags answered Not sure.
    pub not_sure: usize,
    /// Tags the mapping does not name.
    pub not_in_mapping: usize,
}
fn details(row: &RawMappingRow) -> String {
    [
        row.signal_property.clone(),
        row.uom.clone(),
        if row.min.is_empty() && row.max.is_empty() {
            String::new()
        } else {
            format!("{}–{}", row.min, row.max)
        },
    ]
    .into_iter()
    .filter(|s| !s.is_empty())
    .collect::<Vec<_>>()
    .join(", ")
}
fn resolved(
    engine: &Engine,
    row: &RawMappingRow,
) -> anyhow::Result<kyubi_context_contract::context::ResolvedContext> {
    let mut fields = engine.defaults().clone();
    for c in engine.columns() {
        let value = row.cell(&c.name);
        if !value.is_empty() {
            fields.insert(c.name.clone(), value.into());
        }
    }
    for l in engine.pack.levels.as_deref().unwrap_or_default() {
        let key = l.field.as_ref().unwrap_or(&l.id);
        let value = row.cell(key);
        if !value.is_empty() {
            fields.insert(key.clone(), value.into());
        }
    }
    fields.insert("device".into(), row.device.clone());
    Ok(engine.resolve(&fields, &row.address)?)
}
impl Model {
    /// Build the tree from a stored mapping.
    pub fn build(
        stored: &Stored,
        configured: &[SourceChannel],
        classes: Option<&HashSet<&str>>,
        engine: &Engine,
    ) -> anyhow::Result<Self> {
        let mut model = Self {
            declined: stored.declined(),
            ..Default::default()
        };
        let mapped = stored.mapped().count();
        model.not_sure = stored.rows.len() - mapped - model.declined;
        let known: HashSet<_> = stored
            .rows
            .iter()
            .map(|r| (r.device.as_str(), r.address.as_str()))
            .collect();
        model.not_in_mapping = configured
            .iter()
            .filter(|c| !known.contains(&(c.device.as_str(), c.address.as_str())))
            .count();
        for row in stored.mapped() {
            if classes.is_some_and(|set| !set.contains(row.equipment_class.as_str())) {
                continue;
            }
            let context = resolved(engine, row)?;
            let mut levels = context.path.components().to_vec();
            if levels.is_empty() {
                levels.push(Level {
                    id: row.device.clone(),
                    segment: row.address.clone(),
                });
            }
            let mut children = &mut model.nodes;
            for (at, level) in levels.iter().enumerate() {
                let node = children
                    .entry(format!("{} {}", level.id, level.segment))
                    .or_insert_with(|| Node {
                        level: (level.id.clone(), level.segment.clone()),
                        ..Node::default()
                    });
                node.bindings
                    .push((row.device.clone(), row.address.clone()));
                // The machine (the schema's owner level) is what the row's kind names: "is a".
                if engine.pack.owner_level.as_deref() == Some(level.id.as_str())
                    && !row.equipment_class.is_empty()
                {
                    node.class
                        .get_or_insert_with(|| row.equipment_class.clone());
                }
                if at + 1 == levels.len() {
                    node.detail_bindings
                        .push((row.device.clone(), row.address.clone()));
                    node.class
                        .get_or_insert_with(|| row.equipment_class.clone());
                    node.details
                        .push(format!("{} | {}", row.device, details(row)));
                }
                children = &mut node.children;
            }
        }
        Ok(model)
    }
    fn unmapped(&self) -> usize {
        self.declined + self.not_sure + self.not_in_mapping
    }
}
pub(crate) fn reference(config: &Path) -> anyhow::Result<WorkspaceReference> {
    let channels = kyubi_collector::workspace::load(config)?;
    let stored = crate::mapping_view::load(config)?;
    let mut entries = Vec::new();
    for row in stored.mapped() {
        let context = resolved(&channels.context, row)?;
        entries.push(WorkspaceReferenceEntry {
            label: context.path.to_string(),
            class: (!row.equipment_class.is_empty()).then(|| row.equipment_class.clone()),
            details: vec![row.device.clone(), details(row)],
        });
    }
    let configured = crate::mapping_import::configured_channels(&channels, false)?;
    let model = Model::build(&stored, &configured, None, &channels.context)?;
    Ok(WorkspaceReference {
        summary: format!(
            "Applied mapping | {} members | {} unmapped tags",
            entries.len(),
            model.unmapped()
        ),
        entries,
    })
}
/// `kyubi model show`: print the plant tree, or JSON.
pub fn run(config: &Path, args: &ModelShowArgs) -> anyhow::Result<()> {
    run_with(config, args, &mut std::io::stdout())
}
pub(crate) fn run_with(
    config: &Path,
    args: &ModelShowArgs,
    out: &mut dyn Write,
) -> anyhow::Result<()> {
    let channels = kyubi_collector::workspace::load(config)?;
    let stored = crate::mapping_view::load(config)?;
    let configured = crate::mapping_import::configured_channels(&channels, false)?;
    let ontology = kyubi_collector::ontology::selected(channels.ontology.as_ref());
    let classes = match &args.class {
        Some(class) if !ontology.has_class(class) => anyhow::bail!("unknown machine type"),
        Some(class) => Some(
            std::iter::once(class.as_str())
                .chain(ontology.descendants(class))
                .collect(),
        ),
        None => None,
    };
    render(
        &Model::build(&stored, &configured, classes.as_ref(), &channels.context)?,
        args.json,
        out,
    )
}
fn render(model: &Model, json: bool, out: &mut dyn Write) -> anyhow::Result<()> {
    if json {
        writeln!(out, "{}", serde_json::to_string_pretty(model)?)?;
        return Ok(());
    }
    fn tree(name: &str, node: &Node) -> termtree::Tree<String> {
        let mut tree = termtree::Tree::new(
            if let Some(class) = &node.class
                && !class.is_empty()
            {
                format!("{name} ({class})")
            } else {
                name.into()
            },
        );
        for detail in &node.details {
            tree.push(detail.clone());
        }
        for (name, child) in &node.children {
            tree.push(tree_node(name, child));
        }
        tree
    }
    fn tree_node(name: &str, node: &Node) -> termtree::Tree<String> {
        tree(name, node)
    }
    for (name, node) in &model.nodes {
        write!(out, "{}", tree(name, node))?;
    }
    if model.nodes.is_empty() {
        writeln!(out, "Nothing is mapped yet: kyubi mapping import <file>")?;
    }
    writeln!(
        out,
        "Unmapped: {} tags ({} answered No, {} Not sure, {} not in the mapping file).",
        model.unmapped(),
        model.declined,
        model.not_sure,
        model.not_in_mapping
    )?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_schema_preserves_source_identity_filters_and_counts() {
        let engine = Engine::empty(std::num::NonZeroUsize::new(100000).unwrap());
        let stored = Stored {
            rows: vec![
                RawMappingRow {
                    device: "d".into(),
                    address: "raw/+/#".into(),
                    equipment_class: "pump".into(),
                    status: "confirmed".into(),
                    ..Default::default()
                },
                RawMappingRow {
                    status: "ignore".into(),
                    ..Default::default()
                },
                RawMappingRow {
                    status: "suggested".into(),
                    ..Default::default()
                },
            ],
        };
        let model = Model::build(&stored, &[], None, &engine).unwrap();
        assert!(model.nodes.contains_key("d raw/+/#"));
        assert_eq!(model.unmapped(), 2);
        let classes = HashSet::from(["tank"]);
        assert!(
            Model::build(&stored, &[], Some(&classes), &engine)
                .unwrap()
                .nodes
                .is_empty()
        );
        let mut out = Vec::new();
        render(&model, true, &mut out).unwrap();
        assert!(serde_json::from_slice::<serde_json::Value>(&out).unwrap()["nodes"].is_object());
    }
    #[test]
    fn empty_model_gives_a_next_action() {
        let mut out = Vec::new();
        render(&Model::default(), false, &mut out).unwrap();
        assert!(
            String::from_utf8(out)
                .unwrap()
                .contains("Nothing is mapped yet")
        );
    }
}
