//! The context hub folding evidence (rules.md 14: each failure case named).
#![allow(clippy::unwrap_used, reason = "a test fails loudly")]
use kyubi_context_contract::evidence::{
    ClaimKind, Decision, Evidence, Source, Standing, Subject, SubjectKind,
};
use kyubi_context_hub::{Hub, Settings};
use kyubi_core::Record;

fn tag(id: &str) -> Subject {
    Subject {
        kind: SubjectKind::Tag,
        id: id.into(),
    }
}

fn says(subject: &Subject, source: Source, value: &str, weight: f64) -> Evidence {
    Evidence {
        subject: subject.clone(),
        claim: ClaimKind::Placement,
        value: value.into(),
        source,
        weight,
        reasons: vec![format!("{} says so", source.name())],
        at_ms: 1,
        by: (source == Source::Person).then(|| "engineer".to_owned()),
    }
}

#[test]
fn agreeing_sources_decide_a_close_call_goes_to_a_person_and_a_person_wins() {
    let mut hub = Hub::new(Settings::shipped());
    let pump = tag("plc\tDB10.0");
    let speed = "Dublin/Packing 2/Pump 101/speed";
    hub.submit(says(&pump, Source::Syntax, speed, 0.9)).unwrap();
    hub.submit(says(&pump, Source::Documents, speed, 0.7))
        .unwrap();
    let why = hub.why(&pump);
    assert_eq!(
        (why[0].decision.value.as_str(), why[0].decision.standing),
        (speed, Standing::Decided)
    );
    assert_eq!(
        why[0].decision.why,
        format!("{speed} (syntax 0.9, documents 0.7)")
    );
    assert_eq!(why[0].evidence.len(), 2);
    // Maths says another place, close behind: a person decides.
    let other = "Dublin/Packing 2/Pump 102/speed";
    let records = hub.submit(says(&pump, Source::Maths, other, 1.3)).unwrap();
    assert_eq!(
        records.len(),
        2,
        "the evidence and the changed decision are sealed"
    );
    assert_eq!(hub.why(&pump)[0].decision.standing, Standing::Conflict);
    let (conflicts, total) = hub.conflicts(None, 10);
    assert_eq!((conflicts.len(), total), (1, 1));
    assert!(conflicts[0].why.contains("also"));
    // A person's confirmation wins, sealed; no producer moves it again.
    hub.submit(says(&pump, Source::Person, other, 0.0)).unwrap();
    let decided = &hub.why(&pump)[0].decision;
    assert_eq!(
        (decided.value.as_str(), decided.standing),
        (other, Standing::Confirmed)
    );
    assert_eq!(decided.why, "confirmed by engineer");
    assert_eq!(hub.conflicts(None, 10).1, 0);
    hub.submit(says(&pump, Source::Syntax, speed, 100.0))
        .unwrap();
    assert_eq!(hub.why(&pump)[0].decision.value, other);
    // The same claim again from the same source changes nothing and seals nothing.
    assert!(
        hub.submit(says(&pump, Source::Syntax, speed, 100.0))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn hostile_evidence_is_refused_and_changes_nothing() {
    let settings = Settings::shipped();
    let mut hub = Hub::new(settings.clone());
    let pump = tag("plc\tDB10.0");
    let base = says(&pump, Source::Syntax, "Dublin", 1.0);
    for bad in [
        Evidence {
            weight: f64::NAN,
            ..base.clone()
        },
        Evidence {
            weight: f64::INFINITY,
            ..base.clone()
        },
        Evidence {
            weight: -1.0,
            ..base.clone()
        },
        Evidence {
            reasons: vec!["x".repeat(settings.bounds.reason_bytes + 1)],
            ..base.clone()
        },
        Evidence {
            reasons: vec!["r".into(); settings.bounds.reasons + 1],
            ..base.clone()
        },
        Evidence {
            value: "a\u{0}b".into(),
            ..base.clone()
        },
        Evidence {
            value: "v".repeat(1 << 20),
            ..base.clone()
        },
        Evidence {
            subject: tag(""),
            ..base.clone()
        },
        Evidence {
            by: Some("someone".into()),
            ..base.clone()
        },
        Evidence {
            source: Source::Person,
            by: None,
            ..base.clone()
        },
    ] {
        assert!(hub.submit(bad).is_err());
    }
    assert!(hub.is_empty());
    // An unknown source cannot even be read from a record.
    let mut bytes = Record::of(&base).unwrap().to_bytes();
    let at = bytes
        .windows(b"Dublin".len())
        .position(|w| w == b"Dublin")
        .unwrap()
        + b"Dublin".len();
    bytes[at] = 9;
    assert!(
        Record::from_bytes(&bytes)
            .ok()
            .and_then(|r| r.open::<Evidence>())
            .is_none_or(|r| r.is_err())
    );
    // A full hub refuses a new subject.
    let small = Settings::parse(
        &include_str!("../../hub.toml").replace("subjects = 1000000", "subjects = 1"),
    )
    .unwrap();
    let mut full = Hub::new(small);
    full.submit(base).unwrap();
    assert!(
        full.submit(says(&tag("other"), Source::Syntax, "x", 1.0))
            .unwrap_err()
            .0
            .contains("limit")
    );
}

#[test]
fn a_hundred_thousand_subjects_from_five_sources_fold_within_counted_work_and_replay_the_same() {
    let mut hub = Hub::new(Settings::shipped());
    let mut sealed: Vec<Record> = Vec::new();
    let mut submitted = 0_u64;
    for i in 0..100_000_u32 {
        let subject = tag(&format!("plc\tDB{}.{}", i / 100, i % 100));
        for (k, source) in Source::ALL.into_iter().enumerate() {
            // Every tenth subject confirmed by a person; the others from the four producers.
            if source == Source::Person && i % 10 != 0 {
                continue;
            }
            let value = if k == 2 && i % 7 == 0 {
                "elsewhere".to_owned()
            } else {
                format!("area-{}/m-{i}", i % 4)
            };
            sealed.extend(
                hub.submit(says(
                    &subject,
                    source,
                    &value,
                    1.0 + f64::from(k as u32) / 10.0,
                ))
                .unwrap(),
            );
            submitted += 1;
        }
    }
    assert_eq!(hub.len(), 100_000);
    // Each submission costs one step and one per source weighed, whatever the hub holds.
    assert!(
        hub.work() <= submitted * (1 + Source::ALL.len() as u64),
        "work {}",
        hub.work()
    );
    // Replayed from the sealed log: the same model, decision for decision.
    let again = Hub::replay(Settings::shipped(), &sealed).unwrap();
    let ours: Vec<&Decision> = hub.decisions().collect();
    let theirs: Vec<&Decision> = again.decisions().collect();
    assert_eq!(ours, theirs);
    assert_eq!(
        hub.conflicts(None, usize::MAX).1,
        again.conflicts(None, usize::MAX).1
    );
    // The last sealed decision of each subject is the one rebuilt.
    let last: std::collections::BTreeMap<(String, ClaimKind), Decision> = sealed
        .iter()
        .filter_map(|r| r.open::<Decision>())
        .map(|d| d.unwrap())
        .map(|d| ((d.subject.id.clone(), d.claim), d))
        .collect();
    assert_eq!(last.len(), ours.len());
    assert!(
        ours.iter()
            .all(|d| last[&(d.subject.id.clone(), d.claim)] == **d)
    );
}
