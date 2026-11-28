#![allow(clippy::unwrap_used, reason = "a test fails loudly")]
use super::*;
use crate::{Finding, Kind, Settings, Sure};
use kyubi_core::Record;

const HALL: &[u8] = include_bytes!("../../../testdata/documents/filter-hall.dexpi.xml");

/// A model that places every item under one site, in the group, and knows one word.
struct Flat;

impl Placing for Flat {
    fn place(&self, group: &str, item: &str) -> Result<Vec<(String, String)>, String> {
        if item.contains('/') {
            return Err("the schema cannot write this name".into());
        }
        Ok(vec![
            ("site".into(), "works".into()),
            ("area".into(), group.into()),
            ("machine".into(), item.into()),
        ])
    }
    fn concept(&self, reader: &str, word: &str) -> Option<u32> {
        (reader == "dexpi" && word == "Tank").then_some(7)
    }
    /// The plant's own machines, the ones tags are mapped to, are all in its hall.
    fn measured(&self, owner: &str) -> bool {
        owner.starts_with("works/hall/")
    }
}

fn limits() -> settings::Declared {
    Settings::shipped().unwrap().declared().unwrap()
}

fn keep(docs: &mut Documents, name: &str, bytes: &[u8], at_ms: i64) -> String {
    let settings = Settings::shipped().unwrap();
    for record in docs
        .keep(name, Kind::Dexpi, bytes, &settings, at_ms)
        .unwrap()
    {
        docs.take(record);
    }
    crate::version(bytes)
}

fn decide(docs: &mut Documents, version: &str, confirmed: bool, by: &str, at_ms: i64) {
    docs.take(DocumentRecord::DocumentDecision {
        version: version.to_owned(),
        confirmed,
        by: by.to_owned(),
        at_ms,
        findings: 0,
    });
}

/// Seal-and-take: every record passes its own check and reads back as it was written.
fn apply(docs: &mut Documents, outcome: &Outcome) {
    for record in &outcome.records {
        let back: DocumentRecord = Record::of(record).unwrap().open().unwrap().unwrap();
        assert_eq!(&back, record);
        docs.take(back);
    }
}

fn reconcile(docs: &Documents) -> Outcome {
    docs.reconcile(&limits(), &Flat, "engineer", 900)
}

#[test]
fn every_unmatched_item_of_a_confirmed_drawing_is_declared_and_a_matched_one_is_not() {
    let mut docs = Documents::new(&Settings::shipped().unwrap());
    let version = keep(&mut docs, "filter-hall.dexpi.xml", HALL, 10);
    // Not confirmed yet: a document only read declares nothing.
    assert!(reconcile(&docs).records.is_empty());
    decide(&mut docs, &version, true, "anna", 20);
    // One of its 24 items is a machine the plant has already: a sealed link says so.
    docs.take(DocumentRecord::DocumentLinked {
        version: version.clone(),
        to: format!(
            "item-machine:{}",
            serde_json::json!(["EQ-T301", "works/hall/t-301"])
        ),
        by: "anna".into(),
        at_ms: 20,
    });
    let outcome = reconcile(&docs);
    assert!(outcome.refused.is_empty());
    assert_eq!(outcome.records.len(), 23);
    apply(&mut docs, &outcome);
    assert_eq!(docs.declared().count(), 23);
    assert!(docs.declared().all(|d| d.item != "EQ-T301"));
    // The matched machine is named by this source too, through its link.
    assert_eq!(
        docs.matched(),
        [(
            id("filter-hall.dexpi.xml", "EQ-T301"),
            "works/hall/t-301".to_owned()
        )]
    );
    let tank = docs
        .declaration(&id("filter-hall.dexpi.xml", "EQ-T302"))
        .unwrap();
    assert_eq!(
        (tank.name.as_str(), tank.word.as_str(), tank.concept),
        ("T-302", "Tank", Some(7))
    );
    assert_eq!((tank.by.as_str(), tank.at_ms), ("anna", 20));
    assert_eq!(tank.version, version);
    assert_eq!(
        tank.place,
        [
            ("site".to_owned(), "works".to_owned()),
            ("area".to_owned(), "filter-hall.dexpi.xml".to_owned()),
            ("machine".to_owned(), "T-302".to_owned()),
        ]
    );
    // A word the dictionary does not know stays a word: no number is guessed.
    let filter = docs
        .declaration(&id("filter-hall.dexpi.xml", "EQ-F321"))
        .unwrap();
    assert_eq!(
        (filter.word.as_str(), filter.concept),
        ("SandFilterCell", None)
    );
    // In line already: nothing more is sealed.
    assert_eq!(reconcile(&docs), Outcome::default());
}

