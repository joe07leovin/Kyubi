//! Read-only model projection over the active context, with no built-in hierarchy. The tree is
//! everything a source declared plus everything the tags map to; a node can be in one or both.
//! What declared a thing (a drawing, a program, a list) is not known here: a declaration is an
//! identity, a place and a type.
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
    /// The declarations that say this thing exists, by identity; empty when only tags do.
    #[serde(skip)]
    pub declared: Vec<String>,
}
/// How a thing of the model is known: by what was declared, by what is measured, or both.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Presence {
    /// A source declared it and tags are mapped to it.
    Measured,
    /// A source declared it and no tag is mapped to it: known, not measured.
    DeclaredOnly,
    /// Tags are mapped to it and no source declared it.
    Undeclared,
}
impl Node {
    /// How this thing is known.
    pub fn presence(&self) -> Presence {
        match (self.declared.is_empty(), self.bindings.is_empty()) {
            (true, _) => Presence::Undeclared,
            (false, true) => Presence::DeclaredOnly,
            (false, false) => Presence::Measured,
        }
    }
}
/// One thing a source declared: its identity, its place from the top (level and segment
/// pairs, the last one the thing itself) and its type when the source's word named one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Declared {
    /// The declaration's identity.
    pub id: String,
    /// Where it sits.
    pub place: Vec<(String, String)>,
    /// Its type, as the mapping names types.
    pub class: Option<String>,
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
    /// Add what the sources declared. A declared thing whose place a mapping row also names
    /// is the same node (the node's identity is its path), now known both ways; one that no
    /// row names is a node with no tag under it. A declaration with no place adds nothing.
    pub fn declare<'a>(&mut self, declared: impl IntoIterator<Item = &'a Declared>) {
        for item in declared {
            let mut children = &mut self.nodes;
            for (at, (level, segment)) in item.place.iter().enumerate() {
                let node = children
                    .entry(format!("{level} {segment}"))
                    .or_insert_with(|| Node {
                        level: (level.clone(), segment.clone()),
                        ..Node::default()
                    });
                if at + 1 == item.place.len() {
                    node.declared.push(item.id.clone());
                    if node.class.as_deref().is_none_or(str::is_empty) {
                        node.class.clone_from(&item.class);
                    }
                }
                children = &mut node.children;
            }
        }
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
    fn declared(id: &str, place: &[(&str, &str)], class: Option<&str>) -> Declared {
        Declared {
            id: id.into(),
            place: place
                .iter()
                .map(|(level, segment)| ((*level).to_owned(), (*segment).to_owned()))
                .collect(),
            class: class.map(str::to_owned),
        }
    }
    fn at<'a>(model: &'a Model, path: &[&str]) -> &'a Node {
        let mut nodes = &model.nodes;
        let mut found = None;
        for key in path {
            let node = nodes.get(*key).unwrap();
            nodes = &node.children;
            found = Some(node);
        }
        found.unwrap()
    }
    /// A shape with a site, a group and a machine level, written as a pack's rows resolve.
    fn row(site: &str, group: &str, machine: &str, signal: &str) -> RawMappingRow {
        RawMappingRow {
            device: format!("site {site}"),
            address: format!("{group}/{machine}/{signal}"),
            status: "confirmed".into(),
            ..Default::default()
        }
    }
    #[test]
    fn the_tree_is_what_was_declared_plus_what_is_mapped_and_says_which() {
        let engine = Engine::empty(std::num::NonZeroUsize::new(100000).unwrap());
        // With no schema a row is one node: its source and address stand for its path.
        let stored = Stored {
            rows: vec![row("a", "hall", "p-1", "speed")],
        };
        let mapped = ("site a", "hall/p-1/speed");
        let both = declared("i1", &[mapped], Some("pump"));
        let only = declared("i2", &[("site a", "hall/p-2")], Some("tank"));
        let nowhere = declared("i3", &[], None);
        let before = Model::build(&stored, &[], None, &engine).unwrap();
        assert_eq!(
            at(&before, &["site a hall/p-1/speed"]).presence(),
            Presence::Undeclared
        );
        let mut model = Model::build(&stored, &[], None, &engine).unwrap();
        model.declare([&both, &only, &nowhere]);
        assert_eq!(model.nodes.len(), 2);
        let node = at(&model, &["site a hall/p-1/speed"]);
        assert_eq!(node.presence(), Presence::Measured);
        assert_eq!(node.declared, ["i1"]);
        let node = at(&model, &["site a hall/p-2"]);
        assert_eq!(node.presence(), Presence::DeclaredOnly);
        assert_eq!(node.class.as_deref(), Some("tank"));
        assert!(node.bindings.is_empty() && node.details.is_empty());
        // The counts of unmapped tags are about tags: a declaration changes none of them.
        assert_eq!(model.unmapped(), before.unmapped());
    }
    #[test]
    fn a_declared_thing_then_mapped_is_the_same_node_at_the_same_place() {
        let engine = Engine::empty(std::num::NonZeroUsize::new(100000).unwrap());
        let place = [("site a", "hall/p-9")];
        let item = declared("i9", &place, Some("pump"));
        let mut first = Model::build(&Stored { rows: vec![] }, &[], None, &engine).unwrap();
        first.declare([&item]);
        let key: Vec<String> = first.nodes.keys().cloned().collect();
        assert_eq!(at(&first, &[&key[0]]).presence(), Presence::DeclaredOnly);
        // A tag is mapped to that place later.
        let stored = Stored {
            rows: vec![RawMappingRow {
                device: "site a".into(),
                address: "hall/p-9".into(),
                status: "confirmed".into(),
                ..Default::default()
            }],
        };
        let mut second = Model::build(&stored, &[], None, &engine).unwrap();
        second.declare([&item]);
        assert_eq!(second.nodes.keys().cloned().collect::<Vec<_>>(), key);
        let node = at(&second, &[&key[0]]);
        assert_eq!(node.presence(), Presence::Measured);
        assert_eq!(
            (node.declared.as_slice(), node.bindings.len()),
            (&["i9".to_owned()][..], 1)
        );
        // The declared type stands where the mapping gives none.
        assert_eq!(node.class.as_deref(), Some("pump"));
    }
    #[test]
    fn five_thousand_declared_machines_and_twenty_thousand_tags_make_one_tree() {
        let engine = Engine::empty(std::num::NonZeroUsize::new(100000).unwrap());
        let (machines, tags) = (5_000_usize, 20_000_usize);
        // Four tags on each machine; the first thousand machines are declared too, and four
        // thousand more are declared with no tag at all.
        let stored = Stored {
            rows: (0..tags)
                .map(|n| RawMappingRow {
                    device: "site a".into(),
                    address: format!("hall/m-{:05}", n / 4),
                    signal_property: format!("s{}", n % 4),
                    status: "confirmed".into(),
                    ..Default::default()
                })
                .collect(),
        };
        let items: Vec<Declared> = (0..machines)
            .map(|n| {
                let name = format!("hall/m-{:05}", if n < 1_000 { n } else { n + 10_000 });
                declared(&format!("i{n}"), &[("site a", name.as_str())], None)
            })
            .collect();
        let started = std::time::Instant::now();
        let mut model = Model::build(&stored, &[], None, &engine).unwrap();
        let built = started.elapsed();
        let started = std::time::Instant::now();
        model.declare(&items);
        let merged = started.elapsed();
        let count = |presence| {
            model
                .nodes
                .values()
                .filter(|node| node.presence() == presence)
                .count()
        };
        assert_eq!(model.nodes.len(), 9_000);
        assert_eq!(
            (
                count(Presence::Measured),
                count(Presence::DeclaredOnly),
                count(Presence::Undeclared)
            ),
            (1_000, 4_000, 4_000)
        );
        let bound: usize = model.nodes.values().map(|node| node.bindings.len()).sum();
        assert_eq!(bound, tags);
        let held: usize = model
            .nodes
            .iter()
            .map(|(key, node)| {
                std::mem::size_of::<Node>()
                    + key.len()
                    + node.declared.iter().map(String::len).sum::<usize>()
                    + node
                        .bindings
                        .iter()
                        .chain(&node.detail_bindings)
                        .map(|(d, a)| d.len() + a.len() + 48)
                        .sum::<usize>()
                    + node.details.iter().map(|d| d.len() + 24).sum::<usize>()
            })
            .sum();
        eprintln!(
            "merged tree load: {tags} tags built in {built:?}, {machines} declared items merged \
             in {merged:?}, {} nodes, about {held} bytes held",
            model.nodes.len()
        );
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
