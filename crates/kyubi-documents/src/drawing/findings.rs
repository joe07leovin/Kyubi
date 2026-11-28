//! Convert source identities and geometry into the shared document evidence.
use super::{pages_from_root, parse, xml_limits};
use crate::{DrawingFrame, DrawingPosition, Finding, Refused, Settings, Sure, refused};
use kyubi_names::xml::Node;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

mod svg;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
/// Site mapping from source attributes, styles and label words to drawing evidence.
pub struct Profile {
    svg_id: String,
    unit: String,
    comparisons: usize,
    label_distance: u32,
    labels: BTreeMap<String, String>,
    styles: BTreeMap<String, String>,
    svg: BTreeMap<String, String>,
}

type Bounds = [i64; 4];

struct Shape {
    elliptical: bool,
    label: String,
    class: Option<String>,
    bounds: Bounds,
}

#[derive(Default)]
struct Page {
    shapes: BTreeMap<String, Shape>,
    edges: Vec<(String, String, String)>,
    frame: Option<Bounds>,
    inferred: bool,
    statuses: HashMap<String, String>,
}

fn coord(raw: &str) -> Result<i64, Refused> {
    let scaled = raw
        .trim()
        .parse::<f64>()
        .map_err(|_| refused("invalid drawing coordinate"))?
        * 1000.0;
    if !scaled.is_finite() || scaled < i64::MIN as f64 || scaled >= i64::MAX as f64 {
        return Err(refused("drawing coordinate exceeds its range"));
    }
    Ok(scaled.round() as i64)
}
fn attr(n: &Node, key: &str) -> Result<i64, Refused> {
    coord(n.attr(key).unwrap_or("0"))
}
fn add(a: i64, b: i64) -> Result<i64, Refused> {
    a.checked_add(b)
        .ok_or_else(|| refused("drawing coordinates overflow"))
}
fn bounds(x: i64, y: i64, w: i64, h: i64) -> Result<Bounds, Refused> {
    if w < 0 || h < 0 {
        return Err(refused("negative drawing extent"));
    }
    Ok([x, y, add(x, w)?, add(y, h)?])
}

fn graph_page(graph: &Node, profile: &Profile) -> Result<Page, Refused> {
    let root = graph
        .child("root")
        .ok_or_else(|| refused("missing drawing root"))?;
    let mut cells = BTreeMap::new();
    for entry in &root.children {
        let cell = entry.child("mxCell").unwrap_or(entry);
        let id = entry
            .attr("id")
            .or_else(|| cell.attr("id"))
            .ok_or_else(|| refused("missing cell id"))?;
        cells.insert(id, (cell, entry));
    }
    let mut origins = HashMap::<&str, (i64, i64)>::new();
    let mut page = Page::default();
    for (&id, &(cell, entry)) in &cells {
        if let Some(status) = entry.attr("status").or_else(|| cell.attr("status")) {
            page.statuses.insert(id.into(), status.into());
        }
        if cell.attr("edge") == Some("1") {
            if let (Some(a), Some(b)) = (cell.attr("source"), cell.attr("target")) {
                page.edges.push((id.into(), a.into(), b.into()));
            }
            continue;
        }
        if cell.attr("vertex") != Some("1") {
            continue;
        }
        let Some(geometry) = cell.child("mxGeometry") else {
            continue;
        };
        let mut path = Vec::new();
        let mut next = Some(id);
        let mut origin = (0, 0);
        while let Some(key) = next {
            if let Some(&known) = origins.get(key) {
                origin = known;
                break;
            }
            let (parent, _) = cells
                .get(key)
                .ok_or_else(|| refused("missing drawing parent"))?;
            path.push((key, parent.child("mxGeometry")));
            next = parent.attr("parent");
        }
        for (key, geometry) in path.into_iter().rev() {
            if let Some(g) = geometry {
                if g.attr("relative") == Some("1") {
                    return Err(refused("relative vertex geometry is unsupported"));
                }
                origin = (add(origin.0, attr(g, "x")?)?, add(origin.1, attr(g, "y")?)?);
            }
            origins.insert(key, origin);
        }
        let label = entry
            .attr("label")
            .or_else(|| cell.attr("value"))
            .unwrap_or_default();
        let class = cell
            .attr("style")
            .and_then(|style| style.split(';').find_map(|s| profile.styles.get(s)))
            .cloned();
        page.shapes.insert(
            id.into(),
            Shape {
                elliptical: false,
                label: label.into(),
                class,
                bounds: bounds(
                    origin.0,
                    origin.1,
                    attr(geometry, "width")?,
                    attr(geometry, "height")?,
                )?,
            },
        );
    }
    Ok(page)
}

