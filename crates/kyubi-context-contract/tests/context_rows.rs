//! Effective context is deterministic and cannot overwrite past meaning.
use kyubi_context_contract::testing::*;
use kyubi_core::{Envelope, Record};
#[test]
fn remap_closes_only_changed_point_and_roundtrips_sealed_evidence() {
    let evidence = evidence();
    for envelope in &evidence {
        assert_eq!(Envelope::decode(&envelope.to_bytes()).unwrap(), *envelope);
    }
    let Some(first) = evidence[0]
        .record()
        .open::<kyubi_context_contract::context_rows::Snapshot>()
        .map(Result::unwrap)
    else {
        panic!()
    };
    let Some(second) = evidence[3]
        .record()
        .open::<kyubi_context_contract::context_rows::Snapshot>()
        .map(Result::unwrap)
    else {
        panic!()
    };
    assert_eq!(second.closed.len(), 1);
    assert_eq!(second.closed[0].entity, "point");
    assert_eq!(second.closed[0].valid_to, Some(2000));
    assert!(
        second
            .rows()
            .iter()
            .filter(|r| r.entity != "point")
            .all(|r| r.version == "approved-a" && r.valid_from == 1000)
    );
    assert_eq!(
        first
            .things
            .iter()
            .find(|t| t.entity == "point")
            .unwrap()
            .fields["sort"],
        None
    );
    assert_eq!(
        first
            .things
            .iter()
            .find(|t| t.entity == "point")
            .unwrap()
            .id,
        channel().id().to_string()
    );
    let mut replay = second.clone();
    replay.transition(Some(&second)).unwrap();
    assert!(replay.closed.is_empty());
    assert_eq!(replay.rows(), second.rows());
}
#[test]
fn removal_closes_prior_members_and_cyclic_or_tampered_sets_fail() {
    let mut first = snapshot("a", 1000, "temperature");
    first.transition(None).unwrap();
    let mut empty = kyubi_context_contract::context_rows::Snapshot::new("b".into(), 2000);
    empty.transition(Some(&first)).unwrap();
    assert_eq!(empty.closed.len(), first.rows().len());
    assert!(empty.rows().is_empty());
    let mut wrong = first.clone();
    wrong.current[0].fields.clear();
    assert!(wrong.validate().is_err());
    let mut cycle = first.clone();
    let mut edge = cycle
        .things
        .iter()
        .find(|t| t.entity == "part")
        .unwrap()
        .clone();
    edge.id = "cycle".into();
    let parent = edge.fields["parent"].clone();
    edge.fields
        .insert("parent".into(), edge.fields["child"].clone());
    edge.fields.insert("child".into(), parent);
    cycle.things.push(edge);
    assert!(cycle.validate().is_err());
    let mut backwards = snapshot("c", 500, "pressure");
    assert!(backwards.transition(Some(&first)).is_err());
}

#[test]
fn another_declared_type_and_relationship_roundtrip_without_engine_vocabulary() {
    use kyubi_context_contract::context_rows::{Definition, Thing};
    use std::collections::BTreeMap;
    let mut data = snapshot("a", 1000, "temperature");
    let owner = data
        .things
        .iter()
        .find(|t| t.entity == "asset")
        .unwrap()
        .id
        .clone();
    data.schema.insert(
        "document".into(),
        Definition {
            attributes: BTreeMap::from([("title".into(), "text".into())]),
            ..Default::default()
        },
    );
    data.schema.insert(
        "attachment".into(),
        Definition {
            attributes: BTreeMap::from([
                ("source".into(), "short_text".into()),
                ("target".into(), "short_text".into()),
            ]),
            references: BTreeMap::from([
                ("source".into(), "document".into()),
                ("target".into(), "asset".into()),
            ]),
            endpoints: vec!["source".into(), "target".into()],
            acyclic: false,
        },
    );
    data.things.push(Thing {
        entity: "document".into(),
        id: "drawing-1".into(),
        fields: BTreeMap::from([("title".into(), Some("A drawing".into()))]),
    });
    data.things.push(Thing {
        entity: "attachment".into(),
        id: "link-1".into(),
        fields: BTreeMap::from([
            ("source".into(), Some("drawing-1".into())),
            ("target".into(), Some(owner)),
        ]),
    });
    data.schema
        .get_mut("asset")
        .unwrap()
        .attributes
        .insert("zone".into(), "text".into());
    for thing in data.things.iter_mut().filter(|t| t.entity == "asset") {
        thing.fields.insert("zone".into(), Some("north".into()));
    }
    data.transition(None).unwrap();
    let sealed = Envelope::seal(
        kyubi_core::SeqId::FIRST,
        *evidence()[0].hash(),
        Record::of(&data.clone()).unwrap(),
    );
    assert_eq!(Envelope::decode(&sealed.to_bytes()).unwrap(), sealed);
    let mut invalid = data.clone();
    invalid
        .things
        .last_mut()
        .unwrap()
        .fields
        .insert("target".into(), Some("missing".into()));
    assert!(
        invalid
            .validate()
            .unwrap_err()
            .to_string()
            .contains("endpoint")
    );
}
