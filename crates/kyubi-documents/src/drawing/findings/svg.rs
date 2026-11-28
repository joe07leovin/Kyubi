//! Read a static SVG subset in its viewBox coordinates, without rendering it.
use super::*;

type Point = (i64, i64);
struct Content {
    page: Page,
    labels: Vec<(Point, String)>,
    lines: Vec<(String, Point, Point)>,
    ids: HashSet<String>,
}

fn numbers(text: &str) -> impl Iterator<Item = Result<i64, Refused>> + '_ {
    text.split(|c: char| c.is_ascii_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .map(coord)
}

// Only literal paint and geometry values are accepted. Never resolve a URL or interpret CSS.
fn static_attributes(node: &Node, profile: &Profile) -> Result<(), Refused> {
    for (k, v) in &node.attributes {
        if k == "xmlns" && v == "http://www.w3.org/2000/svg" {
            continue;
        }
        if k == &profile.svg_id
            && !k.starts_with("on")
            && !k.contains(':')
            && !matches!(k.as_str(), "href" | "style")
        {
            continue;
        }
        let valid = match k.as_str() {
            "id" | "class" | "viewBox" | "points" | "x" | "y" | "x1" | "y1" | "x2" | "y2"
            | "width" | "height" | "r" | "cx" | "cy" | "rx" | "ry" => true,
            "fill" | "stroke" => v.chars().all(|c| c.is_ascii_alphanumeric() || c == '#'),
            "stroke-width" | "opacity" | "font-size" => coord(v).is_ok(),
            _ => false,
        };
        if !valid {
            return Err(refused(format!("unsupported SVG attribute {k}")));
        }
    }
    Ok(())
}

impl Content {
    fn visit(&mut self, node: &Node, p: &Profile) -> Result<(), Refused> {
        if node.namespace.as_deref() != Some("http://www.w3.org/2000/svg") {
            return Err(refused("unexpected SVG namespace"));
        }
        static_attributes(node, p)?;
        let id = node.attr(&p.svg_id).unwrap_or("");
        if !id.is_empty() && !self.ids.insert(id.into()) {
            return Err(refused("duplicate SVG item identity"));
        }
        let op = p
            .svg
            .get(node.local())
            .ok_or_else(|| refused("unsupported SVG element"))?;
        let xy = || Ok::<_, Refused>((attr(node, "x")?, attr(node, "y")?));
        match op.as_str() {
            "group" => {
                for c in &node.children {
                    self.visit(c, p)?;
                }
                return Ok(());
            }
            "description" => {}
            "label" => self.labels.push((xy()?, node.text.clone())),
            "box" | "circle" | "ellipse" => {
                let b = if op == "box" {
                    let (x, y) = xy()?;
                    bounds(x, y, attr(node, "width")?, attr(node, "height")?)?
                } else {
                    let x = attr(node, "cx")?;
                    let y = attr(node, "cy")?;
                    let (a, b) = if op == "circle" {
                        let r = attr(node, "r")?;
                        (r, r)
                    } else {
                        (attr(node, "rx")?, attr(node, "ry")?)
                    };
                    if a < 0 || b < 0 {
                        return Err(refused("negative SVG radius"));
                    }
                    [add(x, -a)?, add(y, -b)?, add(x, a)?, add(y, b)?]
                };
                if !id.is_empty() {
                    self.page.shapes.insert(
                        id.into(),
                        Shape {
                            elliptical: op != "box",
                            label: String::new(),
                            class: node
                                .attr("class")
                                .and_then(|s| {
                                    s.split_whitespace().find_map(|name| p.styles.get(name))
                                })
                                .cloned(),
                            bounds: b,
                        },
                    );
                }
            }
            "line" | "segment" => {
                let (a, b) = if op == "segment" {
                    (
                        (attr(node, "x1")?, attr(node, "y1")?),
                        (attr(node, "x2")?, attr(node, "y2")?),
                    )
                } else {
                    let mut points = numbers(node.attr("points").unwrap_or(""));
                    let mut next = || match (points.next(), points.next()) {
                        (None, None) => Ok(None),
                        (Some(x), Some(y)) => Ok(Some((x?, y?))),
                        _ => Err(refused("incomplete SVG coordinate pair")),
                    };
                    let a = next()?.ok_or_else(|| refused("empty SVG polyline"))?;
                    let mut b = next()?.ok_or_else(|| refused("short SVG polyline"))?;
                    while let Some(q) = next()? {
                        b = q;
                    }
                    (a, b)
                };
                if !id.is_empty() {
                    self.lines.push((id.into(), a, b));
                }
            }
            _ => return Err(refused("unknown SVG geometry operation")),
        }
        if !node.children.is_empty() {
            return Err(refused("unsupported nested SVG geometry"));
        }
        Ok(())
    }
}