fn evidence(kind: &str, subject: &str, value: &str, place: &str, page: u32, how: &str) -> Finding {
    Finding {
        kind: kind.into(),
        subject: subject.into(),
        value: value.into(),
        place: place.into(),
        page,
        how: how.into(),
        sure: Sure::High,
        item: None,
        other_item: None,
        status: None,
        position: None,
        relation: None,
        name: None,
        frame: None,
    }
}

impl Page {
    fn findings(
        self,
        profile: &Profile,
        page: u32,
        how: &str,
        remaining: usize,
    ) -> Result<Vec<Finding>, Refused> {
        let mut result = Vec::new();
        let mut limits = self.frame;
        for (id, shape) in &self.shapes {
            let b = shape.bounds;
            if self.frame.is_none() {
                limits = Some(limits.map_or(b, |p| {
                    [
                        p[0].min(b[0]),
                        p[1].min(b[1]),
                        p[2].max(b[2]),
                        p[3].max(b[3]),
                    ]
                }));
            }
            let subject = if shape.label.is_empty() {
                id
            } else {
                &shape.label
            };
            let mut f = evidence("position", subject, "", id, page, how);
            f.item = Some(id.clone());
            f.status = self.statuses.get(id).cloned();
            f.position = Some(Box::new(DrawingPosition {
                point: [b[0], b[1]],
                extent: Some(b),
            }));
            result.push(f);
            if !shape.label.is_empty() {
                let mut f = evidence("tag", subject, &shape.label, id, page, how);
                f.item = Some(id.clone());
                f.status = self.statuses.get(id).cloned();
                f.sure = Sure::Low;
                result.push(f);
            }
            if let Some(class) = shape.class.as_ref().or_else(|| {
                shape
                    .label
                    .split_whitespace()
                    .find_map(|w| profile.labels.get(&w.to_lowercase()))
            }) {
                let mut f = evidence(class, subject, &shape.label, id, page, how);
                f.item = Some(id.clone());
                f.status = self.statuses.get(id).cloned();
                f.sure = Sure::Medium;
                result.push(f);
            }
            if result.len() > remaining {
                return Err(refused("drawing exceeds findings budget"));
            }
        }
        if let Some(b) = limits {
            let mut f = evidence("frame", "drawing", "", "frame", page, how);
            f.frame = Some(Box::new(DrawingFrame {
                unit: Some(profile.unit.clone()),
                y_grows: "down".into(),
                bounds: b,
            }));
            result.push(f);
        }
        for (id, a, b) in self.edges {
            let (Some(source), Some(target)) = (self.shapes.get(&a), self.shapes.get(&b)) else {
                continue;
            };
            let label = |s: &Shape, id: &str| {
                if s.label.is_empty() {
                    id.to_owned()
                } else {
                    s.label.clone()
                }
            };
            let mut f = evidence(
                "connection",
                &label(source, &a),
                &label(target, &b),
                &id,
                page,
                how,
            );
            f.item = Some(a);
            f.other_item = Some(b);
            let grade = if self.inferred {
                "inferred from geometry"
            } else {
                "explicit"
            };
            f.status = Some(self.statuses.get(&id).map_or(grade, String::as_str).into());
            f.how = format!("{how}: {grade}");
            if self.inferred {
                f.sure = Sure::Low;
            }
            result.push(f);
            if result.len() > remaining {
                return Err(refused("drawing exceeds findings budget"));
            }
        }
        if result.len() > remaining {
            return Err(refused("drawing exceeds findings budget"));
        }
        Ok(result)
    }
}

