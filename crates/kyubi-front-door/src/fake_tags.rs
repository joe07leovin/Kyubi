//! The simulator's EXAMPLE site for Site › Tags: 1,240 tag names as a PLC in Dublin might send
//! them (site, area, machine type and number, signal), 42 that do not follow the pattern, the
//! meanings Kyubi would suggest, and newest values. Fixture words only; a real box reads its
//! own names and suggests no meaning it does not know.
use crate::tag_pattern::Item;
use kyubi_engine_api as api;
use std::collections::BTreeMap;

/// The levels of the EXAMPLE schema, in order.
pub(crate) const LEVELS: [(&str, &str); 4] = [
    ("site", "Site"),
    ("area", "Area"),
    ("equipment", "Equipment"),
    ("signal", "Signal"),
];
const SOURCE: &str = "plc-packing";
/// Area code, meaning, tags in it.
const AREAS: [(&str, &str, usize); 4] = [
    ("PK1", "Packing 1", 312),
    ("PK2", "Packing 2", 298),
    ("UT1", "Utilities", 344),
    ("WT1", "Water treatment", 244),
];
/// Machine type letter, meaning, its signals.
const KINDS: [(&str, &str, &[&str]); 4] = [
    ("P", "Pump", &["SPD", "PRS", "CUR", "RUN", "FLT"]),
    ("V", "Valve", &["POS", "CMD", "FLT"]),
    ("M", "Motor", &["SPD", "CUR", "TMP", "RUN"]),
    ("T", "Tank", &["LVL", "TMP"]),
];
/// Signal code, meaning, unit, an EXAMPLE newest value.
const SIGNALS: [(&str, &str, &str, &str); 9] = [
    ("SPD", "speed", "rpm", "1,482"),
    ("PRS", "pressure", "bar", "3.4"),
    ("POS", "position", "%", "62"),
    ("TMP", "temperature", "°C", "41.5"),
    ("CUR", "current", "A", "12.8"),
    ("LVL", "level", "%", "71"),
    ("RUN", "running", "on/off", "on"),
    ("FLT", "fault", "on/off", "off"),
    ("CMD", "command", "%", "60"),
];
/// What the EXAMPLE dictionary reads in a signal code: its measure and unit (none for a state).
pub(crate) fn measure(value: &str) -> Option<api::MeasureProposal> {
    let (code, word, unit, _) = SIGNALS.iter().find(|s| s.0 == value)?;
    Some(api::MeasureProposal {
        measure: (*word).to_owned(),
        unit: (*unit != "on/off").then(|| (*unit).to_owned()),
        reason: format!("the dictionary reads {word} in {code}"),
    })
}

/// The names that do not follow the pattern: name, guessed place, why, unit, value.
const ODD: [(&str, &str, &str, &str, &str); 6] = [
    (
        "FLOW_TOTAL_1",
        "Dublin › Utilities › Flow meter 1 › total",
        "rises only, resets daily",
        "m³",
        "8,214",
    ),
    (
        "TMP_AMB",
        "Dublin › ambient temperature",
        "12 to 19 °C, follows the day",
        "°C",
        "14.2",
    ),
    ("PK2_SPARE_07", "", "no value seen yet", "", ""),
    (
        "WT1-DOSE-RATE",
        "Dublin › Water treatment › dosing › rate",
        "moves with the inflow",
        "l/h",
        "3.1",
    ),
    (
        "CIP_STEP",
        "Dublin › Packing 1 › cleaning › step",
        "whole numbers 0 to 9, changes in steps",
        "",
        "4",
    ),
    (
        "UT1_AIR_P",
        "Dublin › Utilities › compressed air › pressure",
        "6 to 7 bar, like other pressures",
        "bar",
        "6.6",
    ),
];