// Ties have no unique subject. For labels inside nested shapes prefer the tighter extent.
fn nearest(
    shapes: &BTreeMap<String, Shape>,
    point: Point,
    tolerance: i64,
    edge: bool,
    work: &mut usize,
) -> Result<Option<String>, Refused> {
    *work = work
        .checked_sub(shapes.len())
        .ok_or_else(|| refused("drawing geometry comparison budget exhausted"))?;
    let (x, y) = point;
    let mut best = None;
    let mut match_id = None;
    for (id, s) in shapes {
        let [l, t, r, b] = s.bounds;
        let dx = x.abs_diff(x.clamp(l, r));
        let dy = y.abs_diff(y.clamp(t, b));
        let distance = dx.max(dy);
        if distance > tolerance as u64 {
            continue;
        }
        if edge {
            let touches = if s.elliptical && l != r && t != b {
                let nx = 2.0 * (i128::from(x) - i128::from(l)) as f64 / l.abs_diff(r) as f64 - 1.0;
                let ny = 2.0 * (i128::from(y) - i128::from(t)) as f64 / t.abs_diff(b) as f64 - 1.0;
                (nx.hypot(ny) - 1.0).abs() <= f64::EPSILON
            } else {
                x == l || x == r || y == t || y == b
            };
            if !touches {
                continue;
            }
        }
        let rank = (
            distance,
            u128::from(l.abs_diff(r)) * u128::from(t.abs_diff(b)),
        );
        if best.is_none_or(|prev| rank < prev) {
            best = Some(rank);
            match_id = Some(id.clone());
        } else if best == Some(rank) {
            match_id = None;
        }
    }
    Ok(match_id)
}

pub(super) fn read(root: &Node, p: &Profile, source: &str) -> Result<Page, Refused> {
    // The shared XML reader ignores processing instructions. SVG stylesheets may resolve off-document.
    let body = source
        .trim_start()
        .strip_prefix("<?xml ")
        .and_then(|s| s.split_once("?>"))
        .map_or(source, |(_, body)| body);
    if body.contains("<?") {
        return Err(refused("processing instructions are unsupported in SVG"));
    }
    let mut content = Content {
        page: Page {
            inferred: true,
            ..Page::default()
        },
        labels: Vec::new(),
        lines: Vec::new(),
        ids: HashSet::new(),
    };
    if let Some(v) = root.attr("viewBox") {
        let mut it = numbers(v);
        let mut n = || it.next().ok_or_else(|| refused("incomplete SVG viewBox"))?;
        content.page.frame = Some(bounds(n()?, n()?, n()?, n()?)?);
        if it.next().is_some() {
            return Err(refused("invalid SVG viewBox"));
        }
    }
    content.visit(root, p)?;
    let mut work = p.comparisons;
    for (point, text) in content.labels {
        if let Some(shape) = nearest(
            &content.page.shapes,
            point,
            i64::from(p.label_distance) * 1000,
            false,
            &mut work,
        )?
        .and_then(|id| content.page.shapes.get_mut(&id))
        {
            if !shape.label.is_empty() {
                shape.label.push(' ');
            }
            shape.label.push_str(text.trim());
        }
    }
    for (id, a, b) in content.lines {
        if let (Some(start), Some(end)) = (
            nearest(&content.page.shapes, a, 0, true, &mut work)?,
            nearest(&content.page.shapes, b, 0, true, &mut work)?,
        ) {
            content.page.edges.push((id, start, end));
        }
    }
    Ok(content.page)
}