/// Read a drawing using the shipped extraction profile.
///
/// # Errors
/// Refuses malformed documents and inputs outside the configured limits.
pub fn read(bytes: &[u8], settings: &Settings) -> Result<(usize, Vec<Finding>), Refused> {
    let shipped;
    let p = if let Some(site) = &settings.drawing {
        site
    } else {
        shipped = toml::from_str(include_str!("../../../../config/drawing-profile.toml"))
            .map_err(|e| refused(format!("drawing profile: {e}")))?;
        &shipped
    };
    let text = std::str::from_utf8(bytes).map_err(|_| refused("drawing is not UTF-8"))?;
    let limits = xml_limits(settings)?;
    let root = parse(text, limits)?;
    if root.local() == "svg" {
        let page = svg::read(&root, p, text)?;
        return Ok((1, page.findings(p, 1, "svg", settings.findings)?));
    }
    let graphs = pages_from_root(root, settings, limits)?;
    let count = graphs.len();
    let mut out = Vec::new();
    let mut ids = HashSet::new();
    for (i, g) in graphs.iter().enumerate() {
        let page = graph_page(g, p)?;
        if page.shapes.keys().any(|id| !ids.insert(id.clone())) {
            return Err(refused("drawing item identities repeat across pages"));
        }
        out.extend(page.findings(
            p,
            u32::try_from(i + 1).map_err(|_| refused("too many drawing pages"))?,
            "drawio",
            settings.findings - out.len(),
        )?);
    }
    Ok((count, out))
}
#[cfg(test)]
mod contract_tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::{Documents, Kind, filing::guess_kind};
    use std::fmt::Write as _;

    #[test]
    fn all_fixture_forms_retain_identity_and_grade_at_the_filing_boundary() {
        let settings = Settings::shipped().unwrap();
        let samples: &[(&str, &[u8], &str)] = &[
            (
                "loop.drawio",
                include_bytes!("../../../../testdata/documents/training-loop.drawio"),
                "explicit",
            ),
            (
                "packed.drawio",
                include_bytes!("../../../../testdata/documents/training-loop-compressed.drawio"),
                "explicit",
            ),
            (
                "loop.svg",
                include_bytes!("../../../../testdata/documents/training-loop.svg"),
                "inferred from geometry",
            ),
        ];
        for &(name, bytes, status) in samples {
            let kind = guess_kind(name, bytes).unwrap();
            assert_eq!(kind, Kind::Drawing);
            let findings = crate::read(kind, bytes, &settings).unwrap().findings;
            let pump = findings
                .iter()
                .find(|f| f.kind == "position" && f.item.as_deref() == Some("pump"))
                .unwrap();
            assert_eq!(
                pump.position.as_ref().unwrap().extent,
                Some([50000, 55000, 115000, 90000])
            );
            assert!(
                findings
                    .iter()
                    .any(|f| f.frame.as_ref().is_some_and(|v| v.y_grows == "down"))
            );
            let edges: Vec<_> = findings.iter().filter(|f| f.kind == "connection").collect();
            assert_eq!(edges.len(), 3);
            assert!(edges.iter().any(|f| f.item.as_deref() == Some("pump")
                && f.other_item.as_deref() == Some("header")
                && f.place == "supply"
                && f.status.as_deref() == Some(status)));
            assert!(
                findings
                    .iter()
                    .any(|f| f.kind == "tag" && f.subject.contains("1O1") && f.sure == Sure::Low)
            );
            let mut docs = Documents::new(&settings);
            for record in docs.keep(name, kind, bytes, &settings, 1).unwrap() {
                docs.take(record);
            }
            assert!(docs.evidence().is_empty());
        }
    }

    #[test]
    fn svg_refuses_active_content_and_external_references() {
        let s = Settings::shipped().unwrap();
        for content in [
            r#"<script/>"#,
            r#"<image href="https://example.invalid/img"/>"#,
            r#"<rect id="a" onclick="run()"/>"#,
            r#"<rect id="b" fill="url(external.svg)"/>"#,
            r#"<?xml-stylesheet href="other.css"?>"#,
        ] {
            let source = format!(r#"<svg xmlns="http://www.w3.org/2000/svg">{content}</svg>"#);
            assert!(crate::read(Kind::Drawing, source.as_bytes(), &s).is_err());
        }
    }

    #[test]
    fn filing_five_thousand_cells_records_their_source_positions() {
        let s = Settings::shipped().unwrap();
        let mut graph = String::from("<mxGraphModel><root>");
        for id in 0..5000 {
            write!(graph,r#"<mxCell id="{id}" vertex="1"><mxGeometry x="{id}" width="1" height="1"/></mxCell>"#).unwrap();
        }
        graph.push_str("</root></mxGraphModel>");
        let now = std::time::Instant::now();
        let docs = Documents::new(&s);
        let records = docs
            .keep("load.drawio", Kind::Drawing, graph.as_bytes(), &s, 1)
            .unwrap();
        let n=records.iter().filter(|r|matches!(r,crate::DocumentRecord::DocumentEvidence{finding,..} if finding.position.is_some())).count();
        assert_eq!(n, 5000);
        println!(
            "Prepared filing records for {n} drawing cells in {:?}",
            now.elapsed()
        );
    }
    #[test]
    fn source_status_survives_and_site_profile_selects_companion_ids() {
        let mut settings = Settings::shipped().unwrap();
        let plain = include_str!("../../../../testdata/documents/training-loop.drawio")
            .replace("id=\"supply\"", "id=\"supply\" status=\"needs review\"");
        let r = crate::read(Kind::Drawing, plain.as_bytes(), &settings).unwrap();
        let edge = r.findings.iter().find(|f| f.place == "supply").unwrap();
        assert_eq!(edge.status.as_deref(), Some("needs review"));
        assert_eq!(edge.sure, Sure::High);
        let mut profile: Profile =
            toml::from_str(include_str!("../../../../config/drawing-profile.toml")).unwrap();
        profile.svg_id = "data-item".into();
        settings.drawing = Some(profile);
        let input = br#"<svg xmlns="http://www.w3.org/2000/svg"><rect id="art" data-item="source" width="1" height="2"/></svg>"#;
        let r = crate::read(Kind::Drawing, input, &settings).unwrap();
        assert!(
            r.findings
                .iter()
                .any(|f| f.item.as_deref() == Some("source"))
        );
    }
}