/// The EXAMPLE tags, as read at `at_ms`.
pub(crate) fn items(at_ms: i64) -> Vec<Item> {
    let mut out = Vec::new();
    let mut numbers: BTreeMap<&str, usize> = BTreeMap::new();
    for (area, _, wanted) in AREAS {
        let mut made = 0;
        let mut kind = 0;
        while made < wanted {
            let (letter, _, signals) = KINDS[kind % KINDS.len()];
            kind += 1;
            let n = numbers.entry(letter).or_insert(100);
            *n += 1;
            for signal in signals.iter().take(wanted - made) {
                let (_, _, unit, value) = SIGNALS
                    .iter()
                    .find(|s| s.0 == *signal)
                    .copied()
                    .unwrap_or(SIGNALS[0]);
                let name = format!("DUB-{area}-{letter}{n}-{signal}");
                out.push(Item {
                    tag: api::TagRef {
                        device: SOURCE.into(),
                        address: format!("DB{}.{}", 10 + out.len() / 100, out.len() % 100),
                    },
                    name,
                    unit: Some(unit.to_owned()),
                    placed: false,
                    place: Vec::new(),
                    guessed: Vec::new(),
                    held: None,
                    cells: Vec::new(),
                    why: String::new(),
                    confidence: None,
                    // A state reads as its word (on, off); a measure with its unit.
                    last: Some(if unit == "on/off" {
                        value.to_owned()
                    } else {
                        format!("{value} {unit}")
                    }),
                    at_ms: Some(at_ms),
                });
                made += 1;
            }
        }
    }
    for i in 0..42 {
        let (name, place, why, unit, value) = ODD[i % ODD.len()];
        let confidence = match name {
            "FLOW_TOTAL_1" => Some(82),
            "TMP_AMB" => Some(66),
            "WT1-DOSE-RATE" => Some(74),
            "CIP_STEP" => Some(70),
            "UT1_AIR_P" => Some(76),
            _ => None,
        };
        let name = if i < ODD.len() {
            name.to_owned()
        } else {
            format!("{name}_{}", i / ODD.len() + 1)
        };
        out.push(Item {
            tag: api::TagRef {
                device: SOURCE.into(),
                address: format!("DB90.{i}"),
            },
            name,
            unit: (!unit.is_empty()).then(|| unit.to_owned()),
            placed: false,
            cells: Vec::new(),
            place: place
                .split(" › ")
                .filter(|p| !p.is_empty())
                .map(str::to_owned)
                .collect(),
            held: None,
            // A guess of every level is known level by level; a shorter one is not.
            guessed: Some(place.split(" › ").collect::<Vec<_>>())
                .filter(|p| p.len() == LEVELS.len())
                .map(|p| {
                    LEVELS
                        .iter()
                        .zip(p)
                        .map(|((l, _), v)| ((*l).to_owned(), v.to_owned()))
                        .collect()
                })
                .unwrap_or_default(),
            why: why.into(),
            confidence,
            last: (!value.is_empty()).then(|| format!("{value} {unit}").trim().to_owned()),
            at_ms: (!value.is_empty()).then_some(at_ms),
        });
    }
    out
}

/// The meanings the simulator suggests for the EXAMPLE values.
pub(crate) fn suggested(pattern: &mut api::NamePattern) {
    let known: BTreeMap<&str, &str> = [("DUB", "Dublin")]
        .into_iter()
        .chain(AREAS.iter().map(|(code, meaning, _)| (*code, *meaning)))
        .chain(KINDS.iter().map(|(letter, meaning, _)| (*letter, *meaning)))
        .chain(SIGNALS.iter().map(|(code, meaning, ..)| (*code, *meaning)))
        .collect();
    for (position, (level, _)) in pattern.positions.iter_mut().zip(LEVELS) {
        if position.role.is_empty() {
            position.role = level.to_owned();
        }
        for (value, meaning) in &mut position.meanings {
            if let Some(word) = known.get(value.as_str()) {
                *meaning = (*word).to_owned();
            }
        }
    }
}

