//! The `diagram` view: the site's plant graph laid out on a grid, deterministically (the same
//! model always gives the same picture, so a diagram diffs and seals). The tree of paths goes
//! left to right, one column per level, one row per machine; a parent sits level with the middle
//! of its children. Relations between machines are drawn as curves on the right of their
//! nodes. The sizes are the pack's own (`[grid]`), never the engine's.
use crate::views::Views;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A pack's grid, in its own units (pixels for SVG).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grid {
    /// From one level's column to the next.
    pub column: i64,
    /// From one row to the next.
    pub row: i64,
    /// A node's width.
    pub node_width: i64,
    /// A node's height.
    pub node_height: i64,
    /// Space around the drawing.
    pub margin: i64,
    /// How an area no source placed is arranged (the drawing engine's choice; one row when
    /// the pack does not say).
    #[serde(default)]
    pub arrangement: kyubi_drawing::Arrangement,
    /// Room under a machine for its name, kept clear of routed pipes.
    #[serde(default)]
    pub label: i64,
    /// How wide a name may be, centred under its machine.
    #[serde(default)]
    pub label_width: i64,
    /// How many times a layered area reorders its columns.
    #[serde(default)]
    pub sweeps: usize,
}

/// One box: the site, a level of a path, or a machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Node {
    /// Unique in the diagram (`N1`…).
    pub xid: String,
    /// What it says.
    pub label: String,
    /// Its path (empty for the site).
    pub path: String,
    /// Its level (the site is 0).
    pub depth: i64,
    /// Top left corner and size.
    pub x: i64,
    /// Top left corner and size.
    pub y: i64,
    /// Top left corner and size.
    pub w: i64,
    /// Top left corner and size.
    pub h: i64,
    /// Whether it is a machine (has signals of its own).
    pub machine: bool,
}

/// A line: part of (parent to child, straight) or a relation (a curve with two control points).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Edge {
    /// `part` or the relation's kind.
    pub kind: String,
    /// Whether it is a relation (a curve) rather than part of the tree.
    pub relation: bool,
    /// The node it leaves (`xid`).
    pub from: String,
    /// The node it reaches (`xid`).
    pub to: String,
    /// Start.
    pub x1: i64,
    /// Start.
    pub y1: i64,
    /// First control point (equal to the start for a straight line).
    pub cx1: i64,
    /// First control point.
    pub cy1: i64,
    /// Second control point (equal to the end for a straight line).
    pub cx2: i64,
    /// Second control point.
    pub cy2: i64,
    /// End.
    pub x2: i64,
    /// End.
    pub y2: i64,
}

/// The laid-out picture.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Diagram {
    /// Total width.
    pub width: i64,
    /// Total height.
    pub height: i64,
    /// Boxes, site first, then in path order.
    pub nodes: Vec<Node>,
    /// Lines, tree first, then relations.
    pub edges: Vec<Edge>,
}

/// Lay out `views` on `grid`.
pub fn layout(views: &Views, grid: Grid) -> Diagram {
    // Every prefix of every machine's path, with its children.
    let mut children: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for machine in &views.machines {
        let mut parent = String::new();
        for level in &machine.levels {
            let path = if parent.is_empty() {
                level.clone()
            } else {
                format!("{parent}/{level}")
            };
            let list = children.entry(parent.clone()).or_default();
            if !list.contains(&path) {
                list.push(path.clone());
            }
            parent = path;
        }
    }
    let machines: BTreeMap<&str, ()> = views.machines.iter().map(|m| (m.id.as_str(), ())).collect();
    let mut nodes = Vec::new();
    let mut edges = Vec::new();
    let mut rows = 0_i64;
    // Depth-first: a leaf takes the next row; a parent the middle of its children.
    #[allow(clippy::too_many_arguments)]
    fn place(
        path: &str,
        depth: i64,
        label: &str,
        children: &BTreeMap<String, Vec<String>>,
        machines: &BTreeMap<&str, ()>,
        grid: Grid,
        rows: &mut i64,
        nodes: &mut Vec<Node>,
        edges: &mut Vec<Edge>,
    ) -> i64 {
        let at = nodes.len();
        nodes.push(Node {
            xid: format!("N{}", at + 1),
            label: label.to_owned(),
            path: path.to_owned(),
            depth,
            x: grid.margin + depth * grid.column,
            y: 0,
            w: grid.node_width,
            h: grid.node_height,
            machine: machines.contains_key(path),
        });
        let kids = children.get(path).cloned().unwrap_or_default();
        let y = if kids.is_empty() {
            let y = grid.margin + *rows * grid.row;
            *rows += 1;
            y
        } else {
            let ys: Vec<i64> = kids
                .iter()
                .map(|kid| {
                    let name = kid.rsplit('/').next().unwrap_or(kid);
                    place(
                        kid,
                        depth + 1,
                        name,
                        children,
                        machines,
                        grid,
                        rows,
                        nodes,
                        edges,
                    )
                })
                .collect();
            (ys[0] + ys[ys.len() - 1]) / 2
        };
        nodes[at].y = y;
        // Lines from this node to its children, now that every y is known.
        let (x1, y1) = (nodes[at].x + grid.node_width, y + grid.node_height / 2);
        for kid in &kids {
            if let Some(child) = nodes.iter().find(|n| &n.path == kid) {
                let (x2, y2) = (child.x, child.y + grid.node_height / 2);
                edges.push(Edge {
                    kind: "part".into(),
                    relation: false,
                    from: nodes[at].xid.clone(),
                    to: child.xid.clone(),
                    x1,
                    y1,
                    cx1: x1,
                    cy1: y1,
                    cx2: x2,
                    cy2: y2,
                    x2,
                    y2,
                });
            }
        }
        y
    }
    place(
        "",
        0,
        &views.site.name,
        &children,
        &machines,
        grid,
        &mut rows,
        &mut nodes,
        &mut edges,
    );
    for relation in &views.relations {
        let (Some(from), Some(to)) = (
            nodes.iter().find(|n| n.path == relation.from),
            nodes.iter().find(|n| n.path == relation.to),
        ) else {
            continue;
        };
        let (x1, y1) = (from.x + from.w, from.y + from.h / 2);
        let (x2, y2) = (to.x + to.w, to.y + to.h / 2);
        let bow = grid.column / 2;
        edges.push(Edge {
            kind: relation.kind.clone(),
            relation: true,
            from: from.xid.clone(),
            to: to.xid.clone(),
            x1,
            y1,
            cx1: x1 + bow,
            cy1: y1,
            cx2: x2 + bow,
            cy2: y2,
            x2,
            y2,
        });
    }
    let depth = nodes.iter().map(|n| n.depth).max().unwrap_or(0);
    Diagram {
        width: 2 * grid.margin + depth * grid.column + grid.node_width + grid.column / 2,
        height: 2 * grid.margin + rows.max(1) * grid.row,
        nodes,
        edges,
    }
}
