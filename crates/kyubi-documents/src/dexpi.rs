//! DEXPI (Proteus XML): the structured, strongest source. Equipment with its class, instruments
//! with what they sit on, and pipe connections from one item to another (through nozzles) become
//! findings with the element they come from. Read with the shared bounded XML reader of the
//! names readers (kyubi-names), never a second one.
use crate::{DrawingFrame, DrawingPosition, Finding, Refused, Settings, Sure, refused};
use kyubi_names::xml::Node;
use std::collections::BTreeMap;
use std::num::NonZeroUsize;

fn n(value: usize) -> NonZeroUsize {
    NonZeroUsize::new(value).unwrap_or(NonZeroUsize::MIN)
}

/// The tag an item carries: `TagName` (DEXPI 1.3+), else `ComponentName`.
fn tag(node: &Node) -> Option<&str> {
    node.attr("TagName")
        .or_else(|| node.attr("ComponentName"))
        .filter(|t| !t.trim().is_empty())
}

fn finding(kind: &str, subject: &str, value: &str, place: &str) -> Finding {
    Finding {
        item: None,
        other_item: None,
        status: None,
        frame: None,
        position: None,
        relation: None,
        name: None,
        kind: kind.into(),
        subject: subject.into(),
        value: value.into(),
        page: 0,
        place: place.into(),
        sure: Sure::High,
        how: "dexpi".into(),
    }
}

/// Read a DEXPI document's equipment, instruments and connections.
///
/// # Errors
/// The document is not UTF-8, not well-formed XML, or beyond the XML bounds.
pub fn read(bytes: &[u8], settings: &Settings) -> Result<Vec<Finding>, Refused> {
    let text = std::str::from_utf8(bytes).map_err(|_| refused("a DEXPI file is UTF-8 XML"))?;
    let limits = kyubi_names::Limits {
        document_bytes: n(settings.document_bytes),
        rows: n(settings.findings),
        xml_depth: n(settings.xml_depth),
        xml_nodes: n(settings.xml_nodes),
        runtime_threads: NonZeroUsize::MIN,
    };
    let root = kyubi_names::xml::document(text, limits)
        .map_err(|e| refused(format!("not a readable DEXPI file: {e:?}")))?;
    if root.local() != "PlantModel" {
        return Err(refused("a DEXPI file's root is PlantModel"));
    }
    // Every item with an ID, and the tagged item each ID belongs to (a nozzle is its equipment).
    let mut owners = Owners::default();
    let mut findings = Vec::new();
    let source_unit = root
        .child("PlantInformation")
        .and_then(|info| info.attr("Units"));
    for drawing in root
        .children
        .iter()
        .filter(|child| child.local() == "Drawing" && child.namespace == root.namespace)
    {
        if let (Some(id), Some(extent)) = (drawing.attr("ID"), bounds(drawing)) {
            let frame = DrawingFrame {
                unit: drawing.attr("Units").or(source_unit).map(str::to_owned),
                y_grows: "up".into(),
                bounds: extent,
            };
            let mut found = finding(
                "frame",
                id,
                &serde_json::json!(&frame).to_string(),
                &format!("Drawing {id}"),
            );
            found.frame = Some(Box::new(frame));
            findings.push(found);
        }
    }
    walk(&root, None, &mut owners, &mut findings);
    connections(&root, &owners, &mut findings, settings.findings)?;
    Ok(findings)
}

/// Convert source coordinates to integer thousandths. Refuse out-of-range values before casting.
fn coordinates(node: &Node) -> Option<[i64; 2]> {
    let axis = |key| {
        let scaled = (node.attr(key)?.parse::<f64>().ok()? * 1000.0).round();
        (scaled >= i64::MIN as f64 && scaled < -(i64::MIN as f64)).then_some(scaled as i64)
    };
    Some([axis("X")?, axis("Y")?])
}

fn bounds(node: &Node) -> Option<[i64; 4]> {
    let extent = node.child("Extent")?;
    let [left, bottom] = coordinates(extent.child("Min")?)?;
    let [right, top] = coordinates(extent.child("Max")?)?;
    (left <= right && bottom <= top).then_some([left, bottom, right, top])
}

fn geometry(node: &Node, tag: &str, id: &str, findings: &mut Vec<Finding>) {
    if let Some(point) = node
        .child("Position")
        .and_then(|position| position.child("Location"))
        .and_then(coordinates)
    {
        let position = DrawingPosition {
            point,
            extent: bounds(node),
        };
        let mut found = finding(
            "position",
            tag,
            &serde_json::json!(&position).to_string(),
            &format!("Position {id}"),
        );
        found.position = Some(Box::new(position));
        findings.push(found);
    }
}

/// Preserve the document author's attribute names and values at the owning element.
fn attributes(
    node: &Node,
    subject: &str,
    place: &str,
    findings: &mut Vec<Finding>,
) -> Option<String> {
    let mut status = None;
    for group in node
        .children
        .iter()
        .filter(|n| n.local() == "GenericAttributes" && n.namespace == node.namespace)
    {
        for child in &group.children {
            if child.local() == "GenericAttribute"
                && child.namespace == node.namespace
                && let (Some(name), Some(value)) = (child.attr("Name"), child.attr("Value"))
            {
                if matches!(name, "TagStatus" | "Status") && status.is_none() {
                    status = Some(value.to_owned());
                }
                let pair = serde_json::json!([name, value]).to_string();
                findings.push(finding("attribute", subject, &pair, place));
            }
        }
    }
    status
}

