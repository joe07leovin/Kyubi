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
        let frames: BTreeSet<_> = visible
            .iter()
            .filter_map(|id| drawing_points.get(*id).map(|p| &p.frame))
            .collect();
        if frames.len() > 1 {
            return Err(fail!(
                "area {area} contains positions from different drawing frames"
            ));
        }
        let frame = frames.first();
        let mut unplaced = Vec::new();
        let mut positions = BTreeMap::new();
        let mut nodes = Vec::new();
        for m in machines {
            let Some(id) = m["id"].as_str().filter(|id| visible.contains(id)) else {
                continue;
            };
            let (x, y) = if let Some(point) = drawing_points.get(id) {
                let span = context["values"]["drawing_span"]
                    .as_i64()
                    .filter(|n| *n > 0)
                    .ok_or_else(|| fail!("a filed drawing needs a positive drawing_span"))?;
                let longest = point.size[0].max(point.size[1]);
                if point.size.iter().any(|n| *n <= 0) {
                    return Err(fail!("invalid drawing frame"));
                }
                let axis = |offset: i128| -> Result<i64, Error> {
                    let scaled = offset
                        .checked_mul(i128::from(span))
                        .ok_or_else(|| fail!("drawing scale overflow"))?
                        / longest;
                    i64::try_from(scaled)
                        .ok()
                        .and_then(|n| n.checked_add(grid.margin))
                        .ok_or_else(|| fail!("drawing coordinate overflow"))
                };
                (axis(point.offset[0])?, axis(point.offset[1])?)
            } else if frame.is_some() {
                unplaced.push(id);
                continue;
            } else {
                let column = i64::try_from(nodes.len()).map_err(|_| fail!("too many columns"))?;
                let x = column
                    .checked_mul(grid.column)
                    .and_then(|n| n.checked_add(grid.margin))
                    .ok_or_else(|| fail!("area width overflows grid"))?;
                (x, grid.row)
            };
            positions.insert(id, (x, y));
            let mut node = m.clone();
            node["x"] = x.into();
            node["y"] = y.into();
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
            let detour =
                frame.is_none() && (end <= start || end.abs_diff(start) > grid.column as u64);
            let elbow = frame.is_some() && start != end && start_y != end_y;
            segments.push(json!({"from":from,"to":to,"kind":kind,"width":width,"style":style,"x1":start,"x2":end,"y":start_y,"y1":start_y,"y2":end_y,"detour":detour,"elbow":elbow,"lane":grid.row/2}));
        }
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
