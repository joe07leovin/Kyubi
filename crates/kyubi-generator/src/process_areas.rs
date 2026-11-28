//! Area-local coordinates, resolved before rendering so drawing bounds exist on first paint.
use crate::{Error, Limits, diagram::Grid, fail};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) fn layout(
    context: &Map<String, Value>,
    drawing_points: &BTreeMap<String, crate::views::DrawingPoint>,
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
        // Where each machine sits and how each tie runs is the drawing engine's decision; this
        // only says what is in the area and writes the answer into the pack's context.
        let points: BTreeMap<&str, kyubi_drawing::Placed> = machines
            .iter()
            .filter_map(|m| m["id"].as_str())
            .filter(|id| visible.contains(id))
            .filter_map(|id| {
                drawing_points.get(id).map(|p| {
                    (
                        id,
                        kyubi_drawing::Placed {
                            frame: p.frame.clone(),
                            offset: p.offset,
                            size: p.size,
                        },
                    )
                })
            })
            .collect();
        let things: Vec<_> = machines
            .iter()
            .filter_map(|m| m["id"].as_str())
            .filter(|id| visible.contains(id))
            .map(|id| kyubi_drawing::Thing {
                id,
                placed: points.get(id),
            })
            .collect();
        let ties: Vec<_> = edges
            .iter()
            .map(|(from, to, _, _)| kyubi_drawing::Tie { from, to })
            .collect();
        let settings = kyubi_drawing::Settings {
            column: grid.column,
            row: grid.row,
            node_width: grid.node_width,
            node_height: grid.node_height,
            margin: grid.margin,
            label: grid.label,
            label_width: grid.label_width,
            sweeps: grid.sweeps,
            span: context["values"]["drawing_span"].as_i64(),
        };
        let drawn = kyubi_drawing::arrange_as(grid.arrangement, &things, &ties, settings).map_err(
            |why| match why {
                kyubi_drawing::Error::Frames => {
                    fail!("area {area} contains positions from different drawing frames")
                }
                kyubi_drawing::Error::Refused(why) => Error(why),
            },
        )?;
        let by_id: BTreeMap<&str, &Value> = machines
            .iter()
            .filter_map(|m| Some((m["id"].as_str()?, m)))
            .collect();
        let mut nodes = Vec::new();
        for node in &drawn.nodes {
            let mut machine = (*by_id
                .get(node.id)
                .ok_or_else(|| fail!("a drawn machine is not in the area"))?)
            .clone();
            machine["x"] = node.x.into();
            machine["y"] = node.y.into();
            nodes.push(machine);
        }
        let mut segments = Vec::new();
        for path in &drawn.paths {
            let (from, to, kind, style) = edges[path.tie];
            let width: u32 = style["width"]
                .as_str()
                .and_then(|w| w.parse().ok())
                .filter(|w| *w > 0)
                .ok_or_else(|| fail!("invalid line width"))?;
            segments.push(json!({"from":from,"to":to,"kind":kind,"width":width,"style":style,"x1":path.x1,"x2":path.x2,"y":path.y1,"y1":path.y1,"y2":path.y2,"detour":path.detour,"elbow":path.elbow,"lane":grid.row/2,
                "routed":!path.points.is_empty(),"straight":path.points.is_empty(),
                "points":path.points.iter().map(|[x, y]| json!({"x":x,"y":y})).collect::<Vec<_>>()}));
        }
        let frame = drawn.frame;
        let unplaced = drawn.unplaced;
        areas.push(json!({"id":area,"machines":nodes,"edges":segments,"automatic":frame.is_none(),"frame":frame,"unplaced":unplaced}));
    }
    Ok(Value::Array(areas))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::views::DrawingPoint;

    #[test]
    fn filed_geometry_is_stable_when_a_different_item_moves() {
        let point = |x, y| DrawingPoint {
            frame: ("version".into(), "plan".into()),
            offset: [x, y],
            size: [200000, 120000],
        };
        let mut points = BTreeMap::from([
            ("area/a".into(), point(22000, 46000)),
            ("area/b".into(), point(68000, 97000)),
        ]);
        let context = json!({"process_machines":[{"id":"area/a"},{"id":"area/b"},{"id":"area/c"}],
            "relations":[{"from":"area/a","to":"area/b","kind":"example_relation"}],
            "values":{"drawing_span":640,"connections":{"example_relation":{"width":"2"}}}});
        let context = context.as_object().unwrap();
        let grid = Grid {
            column: 226,
            row: 90,
            node_width: 120,
            node_height: 80,
            margin: 35,
            arrangement: kyubi_drawing::Arrangement::Row,
            label: 0,
            label_width: 0,
            sweeps: 0,
        };
        let limits = Limits::parse(include_str!("../../../generate/limits.toml")).unwrap();
        let render = |p: &BTreeMap<String, DrawingPoint>| layout(context, p, grid, limits).unwrap();
        let before = render(&points);
        assert_eq!(before[0]["edges"][0]["elbow"], true);
        assert_eq!(before[0]["edges"][0]["detour"], false);
        assert_eq!(before, render(&points));
        assert_eq!(before[0]["automatic"], false);
        assert_eq!(before[0]["unplaced"], json!(["area/c"]));
        assert_eq!(
            (
                before[0]["machines"][0]["x"].as_i64(),
                before[0]["machines"][0]["y"].as_i64()
            ),
            (Some(105), Some(182))
        );
        assert_eq!(before[0]["edges"][0]["y2"], 385);
        points.insert("area/b".into(), point(100000, 27000));
        let after = render(&points);
        assert_eq!(before[0]["machines"][0], after[0]["machines"][0]);
        assert_ne!(before[0]["machines"][1]["y"], after[0]["machines"][1]["y"]);
        assert_eq!(render(&BTreeMap::new())[0]["automatic"], true);
    }
}
