//! The context hub's folding rules, one by one (rules.md 14).
#![allow(clippy::unwrap_used, reason = "a test fails loudly")]
use kyubi_context_contract::evidence::{
    ClaimKind, Decision, Evidence, Source, Standing, Subject, SubjectKind,
};
use kyubi_context_hub::{Hub, Settings};
use kyubi_core::Record;

const SHIPPED: &str = include_str!("../../hub.toml");

fn tag(id: &str) -> Subject {
    Subject {
        kind: SubjectKind::Tag,
        id: id.into(),
    }
}

fn claim(subject: &Subject, source: Source, value: &str, weight: f64) -> Evidence {
    Evidence {
        subject: subject.clone(),
        claim: ClaimKind::Placement,
        value: value.into(),
        source,
        weight,
        reasons: vec![format!("{} reason", source.name())],
        at_ms: 1,
        by: (source == Source::Person).then(|| "engineer".to_owned()),
    }
}

fn decision(hub: &Hub, subject: &Subject) -> Decision {
    hub.why(subject)
        .into_iter()
        .find(|w| w.claim == ClaimKind::Placement)
        .unwrap()
        .decision
}

#[test]
fn agreeing_sources_add_up_and_the_why_says_who_said_what() {
    let mut hub = Hub::new(Settings::shipped());
    let s = tag("t1");
    hub.submit(claim(&s, Source::Syntax, "A", 0.4)).unwrap();
    hub.submit(claim(&s, Source::Maths, "B", 0.5)).unwrap();
    // B leads alone; A agreeing with a second source raises it above B.
    assert_eq!(decision(&hub, &s).value, "B");
    hub.submit(claim(&s, Source::Documents, "A", 0.4)).unwrap();
    let d = decision(&hub, &s);
    assert_eq!(d.value, "A");
    assert_eq!(d.why, "A (syntax 0.4, documents 0.4); also B (maths 0.5)");
}

#[test]
fn a_runner_up_at_the_setting_is_a_conflict_below_it_the_heaviest_wins() {
    let s = tag("t1");
    // Shipped ratio 0.75: 0.7 against 1.0 is below it, decided.
    let mut hub = Hub::new(Settings::shipped());
    hub.submit(claim(&s, Source::Syntax, "A", 1.0)).unwrap();
    hub.submit(claim(&s, Source::Maths, "B", 0.7)).unwrap();
    let d = decision(&hub, &s);
    assert_eq!((d.value.as_str(), d.standing), ("A", Standing::Decided));
    assert!(d.why.contains("also B (maths 0.7)"));
    assert_eq!(hub.conflicts(None, 10).1, 0);
    // 0.8 against 1.0 is at or above it: a conflict for a person (Decisions).
    hub.submit(claim(&s, Source::Maths, "B", 0.8)).unwrap();
    assert_eq!(decision(&hub, &s).standing, Standing::Conflict);
    assert_eq!(hub.conflicts(None, 10).0[0].subject, s);
    // The setting decides: at ratio 0.9 the same evidence is decided.
    let strict =
        Settings::parse(&SHIPPED.replace("conflict_ratio = 0.75", "conflict_ratio = 0.9")).unwrap();
    let mut hub = Hub::new(strict);
    hub.submit(claim(&s, Source::Syntax, "A", 1.0)).unwrap();
    hub.submit(claim(&s, Source::Maths, "B", 0.8)).unwrap();
    assert_eq!(decision(&hub, &s).standing, Standing::Decided);
    // A source's weight in the settings scales its evidence.
    let doubled = Settings::parse(&SHIPPED.replace("maths = 1.0", "maths = 2.0")).unwrap();
    let mut hub = Hub::new(doubled);
    hub.submit(claim(&s, Source::Syntax, "A", 1.0)).unwrap();
    hub.submit(claim(&s, Source::Maths, "B", 0.8)).unwrap();
    assert_eq!(decision(&hub, &s).value, "B");
    // An equal tie goes to the value that sorts first, every time (deterministic).
    let mut hub = Hub::new(Settings::shipped());
    hub.submit(claim(&s, Source::Syntax, "Z", 1.0)).unwrap();
    hub.submit(claim(&s, Source::Maths, "Y", 1.0)).unwrap();
    assert_eq!(decision(&hub, &s).value, "Y");
}

