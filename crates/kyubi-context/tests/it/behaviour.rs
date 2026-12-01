//! Clue makers, weighing and name states over hand-made numbers, with packs written here: the
//! engine holds no shape, measure, unit, event order or evidence kind of its own.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use kyubi_context::{
    behaviour::{
        Observed, Onset, Subject,
        clues::{ClueKind, make},
        name_state::{self, Change, Minimum, Name, NameState, Refused},
        pattern_pack::{Pack, Patterns},
        unit_pack::{self, Units},
        weigh::{Answer, Trust, Unknown, weigh},
    },
    mapping_evidence::BetaWeight,
    naming_pack::Selection,
};
use std::{collections::BTreeMap, num::NonZeroUsize};

fn patterns(text: &str) -> Patterns {
    Patterns::from_packs(vec![toml::from_str::<Pack>(text).unwrap()]).unwrap()
}

const PACK: &str = r#"
id = "test"
address_block = "^(.*?)[0-9]$"
name = "{thing} {kind}"
compare = ["mean"]
spread = "span"
low = "min"
high = "max"
unit_field = "kind"
[thresholds]
together_ms = 1000
moves_with = 0.6
group_max = 3
tolerance = 0.02
propose_at = 0.55
high_at = 0.8
conflict_margin = 0.1
out_of_range_no = 50.0
[wording]
no_clue = "nothing"
conflict = "{field}: {a} or {b}"
out_of_range = "outside"
weak = "weak"
[[evidence]]
id = "strong"
[[evidence]]
id = "middle"
[[evidence]]
id = "light"
[[shapes]]
id = "flips"
why = "flips"
when = [{ number = "distinct", max = 2.0 }]
supports = [{ field = "kind", value = "switch", yes = 20.0 }]
[[shapes]]
id = "wanders"
why = "wanders"
when = [{ number = "distinct", min = 3.0 }]
supports = [{ field = "kind", value = "draw", yes = 20.0 }]
[[events]]
id = "start"
why = "started: {order}"
step_yes = 1.0
steps = [{ field = "kind", value = "switch" }, { field = "kind", value = "draw", within_ms = 500 }]
supports = [{ field = "type", value = "mover", yes = 20.0 }]
[[groups]]
id = "with"
why = "with {other}"
inherits = ["thing"]
yes = 20.0
[[ranges]]
field = "kind"
value = "switch"
min = 0.0
max = 1.0
[[ranges]]
field = "kind"
value = "draw"
min = 0.0
max = 500.0
"#;

fn subject(id: &str, numbers: &[(&str, f64)], onsets: &[i64]) -> Subject {
    Subject {
        id: id.into(),
        group: "g".into(),
        known: BTreeMap::new(),
        observed: Some(Observed {
            numbers: numbers.iter().map(|(n, v)| ((*n).to_owned(), *v)).collect(),
            onsets: onsets
                .iter()
                .map(|at| Onset {
                    at_ms: *at,
                    rise: true,
                })
                .collect(),
        }),
    }
}

fn cold(_: &BTreeMap<String, String>, _: &str, _: &str) -> BetaWeight {
    BetaWeight::COLD_START
}

const SWITCH: &[(&str, f64)] = &[("distinct", 2.0), ("min", 0.0), ("max", 1.0), ("mean", 0.5)];
const DRAW: &[(&str, f64)] = &[
    ("distinct", 9.0),
    ("min", 0.0),
    ("max", 40.0),
    ("mean", 20.0),
];

#[test]
fn tags_that_react_in_a_known_order_get_the_machine_type_and_the_order_as_the_reason() {
    let patterns = patterns(PACK);
    let subjects = [
        subject("run", SWITCH, &[10_000]),
        subject("amps", DRAW, &[10_300]),
    ];
    let findings = make(&patterns, &Units::default(), &subjects, &cold);
    assert!(findings[1].clues.iter().any(|c| c.kind == ClueKind::Event));
    let answer = weigh(
        &patterns,
        &findings[1],
        &subjects[1].known,
        &cold,
        &Trust::new(),
    );
    let Answer::Proposed { cells, name, .. } = &answer.answer else {
        panic!("{answer:?}");
    };
    assert_eq!(
        (cells["kind"].as_str(), cells["type"].as_str()),
        ("draw", "mover")
    );
    assert_eq!(name, "draw");
    assert!(answer.why.contains("started: run, amps"), "{}", answer.why);
    assert_eq!(answer.rules, ["wanders", "start"]);

    // Too late, or in the wrong order, is no event.
    for late in [[10_000, 10_600], [10_300, 10_000]] {
        let subjects = [
            subject("run", SWITCH, &late[..1]),
            subject("amps", DRAW, &late[1..]),
        ];
        let findings = make(&patterns, &Units::default(), &subjects, &cold);
        assert!(
            findings
                .iter()
                .flat_map(|f| &f.clues)
                .all(|c| c.kind != ClueKind::Event)
        );
    }
}

