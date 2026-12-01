//! A machine's kind proposed from its evidence (EXAMPLE kinds over ONT-001): measures against
//! the kinds' rules, names, confirmed site rules and documents; the stronger evidence wins and
//! says so; what would decide it when nothing does; bounded on hostile input.
#![allow(clippy::unwrap_used)]
use kyubi_context::dictionary_pack::Dictionary;
use kyubi_context::kind_proposals::{
    DocumentSays, MachineEvidence, NameMatch, Policy, SiteKindRule, Source, applies, letter_code,
    propose, rule_proposals,
};
use kyubi_context::mapping_evidence::EvidenceWeights;
use std::collections::BTreeSet;
use std::num::NonZeroUsize;

const SAMPLE: &str = include_str!("../../../../context/dictionary/ont-001.toml");

fn dictionary() -> Dictionary {
    let dir = tempfile::tempdir().unwrap();
    let languages = dir.path().join("languages");
    std::fs::create_dir(&languages).unwrap();
    std::fs::write(
        languages.join("en.toml"),
        include_str!("../../../../context/dictionary/languages/en.toml"),
    )
    .unwrap();
    std::fs::write(dir.path().join("ont-001.toml"), SAMPLE).unwrap();
    let mut value: toml::Value = toml::from_str(SAMPLE).unwrap();
    let table = value.as_table_mut().unwrap();
    for key in [
        "equipment_classes",
        "signal_properties",
        "units",
        "sorts",
        "language_folder",
        "base_language",
    ] {
        table.remove(key);
    }
    table.insert("id".into(), "company".into());
    table.insert("extends".into(), toml::Value::Array(vec!["ONT-001".into()]));
    let extra: toml::Value = toml::from_str(
        r#"equipment_classes = [
  { name = "drive", description = "Turns a motor at a set speed.", synonyms = ["drv"] },
  { name = "filter-press", description = "Presses slurry through filter cloths.", synonyms = ["fpr"] },
]
sentences = [
  "pump must have flow",
  "pump can have pressure",
  "drive must have speed",
  "drive can have frequency",
  "filter-press must have pressure",
  "filter-press can have weight",
]"#,
    )
    .unwrap();
    for key in ["equipment_classes", "sentences"] {
        table.insert(key.into(), extra[key].clone());
    }
    std::fs::write(
        dir.path().join("company.toml"),
        toml::to_string(&value).unwrap(),
    )
    .unwrap();
    Dictionary::load(
        dir.path(),
        &["ONT-001".into(), "company".into()],
        NonZeroUsize::new(1 << 20).unwrap(),
    )
    .unwrap()
}

fn machine(label: &str, measures: &[&str]) -> MachineEvidence {
    MachineEvidence {
        label: label.into(),
        tags: vec![],
        measures: measures
            .iter()
            .map(|m| (*m).to_owned())
            .collect::<BTreeSet<_>>(),
        documents: vec![],
    }
}

fn setup() -> (Dictionary, EvidenceWeights, Policy) {
    let d = dictionary();
    let w = EvidenceWeights::from_ontology(&d.ontology, 0.5);
    (d, w, Policy::shipped().unwrap())
}

#[test]
fn the_weights_are_pack_data_and_a_bad_policy_is_refused() {
    let p = Policy::shipped().unwrap();
    assert_eq!(p.rank.first(), Some(&Source::Documents));
    for bad in [
        "rank = [\"documents\"]\n[weights]\ndocuments = 1.0\nnames = 1.0\n[decide]\nmargin = 0.1\nmin_score = 0.1\nreasons = 2",
        "rank = [\"documents\"]\n[weights]\ndocuments = -1.0\n[decide]\nmargin = 0.1\nmin_score = 0.1\nreasons = 2",
        "rank = [\"documents\", \"documents\"]\n[weights]\ndocuments = 1.0\n[decide]\nmargin = 0.1\nmin_score = 0.1\nreasons = 2",
    ] {
        assert!(Policy::parse(bad).is_err(), "{bad}");
    }
}

#[test]
fn measures_against_the_rules_propose_a_kind_with_a_runner_up_and_reasons() {
    let (d, w, p) = setup();
    let found = propose(
        &d.ontology,
        &w,
        &[],
        &p,
        &machine("M-7", &["speed", "frequency"]),
    );
    let best = found.best.unwrap();
    assert_eq!(
        (best.kind.as_str(), found.won_by),
        ("drive", Some(Source::Measures))
    );
    assert!(
        best.reasons.iter().any(|r| r.contains("speed")),
        "{:?}",
        best.reasons
    );
    let runner = found.runner_up.unwrap();
    assert_ne!(runner.kind, "drive");
    assert!(runner.score < best.score);
    assert!(found.would_decide.is_none());
}