#[test]
fn a_persons_confirmation_wins_and_later_machine_evidence_never_moves_it() {
    let mut hub = Hub::new(Settings::shipped());
    let s = tag("t1");
    hub.submit(claim(&s, Source::Syntax, "A", 1.0)).unwrap();
    hub.submit(claim(&s, Source::Person, "P", 0.0)).unwrap();
    for (source, weight) in [
        (Source::Syntax, 1e9),
        (Source::Maths, 5.0),
        (Source::Documents, 5.0),
        (Source::Learning, 5.0),
    ] {
        let sealed = hub.submit(claim(&s, source, "A", weight)).unwrap();
        // The evidence is sealed; the decision does not change, so none is sealed.
        assert_eq!(sealed.len(), 1);
        let d = decision(&hub, &s);
        assert_eq!((d.value.as_str(), d.standing), ("P", Standing::Confirmed));
    }
    // A person can change their mind; their latest word stands.
    hub.submit(Evidence {
        at_ms: 2,
        ..claim(&s, Source::Person, "Q", 0.0)
    })
    .unwrap();
    assert_eq!(decision(&hub, &s).value, "Q");
    // And it survives a replay.
    let mut sealed = Vec::new();
    let mut again = Hub::new(Settings::shipped());
    for e in [
        claim(&s, Source::Person, "P", 0.0),
        claim(&s, Source::Syntax, "A", 9.0),
    ] {
        sealed.extend(again.submit(e).unwrap());
    }
    assert_eq!(
        decision(&Hub::replay(Settings::shipped(), &sealed).unwrap(), &s).value,
        "P"
    );
}

#[test]
fn hostile_evidence_is_refused_with_a_plain_reason() {
    let settings = Settings::shipped();
    let mut hub = Hub::new(settings.clone());
    let s = tag("t1");
    let base = claim(&s, Source::Syntax, "A", 1.0);
    let cases = [
        (
            Evidence {
                weight: f64::NAN,
                ..base.clone()
            },
            "finite number",
        ),
        (
            Evidence {
                weight: -0.5,
                ..base.clone()
            },
            "at least 0",
        ),
        (
            Evidence {
                reasons: vec!["r".repeat(settings.bounds.reason_bytes + 1)],
                ..base.clone()
            },
            "reasons",
        ),
        (
            Evidence {
                reasons: vec!["r".into(); settings.bounds.reasons + 1],
                ..base.clone()
            },
            "reasons",
        ),
        (
            Evidence {
                value: "\u{1b}[2J".into(),
                ..base.clone()
            },
            "plain text",
        ),
        (
            Evidence {
                source: Source::Person,
                ..base.clone()
            },
            "names the person",
        ),
    ];
    for (bad, why) in cases {
        let error = hub.submit(bad).unwrap_err().0;
        assert!(error.contains(why), "{why}: {error}");
        assert!(
            !error.chars().any(char::is_control),
            "a plain error: {error:?}"
        );
    }
    assert!(hub.is_empty());
    // An unknown source is not a source: the settings refuse it by name, a record cannot carry it.
    assert!(Source::parse("oracle").is_none());
    let error = Settings::parse(&SHIPPED.replace("learning = 1.0", "oracle = 1.0"))
        .unwrap_err()
        .0;
    assert!(error.contains("oracle is not a producer"), "{error}");
    let mut bytes = Record::of(&base).unwrap().to_bytes();
    let at = bytes.windows(1).rposition(|w| w[0] == 0).unwrap();
    let _ = at;
    let value_end = bytes.windows(1).position(|w| w == b"A").unwrap() + 1;
    bytes[value_end] = 200;
    let opened = Record::from_bytes(&bytes)
        .ok()
        .and_then(|r| r.open::<Evidence>());
    assert!(
        opened.is_none_or(|r| r.is_err()),
        "a source code past the list is refused when read"
    );
}

fn digest(decisions: impl Iterator<Item = Decision>) -> Vec<u8> {
    decisions
        .flat_map(|d| Record::of(&d).unwrap().to_bytes())
        .collect()
}

