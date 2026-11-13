//! Named-place contract, using the real package declarations and source examples.
#![allow(clippy::unwrap_used)]
use kyubi_names::finding::*;
use std::{collections::BTreeSet, path::Path};
fn limits() -> kyubi_names::Limits {
    toml::from_str(include_str!(
        "../../../connectors/template-names/policy.toml"
    ))
    .unwrap()
}
fn recognition(package: &str) -> Recognition {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../connectors")
        .join(package)
        .join("setup.toml");
    let setup: kyubi_core::connection_setup::SetupAdapter =
        toml::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    serde_json::from_str(
        setup
            .fields
            .iter()
            .find(|f| f.id == "recognition")
            .unwrap()
            .default
            .as_ref()
            .unwrap(),
    )
    .unwrap()
}
fn budget() -> Budget {
    toml::from_str(include_str!("../finding-policy.toml")).unwrap()
}
#[test]
fn all_known_content_renames_unknowns_and_changed_revision() {
    let root = tempfile::tempdir().unwrap();
    let packages = ["kyubi-l5x-names", "kyubi-plcopen-names", "kyubi-cx-names"];
    let examples = [
        include_bytes!("../../../connectors/kyubi-l5x-names/sample.xml").as_slice(),
        include_bytes!("../../../connectors/kyubi-plcopen-names/sample.xml").as_slice(),
        include_bytes!("../../../connectors/kyubi-cx-names/sample.tsv").as_slice(),
    ];
    for (i, bytes) in examples.iter().enumerate() {
        std::fs::write(root.path().join(format!("renamed-{i}.unrelated")), bytes).unwrap();
    }
    std::fs::write(root.path().join("unknown-a.bin"), b"\xff\0\x01").unwrap();
    std::fs::write(
        root.path().join("unknown-b.bin"),
        b"a different unsupported file",
    )
    .unwrap();
    let readers: Vec<_> = packages.iter().map(|p| recognition(p)).collect();
    let mut seen = BTreeSet::new();
    let first = walk(root.path(), budget(), None).unwrap();
    let mut counts = vec![0; 3];
    let mut unknown = 0;
    for file in first.files {
        seen.insert(hash(&file.bytes));
        let mut claims = 0;
        for (index, reader) in readers.iter().enumerate() {
            if reader.recognise(&file.bytes, limits()).unwrap().is_some() {
                counts[index] += 1;
                claims += 1;
            }
        }
        if claims == 0 {
            unknown += 1;
        }
    }
    assert_eq!(counts, [1, 1, 1]);
    assert_eq!(unknown, 2);
    let again = walk(root.path(), budget(), None).unwrap();
    assert!(again.files.iter().all(|f| seen.contains(&hash(&f.bytes))));
    let changed = String::from_utf8(examples[0].to_vec())
        .unwrap()
        .replace("Feed flow", "Revised flow");
    std::fs::write(root.path().join("renamed-0.unrelated"), changed).unwrap();
    assert_eq!(
        walk(root.path(), budget(), None)
            .unwrap()
            .files
            .iter()
            .filter(|f| !seen.contains(&hash(&f.bytes)))
            .count(),
        1
    );
    assert_eq!(
        recognition(packages[0])
            .recognise(examples[0], limits())
            .unwrap(),
        Some(Some("Fixture".into()))
    );
    assert_eq!(
        recognition(packages[1])
            .recognise(examples[1], limits())
            .unwrap(),
        Some(None)
    );
}
#[test]
fn copied_template_and_ambiguous_claims_need_no_registry() {
    let reader = recognition("template-names");
    let bytes = include_bytes!("../../../connectors/template-names/sample.tsv");
    let copied =
        serde_json::from_str::<Recognition>(&serde_json::to_string(&reader).unwrap()).unwrap();
    assert!(copied.recognise(bytes, limits()).unwrap().is_some());
    assert_eq!(
        [("new-reader", &copied), ("other-reader", &reader)]
            .into_iter()
            .filter(|(_, r)| r.recognise(bytes, limits()).unwrap().is_some())
            .count(),
        2
    );
}
#[test]
fn file_depth_byte_budgets_stop_visibly_and_sources_stay_unchanged() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("one"), b"original").unwrap();
    std::fs::write(root.path().join("two"), b"original").unwrap();
    std::fs::create_dir(root.path().join("nested")).unwrap();
    std::fs::write(root.path().join("nested/third"), b"original").unwrap();
    let mut b = budget();
    b.files = 1.try_into().unwrap();
    assert!(
        walk(root.path(), b, None)
            .unwrap()
            .notices
            .iter()
            .any(|n| n.contains("budget"))
    );
    b = budget();
    b.bytes = 1.try_into().unwrap();
    assert!(
        walk(root.path(), b, None)
            .unwrap()
            .notices
            .iter()
            .any(|n| n.contains("byte budget"))
    );
    b = budget();
    b.depth = 0;
    let result = walk(root.path(), b, None).unwrap();
    assert_eq!(result.files.len(), 2);
    assert!(result.notices.iter().any(|n| n.contains("depth budget")));
    assert_eq!(std::fs::read(root.path().join("one")).unwrap(), b"original");
}
#[cfg(unix)]
#[test]
fn links_outside_and_root_links_are_never_followed() {
    let root = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("secret"), b"must not read").unwrap();
    std::os::unix::fs::symlink(outside.path(), root.path().join("escape")).unwrap();
    std::os::unix::fs::symlink(outside.path().join("secret"), root.path().join("file")).unwrap();
    let result = walk(root.path(), budget(), None).unwrap();
    assert!(result.files.is_empty());
    assert_eq!(result.notices.len(), 2);
    assert!(walk(&root.path().join("escape"), budget(), None).is_err());
}
#[test]
fn missing_words_answers_and_confirmed_peers_are_proposals_only() {
    let words: Wording = toml::from_str(include_str!("../missing-words.toml")).unwrap();
    let points = vec![
        Point {
            device: "target".into(),
            address: "a".into(),
            name: "flow".into(),
            unit: String::new(),
            class: "machine".into(),
            confirmed: true,
        },
        Point {
            device: "peer".into(),
            address: "a".into(),
            name: "flow".into(),
            unit: "L/s".into(),
            class: "machine".into(),
            confirmed: true,
        },
        Point {
            device: "unreviewed".into(),
            address: "a".into(),
            name: "wrong".into(),
            unit: "unknown".into(),
            class: "machine".into(),
            confirmed: false,
        },
    ];
    let lines = missing(
        &points,
        &BTreeSet::from(["target".into(), "empty".into()]),
        &[],
        &words,
    )
    .unwrap();
    assert!(
        lines
            .iter()
            .any(|l| l.condition == "names" && l.device == "empty")
    );
    let request = lines.into_iter().find(|l| l.condition == "units").unwrap();
    let candidates = peers(&request, &points);
    assert_eq!(candidates.len(), 1);
    let p = proposal(
        request,
        Answer::DoesNotExist,
        "Joe".into(),
        "2026-11-13T00:00:00Z".into(),
        candidates,
    )
    .unwrap();
    assert_eq!(p.candidates[0].device, "peer");
    assert!(points[0].unit.is_empty());
    assert!(
        proposal(
            p.request,
            Answer::Text { value: "".into() },
            "Joe".into(),
            "now".into(),
            vec![]
        )
        .is_err()
    );
}