#[test]
fn when_measures_do_not_decide_it_says_what_would() {
    let (d, w, p) = setup();
    // Temperature alone: every vessel can have it; none leads enough.
    let found = propose(&d.ontology, &w, &[], &p, &machine("M-9", &["temperature"]));
    assert!(found.best.is_none(), "{found:#?}");
    // Two kinds with the same rules: only a drawing or the program tells them apart.
    let why = found.would_decide.unwrap();
    assert!(
        why.ends_with("a drawing or the PLC program would decide it"),
        "{why}"
    );
    let (a, b) = why.split_once(':').unwrap().0.split_once(" or ").unwrap();
    assert_ne!(a, b, "two different kinds");
    // Frequency alone: a drive can have it, and a drive must have speed; a speed signal decides.
    let frequency = propose(&d.ontology, &w, &[], &p, &machine("M-8", &["frequency"]));
    assert!(frequency.best.is_none());
    assert!(
        frequency
            .would_decide
            .as_deref()
            .unwrap()
            .ends_with("a speed signal would decide it"),
        "{frequency:#?}"
    );
    // No evidence at all: nothing proposed, and it says what would decide it.
    let nothing = propose(&d.ontology, &w, &[], &p, &machine("M-0", &[]));
    assert!(nothing.best.is_none());
    assert!(nothing.would_decide.unwrap().contains("would decide it"));
}

#[test]
fn a_name_against_the_measures_does_not_decide_it_and_says_what_would() {
    let (d, w, p) = setup();
    // Named like a pump, but its pressure and weight fit a filter press: the name does not win
    // over the measures; nothing is proposed, and it says what would decide it.
    let found = propose(
        &d.ontology,
        &w,
        &[],
        &p,
        &machine("P-7", &["pressure", "weight"]),
    );
    assert!(found.best.is_none(), "{found:#?}");
    assert_eq!(
        found.would_decide.as_deref(),
        Some("pump or filter-press: a flow signal would decide it")
    );
    // Name and measures agree: both are reasons (flow and pressure alone leave a pump and a
    // filter press close; the name adds to the pump).
    let both = propose(
        &d.ontology,
        &w,
        &[],
        &p,
        &machine("P-8", &["flow", "pressure"]),
    );
    let best = both.best.unwrap();
    assert_eq!(best.kind, "pump");
    assert!(
        best.reasons
            .iter()
            .any(|r| r.contains("P-8 reads as a pump"))
    );
    assert!(both.overruled.is_empty());
}

#[test]
fn a_document_outranks_a_letter_code_and_the_proposal_says_which_won() {
    let (d, w, p) = setup();
    // The name reads as a pump (P-101) and its flow fits a pump; the PLC program types it a drive.
    let mut m = machine("P-101", &["flow"]);
    m.documents.push(DocumentSays {
        document: "LINE-A-program.xml".into(),
        says: "drive".into(),
        place: "DRIVES, line 12".into(),
    });
    let found = propose(&d.ontology, &w, &[], &p, &m);
    assert_eq!(found.best.as_ref().unwrap().kind, "drive");
    assert_eq!(found.won_by, Some(Source::Documents));
    assert!(found.best.unwrap().reasons[0].contains("LINE-A-program.xml types it drive"));
    assert!(
        found
            .overruled
            .iter()
            .any(|o| o.contains("P-101 reads as a pump")),
        "{:?}",
        found.overruled
    );
}

#[test]
fn a_confirmed_site_rule_beats_the_naming_standard_and_never_silently() {
    let (d, w, p) = setup();
    // FPR reads as a filter press by its synonym; here a site rule says FPR is a pump.
    let rules = [SiteKindRule {
        name_match: NameMatch::Substring,
        contains: "FPR".into(),
        kind: "pump".into(),
        origin: "confirmed by engineer, 2026-11-03".into(),
    }];
    // Its pressure and weight fit a filter press too: only the rule makes it a pump.
    let found = propose(
        &d.ontology,
        &w,
        &rules,
        &p,
        &machine("FPR-A3", &["pressure", "weight"]),
    );
    assert_eq!(found.best.as_ref().unwrap().kind, "pump");
    assert_eq!(found.won_by, Some(Source::SiteRules));
    assert!(found.best.unwrap().reasons[0].contains("confirmed by engineer"));
    assert!(
        found.overruled.iter().any(|o| o.contains("filter-press")),
        "{:?}",
        found.overruled
    );
    // A rule naming a kind the packs do not define is no evidence.
    let unknown = [SiteKindRule {
        name_match: NameMatch::Substring,
        contains: "FPR".into(),
        kind: "spaceship".into(),
        origin: "x".into(),
    }];
    let found = propose(&d.ontology, &w, &unknown, &p, &machine("FPR-A3", &[]));
    assert_ne!(found.won_by, Some(Source::SiteRules));
}

