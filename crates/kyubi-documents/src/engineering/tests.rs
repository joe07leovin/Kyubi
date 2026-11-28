#![allow(clippy::unwrap_used)]
use super::*;
use crate::{DocumentRecord, Documents, Kind};
use kyubi_core::{Decoder, Encoder, Record, RecordKind};
const XML: &[u8] = include_bytes!("../../../../testdata/documents/electrical/example-loop.aml");
fn settings() -> Settings {
    let mut s = Settings::shipped().unwrap();
    s.engineering = Some(
        toml::from_str(include_str!(
            "../../../../testdata/documents/electrical/site-profiles.toml"
        ))
        .unwrap(),
    );
    s
}
#[test]
fn normal_document_path_keeps_reviewable_typed_links_and_source_ids() {
    let s = settings();
    assert_eq!(
        crate::filing::guess_kind_with("anything.aml", XML, &s),
        Some(Kind::Engineering)
    );
    let mut docs = Documents::new(&s);
    let records = docs
        .keep("EXAMPLE.aml", Kind::Engineering, XML, &s, 1)
        .unwrap();
    assert!(docs.evidence().is_empty());
    for r in records {
        let round = Record::of(&r)
            .unwrap()
            .open::<DocumentRecord>()
            .unwrap()
            .unwrap();
        assert_eq!(r, round);
        docs.take(round);
    }
    let version = crate::version(XML);
    let kept = docs.get(&version).unwrap();
    assert_eq!(kept.findings.len(), 5);
    let edge = kept
        .findings
        .iter()
        .find(|f| f.kind == "connection")
        .unwrap();
    assert_eq!(edge.relationship.as_deref(), Some("drives"));
    assert_eq!((edge.subject.as_str(), edge.value.as_str()), ("D-1", "M-1"));
    assert_eq!(
        (edge.item.as_deref(), edge.other_item.as_deref()),
        (Some("drive-1"), Some("motor-1"))
    );
    assert!(
        docs.evidence().is_empty(),
        "source facts never approve themselves"
    );
    assert!(
        docs.keep("again.aml", Kind::Engineering, XML, &s, 2)
            .unwrap()
            .is_empty()
    );
    let schema: toml::Value =
        toml::from_str(include_str!("../../../../context/schema/common.toml")).unwrap();
    assert!(
        schema["links"]
            .get(edge.relationship.as_deref().unwrap())
            .is_some()
    );
}
#[test]
fn source_wires_do_not_become_drive_relations_without_explicit_semantic_data() {
    let s = Settings::shipped().unwrap();
    let f = read(XML, &s).unwrap();
    assert!(
        f.iter()
            .all(|f| f.kind != "machine" && f.relationship.is_none())
    );
    assert_eq!(f.iter().filter(|f| f.kind == "connection").count(), 1);
    let mut no = s.clone();
    no.engineering = Some(Profiles { profile: vec![] });
    assert!(read(XML, &no).unwrap().is_empty());
}
#[test]
fn another_xml_layout_reuses_the_same_mechanism_and_semantic_mapping() {
    #[derive(Deserialize)]
    struct Shapes {
        profile: Vec<graph::Profile>,
    }
    let shape: Shapes = toml::from_str(include_str!(
        "../../../../testdata/documents/electrical/graph-profiles.toml"
    ))
    .unwrap();
    let mut s = settings();
    let p = &mut s.engineering.as_mut().unwrap().profile[0];
    p.graph = shape.profile[1].clone();
    p.classes = BTreeMap::from([
        ("drive".into(), "drive".into()),
        ("motor".into(), "motor".into()),
    ]);
    p.relationships = vec![Relationship {
        class: Some("power".into()),
        first_class: None,
        second_class: None,
        first_interface: None,
        second_interface: None,
        relationship: "drives".into(),
        reverse: false,
    }];
    let found = read(
        include_bytes!("../../../../testdata/documents/electrical/object-list.xml"),
        &s,
    )
    .unwrap();
    let model = |found: Vec<Finding>| {
        found
            .into_iter()
            .filter(|f| f.kind == "machine" || f.kind == "connection")
            .map(|f| (f.kind, f.subject, f.value, f.relationship))
            .collect::<Vec<_>>()
    };
    assert_eq!(model(found), model(read(XML, &settings()).unwrap()));
}
#[test]
fn sandbox_envelope_preserves_relationship_metadata_and_existing_reader_requests() {
    let s = settings();
    let input = confined_input(&s, XML);
    let answer = confined_read(&input).unwrap();
    assert_eq!(confined_findings(&answer).unwrap(), read(XML, &s).unwrap());
    assert_eq!(input, crate::plc::confined_input(&s, XML));
    assert_eq!(input, crate::workbook::confined_input(&s, XML));
    for bytes in [&b""[..], &b"123"[..], &[255; 4][..], &b"\0\0\0\x02{}"[..]] {
        assert!(confined_read(bytes).is_err());
    }
}
#[test]
fn ambiguity_hostile_input_and_budgets_refuse_before_replacing_good_evidence() {
    let s = settings();
    let mut docs = Documents::new(&s);
    for r in docs
        .keep("EXAMPLE.aml", Kind::Engineering, XML, &s, 1)
        .unwrap()
    {
        docs.take(r)
    }
    let text = std::str::from_utf8(XML).unwrap();
    for bad in [
        text.replace("motor-1:in", "absent:in"),
        text.replace("ID=\"motor-1\"", "ID=\"drive-1\""),
        text.replace("SchemaVersion=\"2.15\"", "SchemaVersion=\"unknown\""),
        text.replace(
            "<InstanceHierarchy",
            "<!DOCTYPE X [<!ENTITY x SYSTEM 'file:///private'>]><InstanceHierarchy",
        ),
    ] {
        assert!(
            docs.keep("EXAMPLE.aml", Kind::Engineering, bad.as_bytes(), &s, 2)
                .is_err()
        );
        assert_eq!(docs.versions().len(), 1);
    }
    let mut small = s.clone();
    small.findings = 4;
    assert!(read(XML, &small).is_err());
    let mut ambiguous = s.clone();
    {
        let p = &mut ambiguous.engineering.as_mut().unwrap().profile[0];
        p.relationships.push(p.relationships[0].clone());
    }
    assert!(read(XML, &ambiguous).is_err());
    let p = &mut ambiguous.engineering.as_mut().unwrap().profile[0];
    p.relationships.clear();
    p.relationships.push(Relationship {
        class: None,
        first_class: None,
        second_class: None,
        first_interface: None,
        second_interface: None,
        relationship: "drives".into(),
        reverse: false,
    });
    assert!(
        read(XML, &ambiguous).is_err(),
        "a wildcard cannot turn all wires into a model relation"
    );
}
#[test]
fn typed_links_round_trip_but_older_geometry_records_still_read() {
    let mut f = read(XML, &settings())
        .unwrap()
        .into_iter()
        .find(|f| f.kind == "connection")
        .unwrap();
    f.relationship = None;
    let r = DocumentRecord::DocumentEvidence {
        version: "v".into(),
        finding: f.clone(),
    };
    let mut enc = Encoder::new(b"");
    r.encode_body(&mut enc);
    let mut bytes = enc.into_bytes();
    assert_eq!(bytes.pop(), Some(0)); // independent version4 body, before the optional link field.
    let mut dec = Decoder::new(&bytes);
    dec.bytes().unwrap();
    assert_eq!(
        DocumentRecord::decode_body("DocumentEvidence", 4, &mut dec).unwrap(),
        r
    );
    let mut json = serde_json::to_value(&f).unwrap();
    json.as_object_mut().unwrap().remove("relationship");
    assert_eq!(serde_json::from_value::<Finding>(json).unwrap(), f);
    for id in ["", "bad:kind", "bad\nkind"] {
        let mut f = f.clone();
        f.relationship = Some(id.into());
        assert!(
            Record::of(&DocumentRecord::DocumentEvidence {
                version: "v".into(),
                finding: f
            })
            .is_err()
        );
    }
    let mut dec = Decoder::new(&bytes);
    dec.bytes().unwrap();
    assert!(DocumentRecord::decode_body("DocumentEvidence", 5, &mut dec).is_err());
}

