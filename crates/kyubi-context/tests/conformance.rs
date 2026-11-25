//! The knowledge graph against the ontology: part, measure and relation rules from pack data,
//! drafts only warn, and the check looks again only at what changed. EXAMPLE kinds.
#![allow(clippy::unwrap_used)]
use kyubi_context::conformance::{Breach, Conformance, Link, Node};
use kyubi_context::dictionary_pack::Dictionary;
use std::collections::BTreeSet;
use std::num::NonZeroUsize;
use std::path::Path;

const SAMPLE: &str = include_str!("../../../context/dictionary/ont-001.toml");

/// ONT-001 and a company pack with EXAMPLE kinds, part rules and relation rules.
fn dictionary(draft: bool) -> Dictionary {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("ont-001.toml"), SAMPLE).unwrap();
    let mut value: toml::Value = toml::from_str(SAMPLE).unwrap();
    let table = value.as_table_mut().unwrap();
    for key in ["equipment_classes", "signal_properties", "units", "sorts"] {
        table.remove(key);
    }
    table.insert("id".into(), "company".into());
    table.insert("draft".into(), draft.into());
    table.insert("extends".into(), toml::Value::Array(vec!["ONT-001".into()]));
    let classes: toml::Value = toml::from_str(
        r#"equipment_classes = [
  { name = "agitator", description = "Stirs a vessel's contents." },
  { name = "press", description = "Shapes material under force." },
  { name = "hydraulic-unit", description = "Delivers oil under pressure." },
  { name = "pump", description = "Moves a liquid." },
]"#,
    )
    .unwrap();
    table.insert(
        "equipment_classes".into(),
        classes["equipment_classes"].clone(),
    );
    table.insert(
        "sentences".into(),
        toml::Value::Array(
            [
                "tank can have agitator",
                "tank must not have reactor",
                "press has part hydraulic-unit",
                "press must have pressure",
            ]
            .into_iter()
            .map(Into::into)
            .collect(),
        ),
    );
    let rules: toml::Value = toml::from_str(
        r#"relation_rules = [
  { kind = "pump", relation = "feeds", target = "reactor", effect = "must_not" },
  { kind = "pump", relation = "feeds", target = "vessel", effect = "must" },
]"#,
    )
    .unwrap();
    table.insert("relation_rules".into(), rules["relation_rules"].clone());
    std::fs::write(
        dir.path().join("company.toml"),
        toml::to_string(&value).unwrap(),
    )
    .unwrap();
    Dictionary::load(
        dir.path(),
        &["ONT-001".into(), "company".into()],
        NonZeroUsize::new(1 << 20).unwrap(),
    )
    .unwrap()
}

fn node(id: &str, kind: Option<&str>, parent: Option<&str>, measures: &[&str]) -> Node {
    Node {
        id: id.into(),
        kind: kind.map(Into::into),
        parent: parent.map(Into::into),
        measures: measures
            .iter()
            .map(|m| (*m).to_owned())
            .collect::<BTreeSet<_>>(),
    }
}

fn link(from: &str, relation: &str, to: &str) -> Link {
    Link {
        from: from.into(),
        relation: relation.into(),
        to: to.into(),
    }
}

#[test]
fn part_and_relation_rules_between_kinds_are_pack_data() {
    let d = dictionary(false);
    let o = &d.ontology;
    let parts: Vec<_> = o
        .part_rules()
        .iter()
        .map(|r| (r.kind.as_str(), r.part.as_str(), r.effect))
        .collect();
    use kyubi_context::mapping_ontology::KindEffect::*;
    assert!(parts.contains(&("tank", "agitator", Can)));
    assert!(parts.contains(&("tank", "reactor", MustNot)));
    assert!(
        parts.contains(&("press", "hydraulic-unit", Must)),
        "\"has part\" is a part it must have"
    );
    assert_eq!(o.relation_rules().len(), 2);
    assert!(
        o.relation_rules()
            .iter()
            .all(|r| r.source.ends_with("company.toml") && !r.draft)
    );
}

