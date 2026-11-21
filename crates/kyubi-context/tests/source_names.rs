//! Source proposals use the ordinary review session and explicit answers.
#![allow(clippy::unwrap_used)]
use kyubi_adapter_contract::adapter_capabilities::{
    DiscoveredChannel, DiscoveryHints, SourceNames,
};
use kyubi_adapter_contract::adapter_source::{WireChannel, WireProtocol};
use kyubi_context::{mapping_review::ReviewSession, mapping_rules::MappingStatus, source_names::*};
#[path = "support/schema.rs"]
mod fixture;
fn capture(source: &str, name: &str, comment: &str) -> Capture {
    Capture {
        source: source.into(),
        device: "plc".into(),
        digest: hash(format!("{name}/{comment}").as_bytes()).to_string(),
        complete: true,
        points: vec![DiscoveredChannel {
            channel: WireChannel {
                protocol: WireProtocol {
                    namespace: "test".into(),
                },
                address: "address".into(),
                encoding: "json".into(),
                settings: Default::default(),
            },
            name: name.into(),
            display_name: name.into(),
            path: vec![name.into()],
            properties: Default::default(),
            hints: DiscoveryHints {
                names: Some(SourceNames {
                    comment: Some(comment.into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
        }],
    }
}
#[test]
fn disagreement_review_and_feedback_are_explicit() {
    let schema = fixture::engine(&[]).mapping_schema().unwrap();
    let ontology = kyubi_context::mapping_ontology::Ontology::new(vec![], vec![], vec![]);
    let mut book = Book::default();
    assert!(book.add(capture("one", "First", "Comment")));
    assert!(!book.add(capture("one", "First", "Comment")));
    let initial = book.review(vec![], &schema, &ontology);
    assert_eq!(initial[0].tag_name, "First");
    assert!(book.feedback(&initial).is_empty());
    let mut session = ReviewSession::new(initial, vec![], schema.clone());
    session.answer(0, MappingStatus::Confirmed);
    let confirmed = session.snapshot().rows;
    assert_eq!(book.feedback(&confirmed)["one"], (1, 0));
    book.add(capture("two", "Second", "Other"));
    let rows = book.review(confirmed, &schema, &ontology);
    assert_eq!(
        rows[0].tag_name, "First",
        "proposal replaced accepted mapping"
    );
    assert_eq!(review_lines(&rows[0]).len(), 2);
    assert!(
        book.feedback(&rows).is_empty(),
        "new evidence inherited an old approval"
    );
    let mut session = ReviewSession::new(rows, vec![], schema.clone());
    session.entries_mut()[0].row.tag_name = "Second".into();
    session.answer(0, MappingStatus::Confirmed);
    let counts = book.feedback(&session.snapshot().rows);
    assert_eq!(counts["one"], (0, 1));
    assert_eq!(counts["two"], (1, 0));
    book.add(capture("one", "Renamed", "Comment"));
    assert!(book.proposals().iter().any(|p| p.changed));
    let mut gone = capture("one", "Gone", "Gone");
    gone.points.clear();
    book.add(gone);
    assert!(book.proposals().iter().any(|p| p.vanished));
    assert_eq!(book.review(vec![], &schema, &ontology).len(), 1);
}
#[test]
fn incomplete_capture_never_claims_removal() {
    let mut book = Book::default();
    book.add(capture("one", "First", "Comment"));
    let mut incomplete = capture("one", "Changed", "Other");
    incomplete.points.clear();
    incomplete.complete = false;
    book.add(incomplete);
    assert!(!book.proposals()[0].vanished);
    assert_eq!(book.proposals()[0].point.name, "First");
}