#[test]
fn a_tag_takes_the_machine_of_a_confirmed_tag_it_moves_with_and_only_inside_its_group() {
    let patterns = patterns(PACK);
    let mut confirmed = subject("TK1.level", DRAW, &[1000, 5000, 9000]);
    confirmed.known.insert("thing".into(), "TK-1".into());
    let mut subjects = vec![
        confirmed,
        subject(
            "x7",
            &[
                ("distinct", 9.0),
                ("min", 0.0),
                ("max", 300.0),
                ("mean", 150.0),
            ],
            &[1100, 5200, 9050],
        ),
    ];
    let findings = make(&patterns, &Units::default(), &subjects, &cold);
    let answer = weigh(
        &patterns,
        &findings[1],
        &subjects[1].known,
        &cold,
        &Trust::new(),
    );
    let Answer::Proposed { cells, name, .. } = &answer.answer else {
        panic!("{answer:?}");
    };
    assert_eq!(cells["thing"], "TK-1");
    assert_eq!(name, "TK-1 draw");
    assert!(answer.why.contains("with TK1.level"), "{}", answer.why);

    // Another group: never compared.
    subjects[1].group = "other".into();
    let findings = make(&patterns, &Units::default(), &subjects, &cold);
    assert!(findings[1].clues.iter().all(|c| c.kind != ClueKind::Group));

    // A group over the pack's limit is not compared at all, rather than all against all.
    subjects[1].group = "g".into();
    subjects.extend((0..2).map(|n| subject(&format!("more{n}"), DRAW, &[1000, 5000, 9000])));
    let findings = make(&patterns, &Units::default(), &subjects, &cold);
    assert!(
        findings
            .iter()
            .flat_map(|f| &f.clues)
            .all(|c| c.kind != ClueKind::Group)
    );
    assert!(findings.iter().all(|f| f.stops.is_empty()));
}

#[test]
fn conflicting_clues_and_readings_outside_every_range_are_unknown_never_the_nearest_guess() {
    let both = PACK.replace(
        "[[events]]",
        "[[shapes]]\nid = \"also\"\nwhy = \"also\"\nwhen = [{ number = \"distinct\", min = 3.0 }]\nsupports = [{ field = \"kind\", value = \"pull\", yes = 19.0 }]\n[[events]]",
    );
    let patterns_both = patterns(&both);
    let subjects = [subject("a", DRAW, &[])];
    let findings = make(&patterns_both, &Units::default(), &subjects, &cold);
    let answer = weigh(
        &patterns_both,
        &findings[0],
        &subjects[0].known,
        &cold,
        &Trust::new(),
    );
    assert_eq!(answer.answer, Answer::Unknown(Unknown::Conflict));
    assert_eq!(answer.why, "kind: draw or pull");

    let patterns = patterns(PACK);
    let wild = [subject(
        "b",
        &[("distinct", 9.0), ("min", -5.0), ("max", 9e9)],
        &[],
    )];
    let findings = make(&patterns, &Units::default(), &wild, &cold);
    let answer = weigh(
        &patterns,
        &findings[0],
        &wild[0].known,
        &cold,
        &Trust::new(),
    );
    assert_eq!(answer.answer, Answer::Unknown(Unknown::OutOfRange));
    assert_eq!(answer.why, "outside");

    // Inside one range but outside the shape's own: that value loses, nothing else is guessed.
    let odd = [subject(
        "c",
        &[("distinct", 2.0), ("min", 0.0), ("max", 300.0)],
        &[],
    )];
    let findings = make(&patterns, &Units::default(), &odd, &cold);
    let answer = weigh(&patterns, &findings[0], &odd[0].known, &cold, &Trust::new());
    assert_eq!(answer.answer, Answer::Unknown(Unknown::Weak));

    // No measurement at all.
    let mut blind = subject("d", &[], &[]);
    blind.observed = None;
    let findings = make(&patterns, &Units::default(), &[blind], &cold);
    let answer = weigh(
        &patterns,
        &findings[0],
        &BTreeMap::new(),
        &cold,
        &Trust::new(),
    );
    assert_eq!(answer.answer, Answer::Unknown(Unknown::NoClue));
}