#[test]
fn withdrawing_a_source_closes_its_declarations_with_who_and_when_and_they_stay_readable() {
    let mut docs = Documents::new(&Settings::shipped().unwrap());
    let version = keep(&mut docs, "filter-hall.dexpi.xml", HALL, 10);
    decide(&mut docs, &version, true, "anna", 20);
    let declared = reconcile(&docs);
    apply(&mut docs, &declared);
    assert_eq!(docs.declared().count(), 24);
    decide(&mut docs, &version, false, "ben", 55);
    let closed = reconcile(&docs);
    assert_eq!(closed.records.len(), 24);
    assert!(closed.records.iter().all(|record| matches!(
        record,
        DocumentRecord::DeclarationClosed { version: v, by, at_ms: 55, .. }
            if v == &version && by == "ben"
    )));
    apply(&mut docs, &closed);
    assert_eq!(docs.declared().count(), 0);
    assert!(docs.matched().is_empty());
    let (history, not_kept) = docs.closed_declarations();
    let history: Vec<_> = history.collect();
    assert_eq!((history.len(), not_kept), (24, 0));
    assert!(
        history
            .iter()
            .all(|c| c.by == "ben" && c.at_ms == 55 && c.declaration.by == "anna")
    );
    assert_eq!(reconcile(&docs), Outcome::default());
    // The whole story replays from the sealed records alone, in order.
    let mut again = Documents::new(&Settings::shipped().unwrap());
    keep(&mut again, "filter-hall.dexpi.xml", HALL, 10);
    decide(&mut again, &version, true, "anna", 20);
    apply(&mut again, &declared);
    decide(&mut again, &version, false, "ben", 55);
    apply(&mut again, &closed);
    assert_eq!(again, docs);
    // Confirmed again: declared again under the same identities.
    decide(&mut docs, &version, true, "cara", 70);
    let back = reconcile(&docs);
    apply(&mut docs, &back);
    assert!(
        docs.declaration(&id("filter-hall.dexpi.xml", "EQ-T302"))
            .is_some_and(|d| d.by == "cara")
    );
}

#[test]
fn a_new_version_of_a_document_supersedes_and_keeps_identity_and_place() {
    let mut docs = Documents::new(&Settings::shipped().unwrap());
    let first = keep(&mut docs, "filter-hall.dexpi.xml", HALL, 10);
    decide(&mut docs, &first, true, "anna", 20);
    let declared = reconcile(&docs);
    apply(&mut docs, &declared);
    let before = docs
        .declaration(&id("filter-hall.dexpi.xml", "EQ-T302"))
        .unwrap()
        .clone();
    // The next revision drops one item and renames nothing.
    let text = std::str::from_utf8(HALL).unwrap();
    let revised = text.replace("TagName=\"H-361\"", "");
    assert_ne!(revised, text);
    let second = keep(&mut docs, "filter-hall.dexpi.xml", revised.as_bytes(), 30);
    decide(&mut docs, &second, true, "ben", 40);
    let outcome = reconcile(&docs);
    apply(&mut docs, &outcome);
    assert!(
        outcome
            .records
            .iter()
            .all(|r| matches!(r, DocumentRecord::ItemDeclared(_)))
    );
    let after = docs
        .declaration(&id("filter-hall.dexpi.xml", "EQ-T302"))
        .unwrap();
    assert_eq!(
        (after.id.as_str(), &after.place),
        (before.id.as_str(), &before.place)
    );
    assert_eq!(
        (after.version.as_str(), after.by.as_str()),
        (second.as_str(), "ben")
    );
    // The dropped item is still declared by the first version, which is still confirmed.
    let dropped = docs
        .declaration(&id("filter-hall.dexpi.xml", "EQ-H361"))
        .unwrap();
    assert_eq!(dropped.version, first);
    // Withdrawing the first version ends only what nothing else declares.
    decide(&mut docs, &first, false, "ben", 50);
    let outcome = reconcile(&docs);
    assert_eq!(outcome.records.len(), 1);
    apply(&mut docs, &outcome);
    assert_eq!(docs.declared().count(), 23);
}