/// The EXAMPLE site's instruments, as the syntax engine's names (with what each is).
const INSTRUMENTS: [(&str, &str); 8] = [
    ("PT-101", "Pressure, Pump 101 discharge · bar"),
    ("PT-102", "Pressure, Pump 102 discharge · bar"),
    ("FT-101", "Flow, Pump 101 · m³/h"),
    ("TT-101", "Temperature, Pump 101 bearing · °C"),
    ("LT-301", "Level, Tank 301 · %"),
    ("P-101", "Pump 101, Packing 2"),
    ("P-102", "Pump 102, Packing 2"),
    ("V-201", "Valve 201, Packing 1"),
];

/// `syntax_check` on the simulator: the shipped grammar packs, the EXAMPLE instruments.
pub(crate) fn syntax(
    text: &str,
    context: api::SyntaxContext,
    cursor: usize,
) -> Result<api::SyntaxView, api::Error> {
    let settings = kyubi_syntax::Settings::shipped();
    let place = match context {
        api::SyntaxContext::Ask => "ask",
        api::SyntaxContext::Rule => "rule",
        api::SyntaxContext::Setup => "setup",
    };
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../syntax/packs");
    let load = |name: &str| {
        kyubi_syntax::Grammar::named(&folder, name, &settings).map_err(|_| api::Error::Unavailable)
    };
    let grammar = load(
        settings
            .contexts
            .get(place)
            .ok_or(api::Error::Unsupported)?,
    )?;
    let model = kyubi_syntax::Model::from_names(&Instruments, &settings);
    let checked = match (grammar.kind, grammar.tags.as_deref()) {
        (kyubi_syntax::pack::Kind::Scan, Some(tags)) => {
            kyubi_syntax::scan(&grammar, &load(tags)?, &model, &settings, text, cursor)
        }
        _ => kyubi_syntax::check(&grammar, &model, &settings, text, cursor),
    };
    Ok(api::SyntaxView {
        grammar: grammar.name,
        tokens: checked
            .tokens
            .into_iter()
            .map(|t| api::SyntaxToken {
                start: t.span.start,
                end: t.span.end,
                segment: t.segment,
                text: t.text,
                meaning: t.meaning,
            })
            .collect(),
        diagnostics: checked
            .diagnostics
            .into_iter()
            .map(|d| api::SyntaxDiagnostic {
                severity: match d.severity {
                    kyubi_syntax::Severity::Error => api::SyntaxSeverity::Error,
                    kyubi_syntax::Severity::Warning => api::SyntaxSeverity::Warning,
                    kyubi_syntax::Severity::Info => api::SyntaxSeverity::Info,
                },
                start: d.span.start,
                end: d.span.end,
                message: d.message,
                did_you_mean: d.did_you_mean,
                fix: d.fix,
            })
            .collect(),
        suggestions: checked
            .suggestions
            .into_iter()
            .map(|s| api::SyntaxSuggestion {
                offer: match s.offer {
                    kyubi_syntax::Offer::Name => "name",
                    kyubi_syntax::Offer::Separator => "separator",
                    kyubi_syntax::Offer::Number => "number",
                    kyubi_syntax::Offer::Token => "token",
                }
                .to_owned(),
                insert: s.insert,
                label: s.label,
            })
            .collect(),
        not_shown: checked.not_shown,
    })
}

struct Instruments;