#[test]
fn replaying_the_sealed_log_gives_the_identical_model_byte_for_byte() {
    let mut hub = Hub::new(Settings::shipped());
    let mut sealed = Vec::new();
    for i in 0..2_000_u32 {
        let s = tag(&format!("t{i}"));
        for (k, source) in Source::ALL.into_iter().enumerate() {
            if source == Source::Person && i % 5 != 0 {
                continue;
            }
            let value = format!("v{}", (i + k as u32 * (i % 3)) % 4);
            let weight = 0.2 + f64::from(k as u32) * 0.17 + f64::from(i % 7) / 10.0;
            sealed.extend(hub.submit(claim(&s, source, &value, weight)).unwrap());
            // Some sources change their mind.
            if i % 11 == 0 {
                sealed.extend(hub.submit(claim(&s, source, "late", weight / 2.0)).unwrap());
            }
        }
    }
    // Records cross a byte boundary in the log: replay from their bytes.
    let read: Vec<Record> = sealed
        .iter()
        .map(|r| Record::from_bytes(&r.to_bytes()).unwrap())
        .collect();
    let again = Hub::replay(Settings::shipped(), &read).unwrap();
    let ours = digest(hub.decisions().cloned());
    assert!(
        ours == digest(again.decisions().cloned()),
        "the replayed model differs"
    );
    assert!(!ours.is_empty());
    // Other kinds in the log are passed over; the order of other subjects' evidence does not matter.
    let mut mixed: Vec<Record> = sealed
        .iter()
        .filter(|r| r.open::<Evidence>().is_some())
        .cloned()
        .collect();
    // Grouped by subject (each subject's own evidence keeps its order): the same model.
    mixed.sort_by_key(|r| r.open::<Evidence>().unwrap().unwrap().subject);
    let grouped = digest(
        Hub::replay(Settings::shipped(), &mixed)
            .unwrap()
            .decisions()
            .cloned(),
    );
    assert!(ours == grouped, "grouped replay differs");
}

#[test]
fn why_returns_every_piece_of_evidence_in_source_order_with_its_reasons() {
    let mut hub = Hub::new(Settings::shipped());
    let s = tag("t1");
    for source in [
        Source::Learning,
        Source::Person,
        Source::Syntax,
        Source::Documents,
        Source::Maths,
    ] {
        hub.submit(claim(&s, source, "A", 0.5)).unwrap();
    }
    let unit = Evidence {
        claim: ClaimKind::Unit,
        ..claim(&s, Source::Maths, "rpm", 0.5)
    };
    hub.submit(unit).unwrap();
    let why = hub.why(&s);
    assert_eq!(
        why.iter().map(|w| w.claim).collect::<Vec<_>>(),
        [ClaimKind::Placement, ClaimKind::Unit]
    );
    let sources: Vec<Source> = why[0].evidence.iter().map(|e| e.source).collect();
    assert_eq!(sources, Source::ALL);
    assert!(
        why[0]
            .evidence
            .iter()
            .all(|e| e.reasons == [format!("{} reason", e.source.name())])
    );
    assert_eq!(why[1].evidence.len(), 1);
    assert!(hub.why(&tag("nobody")).is_empty());
}

#[test]
fn conflicts_page_in_subject_order_and_never_more_than_asked() {
    let mut hub = Hub::new(Settings::shipped());
    for i in 0..25 {
        let s = tag(&format!("t{i:02}"));
        hub.submit(claim(&s, Source::Syntax, "A", 1.0)).unwrap();
        hub.submit(claim(&s, Source::Maths, "B", 1.0)).unwrap();
    }
    let (first, total) = hub.conflicts(None, 10);
    assert_eq!((first.len(), total), (10, 25));
    let mut seen: Vec<String> = first.iter().map(|d| d.subject.id.clone()).collect();
    let mut after = first.last().map(|d| (d.subject.clone(), d.claim));
    while let Some(key) = after {
        let (page, _) = hub.conflicts(Some(&key), 10);
        assert!(page.len() <= 10);
        seen.extend(page.iter().map(|d| d.subject.id.clone()));
        after = page.last().map(|d| (d.subject.clone(), d.claim));
    }
    let mut sorted = seen.clone();
    sorted.sort();
    assert_eq!((seen.len(), seen), (25, sorted));
    assert!(hub.conflicts(None, 0).0.is_empty());
    // A person settles one: it leaves the list.
    hub.submit(claim(&tag("t00"), Source::Person, "A", 0.0))
        .unwrap();
    assert_eq!(hub.conflicts(None, 100).1, 24);
}
