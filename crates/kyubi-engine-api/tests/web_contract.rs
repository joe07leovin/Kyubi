//! The web client's API types are checked against these Rust types through one file:
//! web/src/api/contract.json holds a sample of every screen view, edit and answer as this
//! crate serializes it, and web/src/api/decode.test.ts decodes each one. A change on either
//! side fails one of the two tests. `KYUBI_WRITE_CONTRACT=1` rewrites the file after a
//! deliberate change.
#![allow(clippy::unwrap_used)]
// The nested screen samples need more expansion depth than the default.
#![recursion_limit = "256"]
use kyubi_engine_api::*;
use std::{collections::BTreeMap, num::NonZeroUsize};

fn name(text: &str) -> Name {
    Name::new(text).unwrap()
}

fn name_pattern() -> NamePattern {
    NamePattern {
        separator: "-".into(),
        positions: vec![
            PatternPosition {
                role: String::new(),
                typed: false,
                meanings: BTreeMap::from([("DUB".to_owned(), "Dublin".to_owned())]),
            },
            PatternPosition {
                role: "area".into(),
                typed: false,
                meanings: BTreeMap::from([("PK2".to_owned(), "Packing 2".to_owned())]),
            },
            PatternPosition {
                role: "equipment".into(),
                typed: true,
                meanings: BTreeMap::from([("P".to_owned(), "Pump".to_owned())]),
            },
            PatternPosition {
                role: "signal".into(),
                typed: false,
                meanings: BTreeMap::from([("SPD".to_owned(), "speed".to_owned())]),
            },
        ],
    }
}

fn digest() -> Digest {
    serde_json::from_value(serde_json::json!("ab".repeat(32))).unwrap()
}

/// The approvals part of the writes view: one admin, a change waiting for signatures.
fn approvals_view() -> ApprovalsView {
    ApprovalsView {
        site: Some("kyubi.plant.example".into()),
        enrolled: true,
        version: 2,
        digest: Some("cd".repeat(32)),
        people: vec![ApprovalPerson {
            name: "ann".into(),
            keys: vec![ApprovalKey {
                credential: "Y3JlZA".into(),
                fingerprint: "1a2b 3c4d 5e6f 7081 92a3 b4c5 d6e7 f809".into(),
            }],
            admin: true,
            requests: true,
            approves: vec!["plant-writes".into()],
        }],
        classes: vec![ApprovalClass {
            name: "plant-writes".into(),
            points: vec!["speed-sp".into()],
            approvers: 1,
        }],
        stopped: true,
        clears_signed: 0,
        clears_needed: 1,
        recovery_open: false,
        recovered_key: None,
        writes_blocked: true,
        set_aside: 1,
        last_set_aside: Some("record 7: a signature on a command that is not sealed".into()),
        broken: None,
        proposal: Some(ApprovalProposal {
            version: 3,
            digest: "ab".repeat(32),
            changes: vec![
                PolicyChange::AddKey {
                    person: "bob".into(),
                    fingerprint: "0011 2233 4455 6677 8899 aabb ccdd eeff".into(),
                },
                PolicyChange::Roles {
                    person: "bob".into(),
                    admin: false,
                    requests: false,
                    approves: vec!["plant-writes".into()],
                },
                PolicyChange::RemoveKey {
                    person: "ann".into(),
                    fingerprint: "ffee ddcc bbaa 9988 7766 5544 3322 1100".into(),
                },
                PolicyChange::RemovePerson {
                    person: "cy".into(),
                },
                PolicyChange::Class {
                    name: "valves".into(),
                    points: vec!["valve-1".into()],
                    approvers: 2,
                    weaker_tier: false,
                },
                PolicyChange::RemoveClass {
                    name: "old-writes".into(),
                },
                PolicyChange::Setting {
                    name: "kill_clear_approvals".into(),
                    value: "2".into(),
                },
            ],
            signed_by: vec![],
            needed: 1,
            first: false,
            handed: false,
        }),
        you_admin: true,
        inbox: true,
    }
}

