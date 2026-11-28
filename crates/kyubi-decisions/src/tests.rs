use super::*;

const SHIPPED: &str = include_str!("../../../context/decisions/reasons.toml");

fn reasons() -> Reasons {
    Reasons::parse(SHIPPED).unwrap()
}

fn proposal(kind: &str, subject: &str, proposed: &str, rule: &str) -> Proposal {
    Proposal {
        kind: kind.into(),
        subject: subject.into(),
        proposed: proposed.into(),
        rule: rule.into(),
    }
}

fn no(reason: &str) -> Answer {
    Answer::No {
        reason: reason.into(),
        note: None,
    }
}

fn instead(value: &str, reason: &str) -> Answer {
    Answer::Instead {
        value: value.into(),
        reason: reason.into(),
        note: None,
    }
}

#[test]
fn the_shipped_data_reads_and_every_reason_says_what_it_does() {
    let r = reasons();
    assert!(
        r.effects("tag_name", "not_a_signal")
            .unwrap()
            .contains(&Effect::NeverAgain)
    );
    assert!(
        r.effects("rule_warning", "fix_later")
            .unwrap()
            .contains(&Effect::LeaveOut)
    );
    assert!(
        r.effects("link", "wrong_direction")
            .unwrap()
            .contains(&Effect::AskValue)
    );
    assert_eq!(r.effects("link", "nonsense"), None);
}

#[test]
fn an_answer_is_checked_against_its_kind() {
    let r = reasons();
    let p = proposal("link", "a>b", "feeds", "drawing:connection");
    assert!(r.decide(p.clone(), Answer::Yes, "engineer", 1).is_ok());
    assert!(
        r.decide(p.clone(), no("not_connected"), "engineer", 1)
            .is_ok()
    );
    assert!(
        r.decide(p.clone(), instead("drives", "wrong_kind"), "engineer", 1)
            .is_ok()
    );
    assert_eq!(
        r.decide(proposal("nothing", "x", "y", ""), Answer::Yes, "e", 1),
        Err(Refused::UnknownKind("nothing".into()))
    );
    assert!(matches!(
        r.decide(p.clone(), no("because"), "e", 1),
        Err(Refused::UnknownReason { .. })
    ));
    // A reason that asks for the right value cannot be a plain no.
    assert!(matches!(
        r.decide(p.clone(), no("wrong_kind"), "e", 1),
        Err(Refused::Value(_))
    ));
    // The right value is not what was proposed.
    assert!(matches!(
        r.decide(p.clone(), instead("feeds", "wrong_kind"), "e", 1),
        Err(Refused::Value(_))
    ));
    // Rule warnings take no yes.
    assert!(matches!(
        r.decide(
            proposal("rule_warning", "p-1", "must have flow", ""),
            Answer::Yes,
            "e",
            1
        ),
        Err(Refused::AnswerNotTaken { .. })
    ));
}

#[test]
fn hostile_text_is_refused_never_cut() {
    let r = reasons();
    let p = proposal("tag_name", "TT-1", "hall/pump/temperature", "pattern:tt");
    for bad in ["", "   ", "a\u{0}b", "line\nbreak", &"x".repeat(100_000)] {
        assert!(
            r.decide(p.clone(), instead(bad, "wrong_meaning"), "e", 1)
                .is_err(),
            "{bad:.20}"
        );
        assert!(
            r.decide(
                p.clone(),
                Answer::No {
                    reason: "other".into(),
                    note: Some(bad.into())
                },
                "e",
                1
            )
            .is_err()
        );
    }
    assert!(r.decide(p.clone(), Answer::Yes, "", 1).is_err());
    assert!(
        r.decide(proposal("tag_name", "", "x", ""), Answer::Yes, "e", 1)
            .is_err()
    );
}

#[test]
fn trust_moves_only_for_reasons_that_say_the_rule_was_wrong() {
    let r = reasons();
    let p = |subject: &str| proposal("rule_warning", subject, "must have flow", "rule:pump-flow");
    let t = |subject: &str| proposal("tag_name", subject, "x", "pattern:tt");
    let decided = vec![
        r.decide(p("p-1"), no("fix_later"), "e", 1).unwrap(),
        r.decide(p("p-2"), no("correct_as_is"), "e", 2).unwrap(),
        r.decide(t("TT-1"), Answer::Yes, "e", 3).unwrap(),
        r.decide(t("TT-2"), Answer::Yes, "e", 4).unwrap(),
        r.decide(t("TT-3"), instead("y", "wrong_meaning"), "e", 5)
            .unwrap(),
        r.decide(t("TT-4"), no("other"), "e", 6).unwrap(),
        r.decide(t("TT-5"), Answer::NotSure { to: None }, "e", 7)
            .unwrap(),
    ];
    let state = Decided::fold(&r, &decided);
    assert_eq!(state.trust("rule:pump-flow"), Trust { kept: 0, wrong: 1 });
    assert_eq!(state.trust("pattern:tt"), Trust { kept: 2, wrong: 1 });
    assert!((state.trust("pattern:tt").reliability() - 0.75).abs() < 1e-9);
    assert_eq!(state.trust("unknown").reliability(), 1.0);
}

