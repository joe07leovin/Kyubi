//! Area-local coordinates, resolved before rendering so drawing bounds exist on first paint.
use crate::{Error, Limits, diagram::Grid, fail};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) fn layout(
    context: &Map<String, Value>,
    grid: Grid,
    limits: Limits,
) -> Result<Value, Error> {
    let list = |key: &str| {
        context
            .get(key)
            .and_then(Value::as_array)
            .ok_or_else(|| fail!("process areas need {key}"))
    };
    let machines = list("process_machines")?;
    let relations = list("relations")?;
    let styles = &context["values"]["connections"];
    let mut groups: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    let mut membership = 0;
    for machine in machines {
        let id = machine["id"]
            .as_str()
            .ok_or_else(|| fail!("machine lacks an id"))?;
        let mut area = id.rsplit_once('/').map_or("", |(area, _)| area);
        loop {
            membership += 1;
            if membership > limits.items {
                return Err(fail!("too many area members"));
            }
            groups.entry(area).or_default().insert(id);
            if let Some((parent, _)) = area.rsplit_once('/') {
                area = parent;
            } else {
                break;
            }
        }
    }
    let mut areas = Vec::new();
    for (area, local) in groups {
        let mut visible = local.clone();
        let mut edges = Vec::new();
        for relation in relations {
            let (Some(from), Some(to), Some(kind)) = (
                relation["from"].as_str(),
                relation["to"].as_str(),
                relation["kind"].as_str(),
            ) else {
                continue;
            };
            if (local.contains(from) || local.contains(to))
                && let Some(style) = styles.get(kind)
            {
                visible.extend([from, to]);
                edges.push((from, to, kind, style));
            }
        }
        let mut positions = BTreeMap::new();
        let mut nodes = Vec::new();
        for m in machines {
            let Some(id) = m["id"].as_str().filter(|id| visible.contains(id)) else {
                continue;
            };
            let column = i64::try_from(nodes.len()).map_err(|_| fail!("too many columns"))?;
            let x = column
                .checked_mul(grid.column)
                .and_then(|n| n.checked_add(grid.margin))
                .ok_or_else(|| fail!("area width overflows grid"))?;
            positions.insert(id, (x, grid.row));
            let mut node = m.clone();
            node["x"] = x.into();
            node["y"] = grid.row.into();
            nodes.push(node);
        }
        let mut segments = Vec::new();
        for (from, to, kind, style) in edges {
            let (Some(&(x1, y1)), Some(&(x2, y2))) = (positions.get(from), positions.get(to))
            else {
                continue;
            };
            let center = |x: i64, half: i64| {
                x.checked_add(half)
                    .ok_or_else(|| fail!("area coordinate overflow"))
            };
            let start = center(x1, grid.node_width / 2)?;
            let end = center(x2, grid.node_width / 2)?;
            let start_y = center(y1, grid.node_height / 2)?;
            let end_y = center(y2, grid.node_height / 2)?;
            let width: u32 = style["width"]
                .as_str()
                .and_then(|w| w.parse().ok())
                .filter(|w| *w > 0)
                .ok_or_else(|| fail!("invalid line width"))?;
            let detour = end <= start || end.abs_diff(start) > grid.column as u64;
            segments.push(json!({"from":from,"to":to,"kind":kind,"width":width,"style":style,"x1":start,"x2":end,"y":start_y,"y1":start_y,"y2":end_y,"detour":detour,"lane":grid.row/2}));
        }
        areas.push(json!({"id":area,"machines":nodes,"edges":segments}));
    }
    Ok(Value::Array(areas))
}