/// A review for each thing a security key signs.
fn signing_reviews() -> Vec<ReviewResult> {
    let signing = |what: Signed, register: Option<SigningPerson>| Signing {
        challenge: "Y2hhbGxlbmdl".into(),
        site: "kyubi.plant.example".into(),
        keys: vec!["Y3JlZA".into()],
        register,
        what,
        digest: "cd".repeat(32),
    };
    [
        signing(
            Signed::Write {
                action: WriteAction::Approve,
                id: "w-1".into(),
                point: "speed-sp".into(),
                encoding: "f32be".into(),
                value: Number(-5.5),
                parameters: None,
                unit: Some("rpm".into()),
                by: "consumer-a".into(),
                issued_at_ms: 1_800_000_000_000,
                expires_at_ms: 1_800_000_030_000,
                gateway_policy: "5e".repeat(32),
                approval_policy: "ab".repeat(32),
            },
            None,
        ),
        signing(
            Signed::Write {
                action: WriteAction::Request,
                id: "w-2".into(),
                point: "work-order".into(),
                encoding: "json".into(),
                value: Number(0.0),
                parameters: Some(SealedBytes::Text(r#"{"order":"PO-17","qty":"40"}"#.into())),
                unit: None,
                by: "ann".into(),
                issued_at_ms: 1_800_000_000_000,
                expires_at_ms: 1_800_000_030_000,
                gateway_policy: "5e".repeat(32),
                approval_policy: "ab".repeat(32),
            },
            None,
        ),
        signing(
            Signed::Key {
                person: "bob".into(),
            },
            Some(SigningPerson {
                name: "bob".into(),
                handle: "aGFuZGxl".into(),
            }),
        ),
        signing(
            Signed::Policy {
                version: 3,
                changes: vec![],
            },
            None,
        ),
        signing(Signed::ClearKill {}, None),
        signing(
            Signed::AcknowledgeRecovery {
                fingerprint: "1a2b 3c4d 5e6f 7081 92a3 b4c5 d6e7 f809".into(),
            },
            None,
        ),
        signing(
            Signed::Release {
                point: "speed-sp".into(),
                kyubi: Some(Number(40.0)),
                other: Number(55.0),
                unit: Some("rpm".into()),
                seen_at_ms: 1_799_999_900_000,
            },
            None,
        ),
        signing(
            Signed::Commission {
                point: "speed-sp".into(),
            },
            None,
        ),
    ]
    .into_iter()
    .map(|signing| {
        ReviewResult::Ready(Review {
            digest: digest(),
            expires_at_ms: 5,
            approval_required: false,
            command_id: Some("w1-ab".into()),
            signing: Some(Box::new(signing)),
        })
    })
    .collect()
}

fn samples() -> serde_json::Value {
    let connection = DraftConnection { replaces: false, certificates: BTreeMap::new(),
        id: "press-1".into(),
        adapter: "reader".into(),
        version: "1.0.0".into(),
        values: BTreeMap::from([("host".to_owned(), "127.0.0.1".to_owned()), ("password".to_owned(), secret_reference("press-1", "password"))]),
        secrets: BTreeMap::from([("password".to_owned(), DraftChange { by: "engineer".into(), at_ms: 2 })]),
        points: vec!["D:100".into()],
        found: vec![FoundPoint { channel: serde_json::from_value(serde_json::json!({"protocol": {"namespace": "fixture"}, "address": "D:100", "encoding": "u16be"})).unwrap(), name: Some("TT100".into()), group: Some("Words".into()), path: vec!["Words".into()], details: [("latest".to_owned(), "1250".to_owned()), ("table rows".to_owned(), "about 30".to_owned())].into() }],
        test: Some(DraftTest { at_ms: 3, ok: false, cause: Some("connect failed".into()), field: Some("endpoint".into()), settings: digest(), preview: vec![kyubi_engine_api::SeenReading { address: "readings/1/temperature".into(), value: "21.5".into(), at_ms: 3 }] }),
    };
    let page = |items: serde_json::Value| serde_json::json!({ "items": items, "next": "10" });
    let tag = TagRef {
        device: "press-1".into(),
        address: "D:100".into(),
    };
    let profile = ConnectionView {
        adapter: "independent-adapter".into(),
        version: "1.2.3".into(),
        protocol: "Independent transport".into(),
        address: Some("127.0.0.1:1234".into()),
        tags: 2,
        enabled: true,
        presentation: Some(Presentation {
            icon: vec!["M3 3.5h10v9H3z".into()],
            tags: vec!["Plant".into(), "Poll".into()],
            group: None,
        }),
    };
    let overview = SiteOverview {
        site: Some(SiteView {
            id: "plant".into(),
            label: "Plant".into(),
            purpose: "Packaging".into(),
        }),
        collector: "edge".into(),
        runtimes: 1,
        named: 1,
        needs_naming: 1,
        assets: 1,
        missing: 1,
        outputs: vec![DestinationView {
            id: "archive".into(),
            profile: profile.clone(),
            state: Some("sending".into()),
            cause: None,
            at_ms: Some(1),
            backlog: Some(0),
            down_since_ms: None,
        }],
        ..Default::default()
    };
    let edits = [
        MappingEdit::Confirm {
            tag: tag.clone(),
            evidence: String::new(),
            asked_at_ms: None,
        },
        MappingEdit::Correct {
            tag: tag.clone(),
            cells: BTreeMap::from([("equipment".to_owned(), "Press 1".to_owned())]),
            evidence: String::new(),
        },
        MappingEdit::ConfirmLookAlikes {
            tag: tag.clone(),
            evidence: "drawing".into(),
        },
        MappingEdit::Confirm {
            tag: tag.clone(),
            evidence: "requested-start".into(),
            asked_at_ms: Some(4),
        },
        MappingEdit::ConfirmSure {
            machine: "Press 1".into(),
            evidence: "drawing".into(),
        },
        MappingEdit::SetKind {
            machine: name("n1"),
            kind: "pump".into(),
            evidence: "drawing".into(),
        },
        MappingEdit::Reject {
            tag: tag.clone(),
            reason: "not on this machine".into(),
        },
        MappingEdit::Maintenance {
            machine: "Press 1".into(),
        },
        MappingEdit::Place {
            fix_past_from: None,
            pattern: name_pattern(),
            tags: vec![],
            count: 1198,
            digest: digest(),
            cells: BTreeMap::new(),
            evidence: String::new(),
        },
        MappingEdit::Place {
            fix_past_from: None,
            pattern: name_pattern(),
            tags: vec![tag.clone()],
            count: 1,
            digest: digest(),
            cells: BTreeMap::from([("area".to_owned(), "Utilities".to_owned())]),
            evidence: "drawing".into(),
        },
        MappingEdit::Unplace {
            tags: vec![tag.clone()],
        },
    ];
    let queries = [
        LookQuery::Screens {},
        LookQuery::Documents {
            search: Some("high temperature alarm".into()),
            limit: NonZeroUsize::MIN,
        },
        LookQuery::DocumentFile {
            version: "ab".repeat(32),
            search: Some("alarm".into()),
            after: 50,
            limit: NonZeroUsize::MIN,
        },
        LookQuery::DocumentDrawing {
            version: "ab".repeat(32),
        },
        LookQuery::MachineKindProposals {
            limit: NonZeroUsize::MIN,
        },
        LookQuery::Sources {},
        LookQuery::Readings {
            source: None,
            after: Some(name("10")),
            limit: NonZeroUsize::MIN,
        },
        LookQuery::Plant {
            parent: Some(name("n1")),
            after: None,
            limit: NonZeroUsize::MIN,
        },
        LookQuery::Machines {
            after: None,
            limit: NonZeroUsize::MIN,
        },
        LookQuery::Measures {
            parent: name("n1"),
            after: None,
            limit: NonZeroUsize::MIN,
        },
        LookQuery::Relationships {
            machine: name("n1"),
        },
        LookQuery::LinkProposals {},
        LookQuery::LinkDraft {
            sentence: "P-101 feeds Tank 2".into(),
        },
        LookQuery::Unsure {
            after: None,
            limit: NonZeroUsize::MIN,
        },
        LookQuery::UnknownWords {
            after: None,
            limit: NonZeroUsize::MIN,
        },
        LookQuery::SetupDraft {},
        LookQuery::Viewer {},
        LookQuery::SetupChoices {},
        LookQuery::SchemaPreview {
            pack: "isa95".into(),
            levels: Some(vec!["Enterprise".into(), "Site".into()]),
            site: Some("Cork packaging".into()),
        },
        LookQuery::Rules {},
        LookQuery::Rule {
            id: name("hot-tank"),
        },
        LookQuery::RuleMoment {
            from_ms: 1_000,
            to_ms: 61_000,
        },
    ];
    let test_reading = RuleTestReading {
        device: "tank-plc".into(),
        adapter: "modbus".into(),
        address: "40001".into(),
        encoding: "f32be".into(),
        at_ms: 1_000,
        value: "82.5".into(),
    };
    let test_case = RuleTestCase {
        name: "night shift overheat".into(),
        why: "TK-201 ran hot on 12 March and nobody was told".into(),
        readings: vec![test_reading.clone()],
        expect: RuleTestExpect::Fires,
    };
    let summary = RuleSummary {
        id: "hot-tank".into(),
        name: "Hot tank".into(),
        state: RuleState::Running,
        since_ms: Some(10),
        summary: "For each tank, flag when temperature is above 80 °C".into(),
        cross_site: false,
        waiting: true,
        waiting_for: Vec::new(),
    };
    let card = |text: &str| RuleCard {
        text: text.into(),
        detail: Some("TK-201 temperature".into()),
        now: None,
        state: CardState::Idle,
    };
    let rule = RuleView {
        view: digest(),
        rule: summary.clone(),
        site: "Cork packaging".into(),
        origin: RuleOrigin::Ask,
        version: 1,
        approved_by: Some("supervisor".into()),
        asked: Some(RuleAsked {
            sentence: "Flag tank TK-201 above 80 degrees Celsius".into(),
            by: "engineer".into(),
            at_ms: 5,
        }),
        when: vec![card("temperature is above 80 °C")],
        only_if: vec![],
        then: vec![card("raise a flag: high temperature")],
        would_have_fired: None,
        tests: vec![
            RuleTestResult {
                case: test_case.clone(),
                outcome: RuleTestOutcome::Passed,
                fired_at_ms: vec![1_000],
                note: None,
            },
            RuleTestResult {
                case: RuleTestCase {
                    expect: RuleTestExpect::Quiet,
                    ..test_case.clone()
                },
                outcome: RuleTestOutcome::NotRun,
                fired_at_ms: vec![],
                note: Some("the site's model is not in the readings Kyubi keeps yet".into()),
            },
        ],
        proposed: Some(RuleProposed {
            version: 2,
            asked: "Flag tank TK-201 above 85 degrees Celsius".into(),
            before: vec![RuleDiffLine {
                change: DiffChange::Changed,
                text: "temperature is above 80 °C".into(),
                detail: None,
                was: None,
            }],
            after: vec![
                RuleDiffLine {
                    change: DiffChange::Changed,
                    text: "temperature is above 85 °C".into(),
                    detail: Some("TK-201 temperature".into()),
                    was: Some("temperature is above 80 °C".into()),
                },
                RuleDiffLine {
                    change: DiffChange::Same,
                    text: "raise a flag: high temperature".into(),
                    detail: None,
                    was: None,
                },
            ],
        }),
        versions: vec![
            RuleVersion {
                version: 2,
                summary: "above 85 °C".into(),
                asked_by: Some("engineer".into()),
                approved_by: None,
                commit: None,
                at_ms: 7,
                running: false,
                from_git: false,
            },
            RuleVersion {
                version: 1,
                summary: "above 80 °C".into(),
                asked_by: Some("engineer".into()),
                approved_by: Some("supervisor".into()),
                commit: None,
                at_ms: 5,
                running: true,
                from_git: false,
            },
        ],
        git: None,
        file: Some(RuleFile {
            path: "rules/hot-tank.yaml".into(),
            text: "schema: kyubi.rule/v1\n".into(),
        }),
        sites: vec![RuleSiteFit {
            site: "Cork packaging".into(),
            box_name: "edge-1".into(),
            this_site: true,
            fits: true,
            note: "TK-201 temperature".into(),
            state: "running".into(),
        }],
    };
    let mut samples = serde_json::json!({
        "errors": Error::ALL,
        // A stated reason: the refusal body the front door sends, and a job's failure.
        "refusal": {"error": "refused", "code": Reason::RequiredLevelEmpty, "message": Reason::RequiredLevelEmpty.to_string()},
        "reasons": Reason::ALL,
        "failed": Progress::Failed { error: Error::Refused(Reason::NotPlaced) },
        "screens": ScreenSettings {
            refresh_ms: std::num::NonZeroU64::new(2000).unwrap(),
            page_items: NonZeroUsize::new(100).unwrap(),
            stale_after_ms: std::num::NonZeroU64::new(15000).unwrap(),
            change_wait_ms: std::num::NonZeroU64::new(600000).unwrap(),
            card_values: std::num::NonZeroUsize::new(12).unwrap(),
            calls_at_once: std::num::NonZeroUsize::new(4).unwrap(),
            notice_ms: std::num::NonZeroU64::new(8000).unwrap(),
            confirm_tags: std::num::NonZeroUsize::new(100).unwrap(),
        },
        "sources": SourcesView {
            overview,
            at_ms: 1,
            sampled_ms: Some(1),
            not_shown: 0,
            sources: [SourceState::Up, SourceState::Stale, SourceState::Retrying, SourceState::Stopped, SourceState::Unknown]
                .into_iter()
                .map(|state| SourceView { profile: Some(profile.clone()),
                    source: "press-1".into(),
                    state,
                    cause: Some("connection refused".into()),
                    down_since_ms: Some(1),
                    last_received_ms: None,
                    next_try_ms: Some(2),
                    received: 3,
                })
                .collect(),
        },
        "readings": ReadingsView {
            total: 2,
            not_tracked: 0,
            replaying: Some(ReplayView { read: 120, of: 400 }),
            page: Page {
                items: vec![
                    ReadingView { source: Some("press-1".into()), address: Some("D:100".into()), point: "press-1 D:100".into(), meaning: Some("site/press/oil".into()), value: Some("41".into()), unit: Some("degC".into()), quality: Some("good".into()), at_ms: Some(1), gap: None, unconfirmed: false, parts: vec!["press-1".into(), "D:100".into()] },
                    ReadingView { source: Some("press-1".into()), address: Some("D:7".into()), point: "press-1 D:7".into(), meaning: None, value: None, unit: None, quality: None, at_ms: Some(1), gap: Some(GapView { cause: "disconnected".into(), last_seen_ms: 0 }), unconfirmed: true, parts: vec!["press-1".into(), "D:7".into()] },
                ],
                next: Some(name("2")),
            },
        },
        "plant": PlantView {
            view: digest(),
            unmapped: Unmapped { declined: 1, not_sure: 2, not_in_mapping: 3 },
            page: Page { items: vec![PlantNode { measures: 1, id: name("n1"), level: Some("site".into()), label: "Plant".into(), class: None, children: 1 }], next: None },
        },
        "machines": MachinesView { view: digest(), total: 1, places: 1, page: Page { items: vec![MachineView { node: PlantNode { id: name("n1"), label: "Press 1".into(), level: Some("custom-owner".into()), class: Some("press".into()), children: 0, measures: 1 }, place: "Packaging".into(), schema: "company-schema".into(), kind: Some("press".into()), requirements: vec!["press must have temperature".into()], sources: vec!["press-1".into()], last: None, presence: Presence::Measured }, MachineView { node: PlantNode { id: name("n2"), label: "t-302".into(), level: Some("custom-owner".into()), class: None, children: 0, measures: 0 }, place: "filter-hall".into(), schema: "company-schema".into(), kind: None, requirements: vec![], sources: vec![], last: None, presence: Presence::DeclaredOnly }], next: None } },
        "link_proposals": LinkProposalsView {
            items: vec![LinkProposalView { id: name("l1"), from: PlantNode { id: name("n1"), label: "P-101".into(), level: Some("equipment".into()), class: Some("pump".into()), children: 0, measures: 1 }, relation: "feeds".into(), word: "feeds".into(), to: PlantNode { id: name("n5"), label: "Tank 2".into(), level: Some("equipment".into()), class: Some("tank".into()), children: 0, measures: 1 }, why: "the drawing shows the line".into(), by: "operator".into(), at_ms: 1, remove: false }],
            total: 1,
            digest: digest(),
        },
        "link_draft": LinkDraftView { from: PlantNode { id: name("n1"), label: "P-101".into(), level: Some("equipment".into()), class: Some("pump".into()), children: 0, measures: 1 }, relation: "feeds".into(), word: "feeds".into(), to: PlantNode { id: name("n5"), label: "Tank 2".into(), level: Some("equipment".into()), class: Some("tank".into()), children: 0, measures: 1 } },
        "link_change": ContextChange { resource: ContextResource::Model, candidate: Artifact { id: name("relationships"), digest: digest() }, edit: None, relationship: Some(RelationshipChange::ProposeRelationship { from: name("n1"), relation: "feeds".into(), to: name("n5"), why: "the drawing shows the line".into() }), language: None, register: None },
        "link_decision": RelationshipChange::DecideRelationship { proposal: name("l1"), approve: true , because: None},
        "link_refusal": RelationshipChange::DecideRelationship { proposal: name("l2"), approve: false, because: Some(Because { reason: "not_connected".into(), note: Some("drawn twice".into()) }) },
        "link_removal": RelationshipChange::RemoveRelationship { from: name("n1"), relation: "feeds".into(), to: name("n5"), why: "the line was cut".into() },
        "relationships": RelationshipsView {
            machine: PlantNode { id: name("n1"), label: "P-101".into(), level: Some("equipment".into()), class: Some("centrifugal pump".into()), children: 0, measures: 1 },
            schema: "isa95-isa88".into(),
            is_a: vec!["centrifugal pump".into(), "pump".into()],
            part_of: vec![PlantNode { id: name("n2"), label: "Line 1".into(), level: Some("unit".into()), class: None, children: 0, measures: 1 }, PlantNode { id: name("n3"), label: "Packing 2".into(), level: Some("area".into()), class: None, children: 0, measures: 1 }],
            has_part: vec![PlantNode { id: name("n4"), label: "Seal S-101".into(), level: Some("equipment".into()), class: Some("seal".into()), children: 0, measures: 1 }],
            has_part_not_shown: 0,
            links_out: vec![LinkedNode { relation: "feeds".into(), word: "feeds".into(), node: PlantNode { id: name("n5"), label: "Tank 2".into(), level: Some("equipment".into()), class: Some("tank".into()), children: 0, measures: 1 } }],
            links_in: vec![],
            link_kinds: vec![LinkKindView { id: "feeds".into(), forward: "feeds".into(), back: "fed by".into() }],
            proposed: vec![],
            rules: vec![
                KindRuleView { effect: KindRuleEffect::Must, measures: vec!["pressure".into()], sentence: "pump must have pressure".into(), kind: "pump".into(), found: vec![RuleSignal { tag: tag.clone(), name: "PT-101".into(), unit: Some("bar".into()) }] },
                KindRuleView { effect: KindRuleEffect::Must, measures: vec!["flow".into()], sentence: "pump must have flow".into(), kind: "pump".into(), found: vec![] },
                KindRuleView { effect: KindRuleEffect::MustNot, measures: vec!["level".into()], sentence: "pump must not have level".into(), kind: "pump".into(), found: vec![] },
            ],
            tables: vec![
                ModelTableView { entity: "asset".into(), columns: vec!["kind".into(), "label".into(), "level".into()], references: vec![] },
                ModelTableView { entity: "part".into(), columns: vec!["child".into(), "parent".into()], references: vec![("child".into(), "asset".into()), ("parent".into(), "asset".into())] },
            ],
        broader: Vec::new(),
        evidenced_kinds: Vec::new(),
            kinds: vec!["centrifugal pump".into(), "tank".into()],
            outputs: vec![ModelOutputView { id: "plant-db".into(), table: Some("plant".into()), layout: "context".into(), register: Some("plant_point_register".into()), kind_views: vec![("centrifugal pump".into(), "plant_kind_centrifugal_pump".into()), ("tank".into(), "plant_kind_tank".into())] }],
        },
        "measures": MeasuresView { machine: None, view: digest(), node: PlantNode { id: name("n1"), label: "Press 1".into(), level: None, class: None, children: 0, measures: 1 }, parent: None, total: 1, page: Page { items: vec![MeasureView { tag: tag.clone(), measure: "oil temperature".into(), kind: Some("reading".into()), unit: Some("degC".into()), reading: Some(ReadingView { source: Some("press-1".into()), address: Some("D:100".into()), point: "press-1 D:100".into(), meaning: None, value: Some("41".into()), unit: Some("degC".into()), quality: Some("good".into()), at_ms: Some(1), gap: None, unconfirmed: false, parts: vec![] }) }], next: None } },
        "name_groups": NameGroupsView {
            view: digest(),
            sure_at_percent: 80,
            sure: NameGroup { key: "sure".into(), by: GroupBy::Sure, label: String::new(), proposed: String::new(), count: 2, preview: vec![NamePreview { tag: tag.clone(), name: "TT101_PV".into(), proposed: "Press 1 / temperature".into() }], digest: digest() },
            likely: vec![NameGroup { key: "p:VSD*_SPEED\u{2192}drive speed".into(), by: GroupBy::Pattern, label: "VSD*_SPEED".into(), proposed: "drive speed".into(), count: 3, preview: vec![], digest: digest() }],
            likely_not_shown: 0,
            unknown: vec![UnknownName { missing: vec![], tag: tag.clone(), name: "Z9".into(), machine: "P-205".into(), machine_tags: 4, reason: "No known pattern matched.".into() }],
            unknown_total: 1,
        },
        "unsure": UnsureView {
            view: digest(),
            columns: vec![ColumnView { column: "equipment".into(), header: "Machine".into() }],
            evidence: vec![EvidenceView { id: "requested-start".into(), label: "Started on request and seen".into(), needs_shift: true }],
            total: 1,
            page: Page {
                items: vec![UnsureTag { cohort: tag.clone(), tag: tag.clone(), name: "TT101_PV".into(), guess: vec![CellView { column: "Machine".into(), value: "Press 1".into() }], confidence: "Medium".into(), reason: "a known word".into(), look_alikes: 4, problems: vec!["`area`: required value is empty".into()], state: "proposed".into(), machine: "Press 1".into(), proposed: "Press 1 temperature".into(), unknown: String::new(), ask: "Start it and Kyubi will watch.".into(), questions: vec!["Is this one in degF?".into()], shifted_at_ms: Some(3), unmatched: "GAA5".into(), missing: vec!["Area".into(), "Process unit".into()] }],
                next: None,
            },
        },
        "unknown_words": page(serde_json::to_value(vec![UnknownWord { column: "Machine type".into(), word: "glorbinator".into() }]).unwrap()),
        "queries": queries,
        "change": ContextChange { resource: ContextResource::Mapping, candidate: Artifact { id: name("mapping"), digest: digest() }, edit: Some(edits[0].clone()), relationship: None, language: None, register: None },
        "edits": edits,
        "tag_pattern": TagPatternView {
            group_counts: Default::default(),
            view: digest(),
            example: "DUB-PK2-P101-SPD".into(),
            patterned: 1198,
            sources: vec!["plc-packing".into()],
            levels: vec![ColumnView { column: "area".into(), header: "Area".into() }, ColumnView { column: "equipment".into(), header: "Equipment".into() }],
            missing: vec![ColumnView { column: "unit".into(), header: "Process unit".into() }],
            pattern: name_pattern(),
            positions: vec![
                PatternColumn { role: "area".into(), typed: false, distinct: 1, values: vec![PatternValue { value: "PK2".into(), meaning: "Packing 2".into(), count: 298, unit: None, measure: None }], not_shown: 0, proposal: Some(PositionProposal { role: "area".into(), reason: "few values (1): an area".into(), confidence: "medium".into() }) },
                PatternColumn { role: "equipment".into(), typed: true, distinct: 186, values: vec![PatternValue { value: "P".into(), meaning: "Pump".into(), count: 64, unit: None, measure: None }], not_shown: 3, proposal: None },
                PatternColumn { role: "signal".into(), typed: false, distinct: 9, values: vec![PatternValue { value: "SPD".into(), meaning: "speed".into(), count: 120, unit: Some("rpm".into()), measure: Some(MeasureProposal { measure: "speed".into(), unit: Some("rpm".into()), reason: "the dictionary reads speed".into() }) }], not_shown: 0, proposal: Some(PositionProposal { role: "signal".into(), reason: "the last part of every name: what is measured".into(), confidence: "high".into() }) },
            ],
            total: 1240,
            placed: 0,
            waiting: 1240,
            fit: 1198,
            fit_digest: digest(),
            misfit: 42,
            evidence: vec![EvidenceView { id: "drawing".into(), label: "Matches a drawing".into(), needs_shift: false }],
            rows: Page {
                items: vec![
                    PatternRow { tag: TagRef { device: "plc-packing".into(), address: "DB10.0".into() }, name: "DUB-PK2-P101-SPD".into(), placed: false, fits: true, place: vec!["Packing 2".into(), "Pump 101".into(), "speed".into()], why: "fits pattern".into(), confidence: None, last: Some("1,482 rpm".into()), at_ms: Some(1_800_000_000_000) },
                    PatternRow { tag: TagRef { device: "plc-packing".into(), address: "DB90.0".into() }, name: "FLOW_TOTAL_1".into(), placed: false, fits: false, place: vec![], why: "1 parts, not the pattern's".into(), confidence: None, last: None, at_ms: None },
                ],
                next: Some(Name::new("2").unwrap()),
            },
            listed: 1240,
        },
        "tag_pattern_query": LookQuery::TagPattern { pattern: Some(name_pattern()), show: TagShow::Misfit, search: Some("flow".into()), after: None, limit: NonZeroUsize::new(50).unwrap() },
        "syntax": SyntaxView {
            grammar: "names-in-text".into(),
            tokens: vec![SyntaxToken { start: 5, end: 11, segment: "name".into(), text: "PT-101".into(), meaning: Some("Pressure, Pump 101 discharge · bar".into()) }],
            diagnostics: vec![
                SyntaxDiagnostic { severity: SyntaxSeverity::Error, start: 5, end: 11, message: "not in this site; did you mean PT-101?".into(), did_you_mean: vec!["PT-101".into()], fix: Some("PT-101".into()) },
                SyntaxDiagnostic { severity: SyntaxSeverity::Warning, start: 30, end: 36, message: "a valid name, not in this site yet: kept as a placeholder".into(), did_you_mean: vec![], fix: None },
                SyntaxDiagnostic { severity: SyntaxSeverity::Info, start: 24, end: 27, message: "the site writes this unit as kPa".into(), did_you_mean: vec![], fix: Some("kPa".into()) },
            ],
            suggestions: vec![SyntaxSuggestion { offer: "name".into(), insert: "PT-102".into(), label: "Pressure, Pump 102 discharge · bar".into() }],
            not_shown: 0,
        },
        "syntax_query": LookQuery::SyntaxCheck { text: "When PT-10l is above 6 KPA".into(), context: SyntaxContext::Rule, cursor: 11 },
        "setup_drafts": [
            SetupDraftView { active: None, view: digest(), draft: SetupDraft::default() },
            SetupDraftView { active: None, view: digest(), draft: SetupDraft { site_name: Some("Cork packaging".into()), site_levels: BTreeMap::from([("enterprise".to_owned(), "Example Group".to_owned())]), schema: Some("isa95".into()), template: Some("water-wastewater".into()), stack: vec!["historian".into()], sources: vec![connection.clone()], outputs: vec![DraftConnection { replaces: false, certificates: BTreeMap::new(), id: "uns".into(), adapter: "mqtt-json".into(), version: "1.0.0".into(), values: BTreeMap::new(), secrets: BTreeMap::new(), points: vec![], found: vec![], test: None }], unchecked_ask: Default::default(), parts: BTreeMap::from([("name".to_owned(), DraftChange { by: "engineer".into(), at_ms: 1 })]), signed: Some(DraftSign { by: "engineer".into(), at_ms: 4, ok: false, cause: Some("Workspace changed during testing; review again".into()) }), changed: Some(DraftChange { by: "engineer".into(), at_ms: 1 }) } },
        ],
        "schema_check": [SchemaCheck { id: Some("company-lines".into()), problem: None }, SchemaCheck { id: None, problem: Some("The file is not a schema pack: line 2: invalid string".into()) }],
        "schema_check_query": LookQuery::SchemaCheck { text: "id = \"company-lines\"".into() },
        "schema_preview": SchemaPreview { pack: "isa95".into(), tree: SchemaTree { levels: vec!["Enterprise".into(), "Site".into()], machine_types: vec!["Pump".into()] }, sample: SchemaSample { topic: "Group/Site A".into(), payload: r#"{"schemaVersion":1,"value":1482,"quality":"good"}"#.into(), lead: vec!["value".into(), "quality".into()] } },
        "setup_choices": SetupChoices { schemas: vec![SchemaChoice { site_levels: vec![SiteLevelChoice { field: "enterprise".into(), label: "Enterprise".into(), required: true }], id: "isa95".into(), title: "ISA-95".into(), line: "Plant hierarchy".into(), icon: vec!["M3 3.5h10v3H3z".into()], recommended: true, machine_types: vec!["Pump".into()], measures: [("Pump".to_owned(), vec!["speed".into(), "pressure".into(), "flow".into()])].into_iter().collect(), levels: vec!["Enterprise".into(), "Site".into()], example: "demo-company/site".into(), category: "Standards".into(), in_use: true }], adapters: vec![AdapterChoice { direction: Direction::In, id: "reader".into(), version: "1.0.0".into(), setup: serde_json::from_value(serde_json::json!({
            "id": "reader", "label": "Reader", "description": "Reads a press", "actions": [],
            "fields": [
                {"id": "host", "label": "Address", "help": "IP", "required": true, "max_bytes": 64, "kind": {"type": "text"}, "default": "127.0.0.1"},
                {"id": "url", "label": "Endpoint", "help": "", "required": false, "max_bytes": 64, "kind": {"type": "endpoint"}},
                {"id": "port", "label": "Port", "help": "", "required": true, "max_bytes": 5, "kind": {"type": "unsigned", "min": 1, "max": 65535, "unit": "port"}},
                {"id": "every", "label": "Every", "help": "", "required": false, "max_bytes": 8, "kind": {"type": "decimal", "min": 0.1, "max": 60.0, "unit": "s"}},
                {"id": "tls", "label": "TLS", "help": "", "required": false, "max_bytes": 5, "kind": {"type": "boolean"}},
                {"id": "mode", "label": "Mode", "help": "", "required": false, "max_bytes": 8, "kind": {"type": "choice", "options": [{"value": "a", "label": "A"}]}},
                {"id": "password", "label": "Password", "help": "", "required": false, "max_bytes": 64, "kind": {"type": "reference"}}
            ]
        })).unwrap(), presentation: Some(Presentation { icon: vec!["M3 3.5h10v9H3z".into()], tags: vec!["Plant".into()], group: None }) }], collector: Some("edge-1".into()), templates: vec![TemplateChoice { id: "water-wastewater".into(), label: "Water and wastewater".into(), description: "ISA-95 with the process pack".into(), card: Some(Presentation { icon: vec!["M3 3.5h10v9H3z".into()], tags: vec!["Process".into()], group: None }), schema: Some("isa95".into()), machine_kinds: vec![TemplateKind { name: "pump".into(), measures: vec!["flow".into(), "pressure".into()] }], sources: vec!["native-mqtt-in".into()], outputs: vec!["native-postgres".into()], rules: vec![StarterRule { name: "Tank high level".into(), sentence: "Flag any tank whose level is above 90 percent for 5 minutes.".into() }], stack: vec!["historian".into()], samples: vec!["Water utility/Plant North/Pump P-101/flow".into()] }] },
        "setup_edits": [
            SetupEdit::Template { id: "water-wastewater".into(), schema: Some("isa95".into()) },
            SetupEdit::Stack { starters: vec!["historian".into()] },
            SetupEdit::SiteName { name: "Cork packaging".into() },
            SetupEdit::Schema { pack: "isa95".into() },
            SetupEdit::SiteLevel { level: "enterprise".into(), value: "Example Group".into() },
            SetupEdit::SchemaUpload { text: "id = \"company-lines\"".into() },
            SetupEdit::Add { direction: Direction::In, id: "press-1".into(), adapter: "reader".into(), version: "1.0.0".into() },
            SetupEdit::Settings { id: "press-1".into(), values: BTreeMap::from([("port".to_owned(), "502".to_owned())]) },
            SetupEdit::Points { id: "press-1".into(), points: vec!["D:100".into()] },
            SetupEdit::Test { id: "press-1".into() },
            SetupEdit::Browse { id: "press-1".into() },
            SetupEdit::Remove { id: "press-1".into() },
            SetupEdit::Sign {},
            SetupEdit::ContractLine { output: "example-db".into(), field: "reading.value".into(), part: Some("value".into()) },
            SetupEdit::ContractLine { output: "example-db".into(), field: "reading.unit".into(), part: None },
            SetupEdit::ContractLines { output: "example-db".into(), lines: vec![LineChange { field: "area.name".into(), part: Some("area".into()) }, LineChange { field: "reading.unit".into(), part: None }] },
            SetupEdit::ContractProposal { output: "example-db".into() },
            SetupEdit::SourceContractLine { source: "example-plc".into(), field: "device".into(), part: Some("machine".into()) },
            SetupEdit::SourceContractLine { source: "example-plc".into(), field: "device=D7".into(), part: Some("machine=P-101".into()) },
            SetupEdit::SourceContractLines { source: "example-plc".into(), lines: vec![LineChange { field: "line".into(), part: Some("machine".into()) }, LineChange { field: "device".into(), part: None }] },
            SetupEdit::SourceContractProposal { languages: None, source: "example-plc".into(), digest: "12".repeat(32) },
            SetupEdit::ContractTable { output: "example-db".into(), table: "asset.current".into(), name: "plant_assets".into() },
        ],
        "rules": RulesView { view: digest(), items: vec![summary, RuleSummary { id: "low-level".into(), name: "Low level".into(), state: RuleState::Draft, since_ms: None, summary: "For each tank, flag when level is below 5 %".into(), cross_site: false, waiting: false, waiting_for: Vec::new() }, RuleSummary { id: "pt-205-high".into(), name: "PT-205 high".into(), state: RuleState::Waiting, since_ms: Some(1_800_000_000_000), summary: "Flag PT-205 above 6 bar".into(), cross_site: false, waiting: false, waiting_for: vec!["PT-205".into()] }] },
        "rule": rule,
        "rule_moment": RuleMomentView { readings: vec![test_reading], truncated: true },
        "rule_changes": [
            RuleChange::Pause {}, RuleChange::Resume {}, RuleChange::Send { version: 2 }, RuleChange::Discard { version: 2 }, RuleChange::Restore { version: 1 }, RuleChange::Offer { sites: vec!["Dublin bottling".into()] }, RuleChange::Tests { version: 2, tests: vec![test_case.clone()] },
        ],
        "rule_change": RuleChangeRequest { resource: RuleResource::Rule, candidate: Artifact { id: name("hot-tank"), digest: digest() }, change: RuleChange::Send { version: 2 } },
        "trend": TrendView { series: vec![TrendSeries { signal: SignalRef { source: "press-1".into(), address: "D:100".into() }, width_ms: 60_000, buckets: vec![TrendBucket(1_800_000_000_000, -1.5, 41.25, 20.5, 40.0, 6), TrendBucket(1_800_000_120_000, 2.0, 3.0, 2.5, 3.0, 2)] }] },
        "flows": FlowsView { at_ms: 1_800_000_000_000, sources: vec![SourceFlowView { source: "press-1".into(), window_readings: 600, window_s: 60, reconnects_24h: 2, gaps_24h: 1, missing_ms_24h: 4_500, connected_since_ms: Some(1_799_999_000_000), last_reading_ms: Some(1_799_999_999_000) }], outputs: vec![OutputFlowView { output: "uns".into(), records_per_second: Some(120), acknowledged: Some(4_096), sends: OutputSends { shapes: vec!["kokonoe-json".into()], targets: vec![SendTarget { label: "Topic".into(), value: "plant/cork".into() }], batch_records: Some(500) } }], not_tracked: 0 },
        "kept": [
            KeptView { records: 3, kinds: vec![KeptKind { kind: "RawPayload".into(), records: 2 }, KeptKind { kind: "DataGap".into(), records: 1 }], head: Some(KeptHead { id: 3, hash: "ab".repeat(32) }), check: ChainCheck::Holds { from: 1 } },
            KeptView { records: 3, kinds: vec![], head: None, check: ChainCheck::Broken { at: 2, reason: "previous hash mismatch".into() } },
            KeptView { records: 0, kinds: vec![], head: None, check: ChainCheck::Empty },
        ],
        "writes": WritesView { points: vec![WritablePoint { alias: "speed-sp".into(), source: "pump-1".into(), address: "pump-1/speed_sp".into(), minimum: Number(-100.0), maximum: Number(100.0), max_step: Number(10.0), ttl_ms: 30_000, business: false, unit: Some("rpm".into()), owner: Some(PointOwnership::Kyubi), deadband: Some(Number(0.5)), fence: Some(PointFence { proven: true, words: "the controller refused a deliberately stale write (6/18446744073709551615): proven".into(), by: "ann".into(), at_ms: 1_799_999_800_000 }), you_commission: true }], approvers: 1, waiting: vec![WaitingWrite { id: "w-3".into(), source: "pump-1".into(), address: "pump-1/speed_sp".into(), value: Number(-5.5), by: "consumer-a".into(), at_ms: 1_800_000_000_000, expires_ms: 1_800_000_030_000, reason: "slow down".into(), fields: vec![], signed_by: vec!["ann".into()], unit: Some("rpm".into()) }], last: vec![LastWrite { id: "w-1".into(), source: None, address: None, value: None, outcome: WriteOutcome::ManualCheck, at_ms: 1_799_999_000_000, receipt: None }, LastWrite { id: "w-2".into(), source: None, address: None, value: None, outcome: WriteOutcome::Cancelled, at_ms: 1_799_999_500_000, receipt: None }], not_kept: 0, policy: Some("5eed000000000000000000000000000000000000000000000000000000000001".into()), you_request: true, you_approve: false, approvals: Some(approvals_view()), holds: vec![HeldPoint { point: "speed-sp".into(), kyubi: Some(Number(40.0)), other: Number(55.0), unit: Some("rpm".into()), seen_at_ms: 1_799_999_900_000, source: "source log record 12".into(), held_at_ms: 1_799_999_901_000, hold: "ab".repeat(32), released_by: vec![], releases_needed: 1, you_release: true }] },
        "write_changes": [
            WriteChangeRequest { resource: WriteResource::Write, candidate: Artifact { id: name("speed-sp"), digest: digest() }, change: WriteChange::Request { point: "speed-sp".into(), value: Number(-5.5), reason: "slow down".into(), replace: false } },
            WriteChangeRequest { resource: WriteResource::Write, candidate: Artifact { id: name("w-3"), digest: digest() }, change: WriteChange::Approve { id: "w-3".into() } },
            WriteChangeRequest { resource: WriteResource::Write, candidate: Artifact { id: name("w-3"), digest: digest() }, change: WriteChange::Refuse { id: "w-3".into() } },
            WriteChangeRequest { resource: WriteResource::Write, candidate: Artifact { id: name("approvals"), digest: digest() }, change: WriteChange::RegisterKey { requests: true, approves: vec!["plant-writes".into()], recovery: Some(SecretText("K7QF-2M9X-VR4D-8HTL-PW3C".into())) } },
            WriteChangeRequest { resource: WriteResource::Write, candidate: Artifact { id: name("approvals"), digest: digest() }, change: WriteChange::SignPolicy {} },
            WriteChangeRequest { resource: WriteResource::Write, candidate: Artifact { id: name("approvals"), digest: digest() }, change: WriteChange::DiscardPolicy {} },
            WriteChangeRequest { resource: WriteResource::Write, candidate: Artifact { id: name("approvals"), digest: digest() }, change: WriteChange::ClearKill {} },
            WriteChangeRequest { resource: WriteResource::Write, candidate: Artifact { id: name("approvals"), digest: digest() }, change: WriteChange::AcknowledgeRecovery {} },
            WriteChangeRequest { resource: WriteResource::Write, candidate: Artifact { id: name("approvals"), digest: digest() }, change: WriteChange::Release { point: "speed-sp".into(), hold: "ab".repeat(32) } },
            WriteChangeRequest { resource: WriteResource::Write, candidate: Artifact { id: name("approvals"), digest: digest() }, change: WriteChange::Commission { point: "speed-sp".into() } },
        ],
        "document_upload": DocumentUpload { name: "P-101 datasheet.pdf".into(), kind: None, from: Some("machine:P-101".into()), content: "JVBERi0xLjc=".into() },
        "document_uploaded": DocumentUploaded { version: "ab".repeat(32), name: "P-101 datasheet.pdf".into(), kind: "datasheet".into(), known: false },
        "documents": DocumentsView {
            documents: vec![DocumentView {
                name: "p101-datasheet.pdf".into(),
                kind: "datasheet".into(),
                version: "ab".repeat(32),
                versions: 2,
                pages: 2,
                bytes: 2048,
                at_ms: 1_800_000_000_000,
                links: vec!["machine:P-101".into()],
                proposed: vec!["kind:datasheet".into(), "area:Pumping station".into()],
                findings: vec![DocumentFindingView { kind: "alarm".into(), subject: "P-101".into(), value: "high temperature 80 °C".into(), page: 2, place: "line 5".into(), sure: "medium".into(), how: "rules".into(), relation: None, meaning: None }],
                not_shown: 0,
                decision: Some(DocumentDecisionView { confirmed: true, by: "engineer".into(), at_ms: 1_800_000_001_000 }),
                digest: digest(),
            }],
            not_shown: 0,
            passages: vec![DocumentPassageView { name: "p101-datasheet.pdf".into(), version: "ab".repeat(32), page: 2, text: "High temperature alarm at 80 °C".into(), score: 412 }],
            refused: vec![RefusedDocument { name: "scan.pdf".into(), reason: "the PDF has no text layer (a scan); not read".into() }],
            model: "hashed-ngram".into(),
            indexed: 14,
            index_bytes: 26_880,
        },
        "document_drawing": DocumentDrawingView {
            width: 600,
            height: 200,
            node_width: 56,
            node_height: 48,
            nodes: vec![
                DrawingNodeView { item: "EQ-T100".into(), name: "Feed tank".into(), tag: Some("T-100".into()), x: 40, y: 40, kind: Some("tank".into()), symbol: None },
                DrawingNodeView { item: "EQ-P101".into(), name: "P-101".into(), tag: None, x: 240, y: 40, kind: None, symbol: None },
            ],
            ties: vec![DrawingTieView { from: "EQ-T100".into(), to: "EQ-P101".into(), link: "feeds".into(), points: vec![[96, 64], [240, 64]] }],
            left_out: 0,
        },
        "document_file": DocumentFileView {
        drawing_matches: Vec::new(),
        more_drawings: None,
            document: DocumentView {
                name: "LINE-A-program.xml".into(),
                kind: "plc".into(),
                version: "ab".repeat(32),
                versions: 3,
                pages: 0,
                bytes: 2_400_000,
                at_ms: 1_800_000_000_000,
                links: vec![],
                proposed: vec!["machine:DRV-A1".into(), "machine:FPR-A3".into()],
                findings: vec![],
                not_shown: 5_012,
                decision: None,
                digest: digest(),
            },
            reader: "plcopen-tc6".into(),
            machines: vec![
                ProgramMachineView { instance: "DRV_A1".into(), fb_type: "DriveStatusX".into(), place: "DRIVES, line 12".into(), line: 12, machine: Some(PlantNode { id: name("n1"), label: "DRV-A1".into(), level: Some("equipment".into()), class: Some("drive".into()), children: 0, measures: 3 }), tags: vec!["DRV-A1/speed".into(), "DRV-A1/current".into()], explained: 2, tags_total: 3 },
                ProgramMachineView { instance: "FPR_A3".into(), fb_type: "FilterSeqX".into(), place: "FILTER, line 3".into(), line: 3, machine: None, tags: vec![], explained: 0, tags_total: 0 },
            ],
            machines_not_shown: 0,
            findings: vec![FoldedFindingView { finding: DocumentFindingView { kind: "limit".into(), subject: "alarmFQ1".into(), value: "= 16#0".into(), page: 454, place: "ALARMS, line 454".into(), sure: "medium".into(), how: "plcopen-tc6".into(), relation: None, meaning: None }, copies: vec!["alarmFQ1Bkp".into()] }],
            total: 5_012,
            folded: 2_506,
            matching: 2_506,
            next: Some(50),
        },
    });
    let mut review_samples = serde_json::json!({
        "machine_kind_proposals": MachineKindProposalsView {
            items: vec![
                KindProposalView {
                    machine: PlantNode { id: name("n1"), label: "P-101".into(), level: Some("equipment".into()), class: Some("tank".into()), children: 0, measures: 3 },
                    now: Some("tank".into()),
                    best: Some(KindScoreView { kind: "pump".into(), percent: 92, reasons: vec!["LINE-A-program.xml types it PumpCtrl (PUMPS, line 7)".into(), "it has flow and pressure".into()] }),
                    runner_up: Some(KindScoreView { kind: "tank".into(), percent: 31, reasons: vec!["it has no level a tank must have".into()] }),
                    won_by: Some("documents".into()),
                    overruled: vec!["site rule \"P is a tank here\" (confirmed on this site)".into()],
                    would_decide: None,
                },
                KindProposalView {
                    machine: PlantNode { id: name("n7"), label: "M-8".into(), level: Some("equipment".into()), class: None, children: 0, measures: 1 },
                    now: None,
                    best: None,
                    runner_up: Some(KindScoreView { kind: "drive".into(), percent: 26, reasons: vec!["it has frequency".into()] }),
                    won_by: None,
                    overruled: vec![],
                    would_decide: Some("drive or agitator: a speed signal would decide it".into()),
                },
            ],
            total: 1,
            undecided: 1,
            rules: vec![KindRuleProposalView { contains: "TAC".into(), kind: "drive".into(), from: vec!["TAC1".into(), "TAC2".into()] }],
            view: digest(),
            digest: digest(),
        },
        "kind_rule_confirm": ContextChange { resource: ContextResource::Model, candidate: Artifact { id: name("kinds.rule.confirm.TAC"), digest: digest() }, edit: None, relationship: None, language: None, register: None },
        "kind_decline": ContextChange { resource: ContextResource::Model, candidate: Artifact { id: name("kinds.decline.n1"), digest: digest() }, edit: None, relationship: None, language: None, register: None },
        "document_change": ContextChange { resource: ContextResource::Model, candidate: Artifact { id: name(&format!("documents.confirm.{}", "ab".repeat(32))), digest: digest() }, edit: None, relationship: None, language: None, register: None },
        "learning": LearningView { view: digest(), packs: vec![
            LearningPackView { id: "drive-behaviour".into(), label: "Drive behaviour".into(), description: "Normal range per state".into(), kind: "normal-range".into(), inputs: vec!["frequency".into()], state: Some("state".into()), target: None, ranges: vec![LearnedRange { display: None, input: "frequency".into(), state: 1, count: 1_200, mean: 49.9, spread: 0.2, low: 49.1, high: 50.6 }], outside: 3, curve: None, samples: 2_400, versions: vec![], last_run: None },
            LearningPackView { id: "pump-curve".into(), label: "Pump curve".into(), description: "Flow against speed".into(), kind: "relation-curve".into(), inputs: vec!["speed".into()], state: None, target: Some("flow".into()), ranges: vec![], outside: 0, curve: Some(LearnedCurve { units: None, a: 1.0, b: 2.0, c: 0.02, r2: 0.98, samples: 800, bins: vec![(10.0, 22.0, 40)] }), samples: 800, versions: vec![], last_run: None },
            LearningPackView { id: "energy-per-machine".into(), label: "Energy per machine".into(), description: "Power from speed and load".into(), kind: "linear".into(), inputs: vec!["speed".into(), "load".into()], state: None, target: Some("power".into()), ranges: vec![], outside: 0, curve: None, samples: 5_000,
                versions: vec![
                    ModelVersionView { id: "energy-per-machine-v2-0011aabb".into(), version: 2, parameters: 3, held_out_fit: 0.97, held_out_loss: 0.03, held_out: 1_000, from_ms: 1_799_000_000_000, to_ms: 1_800_000_000_000, decision: None },
                    ModelVersionView { id: "energy-per-machine-v1-2233ccdd".into(), version: 1, parameters: 3, held_out_fit: 0.95, held_out_loss: 0.05, held_out: 1_000, from_ms: 1_798_000_000_000, to_ms: 1_799_000_000_000, decision: Some(ModelDecisionView { approved: true, by: "engineer".into(), at_ms: 1_799_500_000_000 }) },
                ],
                last_run: Some(TrainingRunView { started_ms: 1_800_000_000_000, finished_ms: 1_800_000_000_400, samples: 5_000, epochs: 200, first_loss: 1.0, last_loss: 0.03 }) },
        ] },
        "learning_query": LookQuery::Learning {},
        "output_contracts_query": LookQuery::OutputContracts {},
        "output_contracts": OutputContractsView { outputs: vec![OutputContractView {
            output: "example-db".into(),
            contract: Some(ContractView { languages: vec![], language: None, cite: "example-db@2".into(), base: "sql-context@2".into(), digest: "ab".repeat(32), losses: vec!["relationship".into()], lines: vec![ContractLine { part: "value".into(), field: "reading.value".into(), by: "proposed".into() }, ContractLine { part: "unit".into(), field: "reading.unit".into(), by: "alice".into() }], tables: vec![ContractTable { role: "asset.current".into(), name: "assets_current".into(), by: "proposed".into(), why: None }, ContractTable { role: "part.current".into(), name: "parts_current_1a2b3c4d".into(), by: "proposed".into(), why: Some("parts_current is already used by archive-db in the same database".into()) }] }),
            fit: FitView::Loses { parts: vec!["relationship".into()] },
            proposal: Some(ContractView { languages: vec![], language: None, cite: "example-db@3".into(), base: "sql-context@2".into(), digest: "cd".repeat(32), losses: vec![], lines: vec![], tables: vec![] }),
            paused: Some("contract broken: `reading.value` is gone".into()),
            paused_since_ms: Some(1_800_000_000_000),
            unchecked: vec![UncheckedFieldView { field: "reading.unit".into(), why: UncheckedWhy::Created }],
            parts: vec![MapPart { name: "value".into(), group: "reading".into(), kind: "number".into() }],
            fields: vec![MapField { name: "reading.value".into(), kind: "number".into(), required: true, object: Some("reading".into()), guess: None }, MapField { name: "area.name".into(), kind: "text".into(), required: false, object: Some("area".into()), guess: Some("no table is called area; matched by meaning".into()) }],
            objects: vec![MapObject { name: "reading".into(), title: "Readings".into(), each: Some("reading".into()), note: None }, MapObject { name: "area".into(), title: "Areas".into(), each: Some("area".into()), note: None }, MapObject { name: "work".into(), title: "Work orders".into(), each: None, note: Some("Filled by the write policy.".into()) }],
            schema: Some("PostgreSQL context tables".into()),
            template: None,
        }, OutputContractView {
            output: "example-uns".into(), contract: None, fit: FitView::Unknown {}, proposal: None, paused: None, paused_since_ms: None, unchecked: vec![], parts: vec![], fields: vec![], objects: vec![], schema: None, template: Some("{site}/{area}/{machine}/{signal}".into()),
        }, OutputContractView {
            output: "example-cmms".into(), contract: None, fit: FitView::CantTake { why: "needs Equipment.Code; none mapped".into() }, proposal: None, paused: None, paused_since_ms: None, unchecked: vec![], parts: vec![], fields: vec![], objects: vec![], schema: None, template: None,
        }, OutputContractView {
            output: "example-kafka".into(), contract: None, fit: FitView::TakesEverything {}, proposal: None, paused: None, paused_since_ms: None, unchecked: vec![], parts: vec![], fields: vec![], objects: vec![], schema: None, template: None,
        }] },
        "source_contracts_query": LookQuery::SourceContracts {},
        "source_contracts": SourceContractsView { sources: vec![SourceContractView {
            language_sample: Some(SourceLanguageSample { parts: 5, languages: vec![SourceLanguageHits { language: "de".into(), matched: 3 }, SourceLanguageHits { language: "en".into(), matched: 1 }] }),
            source: "example-plc".into(),
            verdict: SourceVerdict::SomeWait { waiting: 1 },
            rows: vec![
                SourceMapRow { group: "tree".into(), part: "machine".into(), field: Some("device".into()), example: Some("P-101".into()), names: 1, decided: true },
                SourceMapRow { group: "reading".into(), part: "unit".into(), field: None, example: None, names: 0, decided: false },
            ],
            contract: Some(ContractView { languages: vec![], language: None, cite: "example-plc@1".into(), base: "source-example-plc@1".into(), digest: "ef".repeat(32), losses: vec![], lines: vec![ContractLine { part: "machine".into(), field: "device".into(), by: "proposed".into() }, ContractLine { part: "machine=P-101".into(), field: "device=D7".into(), by: "alice".into() }], tables: vec![] }),
            proposal: None,
            fields: vec![MapField { name: "device".into(), kind: "text".into(), required: false, object: None, guess: None }],
            parts: vec![MapPart { name: "machine".into(), group: "tree".into(), kind: "text".into() }],
            placed: 41, kept: 1,
            broken: vec![BrokenTag { name: "G/N/D8/speed".into(), why: "contract broken: `G/N/D8/speed`: device `D8` is not in the contract".into() }],
            broken_total: 1,
        }, SourceContractView {
            language_sample: None,
            source: "example-mqtt".into(), verdict: SourceVerdict::NotSigned {}, rows: vec![], contract: None,
            proposal: Some(ContractView { languages: vec![], language: None, cite: "example-mqtt@1".into(), base: "source-example-mqtt@1".into(), digest: "12".repeat(32), losses: vec![], lines: vec![], tables: vec![] }),
            fields: vec![], parts: vec![], placed: 0, kept: 0, broken: vec![], broken_total: 0,
        }] },
        "output_preview_query": LookQuery::OutputPreview { output: "example-db".into(), lines: vec![PreviewLine { part: "value".into(), field: "reading.value".into() }] },
        "output_preview": OutputPreviewView { output: "example-db".into(), fit: FitView::Loses { parts: vec!["relationship".into()] }, items: vec![PreviewItemView { place: "INSERT INTO example_readings".into(), pieces: vec![PreviewPieceView { text: "position = 120\n".into(), field: None, value: None }, PreviewPieceView { text: "value = 1482\n".into(), field: Some("reading.value".into()), value: Some("1482".into()) }] }], more: 2, at_ms: Some(1_800_000_000_000), unavailable: None },
        "output_preview_unavailable": OutputPreviewView { output: "example-uns".into(), fit: FitView::TakesEverything {}, items: vec![], more: 0, at_ms: None, unavailable: Some("this output cannot show what it will send without sending it".into()) },
        "source_came_in_query": LookQuery::SourceCameIn { source: "example-plc".into() },
        "source_came_in": SourceCameInView { source: "example-plc".into(), items: vec![CameInRow {
            name: vec![CameInPiece { text: "G".into(), field: Some("group".into()) }, CameInPiece { text: "/".into(), field: None }, CameInPiece { text: "D7".into(), field: Some("device".into()) }],
            value: Some("1482".into()), unit: Some("rpm".into()), quality: Some("good".into()), at_ms: Some(1_800_000_000_000),
        }], total: 41, unavailable: None },
        "output_arrived_query": LookQuery::OutputArrived { output: "example-db".into(), after: Some("50".into()) },
        "output_arrived": OutputArrivedView { output: "example-db".into(), items: vec![ArrivedRow { place: "example_readings".into(), text: "{\"position\":120,\"value_f64\":1482}".into() }], next: Some("100".into()), unavailable: None },
        "output_arrived_unavailable": OutputArrivedView { output: "example-uns".into(), items: vec![], next: None, unavailable: Some("an MQTT broker keeps no history to read back".into()) },
        "learning_changes": [
            LearningChangeRequest { resource: LearningResource::Pack, candidate: Artifact { id: name("energy-per-machine"), digest: digest() }, change: LearningChange::Train {} },
            LearningChangeRequest { resource: LearningResource::Model, candidate: Artifact { id: name("energy-per-machine-v2-0011aabb"), digest: digest() }, change: LearningChange::Approve {} },
            LearningChangeRequest { resource: LearningResource::Model, candidate: Artifact { id: name("energy-per-machine-v2-0011aabb"), digest: digest() }, change: LearningChange::Refuse {} },
            LearningChangeRequest { resource: LearningResource::Pack, candidate: Artifact { id: name("drive-behaviour"), digest: digest() }, change: LearningChange::Answer { seq: 1, fault: false } },
        ],
        "trend_query": LookQuery::Trend { signals: vec![SignalRef { source: "press-1".into(), address: "D:100".into() }], from_ms: 1_800_000_000_000, to_ms: 1_800_003_600_000, points: std::num::NonZeroUsize::new(60).unwrap() },
        "schemas": SchemasView { view: digest(), items: vec![
            SchemaSummary { id: "data-lake".into(), title: "Data lake".into(), template: "plants.{site}.{equipment}.{signal}".into(), signals: Some(41), outputs: vec!["uns".into()], problem: None },
            SchemaSummary { id: "oee".into(), title: "OEE".into(), template: "{equipment}/{measure}".into(), signals: None, outputs: vec![], problem: Some("plc-1/D:7 cannot be named: the model has no measure for it".into()) },
        ] },
        "schema": SchemaNamesView {
            schema: SchemaSummary { id: "data-lake".into(), title: "Data lake".into(), template: "plants.{site}.{equipment}.{signal}".into(), signals: Some(41), outputs: vec!["uns".into()], problem: None },
            text: "id = \"data-lake\"\n".into(),
            page: Page { items: vec![SchemaName { name: "plants.site_a.vsd_1.output_frequency".into(), signal: SignalRef { source: "plc-1".into(), address: "D:100".into() } }], next: Some(name("plants.site_a.vsd_1.output_frequency")) },
        },
        "signal_names": SignalNamesView { signal: SignalRef { source: "plc-1".into(), address: "D:100".into() }, names: vec![SignalName { schema: "data-lake".into(), name: Some("plants.site_a.vsd_1.output_frequency".into()) }, SignalName { schema: "oee".into(), name: None }] },
        "schema_drafts": [
            SchemaDraftView { sentence: "Name signals for the data lake, dots, snake case".into(), state: AskState::Drafting, text: None, provider: None, elapsed_ms: 400, problem: None },
            SchemaDraftView { sentence: "Name signals for the data lake, dots, snake case".into(), state: AskState::Ready, text: Some("id = \"data-lake\"\n".into()), provider: Some("claude-sonnet".into()), elapsed_ms: 3100, problem: None },
            SchemaDraftView { sentence: "Open valve V-9".into(), state: AskState::Failed, text: None, provider: None, elapsed_ms: 10, problem: Some("Not drafted".into()) },
        ],
        "schema_queries": [
            LookQuery::Schemas {},
            LookQuery::Schema { id: name("data-lake"), after: None, limit: NonZeroUsize::MIN },
            LookQuery::SignalNames { signal: SignalRef { source: "plc-1".into(), address: "D:100".into() } },
        ],
        "schema_changes": [
            SchemaChangeRequest { candidate: Artifact { id: name("data-lake"), digest: digest() }, change: SchemaChange::Put { text: "id = \"data-lake\"\n".into() } },
            SchemaChangeRequest { candidate: Artifact { id: name("oee"), digest: digest() }, change: SchemaChange::Remove {} },
        ],
        "viewer": ViewerView { person: Some("engineer".into()), role: Some("operator".into()), roles: vec!["operator".into(), "viewer".into()] },
        "setup_change": SetupChange { ask: None, resource: SetupResource::Draft, candidate: Artifact { id: name("setup-draft"), digest: digest() }, edit: Some(SetupEdit::SiteName { name: "Cork packaging".into() }) },
        "review": ReviewResult::Ready(Review { digest: digest(), expires_at_ms: 5, approval_required: false, command_id: None, signing: None }),
        "signing_reviews": signing_reviews(),
        "apply": Apply { digest: digest(), approvals: vec![], signature: None },
        "signed_applies": [
            Apply { digest: digest(), approvals: vec![], signature: Some(KeyAnswer::Signed { credential: "Y3JlZA".into(), authenticator_data: "YQ".into(), client_data: "Yw".into(), signature: "cw".into() }) },
            Apply { digest: digest(), approvals: vec![], signature: Some(KeyAnswer::Registered { credential: "Y3JlZA".into(), attestation: "YQ".into(), client_data: "Yw".into() }) },
        ],
        "job": JobHandle { id: name("change-1") },
        "progress": [Progress::Queued, Progress::Running { completed: 1, total: None }, Progress::Complete { result: None }, Progress::Failed { error: Error::Conflict }],
        "ask_sentence": AskSentence { sentence: "For each pump, flag seal temperature above 80 degrees Celsius".into(), attachments: vec![] },
        "ask_drafts": [
            AskDraftView { sentence: "For each pump, flag seal temperature above 80 degrees Celsius".into(), state: AskState::Drafting, for_each: Some("every pump".into()), when: None, only_if: None, then: None, assumptions: vec![], id: None, provider: None, elapsed_ms: 1200, problem: None },
            AskDraftView { sentence: "For each pump, flag seal temperature above 80 degrees Celsius".into(), state: AskState::Ready, for_each: Some("every pump".into()), when: Some("temperature is above 80".into()), only_if: None, then: Some("Raise the flag \"high seal temperature\"".into()), assumptions: vec!["Owner: operator".into()], id: Some("hot-seal".into()), provider: Some("claude-sonnet".into()), elapsed_ms: 4300, problem: None },
            AskDraftView { sentence: "Flag the conveyor".into(), state: AskState::Failed, for_each: None, when: None, only_if: None, then: None, assumptions: vec![], id: None, provider: None, elapsed_ms: 9000, problem: Some("Could not draft a checked answer. Use a kind from the site context.".into()) },
        ],
    });
    // Ask's setup and uploads, beside the rest (one json! call has a recursion limit).
    let terms_query = LanguageTermsQuery {
        language: "de".into(),
        state: LanguageReviewFilter::ToReview,
        group: Some(LanguageTermGroup::EquipmentClass),
        search: Some("zentrifugalpumpe".into()),
        after: None,
        limit: NonZeroUsize::MIN,
    };
    let languages = serde_json::json!({
        "words_query": LookQuery::Words {
            after: std::num::NonZeroU32::new(19),
            limit: NonZeroUsize::new(50).unwrap(),
            known: Some("5f2a".into()),
        },
        "words": WordsView::whole(Some("de".into()), vec![WordView {
            id: std::num::NonZeroU32::new(20).unwrap(),
            group: LanguageTermGroup::EquipmentClass,
            key: "centrifugal-pump".into(),
            label: "Kreiselpumpe".into(),
        }]),
        "language_packs_query": LookQuery::LanguagePacks {},
        "language_packs": LanguagePacksView { packs: vec![LanguagePackSummary {
            language: "de".into(), outputs: vec![], coverage: vec![LanguageGroupCoverage {
                group: LanguageTermGroup::EquipmentClass, total: 3, accepted: 0, proposed: 2
            }]
        }] },
        "language_terms_query": LookQuery::LanguageTerms(terms_query.clone()),
        "language_terms": LanguageTermsPage::filtered(&terms_query, LanguageTermView::revision(&serde_json::from_str::<Vec<LanguageTermView>>(include_str!("../../../testdata/language-table.json")).unwrap()).unwrap(), std::iter::once(LanguageReviewRow::from_pack(20u32.try_into().unwrap(), LanguageTermGroup::EquipmentClass,
                "Centrifugal pump".into(), serde_json::from_str::<LanguageTermView>(include_str!("../../../testdata/language-term.json")).unwrap().wording))).unwrap(),
        "language_term_query": LookQuery::LanguageTerm { language: "de".into(), id: 20u32.try_into().unwrap() },
        "language_term": serde_json::from_str::<LanguageTermView>(include_str!("../../../testdata/language-term.json")).unwrap(),
    });
    samples
        .as_object_mut()
        .unwrap()
        .extend(languages.as_object().unwrap().clone());
    samples
        .as_object_mut()
        .unwrap()
        .append(review_samples.as_object_mut().unwrap());

    samples["ask_setup"] = serde_json::json!(AskSetupView {
        view: digest(),
        provider: AskProvider::Off,
        ready: false,
        reason: Some("No Ask provider is set up".into()),
        key_stored: false,
        owner_steps: vec![],
        upload_bytes: 32_768,
        upload_types: vec!["text/plain".into(), "text/csv".into()],
        upload_per_question: 4
    });
    samples["ask_setup_change"] = serde_json::json!(AskSetupChange {
        view: digest(),
        provider: AskProvider::Claude,
        key: None
    });
    // The packages that came with the program, and installing some of them.
    samples["packages"] = serde_json::json!(PackagesView {
        view: digest(),
        bundled: vec![BundledPackageView {
            id: "native-mqtt-in".into(),
            title: "MQTT in".into(),
            version: "1.0.0".into(),
            group: "plant".into(),
            description: "Reads JSON readings from an MQTT broker.".into(),
            icon: vec!["M2 2h4".into()],
            tags: vec!["Poll".into(), "MQTT".into()],
            section: "Plant systems".into(),
            suggested: true,
            installed: false
        }],
        installing: false,
        last: vec![InstallResultView {
            id: "native-opcua-in".into(),
            result: InstallOutcome::Failed,
            reason: Some("does not match its pin".into())
        }]
    });
    samples["upload"] = serde_json::json!(UploadView {
        digest: digest(),
        name: "pumps.txt".into(),
        media_type: "text/plain".into(),
        bytes: 25,
        by: "anna".into(),
        at_ms: 1_800_000_000_000
    });
    samples["register_map"] = serde_json::json!(RegisterMapView {
        proposals: vec![RegisterProposalView {
            id: format!("{}.3", "ab".repeat(32)),
            name: "Voltage L1-N".into(),
            point: "input/0/float32/CDAB unit V".into(),
            document: "EXAMPLE-EM3 registers.xlsx".into(),
            place: "sheet EXAMPLE, row 3".into(),
            state: "proposed".into(),
            reading: Some(RegisterReading {
                source: "EXAMPLE-meter".into(),
                address: "1/input/0/float32/CDAB".into(),
                value: Some("230.1".into()),
                unit: Some("V".into()),
                quality: Some("good".into()),
                at_ms: Some(1_800_000_000_000),
            }),
        }],
        more: 0,
        packs: vec!["EXAMPLE-EM3".into()],
    });
    samples["register_change"] = serde_json::json!(ContextChange {
        resource: ContextResource::Model,
        candidate: Artifact {
            id: name(&format!("registers.change.{}.3", "ab".repeat(32))),
            digest: digest()
        },
        edit: None,
        relationship: None,
        language: None,
        register: Some(RegisterEdit {
            name: "Voltage L1-N".into(),
            point: "input/0/float32/ABCD unit V".into()
        }),
    });
    samples["upload_request"] = serde_json::json!(Upload {
        name: "pumps.txt".into(),
        media_type: "text/plain".into(),
        text: "Pump 1 trips above 80 C.\n".into()
    });
    samples
}

/// Keys in name order, whatever map order serde_json was built with in this workspace.
fn sorted(value: serde_json::Value) -> serde_json::Value {
    match value {
        serde_json::Value::Object(map) => {
            let ordered: std::collections::BTreeMap<String, serde_json::Value> =
                map.into_iter().map(|(k, v)| (k, sorted(v))).collect();
            serde_json::to_value(ordered).unwrap()
        }
        serde_json::Value::Array(items) => {
            serde_json::Value::Array(items.into_iter().map(sorted).collect())
        }
        other => other,
    }
}

#[test]
fn web_contract_samples_match() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/src/api/contract.json");
    let text = format!(
        "{}\n",
        serde_json::to_string_pretty(&sorted(samples())).unwrap()
    );
    if std::env::var_os("KYUBI_WRITE_CONTRACT").is_some() {
        std::fs::write(&path, &text).unwrap();
    }
    let committed = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        committed, text,
        "the web contract changed; review web/src/api and rewrite with KYUBI_WRITE_CONTRACT=1"
    );
}