#[test]
fn never_again_holds_until_a_later_answer_changes_it_and_the_fold_is_stable() {
    let r = reasons();
    let p = proposal("tag_name", "SPARE-3", "hall/pump/speed", "pattern:spd");
    let first = r.decide(p.clone(), no("not_a_signal"), "e", 1).unwrap();
    let state = Decided::fold(&r, [&first]);
    assert!(state.never_again(&p));
    // The same subject with another proposal is still made.
    assert!(!state.never_again(&proposal("tag_name", "SPARE-3", "other", "")));
    let later = r.decide(p.clone(), Answer::Yes, "e", 2).unwrap();
    let state = Decided::fold(&r, [&first, &later]);
    assert!(!state.never_again(&p));
    assert_eq!(state.answer(&p).unwrap().answer, Answer::Yes);
    assert_eq!(Decided::fold(&r, [&first, &later]), state);
}

#[test]
fn a_bulk_answer_is_all_or_none_and_bounded() {
    let r = reasons();
    let rows: Vec<_> = (0..3)
        .map(|n| proposal("tag_name", &format!("T-{n}"), "p", "rule"))
        .collect();
    assert_eq!(
        r.decide_all(rows.clone(), &Answer::Yes, "e", 1)
            .unwrap()
            .len(),
        3
    );
    let mut bad = rows.clone();
    bad.push(proposal("tag_name", "", "p", "rule"));
    assert!(r.decide_all(bad, &Answer::Yes, "e", 1).is_err());
    let many: Vec<_> = (0..=r.limits().bulk)
        .map(|n| proposal("tag_name", &format!("T-{n}"), "p", ""))
        .collect();
    assert_eq!(
        r.decide_all(many, &Answer::Yes, "e", 1),
        Err(Refused::Bulk(r.limits().bulk))
    );
}

#[test]
fn wrong_reasons_data_is_refused_with_the_reason() {
    let limits = "[limits]\nnote_bytes = 10\nvalue_bytes = 10\nbulk = 1\n";
    for (data, why) in [
        (
            "[proposals.a]\nanswers = [\"no\"]\nreasons = []\n",
            "need reasons",
        ),
        (
            "[proposals.a]\nanswers = [\"no\"]\nreasons = [{ id = \"x\", effects = [\"ask_value\"] }]\n",
            "asks for a value",
        ),
        (
            "[proposals.a]\nanswers = [\"no\"]\nreasons = [{ id = \"x\", effects = [] }, { id = \"x\", effects = [] }]\n",
            "twice",
        ),
        (
            "[proposals.\"A b\"]\nanswers = [\"yes\"]\nreasons = []\n",
            "name",
        ),
        (
            "[proposals.a]\nanswers = [\"maybe\"]\nreasons = []\n",
            "maybe",
        ),
    ] {
        let said = Reasons::parse(&format!("{limits}{data}"))
            .unwrap_err()
            .to_string();
        assert!(said.contains(why), "{said}");
    }
}

#[test]
fn a_decision_round_trips_as_sealed_bytes() {
    let r = reasons();
    let d = r
        .decide(
            proposal("link", "a>b", "feeds", "r"),
            instead("drives", "wrong_kind"),
            "e",
            9,
        )
        .unwrap();
    let text = serde_json::to_string(&d).unwrap();
    assert_eq!(serde_json::from_str::<Decision>(&text).unwrap(), d);
}

#[test]
fn a_hundred_thousand_decisions_fold_in_bounded_time() {
    let r = reasons();
    let decided: Vec<_> = (0..100_000)
        .map(|n| {
            r.decide(
                proposal(
                    "tag_name",
                    &format!("T-{n}"),
                    "p",
                    &format!("rule-{}", n % 50),
                ),
                Answer::Yes,
                "e",
                n,
            )
            .unwrap()
        })
        .collect();
    let started = std::time::Instant::now();
    let state = Decided::fold(&r, &decided);
    assert_eq!(state.trust("rule-7").kept, 2_000);
    // A loose bound for a debug build on a shared machine: it states the scale, not a target.
    assert!(started.elapsed() < std::time::Duration::from_secs(10));
}
