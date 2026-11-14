//! Effective context is deterministic and cannot overwrite past meaning.
#![allow(clippy::unwrap_used)]
use kyubi_core::{Envelope, Record, context_rows::Entity, testing::context::*};
#[test]
fn remap_closes_only_changed_point_and_roundtrips_sealed_evidence() {
    let evidence = evidence();
    for envelope in &evidence {
        assert_eq!(Envelope::decode(&envelope.to_bytes()).unwrap(), *envelope);
    }
    let Record::ContextSnapshot(first) = evidence[0].record() else {
        panic!()
    };
    let Record::ContextSnapshot(second) = evidence[3].record() else {
        panic!()
    };
    assert_eq!(second.closed.len(), 1);
    assert_eq!(second.closed[0].entity, Entity::Point);
    assert_eq!(second.closed[0].valid_to, Some(2000));
    assert!(
        second
            .rows()
            .iter()
            .filter(|r| r.entity != Entity::Point)
            .all(|r| r.version == "approved-a" && r.valid_from == 1000)
    );
    assert_eq!(first.points[0].sort, None);
    assert_eq!(first.points[0].id, channel().id().to_string());
    let mut replay = second.clone();
    replay.transition(Some(second)).unwrap();
    assert!(replay.closed.is_empty());
    assert_eq!(replay.rows(), second.rows());
}
#[test]
fn removal_closes_prior_members_and_cyclic_or_tampered_sets_fail() {
    let mut first = snapshot("a", 1000, "temperature");
    first.transition(None).unwrap();
    let mut empty = kyubi_core::context_rows::Snapshot::new("b".into(), 2000);
    empty.transition(Some(&first)).unwrap();
    assert_eq!(empty.closed.len(), first.rows().len());
    assert!(empty.rows().is_empty());
    let mut wrong = first.clone();
    wrong.current[0].fields.clear();
    assert!(wrong.validate().is_err());
    let mut cycle = first.clone();
    let edge = cycle.parts[0].clone();
    cycle.parts.push(kyubi_core::context_rows::Part {
        id: "cycle".into(),
        parent: edge.child,
        child: edge.parent,
    });
    assert!(cycle.validate().is_err());
    let mut backwards = snapshot("c", 500, "pressure");
    assert!(backwards.transition(Some(&first)).is_err());
}
