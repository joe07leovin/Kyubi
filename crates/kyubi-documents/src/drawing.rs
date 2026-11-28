//! Open plain and compressed drawing pages with shared document limits and validate their cell identities.
use crate::{Refused, Settings, refused};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use flate2::{Decompress, FlushDecompress, Status};
use kyubi_names::{Limits, xml};
use std::{
    collections::{HashMap, HashSet},
    num::NonZeroUsize,
};

/// Open the graph models in a plain or compressed drawing, in page order.
///
/// # Errors
/// Refuses malformed pages and drawings exceeding the site's document, stream or XML bounds.
pub fn graph_pages(bytes: &[u8], settings: &Settings) -> Result<Vec<xml::Node>, Refused> {
    let limits = xml_limits(settings)?;
    let text = std::str::from_utf8(bytes).map_err(|_| refused("drawing is not UTF-8"))?;
    let root = parse(text, limits)?;
    pages_from_root(root, settings, limits)
}

fn xml_limits(settings: &Settings) -> Result<Limits, Refused> {
    let nonzero = |n| NonZeroUsize::new(n).ok_or_else(|| refused("drawing XML budget is zero"));
    Ok(Limits {
        document_bytes: nonzero(settings.document_bytes)?,
        rows: nonzero(settings.findings)?,
        xml_depth: nonzero(settings.xml_depth)?,
        xml_nodes: nonzero(settings.xml_nodes)?,
        runtime_threads: NonZeroUsize::MIN,
    })
}

fn pages_from_root(
    root: xml::Node,
    settings: &Settings,
    mut limits: Limits,
) -> Result<Vec<xml::Node>, Refused> {
    if root.local() == "mxGraphModel" {
        validate_graph(&root)?;
        return Ok(vec![root]);
    }
    if root.local() != "mxfile" || root.children.is_empty() || root.children.len() > settings.pages
    {
        return Err(refused(
            "expected a drawing with pages within the page limit",
        ));
    }
    let mut nodes_left = settings.xml_nodes - node_count(&root);
    let mut bytes_left = settings.document_bytes;
    let mut graphs = Vec::new();
    for mut page in root.children {
        if page.local() != "diagram" {
            return Err(refused("expected a diagram page"));
        }
        let graph = if page.children.is_empty() {
            limits.xml_nodes = NonZeroUsize::new(nodes_left)
                .ok_or_else(|| refused("drawing node budget exhausted"))?;
            let (graph, size) = compressed_page(&page.text, settings, limits, bytes_left)?;
            bytes_left -= size;
            nodes_left -= node_count(&graph);
            graph
        } else if page.children.len() == 1 {
            page.children.remove(0)
        } else {
            return Err(refused("expected one graph per diagram page"));
        };
        validate_graph(&graph)?;
        graphs.push(graph);
    }
    Ok(graphs)
}

// IDs are scoped to the page. An object wrapper can own the identity of its cell.
fn validate_graph(graph: &xml::Node) -> Result<(), Refused> {
    let root = graph
        .child("root")
        .filter(|_| graph.local() == "mxGraphModel")
        .ok_or_else(|| refused("expected a graph model with a root"))?;
    let mut parents = HashMap::new();
    for entry in &root.children {
        let cell = if entry.local() == "mxCell" {
            entry
        } else {
            entry
                .child("mxCell")
                .ok_or_else(|| refused("expected a drawing cell"))?
        };
        let id = entry
            .attr("id")
            .or_else(|| cell.attr("id"))
            .filter(|s| !s.is_empty())
            .ok_or_else(|| refused("drawing cell has no identity"))?;
        if parents.insert(id, cell.attr("parent")).is_some() {
            return Err(refused("duplicate drawing cell identity"));
        }
    }
    // Walk each chain iteratively, including long chains in otherwise shallow XML.
    let mut done = HashSet::new();
    let mut path = HashSet::new();
    for &start in parents.keys() {
        let mut next = Some(start);
        while let Some(id) = next {
            if done.contains(id) {
                break;
            }
            if !path.insert(id) {
                return Err(refused("cyclic drawing cell parents"));
            }
            next = *parents
                .get(id)
                .ok_or_else(|| refused("missing drawing cell parent"))?;
        }
        done.extend(path.drain());
    }
    Ok(())
}

fn node_count(root: &xml::Node) -> usize {
    1 + root.children.iter().map(node_count).sum::<usize>()
}

fn parse(text: &str, limits: Limits) -> Result<xml::Node, Refused> {
    xml::document(text, limits).map_err(|e| refused(format!("invalid drawing XML: {e:?}")))
}