#[test]
fn a_link_gives_an_item_to_a_machine_only_while_that_machine_is_there_without_it() {
    let link = |version: &str, item: &str, machine: &str| DocumentRecord::DocumentLinked {
        version: version.to_owned(),
        to: format!("item-machine:{}", serde_json::json!([item, machine])),
        by: "anna".into(),
        at_ms: 3,
    };
    let mut docs = Documents::new(&Settings::shipped().unwrap());
    let first = confirmed(&mut docs, "first.xml", 4, vec![item("a", "P-1")]);
    let outcome = reconcile(&docs);
    apply(&mut docs, &outcome);
    let own = docs.declaration(&id("first.xml", "a")).unwrap().clone();
    // A later confirmation matches the item, by its name, to the machine its own declaration
    // made. That is no machine of its own: the declaration stands.
    docs.take(link(&first, "a", &owner(&own.place)));
    assert_eq!(reconcile(&docs), Outcome::default());
    // A second document's item is matched to that declared machine: one machine, not two.
    let before = docs.declared_changes();
    let second = confirmed(&mut docs, "second.xml", 5, vec![item("b", "P-1")]);
    docs.take(link(&second, "b", &owner(&own.place)));
    assert!(
        docs.declared_changes() > before,
        "a reader is told to look again"
    );
    assert_eq!(reconcile(&docs), Outcome::default());
    assert_eq!(docs.declared().count(), 1);
    assert_eq!(
        docs.matched(),
        [(id("second.xml", "b"), owner(&own.place))],
        "the item with a declaration of its own is declared, not matched"
    );
    // The first document is withdrawn: its machine goes, and the second document's item,
    // which pointed at it, is now declared in its own right. Nothing points at nothing.
    decide(&mut docs, &first, false, "ben", 6);
    let outcome = reconcile(&docs);
    apply(&mut docs, &outcome);
    let held: Vec<_> = docs.declared().map(|d| d.id.clone()).collect();
    assert_eq!(held, [id("second.xml", "b")]);
    assert_eq!(reconcile(&docs), Outcome::default());
    // A link to a machine tags are mapped to stands whatever the documents do.
    let third = confirmed(&mut docs, "third.xml", 6, vec![item("c", "P-9")]);
    docs.take(link(&third, "c", "works/hall/p-9"));
    assert_eq!(reconcile(&docs), Outcome::default());
}

fn item(id: &str, name: &str) -> Finding {
    Finding {
        item: Some(id.into()),
        other_item: None,
        status: None,
        frame: None,
        position: None,
        relation: None,
        name: None,
        kind: "machine".into(),
        subject: name.into(),
        value: "Tank".into(),
        page: 0,
        place: String::new(),
        sure: Sure::High,
        how: "dexpi".into(),
    }
}

fn confirmed(docs: &mut Documents, name: &str, seed: u8, findings: Vec<Finding>) -> String {
    let version = kyubi_fs::hex::encode(&[seed; 32]);
    docs.take(DocumentRecord::DocumentKept {
        name: name.into(),
        kind: Kind::Dexpi,
        version: version.clone(),
        bytes: 1,
        pages: 1,
        at_ms: 1,
        evidence: Some(u32::try_from(findings.len()).unwrap()),
    });
    for finding in findings {
        docs.take(DocumentRecord::DocumentEvidence {
            version: version.clone(),
            finding,
        });
    }
    decide(docs, &version, true, "anna", 2);
    version
}

#[test]
fn hostile_items_are_refused_with_a_reason_and_never_declared_or_cut() {
    let mut docs = Documents::new(&Settings::shipped().unwrap());
    let long = "N".repeat(limits().name_bytes + 1);
    confirmed(
        &mut docs,
        "hostile.xml",
        1,
        vec![
            // One identifier for two different items: which is meant is unknown.
            item("twice", "A-1"),
            item("twice", "A-2"),
            item("bell", "A-\u{7}3"),
            item("newline", "A-4\nDROP TABLE asset"),
            item("long", &long),
            item(&long, "A-5"),
            item("slash", "../../A-6"),
            item("good", "A-7"),
        ],
    );
    let outcome = reconcile(&docs);
    let refused: Vec<&str> = outcome.refused.iter().map(|r| r.item.as_str()).collect();
    assert_eq!(refused.len(), 6, "{:?}", outcome.refused);
    for id in ["twice", "bell", "newline", "long", "slash"] {
        assert!(refused.contains(&id), "{id}");
    }
    assert!(outcome.refused.iter().all(|r| !r.why.is_empty()));
    assert_eq!(outcome.records.len(), 1);
    apply(&mut docs, &outcome);
    let only: Vec<_> = docs.declared().map(|d| d.name.as_str()).collect();
    assert_eq!(only, ["A-7"]);
    // A record that did not come through here is held to the same rules by its own check.
    let good = docs.declared().next().unwrap().clone();
    for bad in [
        Declaration {
            name: "x\u{0}".into(),
            ..good.clone()
        },
        Declaration {
            id: "not-an-id".into(),
            ..good.clone()
        },
        Declaration {
            place: vec![],
            ..good.clone()
        },
        Declaration {
            concept: Some(0),
            ..good.clone()
        },
        Declaration {
            version: "short".into(),
            ..good.clone()
        },
    ] {
        assert!(Record::of(&DocumentRecord::ItemDeclared(bad)).is_err());
    }
    assert!(
        Record::of(&DocumentRecord::DeclarationClosed {
            id: "i123".into(),
            version: good.version.clone(),
            by: "anna".into(),
            at_ms: 1,
        })
        .is_err()
    );
}