#[test]
fn direction_is_explicit_and_source_labels_never_decide_identity() {
    let mut s = settings();
    s.engineering.as_mut().unwrap().profile[0].relationships[0].reverse = true;
    let same = String::from_utf8(XML.to_vec())
        .unwrap()
        .replace("D-1", "same")
        .replace("M-1", "same");
    let f = read(same.as_bytes(), &s).unwrap();
    let edge = f.iter().find(|f| f.kind == "connection").unwrap();
    assert_eq!(edge.subject, edge.value);
    assert_eq!(edge.item.as_deref(), Some("motor-1"));
    assert_eq!(edge.other_item.as_deref(), Some("drive-1"));
    assert_eq!(edge.relationship.as_deref(), Some("drives"));
    let mut missing = edge.clone();
    missing.item = None;
    assert!(
        Record::of(&DocumentRecord::DocumentEvidence {
            version: "v".into(),
            finding: missing
        })
        .is_err()
    );
    let mut internal = edge.clone();
    internal.other_item = internal.item.clone();
    assert!(
        Record::of(&DocumentRecord::DocumentEvidence {
            version: "v".into(),
            finding: internal
        })
        .is_err()
    );
}
#[test]
fn each_shipped_edition_selects_only_its_own_namespace_and_reference_form() {
    let s = Settings::shipped().unwrap();
    let text = String::from_utf8(XML.to_vec()).unwrap();
    let qualified = text.replace("<CAEXFile ", "<CAEXFile xmlns=\"http://www.dke.de/CAEX\" ");
    assert_eq!(read(qualified.as_bytes(), &s).unwrap().len(), 3);
    let latest = qualified
        .replace("SchemaVersion=\"2.15\"", "SchemaVersion=\"3.0\"")
        .replace("Name=\"out\"", "Name=\"out\" ID=\"port-a\"")
        .replace("Name=\"in\"", "Name=\"in\" ID=\"port-b\"")
        .replace("drive-1:out", "port-a")
        .replace("motor-1:in", "port-b");
    assert_eq!(read(latest.as_bytes(), &s).unwrap().len(), 3);
    assert!(
        read(
            qualified
                .replace("http://www.dke.de/CAEX", "urn:wrong")
                .as_bytes(),
            &s
        )
        .is_err()
    );
}
#[test]
fn a_large_export_keeps_all_candidates_and_edges_or_refuses_the_whole_document() {
    use std::fmt::Write as _;
    let count = 5_000;
    let mut xml =
        String::from("<CAEXFile SchemaVersion=\"2.15\"><InstanceHierarchy Name=\"EXAMPLE\">");
    for n in 0..count {
        write!(xml, "<InternalElement ID=\"id-{n}\" Name=\"EXAMPLE-{n}\"><RoleRequirements RefBaseRoleClassPath=\"Fixture/Drive\"/><ExternalInterface Name=\"out\" RefBaseClassPath=\"Fixture/PowerOut\"/><ExternalInterface Name=\"in\" RefBaseClassPath=\"Fixture/PowerIn\"/></InternalElement>").unwrap();
    }
    for n in 1..count {
        write!(
            xml,
            "<InternalLink RefPartnerSideA=\"id-{}:out\" RefPartnerSideB=\"id-{n}:in\"/>",
            n - 1
        )
        .unwrap();
    }
    xml.push_str("</InstanceHierarchy></CAEXFile>");
    let s = settings();
    let started = std::time::Instant::now();
    let found = read(xml.as_bytes(), &s).unwrap();
    assert_eq!(found.len(), count * 3 - 1);
    assert_eq!(found.iter().filter(|f| f.kind == "machine").count(), count);
    let edges: Vec<_> = found.iter().filter(|f| f.kind == "connection").collect();
    assert_eq!(edges.len(), count - 1);
    for (n, f) in edges.iter().enumerate() {
        assert_eq!(f.item.as_deref(), Some(format!("id-{n}").as_str()));
        assert_eq!(
            f.other_item.as_deref(),
            Some(format!("id-{}", n + 1).as_str())
        );
    }
    println!(
        "{} bytes, {} findings in {:?}",
        xml.len(),
        found.len(),
        started.elapsed()
    );
    let mut too_small = s;
    too_small.findings = found.len() - 1;
    assert!(read(xml.as_bytes(), &too_small).is_err());
}

#[test]
fn source_identified_findings_never_fold_by_apparent_backup_names() {
    let found = read(XML, &settings()).unwrap();
    let mut first = found[0].clone();
    first.subject = "same".into();
    let mut second = first.clone();
    second.subject = "sameBkp".into();
    second.item = Some("different-id".into());
    let findings = vec![first, second];
    let folded = crate::program_file::fold(&findings, &["Bkp".into()]);
    assert_eq!(folded.len(), 2);
    assert!(folded.iter().all(|f| f.copies.is_empty()));
}