#[derive(Clone, Copy)]
struct SourceItem<'a> {
    tag: &'a str,
    id: Option<&'a str>,
}

#[derive(Default)]
struct Owners<'a> {
    by_endpoint: BTreeMap<&'a str, SourceItem<'a>>,
    /// An item, the item it names, and the association's type as written.
    associations: Vec<(SourceItem<'a>, &'a str, &'a str)>,
}

fn walk<'a>(
    node: &'a Node,
    tagged: Option<SourceItem<'a>>,
    owners: &mut Owners<'a>,
    findings: &mut Vec<Finding>,
) {
    let local = node.local();
    let mut here = tagged;
    let is_item = matches!(
        local,
        "Equipment" | "ProcessInstrumentationFunction" | "PipingComponent"
    );
    if is_item && let Some(tag) = tag(node) {
        let id = node.attr("ID").unwrap_or("");
        let class = node.attr("ComponentClass").unwrap_or("").to_owned();
        let kind = if local == "ProcessInstrumentationFunction" {
            "instrument"
        } else {
            "machine"
        };
        let place = format!("{local} {id}");
        let first = findings.len();
        let mut said = finding(kind, tag, &class, &place);
        // The item's own name beside its tag, when the source gives one that is not the tag.
        said.name = node
            .attr("ComponentName")
            .map(str::trim)
            .filter(|name| !name.is_empty() && *name != tag)
            .map(str::to_owned);
        findings.push(said);
        let status = attributes(node, tag, &place, findings);
        geometry(node, tag, id, findings);
        if let Some(on) = tagged.filter(|_| local != "Equipment") {
            let mut link = finding("on", tag, on.tag, &place);
            link.other_item = on.id.map(str::to_owned);
            findings.push(link);
        }
        let id = node.attr("ID").filter(|s| !s.is_empty());
        for finding in &mut findings[first..] {
            finding.item = id.map(str::to_owned);
            finding.status.clone_from(&status);
        }
        here = Some(SourceItem { tag, id });
    }
    if let (Some(id), Some(item)) = (node.attr("ID"), here) {
        owners.by_endpoint.insert(id, item);
    }
    // An item names another through an Association. Its type is kept exactly as written:
    // what kind of link each type is comes from the dictionary's sources, not from here.
    if local == "Association"
        && let (Some(kind), Some(item), Some(tag)) =
            (node.attr("Type"), node.attr("ItemID"), tagged)
        && !kind.trim().is_empty()
    {
        owners.associations.push((tag, item, kind));
    }
    for child in &node.children {
        walk(child, here, owners, findings);
    }
}

fn connections(
    root: &Node,
    owners: &Owners<'_>,
    findings: &mut Vec<Finding>,
    limit: usize,
) -> Result<(), Refused> {
    let mut remaining = limit;
    // Walk the bounded XML tree, never the graph described by its references.
    let mut pending = vec![root];
    while let Some(connection) = pending.pop() {
        pending.extend(connection.children.iter().rev());
        if connection.local() != "Connection" {
            continue;
        }
        remaining = remaining
            .checked_sub(1)
            .ok_or_else(|| refused("the document holds more connections than findings allows"))?;
        let (Some(from), Some(to)) = (
            connection
                .attr("FromID")
                .and_then(|id| owners.by_endpoint.get(id)),
            connection
                .attr("ToID")
                .and_then(|id| owners.by_endpoint.get(id)),
        ) else {
            continue;
        };
        if from.id != to.id {
            let endpoints = format!(
                "{} -> {}",
                connection.attr("FromID").unwrap_or(""),
                connection.attr("ToID").unwrap_or("")
            );
            let place = match connection.attr("ID") {
                Some(id) => format!("Connection {id} ({endpoints})"),
                None => format!("Connection {endpoints}"),
            };
            let mut link = finding("connection", from.tag, to.tag, &place);
            link.relation = Some(connection.local().to_owned());
            link.item = from.id.map(str::to_owned);
            link.other_item = to.id.map(str::to_owned);
            let first = findings.len();
            let status = attributes(connection, from.tag, &place, findings);
            for attribute in &mut findings[first..] {
                attribute.item.clone_from(&link.item);
                attribute.other_item.clone_from(&link.other_item);
                attribute.status.clone_from(&status);
            }
            link.status = status;
            findings.push(link);
        }
    }
    // Items associated with an item elsewhere in the file, each with its type as written.
    for (item, endpoint, kind) in &owners.associations {
        remaining = remaining
            .checked_sub(1)
            .ok_or_else(|| refused("the document holds more associations than findings allows"))?;
        if let Some(other) = owners.by_endpoint.get(endpoint)
            && item.id != other.id
        {
            let mut link = finding(
                "association",
                item.tag,
                other.tag,
                &format!("Association {endpoint}"),
            );
            link.relation = Some((*kind).to_owned());
            link.item = item.id.map(str::to_owned);
            link.other_item = other.id.map(str::to_owned);
            findings.push(link);
        }
    }
    Ok(())
}