#[test]
fn ten_thousand_signals_and_conflicting_evidence_stay_bounded() {
    let (d, w, p) = setup();
    let mut m = machine("TK-1 P-2 DRV-3", &[]);
    m.measures = (0..10_000)
        .map(|i| format!("measure-{i}"))
        .chain(["level".into(), "flow".into(), "speed".into()])
        .collect();
    m.tags = (0..10_000).map(|i| format!("TK-{i}")).collect();
    for kind in ["drive", "pump", "tank"] {
        m.documents.push(DocumentSays {
            document: format!("{kind}.xml"),
            says: kind.into(),
            place: "line 1".into(),
        });
    }
    let started = std::time::Instant::now();
    let found = propose(&d.ontology, &w, &[], &p, &m);
    assert!(
        started.elapsed() < std::time::Duration::from_secs(10),
        "{:?}",
        started.elapsed()
    );
    // Documents disagree among themselves: one of them is proposed, the others are runners-up,
    // and the reasons stay bounded.
    assert_eq!(found.won_by, Some(Source::Documents));
    assert!(found.best.as_ref().unwrap().reasons.len() <= p.decide.reasons);
    assert!(found.runner_up.is_some());
}

#[test]
fn a_confirmed_kind_proposes_a_site_rule_for_its_letter_code_only_where_the_standard_differs() {
    let (d, w, p) = setup();
    let confirmed = |items: &[(&str, &str)]| -> Vec<(String, String)> {
        items
            .iter()
            .map(|(n, k)| ((*n).to_owned(), (*k).to_owned()))
            .collect()
    };
    assert_eq!(letter_code(&p, "TAC1").as_deref(), Some("TAC"));
    assert_eq!(letter_code(&p, "P-205"), None, "one letter is too short");
    assert_eq!(
        letter_code(&p, "STATION1"),
        None,
        "seven letters is a word, not a code"
    );
    // TAC1 confirmed a drive: "TAC is a drive here" is proposed, from TAC1.
    let found = rule_proposals(
        &d.ontology,
        &p,
        &confirmed(&[("TAC1", "drive"), ("TAC2", "drive")]),
        &BTreeSet::new(),
    );
    assert_eq!(found.len(), 1);
    assert_eq!(
        (found[0].contains.as_str(), found[0].kind.as_str()),
        ("TAC", "drive")
    );
    assert_eq!(found[0].from, vec!["TAC1".to_owned(), "TAC2".to_owned()]);
    // The standard already reads TK as a tank: no rule. Machines that disagree: no rule.
    assert!(
        rule_proposals(
            &d.ontology,
            &p,
            &confirmed(&[("TK-1", "tank")]),
            &BTreeSet::new()
        )
        .is_empty()
    );
    assert!(
        rule_proposals(
            &d.ontology,
            &p,
            &confirmed(&[("TAC1", "drive"), ("TAC2", "pump")]),
            &BTreeSet::new()
        )
        .is_empty()
    );
    // A site exception: FPR reads as a filter press by the standard; here they are pumps.
    let here = rule_proposals(
        &d.ontology,
        &p,
        &confirmed(&[("FPR-1", "pump")]),
        &BTreeSet::new(),
    );
    assert_eq!(
        (here[0].contains.as_str(), here[0].kind.as_str()),
        ("FPR", "pump")
    );
    // Once decided (confirmed or declined), not proposed again.
    let decided: BTreeSet<String> = ["TAC".to_owned()].into();
    assert!(rule_proposals(&d.ontology, &p, &confirmed(&[("TAC1", "drive")]), &decided).is_empty());
    // Generated rules use exactly the code that grouped the confirmed examples.
    let rule = SiteKindRule {
        name_match: NameMatch::LeadingCode,
        contains: "TA".into(),
        kind: "drive".into(),
        origin: String::new(),
    };
    assert!(applies(&rule, &p, "ta3"));
    for name in ["TAC1", "Line 2.TA1", "STATION1"] {
        assert!(!applies(&rule, &p, name));
    }
    let workbook = SiteKindRule {
        name_match: NameMatch::Substring,
        ..rule
    };
    assert_eq!(
        propose(&d.ontology, &w, &[workbook], &p, &machine("STATION1", &[])).won_by,
        Some(Source::SiteRules)
    );
}
