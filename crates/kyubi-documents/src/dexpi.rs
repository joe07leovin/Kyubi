//! DEXPI (Proteus XML): the structured, strongest source. Equipment with its class, instruments
//! with what they sit on, and pipe connections from one item to another (through nozzles) become
//! findings with the element they come from. Read with the shared bounded XML reader of the
//! names readers (kyubi-names), never a second one.
use crate::{Finding, Refused, Settings, Sure, refused};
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
    let mut owner: BTreeMap<String, String> = BTreeMap::new();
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
            let value = serde_json::json!({"unit": drawing.attr("Units").or(source_unit), "y_grows":"up", "bounds":extent});
            findings.push(finding(
                "frame",
                id,
                &value.to_string(),
                &format!("Drawing {id}"),
            ));
        }
    }
    walk(&root, None, &mut owner, &mut findings);
    connections(&root, &owner, &mut findings, settings.findings)?;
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
        let value = serde_json::json!({"point":point,"extent":bounds(node)});
        findings.push(finding(
            "position",
            tag,
            &value.to_string(),
            &format!("Position {id}"),
        ));
    }
}

/// Preserve the document author's attribute names and values at the owning element.
fn attributes(node: &Node, subject: &str, place: &str, findings: &mut Vec<Finding>) {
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
                let pair = serde_json::json!([name, value]).to_string();
                findings.push(finding("attribute", subject, &pair, place));
            }
        }
    }
}

fn walk(
    node: &Node,
    tagged: Option<&str>,
    owner: &mut BTreeMap<String, String>,
    findings: &mut Vec<Finding>,
) {
    let local = node.local();
    let mut here = tagged.map(str::to_owned);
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
        findings.push(finding(kind, tag, &class, &place));
        attributes(node, tag, &place, findings);
        geometry(node, tag, id, findings);
        if let Some(on) = tagged.filter(|_| local != "Equipment") {
            findings.push(finding("on", tag, on, &format!("{local} {id}")));
        }
        here = Some(tag.to_owned());
    }
    if let (Some(id), Some(tag)) = (node.attr("ID"), here.as_deref()) {
        owner.insert(id.to_owned(), tag.to_owned());
    }
    // An instrument names what it sits on through an Association to that item's ID.
    if local == "Association"
        && node
            .attr("Type")
            .is_some_and(|t| t.contains("located") || t.contains("measures"))
        && let (Some(item), Some(tag)) = (node.attr("ItemID"), tagged)
    {
        owner
            .entry(format!("assoc:{tag}"))
            .or_insert_with(|| item.to_owned());
    }
    for child in &node.children {
        walk(child, here.as_deref(), owner, findings);
    }
}

fn connections(
    root: &Node,
    owner: &BTreeMap<String, String>,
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
            connection.attr("FromID").and_then(|id| owner.get(id)),
            connection.attr("ToID").and_then(|id| owner.get(id)),
        ) else {
            continue;
        };
        if from != to {
            let endpoints = format!(
                "{} -> {}",
                connection.attr("FromID").unwrap_or(""),
                connection.attr("ToID").unwrap_or("")
            );
            let place = match connection.attr("ID") {
                Some(id) => format!("Connection {id} ({endpoints})"),
                None => format!("Connection {endpoints}"),
            };
            findings.push(finding("connection", from, to, &place));
            attributes(connection, from, &place, findings);
        }
    }
    // Instruments associated with an item elsewhere in the file.
    for (key, item) in owner.range("assoc:".to_owned()..) {
        let Some(instrument) = key.strip_prefix("assoc:") else {
            break;
        };
        if let Some(on) = owner.get(item)
            && on != instrument
        {
            findings.push(finding(
                "on",
                instrument,
                on,
                &format!("Association {item}"),
            ));
        }
    }
    Ok(())
}
