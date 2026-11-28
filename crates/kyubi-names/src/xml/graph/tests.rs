#![allow(clippy::unwrap_used)]
use super::*;
use std::num::NonZeroUsize;

#[derive(Deserialize)]
struct Profiles {
    profile: Vec<Profile>,
}
fn profiles() -> Vec<Profile> {
    toml::from_str::<Profiles>(include_str!(
        "../../../../../testdata/documents/electrical/graph-profiles.toml"
    ))
    .unwrap()
    .profile
}
fn limits() -> Limits {
    Limits {
        document_bytes: NonZeroUsize::new(8 * 1024 * 1024).unwrap(),
        rows: NonZeroUsize::new(30_000).unwrap(),
        xml_depth: NonZeroUsize::new(32).unwrap(),
        xml_nodes: NonZeroUsize::new(120_000).unwrap(),
        runtime_threads: NonZeroUsize::MIN,
    }
}
const FIRST: &str =
    include_str!("../../../../../testdata/documents/electrical/interface-graph.xml");
const SECOND: &str = include_str!("../../../../../testdata/documents/electrical/object-list.xml");

#[test]
fn two_layouts_keep_source_identity_labels_and_explicit_endpoints() {
    let first = read(FIRST, &profiles(), limits()).unwrap().unwrap();
    let second = read(SECOND, &profiles(), limits()).unwrap().unwrap();
    let objects = |g: &Graph| {
        g.objects
            .iter()
            .map(|n| (n.id.clone(), n.label.clone(), n.class.clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(objects(&first), objects(&second));
    assert_eq!(
        first.objects[0].status.as_deref(),
        Some("reviewed in source")
    );
    assert_eq!(first.connections[0].status.as_deref(), Some("explicit"));
    for g in [&first, &second] {
        assert_eq!(g.objects.len(), 2);
        assert_eq!(g.connections.len(), 1);
        assert_eq!(g.connections[0].first, "drive-1");
        assert_eq!(g.connections[0].second, "motor-1");
        assert_eq!(g.connections[0].class.as_deref(), Some("power"));
    }
    assert_eq!(
        first.connections[0].first_class.as_deref(),
        Some("power-out")
    );
    assert_eq!(
        first.connections[0].second_class.as_deref(),
        Some("power-in")
    );
    assert_eq!(first.objects[0].place, vec![0]);
    assert_eq!(first.connections[0].place, vec![2]);
}

#[test]
fn explicit_interface_ids_are_an_alternative_data_profile_not_a_second_reader() {
    let mut profiles = profiles();
    let ports = profiles[0].interfaces.as_mut().unwrap();
    ports.id = Some(Field {
        path: vec![],
        attribute: Some("Key".into()),
    });
    ports.separator = None;
    let source = FIRST
        .replace("Name=\"out\"", "Name=\"out\" Key=\"a\"")
        .replace("Name=\"in\"", "Name=\"in\" Key=\"b\"")
        .replace("drive-1:out", "a")
        .replace("motor-1:in", "b");
    let graph = read(&source, &profiles, limits()).unwrap().unwrap();
    assert_eq!(graph.connections[0].first, "drive-1");
    assert_eq!(graph.connections[0].second, "motor-1");
    assert!(
        read(
            &source.replace("Key=\"b\"", "Key=\"a\""),
            &profiles,
            limits()
        )
        .is_err()
    );
    profiles[0].interfaces.as_mut().unwrap().separator = Some(":".into());
    let graph = read(&source, &profiles, limits()).unwrap().unwrap();
    assert_eq!(graph.connections[0].first, "drive-1");
    let mixed = source.replace("A=\"a\"", "A=\"drive-1:out\"");
    assert_eq!(
        read(&mixed, &profiles, limits())
            .unwrap()
            .unwrap()
            .connections,
        graph.connections
    );
    assert!(
        read(
            &source.replace("Key=\"a\"", "Key=\"drive-1\""),
            &profiles,
            limits()
        )
        .is_err()
    );
    profiles[0].interfaces.as_mut().unwrap().id = None;
    profiles[0].interfaces.as_mut().unwrap().separator = None;
    assert!(read(&source, &profiles, limits()).is_err());
}

#[test]
fn missing_labels_and_duplicate_labels_do_not_change_identity() {
    let source = FIRST
        .replace("Label=\"D-1\"", "Label=\"same\"")
        .replace("Label=\"M-1\"", "Label=\"same\"");
    let g = read(&source, &profiles(), limits()).unwrap().unwrap();
    assert_eq!(g.objects[0].label, g.objects[1].label);
    assert_ne!(g.objects[0].id, g.objects[1].id);
    let source = source.replace("Label=\"same\"", "");
    let g = read(&source, &profiles(), limits()).unwrap().unwrap();
    assert!(g.objects.iter().all(|n| n.label.is_none()));
    assert_eq!(g.connections[0].first, "drive-1");
}

#[test]
fn hostile_references_and_ambiguous_fields_refuse_the_whole_projection() {
    for source in [
        FIRST.replace("Id=\"motor-1\"", "Id=\"drive-1\""),
        FIRST.replace("motor-1:in", "missing:in"),
        FIRST.replace(
            "<Port Name=\"out\" Role=\"power-out\"/>",
            "<Port Name=\"out\"/><Port Name=\"out\"/>",
        ),
        FIRST.replace(
            "<Graph>",
            "<Graph><External href=\"https://example.invalid/a\"/>",
        ),
        FIRST.replace(
            "<Object Id=\"drive-1\"",
            "<Object xmlns=\"urn:hostile\" Id=\"drive-1\"",
        ),
        SECOND.replace(
            "<label>D-1</label>",
            "<label>D-1</label><label>other</label>",
        ),
        FIRST.replace(
            "<Graph>",
            "<!DOCTYPE Graph [<!ENTITY steal SYSTEM 'file:///private'>]><Graph>",
        ),
        FIRST.replace("D-1", "&unknown;"),
        FIRST.replace("</Graph>", ""),
    ] {
        assert!(read(&source, &profiles(), limits()).is_err(), "{source}");
    }
    let mut duplicate = profiles();
    duplicate.push(duplicate[0].clone());
    assert!(read(FIRST, &duplicate, limits()).is_err());
}

#[test]
fn internal_edges_remain_source_evidence_and_explicit_ids_cannot_collide() {
    let source = FIRST.replace("motor-1:in", "drive-1:out");
    let g = read(&source, &profiles(), limits()).unwrap().unwrap();
    assert_eq!(g.connections[0].first, g.connections[0].second);
    assert!(
        read(
            &FIRST.replace("Id=\"wire-1\"", "Id=\"drive-1\""),
            &profiles(),
            limits()
        )
        .is_err()
    );
    let doubled = FIRST.replace(
        "</Graph>",
        "<Edge Id=\"wire-1\" A=\"drive-1:out\" B=\"motor-1:in\"/></Graph>",
    );
    assert!(read(&doubled, &profiles(), limits()).is_err());
}

#[test]
fn every_configured_budget_is_enforced_including_interfaces() {
    let mut exact = limits();
    exact.rows = NonZeroUsize::new(5).unwrap();
    assert_eq!(
        read(FIRST, &profiles(), exact)
            .unwrap()
            .unwrap()
            .objects
            .len(),
        2
    );
    let mut smaller = exact;
    smaller.rows = NonZeroUsize::new(4).unwrap();
    assert!(matches!(
        read(FIRST, &profiles(), smaller),
        Err(SourceFailure::Budget)
    ));
    for bounded in [
        Limits {
            document_bytes: NonZeroUsize::new(8).unwrap(),
            ..limits()
        },
        Limits {
            xml_depth: NonZeroUsize::new(2).unwrap(),
            ..limits()
        },
        Limits {
            xml_nodes: NonZeroUsize::new(3).unwrap(),
            ..limits()
        },
    ] {
        assert!(matches!(
            read(FIRST, &profiles(), bounded),
            Err(SourceFailure::Budget)
        ));
    }
    assert!(read(FIRST, &[], limits()).unwrap().is_none());
    assert!(read("<Unknown/>", &profiles(), limits()).unwrap().is_none());
}

#[test]
fn malicious_labels_are_literal_data_not_queries_or_expressions() {
    let source = FIRST.replace("D-1", "&lt;script&gt;run()&lt;/script&gt;; DROP TABLE x");
    let g = read(&source, &profiles(), limits()).unwrap().unwrap();
    assert_eq!(
        g.objects[0].label.as_deref(),
        Some("<script>run()</script>; DROP TABLE x")
    );
    assert_eq!(g.connections[0].first, "drive-1");
}

#[test]
fn a_large_graph_keeps_every_object_and_edge_with_bounded_references() {
    use std::fmt::Write as _;
    let count = 5000;
    let mut source = String::from("<Export xmlns=\"urn:fixture:electrical\">");
    for n in 0..count {
        write!(
            source,
            "<Device key=\"n{n}\"><label>item{n}</label></Device>"
        )
        .unwrap();
    }
    for n in 1..count {
        write!(source, "<Link from=\"n{}\" to=\"n{n}\"/>", n - 1).unwrap();
    }
    source.push_str("</Export>");
    let started = std::time::Instant::now();
    let graph = read(&source, &profiles(), limits()).unwrap().unwrap();
    assert_eq!(graph.objects.len(), count);
    assert_eq!(graph.connections.len(), count - 1);
    for (n, edge) in graph.connections.iter().enumerate() {
        assert_eq!(edge.first, format!("n{n}"));
        assert_eq!(edge.second, format!("n{}", n + 1));
    }
    println!(
        "{count} objects, {} links, {} bytes, {:?}",
        count - 1,
        source.len(),
        started.elapsed()
    );
}