#[test]
fn the_limit_is_a_setting_and_what_is_beyond_it_is_refused_and_counted() {
    let mut small = limits();
    small.items = 3;
    small.closed = 2;
    let text = include_str!("../../../config/documents.toml")
        .replace("items = 20000", "items = 3")
        .replace("closed = 2000", "closed = 2");
    let settings = Settings::parse(&text).unwrap();
    assert_eq!(settings.declared().unwrap(), small);
    let mut docs = Documents::new(&settings);
    let version = confirmed(
        &mut docs,
        "five.xml",
        2,
        (0..5)
            .map(|n| item(&format!("id-{n}"), &format!("B-{n}")))
            .collect(),
    );
    let outcome = docs.reconcile(&small, &Flat, "engineer", 900);
    assert_eq!((outcome.records.len(), outcome.refused.len()), (3, 2));
    assert!(outcome.refused[0].why.contains("its limit"));
    apply(&mut docs, &outcome);
    // A log that holds more than the bound (sealed under a larger one) is counted, not held.
    let held = docs.declared().next().unwrap().clone();
    docs.take(DocumentRecord::ItemDeclared(Declaration {
        id: id("other.xml", "extra"),
        ..held
    }));
    assert_eq!((docs.declared().count(), docs.declared_not_kept()), (3, 1));
    // The closed history is bounded the same way.
    decide(&mut docs, &version, false, "ben", 5);
    let closing = docs.reconcile(&small, &Flat, "engineer", 900);
    apply(&mut docs, &closing);
    let (history, not_kept) = docs.closed_declarations();
    assert_eq!((history.count(), not_kept), (2, 1));
    // Settings that leave the table out take the shipped one; a broken table is refused.
    let shipped = include_str!("../../../config/documents.toml");
    let without = shipped.split("[declared]").next().unwrap();
    assert_eq!(
        Settings::parse(without).unwrap().declared().unwrap(),
        limits()
    );
    assert!(Settings::parse(&shipped.replace("name_bytes = 128", "name_bytes = 0")).is_err());
    assert!(Settings::parse(&shipped.replace("group = \"{document}\"", "group = \" \"")).is_err());
}

#[test]
fn five_thousand_items_are_declared_closed_and_replayed_in_one_pass_each() {
    let count = 5_000_usize;
    let mut docs = Documents::new(&Settings::shipped().unwrap());
    let version = confirmed(
        &mut docs,
        "large-works.xml",
        3,
        (0..count)
            .map(|n| item(&format!("EQ-{n:05}"), &format!("P-{n:05}")))
            .collect(),
    );
    let started = std::time::Instant::now();
    let outcome = reconcile(&docs);
    let found = started.elapsed();
    assert_eq!((outcome.records.len(), outcome.refused.len()), (count, 0));
    let sealed: usize = outcome
        .records
        .iter()
        .map(|record| Record::of(record).unwrap().encoded_len())
        .sum();
    let started = std::time::Instant::now();
    apply(&mut docs, &outcome);
    let taken = started.elapsed();
    assert_eq!(docs.declared().count(), count);
    let held: usize = docs
        .declared()
        .map(|d| {
            std::mem::size_of::<Declaration>()
                + [
                    &d.id, &d.version, &d.item, &d.name, &d.reader, &d.word, &d.by,
                ]
                .iter()
                .map(|text| text.len())
                .sum::<usize>()
                + d.place
                    .iter()
                    .map(|(l, s)| l.len() + s.len() + 48)
                    .sum::<usize>()
        })
        .sum();
    assert_eq!(reconcile(&docs), Outcome::default());
    decide(&mut docs, &version, false, "ben", 9);
    let started = std::time::Instant::now();
    let closing = reconcile(&docs);
    apply(&mut docs, &closing);
    let closed = started.elapsed();
    assert_eq!(docs.declared().count(), 0);
    let (history, not_kept) = docs.closed_declarations();
    assert_eq!(history.count() as u64 + not_kept, count as u64);
    eprintln!(
        "declared items load: {count} items found in {found:?}, sealed form {sealed} bytes, \
         read back and held in {taken:?} ({held} bytes held), all closed in {closed:?}; \
         limit [declared] items = {}",
        limits().items
    );
}