#[test]
fn corrections_teach_the_weighing_and_the_engine_prior_is_weighed_in() {
    let patterns = patterns(PACK);
    let subjects = [subject("a", DRAW, &[])];
    let findings = make(&patterns, &Units::default(), &subjects, &cold);
    let sure = weigh(
        &patterns,
        &findings[0],
        &BTreeMap::new(),
        &cold,
        &Trust::new(),
    );
    assert!(matches!(sure.answer, Answer::Proposed { .. }));
    // People corrected this rule's proposals nine times out of ten.
    let trust: Trust = [("wanders".to_owned(), (1, 9))].into();
    let taught = weigh(&patterns, &findings[0], &BTreeMap::new(), &cold, &trust);
    assert_eq!(taught.answer, Answer::Unknown(Unknown::Weak));
    // What the engine already knows about the machine type counts against the clue.
    let never = |_: &BTreeMap<String, String>, _: &str, _: &str| BetaWeight::new(0.2, 99.8);
    let against = weigh(
        &patterns,
        &findings[0],
        &BTreeMap::new(),
        &never,
        &Trust::new(),
    );
    assert_eq!(against.answer, Answer::Unknown(Unknown::Weak));
}

#[test]
fn a_confirmation_needs_a_known_evidence_kind_at_least_as_strong_as_the_setting() {
    let patterns = patterns(PACK);
    let minimum = Minimum {
        any: "light".into(),
        by_type: [("mover".to_owned(), "middle".to_owned())].into(),
    };
    let confirm = |evidence: &'static str, machine_type: &'static str| {
        name_state::step(
            &Name::default(),
            Change::Confirm {
                evidence,
                machine_type,
                baseline: BTreeMap::new(),
            },
            &patterns,
            &minimum,
        )
    };
    assert_eq!(
        confirm("light", "other").unwrap().state,
        NameState::Confirmed
    );
    assert_eq!(confirm("strong", "mover").unwrap().evidence, "strong");
    assert_eq!(
        confirm("light", "mover"),
        Err(Refused::TooWeak {
            needed: "middle".into()
        })
    );
    assert_eq!(confirm("made-up", "other"), Err(Refused::Evidence));
    assert_eq!(confirm("", "other"), Err(Refused::Evidence));

    let proposed =
        name_state::step(&Name::default(), Change::Propose, &patterns, &minimum).unwrap();
    assert_eq!(proposed.state, NameState::Proposed);
    assert_eq!(
        name_state::step(
            &proposed,
            Change::Reject { reason: " " },
            &patterns,
            &minimum
        ),
        Err(Refused::Reason)
    );
    let rejected = name_state::step(
        &proposed,
        Change::Reject { reason: "not ours" },
        &patterns,
        &minimum,
    )
    .unwrap();
    assert_eq!(
        (rejected.state, rejected.reason.as_str()),
        (NameState::Rejected, "not ours")
    );
    assert_eq!(
        name_state::step(&rejected, Change::Propose, &patterns, &minimum),
        Err(Refused::State)
    );
    let withdrawn = name_state::step(&proposed, Change::Withdraw, &patterns, &minimum).unwrap();
    assert_eq!(withdrawn.state, NameState::Unknown);
    // Doubt only touches a confirmed name.
    let same = name_state::step(
        &proposed,
        Change::Doubt { reason: "x" },
        &patterns,
        &minimum,
    );
    assert_eq!(same.unwrap(), proposed);
    for state in [
        NameState::Unknown,
        NameState::Proposed,
        NameState::Confirmed,
        NameState::ToReconfirm,
        NameState::Rejected,
    ] {
        assert_eq!(NameState::parse(state.code()), state);
    }
    // With no pack there are no kinds: a person can still confirm.
    let none = Patterns::default();
    let plain = name_state::step(
        &Name::default(),
        Change::Confirm {
            evidence: "",
            machine_type: "",
            baseline: BTreeMap::new(),
        },
        &none,
        &Minimum::default(),
    );
    assert_eq!(plain.unwrap().state, NameState::Confirmed);
}