impl kyubi_syntax::Names for Instruments {
    fn names(&self) -> Vec<(String, Option<String>)> {
        INSTRUMENTS
            .iter()
            .map(|(n, l)| ((*n).to_owned(), Some((*l).to_owned())))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use crate::fake_plant::{Plant, PlantSettings};
    use kyubi_engine_api::*;
    use std::num::{NonZeroU64, NonZeroUsize};

    fn plant() -> Plant {
        Plant::new(PlantSettings {
            at_ms: 1_800_000_000_000,
            refresh_ms: NonZeroU64::new(1000).unwrap(),
            page_items: NonZeroUsize::new(100).unwrap(),
            stale_after_ms: NonZeroU64::new(60_000).unwrap(),
            change_wait_ms: NonZeroU64::new(1000).unwrap(),
            card_values: NonZeroUsize::new(12).unwrap(),
            notice_ms: NonZeroU64::new(8000).unwrap(),
            confirm_tags: NonZeroUsize::new(100).unwrap(),
            review_ms: NonZeroU64::new(60_000).unwrap(),
            unsure_tags: NonZeroUsize::new(8).unwrap(),
            jobs: NonZeroUsize::new(16).unwrap(),
            cell_bytes: NonZeroUsize::new(256).unwrap(),
        })
    }

    fn look(plant: &Plant, pattern: Option<NamePattern>, show: TagShow) -> TagPatternView {
        let budget = ReadBudget {
            calls: NonZeroUsize::new(4).unwrap(),
            items: NonZeroUsize::new(256).unwrap(),
            bytes: NonZeroUsize::new(1 << 20).unwrap(),
        };
        let query = LookQuery::TagPattern {
            pattern,
            show,
            search: None,
            after: None,
            limit: NonZeroUsize::new(50).unwrap(),
        };
        match plant.look(&query, budget).unwrap() {
            LookReply::TagPattern(view) => view,
            other => panic!("{other:?}"),
        }
    }

    fn run(plant: &Plant, view: Digest, edit: MappingEdit) -> Result<(), Error> {
        let caller = Caller {
            person: Some(Name::new("tester").unwrap()),
            role: None,
        };
        let change = ContextChange {
            resource: ContextResource::Mapping,
            candidate: Artifact {
                id: Name::new("mapping").unwrap(),
                digest: view,
            },
            edit: Some(edit),
            relationship: None,
            language: None,
            register: None,
        };
        let ReviewResult::Ready(review) = plant.review(&caller, &change)? else {
            panic!("immediate")
        };
        plant.apply(
            &caller,
            &Apply {
                digest: review.digest,
                approvals: vec![],
                signature: None,
            },
        )?;
        Ok(())
    }

    #[test]
    fn the_example_site_reads_as_dublin_and_places_undoes_and_changes_place_by_group() {
        let plant = plant();
        let first = look(&plant, None, TagShow::Waiting);
        assert_eq!(
            (first.total, first.waiting, first.fit, first.misfit),
            (1240, 1240, 1198, 42)
        );
        assert_eq!(first.example.split('-').count(), 4);
        assert_eq!(first.positions[1].values.len(), 4);
        assert!(first.positions[2].typed);
        assert_eq!(first.pattern.positions[0].meanings["DUB"], "Dublin");
        let row = &first.rows.items[0];
        assert!(row.fits && row.place.len() == 4 && row.last.is_some());
        let place_all = |view: &TagPatternView| MappingEdit::Place {
            fix_past_from: None,
            pattern: view.pattern.clone(),
            tags: vec![],
            count: view.fit,
            digest: view.fit_digest,
            cells: Default::default(),
            evidence: String::new(),
        };
        // A stale count is refused; exactly as shown places all 1,198.
        let mut stale = place_all(&first);
        if let MappingEdit::Place { count, .. } = &mut stale {
            *count -= 1;
        }
        assert_eq!(run(&plant, first.view, stale), Err(Error::Conflict));
        run(&plant, first.view, place_all(&first)).unwrap();
        let placed = look(&plant, Some(first.pattern.clone()), TagShow::Placed);
        assert_eq!((placed.placed, placed.waiting, placed.fit), (1198, 42, 0));
        assert_eq!(
            placed.rows.items[0].place.first().map(String::as_str),
            Some("Dublin")
        );
        // Two that do not fit get one place chosen by the person.
        let odd = look(&plant, Some(first.pattern.clone()), TagShow::Misfit);
        let two: Vec<TagRef> = odd
            .rows
            .items
            .iter()
            .take(2)
            .map(|r| r.tag.clone())
            .collect();
        let cells = [
            ("site", "Dublin"),
            ("area", "Utilities"),
            ("equipment", "Meter 1"),
            ("signal", "total"),
        ]
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
        let change = MappingEdit::Place {
            fix_past_from: None,
            pattern: first.pattern.clone(),
            tags: two.clone(),
            count: 2,
            digest: crate::tag_pattern::digest(&two),
            cells,
            evidence: String::new(),
        };
        run(&plant, odd.view, change).unwrap();
        assert_eq!(
            look(&plant, Some(first.pattern.clone()), TagShow::Waiting).waiting,
            40
        );
        // Undo the group: they wait again.
        let undo = MappingEdit::Unplace { tags: two };
        run(&plant, look(&plant, None, TagShow::All).view, undo.clone()).unwrap();
        assert_eq!(look(&plant, None, TagShow::Waiting).waiting, 42);
        assert_eq!(
            run(&plant, look(&plant, None, TagShow::All).view, undo),
            Err(Error::NotFound)
        );
        // A pattern with a control character in a meaning is refused.
        let mut bad = first.pattern.clone();
        bad.positions[0]
            .meanings
            .insert("DUB".into(), "\u{1b}[31m".into());
        let budget = ReadBudget {
            calls: NonZeroUsize::new(4).unwrap(),
            items: NonZeroUsize::new(256).unwrap(),
            bytes: NonZeroUsize::new(1 << 20).unwrap(),
        };
        let query = LookQuery::TagPattern {
            pattern: Some(bad),
            show: TagShow::All,
            search: None,
            after: None,
            limit: NonZeroUsize::new(5).unwrap(),
        };
        assert_eq!(
            plant.look(&query, budget),
            Err(Error::Refused(kyubi_engine_api::Reason::PatternInvalid))
        );
    }
}

/// The simulator's inbound contract walk through its own ports (what a browser walk does):
/// look, review, apply, look again.
#[cfg(test)]
mod source_contract_walk {
    #![allow(clippy::unwrap_used)]
    use crate::fake_plant::{Plant, PlantSettings};
    use kyubi_engine_api::*;
    use std::num::{NonZeroU64, NonZeroUsize};