#[test]
fn a_graph_breaking_the_rules_says_which_rule_and_where_it_comes_from() {
    let d = dictionary(false);
    let nodes = vec![
        node("area", None, None, &[]),
        node("tank-1", Some("tank"), Some("area"), &["level"]),
        node("rx-1", Some("reactor"), Some("tank-1"), &[]),
        node("mixer-1", Some("agitator"), Some("tank-1"), &[]),
        node("press-1", Some("press"), Some("area"), &[]),
        node("pump-1", Some("pump"), Some("area"), &[]),
        node("pump-2", Some("pump"), Some("area"), &[]),
        node("press-2", Some("press"), Some("area"), &["pressure"]),
        node("hu-2", Some("hydraulic-unit"), Some("press-2"), &[]),
    ];
    let links = vec![
        link("pump-1", "feeds", "rx-1"),
        link("pump-2", "feeds", "press-1"),
        link("pump-2", "feeds", "tank-1"),
    ];
    let (found, total) = Conformance::default().check(&d.ontology, &nodes, &links, 100);
    assert_eq!(found.len(), total);
    let has = |id: &str, breach: Breach, what: &str| {
        found
            .iter()
            .find(|v| v.node == id && v.breach == breach && v.what == what)
    };
    // A tank must not have a reactor: the reactor is named, with the pack's own sentence.
    let forbidden = has("tank-1", Breach::ForbiddenPart, "reactor").unwrap();
    assert_eq!(forbidden.other.as_deref(), Some("rx-1"));
    assert_eq!(forbidden.rule, "tank must not have reactor");
    assert!(forbidden.source.ends_with("company.toml") && !forbidden.draft);
    // An agitator is allowed; nothing said about it.
    assert!(found.iter().all(|v| v.other.as_deref() != Some("mixer-1")));
    // A press must have a hydraulic-unit and pressure.
    assert!(has("press-1", Breach::MissingPart, "hydraulic-unit").is_some());
    assert!(has("press-1", Breach::MissingMeasure, "pressure").is_some());
    assert!(
        found.iter().all(|v| v.node != "press-2"),
        "press-2 keeps every rule"
    );
    // A pump must not feed a reactor (a reactor is a vessel, but the forbidding rule wins).
    let rx = has("pump-1", Breach::RelationForbidden, "feeds").unwrap();
    assert_eq!(rx.other.as_deref(), Some("rx-1"));
    // A pump feeds only vessels: a press is not one.
    assert_eq!(
        has("pump-2", Breach::RelationNotAllowed, "feeds")
            .unwrap()
            .other
            .as_deref(),
        Some("press-1")
    );
    // pump-1 feeds no allowed vessel, so it misses the relation it must have; pump-2 has one.
    assert!(has("pump-1", Breach::MissingRelation, "feeds").is_some());
    assert!(has("pump-2", Breach::MissingRelation, "feeds").is_none());
    // A node with no kind is not judged.
    assert!(found.iter().all(|v| v.node != "area"));
}

#[test]
fn a_draft_rule_only_warns() {
    let d = dictionary(true);
    let nodes = vec![
        node("tank-1", Some("tank"), None, &["level"]),
        node("rx-1", Some("reactor"), Some("tank-1"), &[]),
    ];
    let (found, _) = Conformance::default().check(&d.ontology, &nodes, &[], 100);
    let v = found
        .iter()
        .find(|v| v.breach == Breach::ForbiddenPart)
        .unwrap();
    assert!(v.draft);
}

#[test]
fn ten_thousand_nodes_are_checked_once_and_then_only_what_changed() {
    let d = dictionary(false);
    let mut nodes = vec![node("site", None, None, &[])];
    let mut links = Vec::new();
    for i in 0..2_500 {
        let tank = format!("tank-{i}");
        nodes.push(node(&tank, Some("tank"), Some("site"), &["level"]));
        nodes.push(node(
            &format!("mixer-{i}"),
            Some("agitator"),
            Some(&tank),
            &[],
        ));
        nodes.push(node(&format!("pump-{i}"), Some("pump"), Some("site"), &[]));
        nodes.push(node(&format!("other-{i}"), None, Some("site"), &[]));
        links.push(link(&format!("pump-{i}"), "feeds", &tank));
    }
    assert!(nodes.len() > 10_000);
    let mut check = Conformance::default();
    let started = std::time::Instant::now();
    let (found, total) = check.check(&d.ontology, &nodes, &links, 50);
    assert_eq!((found.len(), total), (0, 0), "{found:?}");
    assert_eq!(check.checked, nodes.len());
    assert!(
        started.elapsed() < std::time::Duration::from_secs(10),
        "{:?}",
        started.elapsed()
    );
    // One reactor put into one tank: only that tank (its parts changed) and the new node are
    // looked at again.
    nodes.push(node("rx-x", Some("reactor"), Some("tank-7"), &[]));
    let (found, total) = check.check(&d.ontology, &nodes, &links, 50);
    assert_eq!(check.checked, 2);
    assert_eq!(total, 1);
    assert_eq!(
        (found[0].node.as_str(), &found[0].breach),
        ("tank-7", &Breach::ForbiddenPart)
    );
    // Bounded: a graph that breaks everywhere answers at most the limit, with the exact count.
    let broken: Vec<Node> = (0..10_000)
        .map(|i| node(&format!("p{i}"), Some("press"), None, &[]))
        .collect();
    let (found, total) = Conformance::default().check(&d.ontology, &broken, &[], 50);
    assert_eq!((found.len(), total), (50, 20_000));
}

#[test]
fn a_relation_rule_naming_an_unknown_kind_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("ont-001.toml"), SAMPLE).unwrap();
    let mut value: toml::Value = toml::from_str(SAMPLE).unwrap();
    let rules: toml::Value = toml::from_str(r#"relation_rules = [{ kind = "tank", relation = "feeds", target = "spaceship", effect = "can" }]"#).unwrap();
    value
        .as_table_mut()
        .unwrap()
        .insert("relation_rules".into(), rules["relation_rules"].clone());
    std::fs::write(
        dir.path().join("ont-001.toml"),
        toml::to_string(&value).unwrap(),
    )
    .unwrap();
    let error = Dictionary::load(
        dir.path(),
        &["ONT-001".into()],
        NonZeroUsize::new(1 << 20).unwrap(),
    )
    .unwrap_err();
    assert!(error.contains("unknown kind"), "{error}");
    let _ = Path::new("");
}