#[test]
fn hostile_or_broken_packs_are_refused_at_load() {
    let bad = |text: &str| {
        toml::from_str::<Pack>(text)
            .map_err(|e| e.to_string())
            .and_then(|p| Patterns::from_packs(vec![p]))
            .is_err()
    };
    assert!(bad("id = \"x\"\naddress_block = \"(\""));
    assert!(bad(&format!(
        "id = \"x\"\nname_stem = \"{}\"",
        "(a*)*".repeat(20_000)
    )));
    assert!(bad("id = \"x\"\n[thresholds]\npropose_at = nan"));
    assert!(bad("id = \"x\"\n[thresholds]\npropose_at = 2.0"));
    assert!(bad("id = \"x\"\n[thresholds]\nshift_limit = -1.0"));
    assert!(bad(
        "id = \"x\"\n[[shapes]]\nid = \"s\"\nsupports = [{ field = \"f\", value = \"v\", yes = inf }]"
    ));
    assert!(bad("id = \"x\"\n[[shapes]]\nwhy = \"no id\""));
    assert!(bad(
        "id = \"x\"\n[[shapes]]\nid = \"s\"\nwhen = [{ number = \"n\", min = nan }]"
    ));
    assert!(bad(
        "id = \"x\"\n[[ranges]]\nfield = \"f\"\nvalue = \"v\"\nmin = 2.0\nmax = 1.0"
    ));
    assert!(bad(
        "id = \"x\"\n[[events]]\nid = \"e\"\nsteps = [{ field = \"f\", value = \"v\" }]"
    ));
    assert!(bad("id = \"x\"\nunknown_key = 1"));
    let unit = |text: &str| {
        toml::from_str::<unit_pack::Pack>(text)
            .map_err(|e| e.to_string())
            .and_then(|p| Units::from_packs(vec![p]))
            .is_err()
    };
    assert!(unit(
        "id = \"u\"\n[[units]]\ncode = \"a\"\nmeasures = \"m\"\nfactor = 0.0"
    ));
    assert!(unit(
        "id = \"u\"\n[[units]]\ncode = \"a\"\nmeasures = \"m\"\nfactor = nan"
    ));
    assert!(unit(
        "id = \"u\"\n[[units]]\ncode = \"\"\nmeasures = \"m\"\nfactor = 1.0"
    ));

    let budget = NonZeroUsize::new(4096).unwrap();
    let folder = tempfile::tempdir().unwrap();
    let select = |ids: &[&str]| Selection {
        directory: Some(folder.path().into()),
        packs: ids.iter().map(|s| (*s).to_owned()).collect(),
    };
    std::fs::write(folder.path().join("a.toml"), "id = \"a\"").unwrap();
    assert!(Patterns::load(&select(&["a"]), budget).is_ok());
    assert!(Patterns::load(&select(&["missing"]), budget).is_err());
    assert!(Patterns::load(&select(&["a", "a"]), budget).is_err());
    assert!(Units::load(&select(&["a", "a"]), budget).is_err());
    // A pack file larger than the byte budget is refused, not read.
    std::fs::write(
        folder.path().join("big.toml"),
        format!("id = \"big\"\n#{}", "x".repeat(8192)),
    )
    .unwrap();
    assert!(Patterns::load(&select(&["a"]), budget).is_err());
    // No selection reads no folder at all.
    assert!(
        Patterns::load(&Selection::default(), budget)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_hostile_name_is_text_in_a_reason_and_never_a_template() {
    let patterns = patterns(PACK);
    let mut confirmed = subject("{kind}'; DROP TABLE x;--", DRAW, &[1000]);
    confirmed
        .known
        .insert("thing".into(), "{kind}{thing}{".into());
    let subjects = [
        confirmed,
        subject(
            "b",
            &[
                ("distinct", 9.0),
                ("min", 0.0),
                ("max", 300.0),
                ("mean", 150.0),
            ],
            &[1000],
        ),
    ];
    let findings = make(&patterns, &Units::default(), &subjects, &cold);
    let answer = weigh(
        &patterns,
        &findings[1],
        &subjects[1].known,
        &cold,
        &Trust::new(),
    );
    let Answer::Proposed { name, .. } = &answer.answer else {
        panic!("{answer:?}");
    };
    assert_eq!(name, "kindthing draw");
    assert!(answer.why.contains("DROP TABLE"), "{}", answer.why);
}