    fn plant() -> Plant {
        Plant::new(PlantSettings {
            at_ms: 1_800_000_000_000,
            refresh_ms: NonZeroU64::new(1000).unwrap(),
            page_items: NonZeroUsize::new(100).unwrap(),
            stale_after_ms: NonZeroU64::new(60_000).unwrap(),
            change_wait_ms: NonZeroU64::new(1000).unwrap(),
            card_values: NonZeroUsize::new(12).unwrap(),
            notice_ms: NonZeroU64::new(8000).unwrap(),
            confirm_tags: NonZeroUsize::new(100).unwrap(),
            review_ms: NonZeroU64::new(60_000).unwrap(),
            unsure_tags: NonZeroUsize::new(8).unwrap(),
            jobs: NonZeroUsize::new(16).unwrap(),
            cell_bytes: NonZeroUsize::new(256).unwrap(),
        })
    }

    fn budget() -> ReadBudget {
        ReadBudget {
            calls: NonZeroUsize::new(4).unwrap(),
            items: NonZeroUsize::new(256).unwrap(),
            bytes: NonZeroUsize::new(1 << 20).unwrap(),
        }
    }

    fn sources(plant: &Plant) -> SourceContractsView {
        match plant
            .look(&LookQuery::SourceContracts {}, budget())
            .unwrap()
        {
            LookReply::SourceContracts(v) => v,
            other => panic!("{other:?}"),
        }
    }

    fn change(plant: &Plant, edit: SetupEdit) -> Progress {
        let caller = Caller {
            person: Some(Name::new("tester").unwrap()),
            role: None,
        };
        let LookReply::SetupDraft(draft) = plant.look(&LookQuery::SetupDraft {}, budget()).unwrap()
        else {
            panic!()
        };
        let ReviewResult::Ready(review) = plant
            .setup_review(
                &caller,
                &SetupChange {
                    from_ask: false,
                    resource: SetupResource::Draft,
                    candidate: Artifact {
                        id: Name::new("setup-draft").unwrap(),
                        digest: draft.view,
                    },
                    edit: Some(edit),
                },
            )
            .unwrap()
        else {
            panic!("immediate")
        };
        let job = plant
            .setup_apply(
                &caller,
                &Apply {
                    digest: review.digest,
                    approvals: vec![],
                    signature: None,
                },
            )
            .unwrap();
        plant.progress(&caller, &job).unwrap()
    }