fn compressed_page(
    encoded: &str,
    settings: &Settings,
    limits: Limits,
    bytes_left: usize,
) -> Result<(xml::Node, usize), Refused> {
    let input = STANDARD
        .decode(encoded.trim())
        .map_err(|_| refused("invalid base64 drawing page"))?;
    let bound = settings
        .stream_bytes
        .min(bytes_left)
        .min(input.len().saturating_mul(settings.inflate_ratio));
    let mut inflater = Decompress::new(false);
    let mut bytes = Vec::new();
    let mut buffer = [0; 8192];
    loop {
        let before = inflater.total_in() as usize;
        let before_out = inflater.total_out();
        let status = inflater
            .decompress(&input[before..], &mut buffer, FlushDecompress::None)
            .map_err(|_| refused("invalid compressed drawing page"))?;
        let count = (inflater.total_out() - before_out) as usize;
        if count > bound - bytes.len() {
            return Err(refused("drawing page exceeds its inflation bound"));
        }
        bytes.extend_from_slice(&buffer[..count]);
        if status == Status::StreamEnd {
            if inflater.total_in() as usize != input.len() {
                return Err(refused("trailing compressed drawing data"));
            }
            break;
        }
        if count == 0 && inflater.total_in() as usize == before {
            return Err(refused("incomplete compressed drawing page"));
        }
    }
    for (i, &byte) in bytes.iter().enumerate() {
        if byte == b'%'
            && !bytes
                .get(i + 1..i + 3)
                .is_some_and(|s| s.iter().all(u8::is_ascii_hexdigit))
        {
            return Err(refused("invalid URI escape in drawing page"));
        }
    }
    let text = percent_encoding::percent_decode(&bytes)
        .decode_utf8()
        .map_err(|_| refused("drawing page is not UTF-8"))?;
    Ok((parse(&text, limits)?, bytes.len()))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn compressed_fixture_is_bounded_and_truncation_and_trailing_bytes_are_refused() {
        let fixture = include_str!("../../../testdata/documents/training-loop-compressed.drawio");
        let mut settings = Settings::shipped().unwrap();
        let plain = include_bytes!("../../../testdata/documents/training-loop.drawio");
        let cells = |pages: Vec<xml::Node>| -> Vec<_> {
            pages[0]
                .child("root")
                .unwrap()
                .children
                .iter()
                .map(|c| c.attributes.clone())
                .collect()
        };
        let expected = cells(graph_pages(plain, &settings).unwrap());
        assert_eq!(expected.len(), 12);
        assert_eq!(
            cells(graph_pages(fixture.as_bytes(), &settings).unwrap()),
            expected
        );
        let page = |data: &str| format!("<mxfile><diagram>{data}</diagram></mxfile>");
        let data = fixture
            .split_once("<diagram name=\"Training loop\">")
            .unwrap()
            .1
            .split_once('<')
            .unwrap()
            .0;
        let mut raw = STANDARD.decode(data).unwrap();
        raw.push(0);
        assert!(graph_pages(page(&STANDARD.encode(&raw)).as_bytes(), &settings).is_err());
        raw.truncate(raw.len() / 2);
        assert!(graph_pages(page(&STANDARD.encode(raw)).as_bytes(), &settings).is_err());
        settings.stream_bytes = 40;
        assert!(graph_pages(fixture.as_bytes(), &settings).is_err());
    }
    #[test]
    fn parent_cycles_and_duplicate_ids_are_refused_before_filing() {
        let settings = Settings::shipped().unwrap();
        for cells in [
            r#"<mxCell id="a" parent="b"/><mxCell id="b" parent="a"/>"#,
            r#"<mxCell id="a"/><mxCell id="a"/>"#,
        ] {
            let graph = format!("<mxGraphModel><root>{cells}</root></mxGraphModel>");
            assert!(graph_pages(graph.as_bytes(), &settings).is_err());
        }
    }
    #[test]
    fn compressed_pages_share_the_xml_node_budget() {
        let fixture = include_str!("../../../testdata/documents/training-loop-compressed.drawio");
        let inner = fixture
            .trim()
            .strip_prefix("<mxfile>")
            .unwrap()
            .strip_suffix("</mxfile>")
            .unwrap();
        let two = format!("<mxfile>{inner}{inner}</mxfile>");
        let mut settings = Settings::shipped().unwrap();
        let nodes = node_count(&graph_pages(fixture.as_bytes(), &settings).unwrap()[0]);
        settings.xml_nodes = 3 + 2 * nodes;
        assert_eq!(graph_pages(two.as_bytes(), &settings).unwrap().len(), 2);
        settings.xml_nodes -= 1;
        assert!(graph_pages(two.as_bytes(), &settings).is_err());
    }
    #[test]
    fn geometry_for_a_hundred_thousand_cells_is_refused_under_the_site_node_limit() {
        use std::fmt::Write as _;
        let settings = Settings::shipped().unwrap();
        let mut input = String::from("<mxGraphModel><root>");
        for id in 0..100_000 {
            write!(
                input,
                r#"<mxCell id="{id}" vertex="1"><mxGeometry/></mxCell>"#
            )
            .unwrap();
        }
        input.push_str("</root></mxGraphModel>");
        assert!(input.len() < settings.document_bytes);
        let failure = graph_pages(input.as_bytes(), &settings).err().unwrap();
        assert!(failure.0.contains("Budget"), "{}", failure.0);
    }
}

mod findings;
pub use findings::{Profile, read};