    fn draft(plant: &Plant) -> SetupDraft {
        let LookReply::SetupDraft(view) = plant.look(&LookQuery::SetupDraft {}, budget()).unwrap()
        else {
            panic!()
        };
        view.draft
    }

    #[test]
    fn a_reset_plant_is_the_plant_it_started_as_whatever_was_changed_before() {
        let plant = plant();
        let fresh = draft(&plant);
        change(
            &plant,
            SetupEdit::SiteName {
                name: "Cork packaging".into(),
            },
        );
        assert_eq!(draft(&plant).site_name.as_deref(), Some("Cork packaging"));
        plant.reset().unwrap();
        assert_eq!(draft(&plant), fresh);
        // A change after the reset is made on the fresh plant as on a new one.
        change(
            &plant,
            SetupEdit::SiteName {
                name: "Other".into(),
            },
        );
        assert_eq!(draft(&plant).site_name.as_deref(), Some("Other"));
    }

    #[test]
    fn a_person_signs_the_proposal_and_changes_a_line_through_the_simulators_ports() {
        let plant = plant();
        let first = sources(&plant);
        let plc = &first.sources[0];
        let digest = plc.proposal.as_ref().unwrap().digest.clone();
        let source = plc.source.clone();
        let done = change(
            &plant,
            SetupEdit::SourceContractProposal {
                languages: None,
                source: source.clone(),
                digest: digest.clone(),
            },
        );
        assert!(matches!(done, Progress::Complete { .. }), "{done:?}");
        assert_eq!(
            sources(&plant).sources[0].contract.as_ref().unwrap().cite,
            format!("{source}@1")
        );
        // The same proposal again: it was signed, it is no longer shown; refused, nothing changes.
        let again = change(
            &plant,
            SetupEdit::SourceContractProposal {
                languages: None,
                source: source.clone(),
                digest,
            },
        );
        assert!(matches!(again, Progress::Failed { .. }), "{again:?}");
        let line = change(
            &plant,
            SetupEdit::SourceContractLine {
                source: source.clone(),
                field: "signal".into(),
                part: None,
            },
        );
        assert!(matches!(line, Progress::Complete { .. }));
        let after = sources(&plant);
        assert_eq!(
            after.sources[0].contract.as_ref().unwrap().cite,
            format!("{source}@2")
        );
        // The Sparkplug-shaped source still shows its broken tags; it was not touched.
        assert_eq!(after.sources[1].broken_total, 2);
        // Moving the Sparkplug source's machine from the device to the edge node is one change:
        // both lines, one version; half of it (a part from two fields) is refused, nothing changes.
        let sp = after.sources[1].source.clone();
        let line = |field: &str, part: Option<&str>| kyubi_engine_api::LineChange {
            field: field.into(),
            part: part.map(str::to_owned),
        };
        let half = change(
            &plant,
            SetupEdit::SourceContractLines {
                source: sp.clone(),
                lines: vec![line("edge_node", Some("machine"))],
            },
        );
        assert!(matches!(half, Progress::Failed { .. }), "{half:?}");
        let moved = change(
            &plant,
            SetupEdit::SourceContractLines {
                source: sp.clone(),
                lines: vec![line("edge_node", Some("machine")), line("device", None)],
            },
        );
        assert!(matches!(moved, Progress::Complete { .. }), "{moved:?}");
        let now = sources(&plant);
        let one = &now.sources[1];
        assert_eq!(one.contract.as_ref().unwrap().cite, format!("{sp}@2"));
        let machine = one.rows.iter().find(|r| r.part == "machine").unwrap();
        assert_eq!(machine.field.as_deref(), Some("edge_node"));
    }
}
