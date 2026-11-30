//! Deterministic evaluator regression scenarios.
#![expect(clippy::expect_used, reason = "fixtures name their failures")]
mod support;
use kyubi_core::{Chain, LogKind, Record};
use kyubi_rules_contract::rules::{Position, RulesRecord, Tick};
use std::collections::BTreeMap;
#[test]
fn sealed_inputs_live_replay_and_checkpoint_have_identical_bytes() {
    let mut raw = Chain::new(support::log(LogKind::Raw));
    let rows = vec![
        raw.append(support::snapshot()).expect("snapshot"),
        raw.append(support::reading(1000, 20)).expect("reading"),
    ];
    let mut live = support::engine();
    let mut replay = support::engine();
    let model = support::layout();
    let mut all = Vec::new();
    for now in (1000..=20000).step_by(1000) {
        let tick = Tick {
            event_time: now,
            positions: vec![Position {
                log: raw.log().clone(),
                seq: 2,
            }],
        };
        let input = if now == 1000 {
            rows.clone()
        } else {
            Vec::new()
        };
        let a = live
            .tick(
                tick.clone(),
                BTreeMap::from([(raw.log().clone(), input.clone())]),
                &model,
            )
            .expect("live tick");
        let b = replay
            .tick(tick, BTreeMap::from([(raw.log().clone(), input)]), &model)
            .expect("replay tick");
        assert_eq!(a, b);
        if let Some(checkpoint) = a.iter().rev().find(|e| {
            matches!(
                e.record().open::<RulesRecord>().map(Result::unwrap),
                Some(RulesRecord::RuleCheckpoint(_))
            )
        }) {
            let mut restored = support::engine();
            restored
                .restore(
                    std::slice::from_ref(checkpoint),
                    &rows
                        .iter()
                        .map(|e| ((raw.log().clone(), e.id()), e.clone()))
                        .collect(),
                )
                .expect("restore");
            replay = restored;
        }
        all.extend(a);
    }
    let entered=all.iter().filter(|e|matches!(e.record().open::<RulesRecord>().map(Result::unwrap), Some(RulesRecord::IncidentEvent(v))if v.event==kyubi_rules_contract::rules::IncidentKind::Enter)).count();
    assert_eq!(entered, 1);
    assert_eq!(
        all.iter()
            .filter(|e| matches!(
                e.record().open::<RulesRecord>().map(Result::unwrap),
                Some(RulesRecord::ActionRequest(_))
            ))
            .count(),
        1
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn one_hundred_partial_seals_recover_every_record_once() {
    use kyubi_core::{Limit, LogStore, RowReader, testing::InMemoryLogStore};
    use kyubi_rules_engine::host;
    use std::sync::Arc;
    let raw_log = support::log(LogKind::Raw);
    let mut raw = InMemoryLogStore::new(raw_log.clone());
    raw.append(vec![support::snapshot(), support::reading(1000, 20)])
        .await
        .expect("raw seal");
    let readers = host::Readers::from([(raw_log.clone(), Arc::new(raw) as Arc<dyn RowReader>)]);
    let ticks = (1000..=20000)
        .step_by(1000)
        .map(|time| Tick {
            event_time: time,
            positions: vec![Position {
                log: raw_log.clone(),
                seq: 2,
            }],
        })
        .collect::<Vec<_>>();
    let model = Arc::new(support::layout());
    let page = Limit::new(10000).expect("page");
    let report = host::replay(support::engine(), &ticks, &readers, model.clone(), page)
        .await
        .expect("replay report");
    let mut seed = 31u64;
    for attempt in 0..100 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let cut = 1 + (seed as usize % (report.records.len() - 1));
        let mut writer = InMemoryLogStore::new(support::log(LogKind::Rules));
        let prefix = writer
            .append(
                report.records[..cut]
                    .iter()
                    .map(|e| e.record().clone())
                    .collect(),
            )
            .await
            .expect("partial durable prefix");
        let mut engine = support::engine();
        host::recover(&mut engine, &readers, &mut writer, model.clone(), page)
            .await
            .expect("recover tail");
        let last_tick = prefix
            .iter()
            .filter_map(|e| {
                if let Some(RulesRecord::Tick(t)) =
                    e.record().open::<RulesRecord>().map(Result::unwrap)
                {
                    Some(t.event_time)
                } else {
                    None
                }
            })
            .max()
            .expect("tick in prefix");
        for tick in ticks.iter().filter(|t| t.event_time > last_tick) {
            host::advance(
                &mut engine,
                tick.clone(),
                &readers,
                &mut writer,
                model.clone(),
                page,
            )
            .await
            .expect("continue");
        }
        assert_eq!(
            writer.rows_since(None, page).await.expect("read"),
            report.records,
            "crash {attempt}, cut {cut}"
        );
    }
}

#[test]
fn edit_keeps_open_incident_and_refuses_action_rename() {
    use kyubi_rules_contract::rules::{Bytes, RuleDefinition, definition_hash, tests_digest};
    for carry in [false, true] {
        let policy = support::policy();
        let pack = support::pack();
        let plans = ["test-rule", "other-rule"]
            .into_iter()
            .map(|id| {
                kyubi_rules_engine::plan::Plan::check(
                    &support::rule().replace("test-rule", id),
                    &support::binding().replace("test-rule", id),
                    &pack,
                    &policy,
                    BTreeMap::new(),
                )
                .expect("plan")
            })
            .collect();
        let mut engine = kyubi_rules_engine::runtime::Engine::new(
            kyubi_rules_contract::rules::SiteId::new("site-a").expect("site"),
            support::log(LogKind::Rules),
            plans,
            pack,
            policy,
            kyubi_core::Hash32::from_bytes([0; 32]),
        )
        .expect("engine");
        let model = support::layout();
        let raw_log = support::log(LogKind::Raw);
        let def_log = support::log(LogKind::Definitions);
        let mut raw = Chain::new(raw_log.clone());
        let mut defs = Chain::new(def_log.clone());
        let rows = vec![
            raw.append(support::snapshot()).expect("context"),
            raw.append(support::reading(1000, 20)).expect("value"),
        ];
        for now in (1000..=5000).step_by(1000) {
            engine
                .tick(
                    Tick {
                        event_time: now,
                        positions: vec![Position {
                            log: raw_log.clone(),
                            seq: 2,
                        }],
                    },
                    BTreeMap::from([(
                        raw_log.clone(),
                        if now == 1000 {
                            rows.clone()
                        } else {
                            Vec::new()
                        },
                    )]),
                    &model,
                )
                .expect("tick");
        }
        let text = support::rule()
            .replace("version: 1", "version: 2")
            .replace("x > 10", "x > 12")
            + &format!("\ncarry_over: {carry}\n");
        let document = kyubi_rules_lang::document::Document::parse(
            kyubi_rules_lang::document::Kind::Rule,
            &text,
            kyubi_rules_lang::document::Limits {
                bytes: 65536,
                depth: 64,
            },
            &support::pack(),
        )
        .expect("edit");
        let canonical = document.canonical_yaml().expect("canonical");
        let record = RuleDefinition {
            rule_id: kyubi_rules_contract::rules::RuleId::new("test-rule").expect("id"),
            version: 2,
            previous: None,
            def_hash: definition_hash(&canonical),
            canonical: Bytes(canonical),
            tests_digest: tests_digest(b"fixture"),
            author: "test".into(),
            reason: "changed floor".into(),
        };
        let edit = defs
            .append(
                RulesRecord::RuleDefinition(record)
                    .into_record()
                    .expect("definition"),
            )
            .expect("seal");
        let tick = Tick {
            event_time: 6000,
            positions: vec![
                Position {
                    log: raw_log.clone(),
                    seq: 2,
                },
                Position {
                    log: def_log.clone(),
                    seq: 1,
                },
            ],
        };
        let output = engine
            .tick(
                tick,
                BTreeMap::from([(raw_log.clone(), Vec::new()), (def_log.clone(), vec![edit])]),
                &model,
            )
            .expect("apply edit");
        assert!(output.iter().all(|e|!matches!(e.record().open::<RulesRecord>().map(Result::unwrap), Some(RulesRecord::IncidentEvent(v))if v.event==kyubi_rules_contract::rules::IncidentKind::Enter)));
        assert!(output.iter().any(|e|matches!(e.record().open::<RulesRecord>().map(Result::unwrap), Some(RulesRecord::RuleHealth(v))if v.detail.contains("closed by edit"))));
        let renamed = text
            .replace("version: 2", "version: 3")
            .replace("name: note", "name: renamed");
        let document = kyubi_rules_lang::document::Document::parse(
            kyubi_rules_lang::document::Kind::Rule,
            &renamed,
            kyubi_rules_lang::document::Limits {
                bytes: 65536,
                depth: 64,
            },
            &support::pack(),
        )
        .expect("renamed proposal");
        let canonical = document.canonical_yaml().expect("canonical");
        let record = RuleDefinition {
            rule_id: kyubi_rules_contract::rules::RuleId::new("test-rule").expect("id"),
            version: 3,
            previous: None,
            def_hash: definition_hash(&canonical),
            canonical: Bytes(canonical),
            tests_digest: tests_digest(b"fixture"),
            author: "test".into(),
            reason: "rename".into(),
        };
        let renamed = defs
            .append(
                RulesRecord::RuleDefinition(record)
                    .into_record()
                    .expect("record"),
            )
            .expect("seal");

        let refusal = engine
            .tick(
                Tick {
                    event_time: 7000,
                    positions: vec![
                        Position {
                            log: raw_log.clone(),
                            seq: 2,
                        },
                        Position {
                            log: def_log.clone(),
                            seq: 2,
                        },
                    ],
                },
                BTreeMap::from([
                    (raw_log.clone(), Vec::new()),
                    (def_log.clone(), vec![renamed]),
                ]),
                &model,
            )
            .expect("refusal must not halt the site");
        assert!(refusal.iter().any(|e| matches!(e.record().open::<RulesRecord>().map(Result::unwrap), Some(RulesRecord::RuleHealth(h))
            if h.state == kyubi_rules_contract::rules::HealthState::Refused && h.detail.contains("action renames"))));
        let continued = engine
            .tick(
                Tick {
                    event_time: 8000,
                    positions: vec![
                        Position {
                            log: raw_log,
                            seq: 2,
                        },
                        Position {
                            log: def_log,
                            seq: 2,
                        },
                    ],
                },
                BTreeMap::new(),
                &model,
            )
            .expect("next tick passes rejected definition");
        assert!(continued.iter().any(
            |e| matches!(e.record().open::<RulesRecord>().map(Result::unwrap), Some(RulesRecord::RuleResult(r))
            if r.rule_id.as_str() == "other-rule")
        ));
    }
}

#[test]
fn sealed_window_scenario_matches_expected_file() {
    use kyubi_rules_contract::rules::{IncidentKind, ResultTruth, Value};
    let mut chain = Chain::new(support::log(LogKind::Raw));
    let mut engine = support::engine();
    let model = support::layout();
    let source = vec![
        chain.append(support::snapshot()).expect("snapshot"),
        chain.append(support::reading(1000, 20)).expect("reading"),
    ];
    let mut finals = Vec::new();
    let mut incidents = Vec::new();
    let mut actions = Vec::new();
    for now in (1000..=6000).step_by(1000) {
        let out = engine
            .tick(
                Tick {
                    event_time: now,
                    positions: vec![Position {
                        log: chain.log().clone(),
                        seq: 2,
                    }],
                },
                BTreeMap::from([(
                    chain.log().clone(),
                    if now == 1000 {
                        source.clone()
                    } else {
                        Vec::new()
                    },
                )]),
                &model,
            )
            .expect("tick");
        for e in out {
            match e.record().open::<RulesRecord>().map(Result::unwrap) {
            Some(RulesRecord::RuleResult(r)) if r.final_result=>finals.push(serde_json::json!({"end":r.event_time,"truth":match r.truth{ResultTruth::True=>"true",ResultTruth::False=>"false",ResultTruth::Unknown=>"unknown",ResultTruth::NotFlag=>"value"},"value":match r.value{Value::Integer(n,_)=>Some(n),_=>None},"complete":r.complete})),
            Some(RulesRecord::IncidentEvent(e))=>incidents.push(match e.event{IncidentKind::Enter=>"enter",IncidentKind::Exit=>"exit",IncidentKind::Confirmed=>"confirmed",IncidentKind::Retracted=>"retracted"}),
            Some(RulesRecord::ActionRequest(a))=>actions.push(a.action.clone()),_=>{}
        }
        }
    }
    assert_eq!(
        serde_json::json!({"finals":finals,"incidents":incidents,"actions":actions}),
        serde_json::from_str::<serde_json::Value>(include_str!("fixtures/flag-window.json"))
            .expect("independent expected scenario")
    );
}

#[test]
fn checkpoint_group_is_partitioned_and_requires_every_rule() {
    use kyubi_core::Hash32;
    use kyubi_rules_contract::rules::SiteId;
    use kyubi_rules_engine::{plan::Plan, runtime::Engine};
    let policy = support::policy();
    let pack = support::pack();
    let plans = ["test-rule", "second-rule"]
        .into_iter()
        .map(|name| {
            Plan::check(
                &support::rule().replace("test-rule", name),
                &support::binding().replace("test-rule", name),
                &pack,
                &policy,
                BTreeMap::new(),
            )
            .expect("plan")
        })
        .collect();
    let mut engine = Engine::new(
        SiteId::new("site-a").expect("site"),
        support::log(LogKind::Rules),
        plans,
        pack,
        policy,
        Hash32::from_bytes([0; 32]),
    )
    .expect("engine");
    let initial = engine.clone();
    let mut raw = Chain::new(support::log(LogKind::Raw));
    let rows = vec![
        raw.append(support::snapshot()).expect("snapshot"),
        raw.append(support::reading(1000, 20)).expect("reading"),
    ];
    let evidence = rows
        .iter()
        .map(|e| ((raw.log().clone(), e.id()), e.clone()))
        .collect();
    let model = support::layout();
    let mut group = Vec::new();
    for now in (1000..=10000).step_by(1000) {
        let out = engine
            .tick(
                Tick {
                    event_time: now,
                    positions: vec![Position {
                        log: raw.log().clone(),
                        seq: 2,
                    }],
                },
                BTreeMap::from([(
                    raw.log().clone(),
                    if now == 1000 {
                        rows.clone()
                    } else {
                        Vec::new()
                    },
                )]),
                &model,
            )
            .expect("tick");
        group.extend(out.into_iter().filter(|e| {
            matches!(
                e.record().open::<RulesRecord>().map(Result::unwrap),
                Some(RulesRecord::RuleCheckpoint(_))
            )
        }));
    }
    assert_eq!(group.len(), 2);
    let mut restored = initial;
    assert!(restored.restore(&group[..1], &evidence).is_err());
    restored.restore(&group, &evidence).expect("complete group");
    for envelope in &group {
        let Some(RulesRecord::RuleCheckpoint(c)) =
            envelope.record().open::<RulesRecord>().map(Result::unwrap)
        else {
            panic!("checkpoint")
        };
        let state: serde_json::Value = serde_json::from_slice(&c.state.0).expect("state");
        assert!(
            state["slots"]
                .as_array()
                .expect("slots")
                .iter()
                .all(|s| s["rule"] == c.rule_id.as_str())
        );
        assert_eq!(
            state["definitions"].as_array().expect("definition").len(),
            1
        );
    }
    let tick = Tick {
        event_time: 11000,
        positions: vec![Position {
            log: raw.log().clone(),
            seq: 2,
        }],
    };
    assert_eq!(
        engine
            .tick(tick.clone(), BTreeMap::new(), &model)
            .expect("live"),
        restored
            .tick(tick, BTreeMap::new(), &model)
            .expect("restored")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn draft_keys_are_scoped_and_unticked_time_triggers_are_refused() {
    use kyubi_core::{Hash32, Limit, LogStore, RowReader, testing::InMemoryLogStore};
    use kyubi_rules_engine::{host, plan::Plan, runtime::Engine};
    use std::sync::Arc;
    let log = support::log(LogKind::Raw);
    let mut raw = InMemoryLogStore::new(log.clone());
    let records = raw
        .append(vec![support::snapshot(), support::reading(1000, 20)])
        .await
        .expect("raw");
    let readers = host::Readers::from([(log.clone(), Arc::new(raw) as Arc<dyn RowReader>)]);
    let ticks = (1000..=6000)
        .step_by(1000)
        .map(|event_time| Tick {
            event_time,
            positions: vec![Position {
                log: log.clone(),
                seq: 2,
            }],
        })
        .collect::<Vec<_>>();
    let model = Arc::new(support::layout());
    let page = Limit::new(1000).expect("page");
    let live = host::replay(support::engine(), &ticks, &readers, model.clone(), page)
        .await
        .expect("replay");
    let draft = host::rehearse(
        support::engine(),
        Hash32::from_bytes([7; 32]),
        &ticks,
        &readers,
        model.clone(),
        page,
    )
    .await
    .expect("draft");
    assert_eq!(draft.evidence().records, live.records);
    let mut scoped = 0;
    for record in &live.records {
        let key = match record.record().open::<RulesRecord>().map(Result::unwrap) {
            Some(RulesRecord::RuleResult(r)) => r.result_key,
            Some(RulesRecord::IncidentEvent(r)) => r.incident_key,
            Some(RulesRecord::ActionRequest(r)) => r.action_id,
            _ => continue,
        };
        assert_ne!(
            draft.key(key),
            host::ReportKey {
                scope: host::ReportScope::Historical,
                key
            }
        );
        scoped += 1;
    }
    assert!(scoped > 3);
    assert!(matches!(
        host::replay_derived(
            support::engine(),
            BTreeMap::from([(log.clone(), records.clone())]),
            model.clone()
        )
        .await,
        Err(host::Error::DerivedTime {
            start: 1000,
            end: 1000
        })
    ));
    let policy = support::policy();
    let pack = support::pack();
    let plan = Plan::check(
        &support::rule().replace(", {every: 2s}", ""),
        &support::binding(),
        &pack,
        &policy,
        BTreeMap::new(),
    )
    .expect("event-only plan");
    let engine = Engine::new(
        kyubi_rules_contract::rules::SiteId::new("site-a").expect("site"),
        support::log(LogKind::Rules),
        vec![plan],
        pack,
        policy,
        Hash32::from_bytes([0; 32]),
    )
    .expect("engine");
    let report = host::replay_derived(engine, BTreeMap::from([(log, records)]), model)
        .await
        .expect("derived replay");
    assert!(report.derived_time);
}

#[test]
fn late_inside_revises_and_after_close_is_named_in_expected_log() {
    use kyubi_rules_contract::rules::{ResultTruth, WindowKey};
    let mut raw = Chain::new(support::log(LogKind::Raw));
    let mut engine = support::engine();
    let model = support::layout();
    let mut finals = Vec::new();
    let mut skips = Vec::new();
    let mut incidents = 0;
    let mut actions = 0;
    for now in (1000..=6000).step_by(1000) {
        let mut input = Vec::new();
        if now == 1000 {
            input.push(raw.append(support::snapshot()).expect("snapshot"));
            input.push(raw.append(support::reading(1000, 20)).expect("reading"));
        }
        if now == 3000 || now == 5000 {
            let mut late = support::reading(
                if now == 3000 { 1500 } else { 1000 },
                if now == 3000 { 5 } else { 30 },
            );
            if let Record::RawPayload(r) = &mut late {
                r.t_wall = kyubi_core::TimestampMs::new(now);
            }
            input.push(raw.append(late).expect("late reading"));
        }
        let out = engine
            .tick(
                Tick {
                    event_time: now,
                    positions: vec![Position {
                        log: raw.log().clone(),
                        seq: if now < 3000 {
                            2
                        } else if now < 5000 {
                            3
                        } else {
                            4
                        },
                    }],
                },
                BTreeMap::from([(raw.log().clone(), input)]),
                &model,
            )
            .expect("tick");
        for e in out {
            match e.record().open::<RulesRecord>().map(Result::unwrap) {
                Some(RulesRecord::RuleResult(r)) if r.final_result => {
                    finals.push(serde_json::json!([
                        r.event_time,
                        match r.truth {
                            ResultTruth::True => "true",
                            ResultTruth::False => "false",
                            _ => "unknown",
                        }
                    ]))
                }
                Some(RulesRecord::RuleSkip(s)) => {
                    if let WindowKey::Span(_, end) = s.window {
                        skips.push(end);
                    }
                }
                Some(RulesRecord::IncidentEvent(_)) => incidents += 1,
                Some(RulesRecord::ActionRequest(_)) => actions += 1,
                _ => {}
            }
        }
    }
    assert_eq!(
        serde_json::json!({"finals":finals,"skips":skips,"incidents":incidents,"actions":actions}),
        serde_json::from_str::<serde_json::Value>(include_str!("fixtures/late-window.json"))
            .expect("expected file")
    );
}

#[test]
fn settings_effective_yesterday_apply_at_merge_and_each_sample_time() {
    use kyubi_core::Hash32;
    use kyubi_expr::evaluate::Type;
    use kyubi_rules_contract::rules::{Setting, SettingsRevision, SiteId, Value};
    use kyubi_rules_engine::{plan::Plan, runtime::Engine};
    let text = support::rule().replace(
        "condition: 'x > 10', value: 'last(x)'",
        "condition: 'true', value: 'sum(x * settings.scale, window.sample)'",
    );
    let policy = support::policy();
    let pack = support::pack();
    let plan = Plan::check(
        &text,
        &support::binding(),
        &pack,
        &policy,
        BTreeMap::from([("settings.scale".into(), Type::Number(String::new()))]),
    )
    .expect("plan");
    let mut engine = Engine::new(
        SiteId::new("site-a").expect("site"),
        support::log(LogKind::Rules),
        vec![plan],
        pack,
        policy,
        Hash32::from_bytes([0; 32]),
    )
    .expect("engine");
    let mut raw = Chain::new(support::log(LogKind::Raw));
    let mut defs = Chain::new(support::log(LogKind::Definitions));
    let mut finals = BTreeMap::new();
    for now in (1000..=4000).step_by(1000) {
        let mut input = Vec::new();
        let mut settings = Vec::new();
        if now == 1000 {
            input.push(raw.append(support::snapshot()).expect("context"));
        }
        if now <= 2000 {
            input.push(raw.append(support::reading(now, 2)).expect("reading"));
            let entries = vec![Setting {
                name: "scale".into(),
                value: Value::Integer(if now == 1000 { 2 } else { 3 }, String::new()),
                effective_from: -86400000,
            }];
            let digest = kyubi_rules_contract::rules::settings_digest(&entries).expect("digest");
            settings.push(
                defs.append(
                    RulesRecord::SettingsRevision(SettingsRevision {
                        site: SiteId::new("site-a").expect("site"),
                        previous: None,
                        entries,
                        digest,
                        author: "test".into(),
                        reason: "mid-window edit".into(),
                    })
                    .into_record()
                    .expect("settings"),
                )
                .expect("seal"),
            );
        }
        let output = engine
            .tick(
                Tick {
                    event_time: now,
                    positions: vec![
                        Position {
                            log: raw.log().clone(),
                            seq: if now == 1000 { 2 } else { 3 },
                        },
                        Position {
                            log: defs.log().clone(),
                            seq: if now == 1000 { 1 } else { 2 },
                        },
                    ],
                },
                BTreeMap::from([(raw.log().clone(), input), (defs.log().clone(), settings)]),
                &support::layout(),
            )
            .expect("tick");
        for e in output {
            if let Some(RulesRecord::RuleResult(r)) =
                e.record().open::<RulesRecord>().map(Result::unwrap)
                && r.final_result
            {
                finals.insert(r.event_time, r.value.clone());
            }
        }
    }
    assert_eq!(finals.get(&2000), Some(&Value::Integer(10, "1".into())));
}

#[test]
fn intent_expiry_uses_source_wall_mapping_and_incomplete_keeps_incident_open() {
    let mut raw = Chain::new(support::log(LogKind::Raw));
    let mut engine = support::engine();
    let mut all = Vec::new();
    let mut reading = support::reading(1000, 20);
    if let Record::RawPayload(r) = &mut reading {
        r.t_wall = kyubi_core::TimestampMs::new(2000);
    }
    let source = vec![
        raw.append(support::snapshot()).expect("snapshot"),
        raw.append(reading).expect("reading"),
    ];
    for now in (2000..=28000).step_by(1000) {
        all.extend(
            engine
                .tick(
                    Tick {
                        event_time: now,
                        positions: vec![Position {
                            log: raw.log().clone(),
                            seq: 2,
                        }],
                    },
                    BTreeMap::from([(
                        raw.log().clone(),
                        if now == 2000 {
                            source.clone()
                        } else {
                            Vec::new()
                        },
                    )]),
                    &support::layout(),
                )
                .expect("tick"),
        );
    }
    let actions = all
        .iter()
        .filter_map(|e| {
            if let Some(RulesRecord::ActionRequest(a)) =
                e.record().open::<RulesRecord>().map(Result::unwrap)
            {
                Some(a)
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].valid_until_event, 12000);
    assert_eq!(actions[0].valid_until_wall, 13000);
    assert!(all.iter().any(|e|matches!(e.record().open::<RulesRecord>().map(Result::unwrap), Some(RulesRecord::RuleHealth(h))if h.state==kyubi_rules_contract::rules::HealthState::InputsUnavailable)));
    assert_eq!(
        all.iter()
            .filter(|e| matches!(
                e.record().open::<RulesRecord>().map(Result::unwrap),
                Some(RulesRecord::IncidentEvent(_))
            ))
            .count(),
        1
    );
}

#[test]
fn chained_windows_wait_for_final_and_across_names_unknown_members() {
    use kyubi_context_contract::context_rows::Thing;
    use kyubi_core::Hash32;
    use kyubi_rules_contract::rules::{HealthState, SiteId, Value};
    use kyubi_rules_engine::{
        plan::{Plan, order},
        runtime::Engine,
    };
    for chained_across in [false, true] {
        let policy = support::policy();
        let pack = support::pack();
        let upstream = Plan::check(
            &support::rule(),
            &support::binding(),
            &pack,
            &policy,
            BTreeMap::new(),
        )
        .expect("upstream");
        let downstream = support::rule()
            .replace("id: test-rule", "id: downstream")
            .replace("of: this", "of: {result: test-rule, instance: this}");
        let binding = support::binding().replace("test-rule", "downstream");
        let downstream = Plan::check(&downstream, &binding, &pack, &policy, BTreeMap::new())
            .expect("downstream");
        let across = support::rule()
            .replace("id: test-rule", "id: aggregate")
            .replace("for_each:", "across:")
            .replace(
                "condition: 'x > 10', value: 'last(x)'",
                "condition: 'sum(over: things, of: x) > 10', value: 'sum(over: things, of: x)'",
            );
        let across = if chained_across {
            across.replace("of: this", "of: {result: test-rule, instance: all}")
        } else {
            across
        };
        let across = Plan::check(
            &across,
            &support::binding().replace("test-rule", "aggregate"),
            &pack,
            &policy,
            BTreeMap::new(),
        )
        .expect("aggregate");
        assert!(
            order(std::slice::from_ref(&downstream), &policy).is_err(),
            "missing upstream refused"
        );
        let mut engine = Engine::new(
            SiteId::new("site-a").expect("site"),
            support::log(LogKind::Rules),
            vec![downstream, across, upstream],
            pack,
            policy,
            Hash32::from_bytes([0; 32]),
        )
        .expect("topological engine");
        let mut snapshot = support::snapshot();
        if let Some(mut s) = snapshot
            .open::<kyubi_context_contract::context_rows::Snapshot>()
            .map(Result::unwrap)
        {
            s.things.push(Thing {
                entity: "machine".into(),
                id: "machine-b".into(),
                fields: BTreeMap::new(),
            });
            s.current.clear();
            s.closed.clear();
            s.transition(None).expect("context");
            snapshot = Record::of(&s).unwrap();
        }
        let mut raw = Chain::new(support::log(LogKind::Raw));
        let source = vec![
            raw.append(snapshot).expect("snapshot"),
            raw.append(support::reading(1000, 20)).expect("reading"),
        ];
        let mut all = Vec::new();
        for now in (1000..=8000).step_by(1000) {
            all.extend(
                engine
                    .tick(
                        Tick {
                            event_time: now,
                            positions: vec![Position {
                                log: raw.log().clone(),
                                seq: 2,
                            }],
                        },
                        BTreeMap::from([(
                            raw.log().clone(),
                            if now == 1000 {
                                source.clone()
                            } else {
                                Vec::new()
                            },
                        )]),
                        &support::layout(),
                    )
                    .expect("tick"),
            );
        }
        for (i, e) in all.iter().enumerate() {
            if let Some(RulesRecord::RuleResult(r)) =
                e.record().open::<RulesRecord>().map(Result::unwrap)
                && r.rule_id.as_str() == "downstream"
                && r.final_result
            {
                assert!(all[..i].iter().any(|e|matches!(e.record().open::<RulesRecord>().map(Result::unwrap), Some(RulesRecord::RuleResult(u)) if u.rule_id.as_str()=="test-rule"&&u.instance==r.instance&&u.window==r.window&&u.final_result)));
                if r.value != Value::Unknown {
                    assert!(r.inputs.iter().any(|i| i.log.kind == LogKind::Rules));
                }
            }
        }
        assert!(all.iter().any(|e|matches!(e.record().open::<RulesRecord>().map(Result::unwrap), Some(RulesRecord::RuleHealth(h)) if h.rule_id.as_str()=="aggregate"&&h.state==HealthState::InputsUnavailable&&h.detail.contains("machine-b"))));
        assert!(!all.iter().any(|e|matches!(e.record().open::<RulesRecord>().map(Result::unwrap), Some(RulesRecord::IncidentEvent(i)) if i.rule_id.as_str()=="aggregate")));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn failed_output_and_missing_source_keep_bookmarks_for_retry() {
    use kyubi_core::{Limit, LogStore, RowReader, testing::InMemoryLogStore};
    use kyubi_rules_engine::host;
    use std::sync::Arc;
    let log = support::log(LogKind::Raw);
    let mut raw = InMemoryLogStore::new(log.clone());
    raw.append(vec![support::snapshot(), support::reading(1000, 20)])
        .await
        .expect("raw");
    let readers = host::Readers::from([(log.clone(), Arc::new(raw) as Arc<dyn RowReader>)]);
    let mut writer = InMemoryLogStore::new(support::log(LogKind::Rules));
    let mut engine = support::engine();
    let tick = Tick {
        event_time: 1000,
        positions: vec![Position { log, seq: 2 }],
    };
    let model = Arc::new(support::layout());
    let page = Limit::new(100).expect("page");
    assert!(matches!(
        host::advance(
            &mut engine,
            tick.clone(),
            &host::Readers::new(),
            &mut writer,
            model.clone(),
            page
        )
        .await,
        Err(host::Error::Source(_))
    ));
    assert!(engine.head().is_none());
    writer.fail_next_append_after(1);
    assert!(matches!(
        host::advance(
            &mut engine,
            tick.clone(),
            &readers,
            &mut writer,
            model.clone(),
            page
        )
        .await,
        Err(host::Error::Store(_))
    ));
    assert!(engine.head().is_none());
    assert!(engine.positions().is_empty());
    let sealed = host::advance(
        &mut engine,
        tick.clone(),
        &readers,
        &mut writer,
        model.clone(),
        page,
    )
    .await
    .expect("retry");
    let report = host::replay(support::engine(), &[tick], &readers, model, page)
        .await
        .expect("replay");
    assert_eq!(sealed, report.records);
}

#[test]
fn early_incidents_confirm_or_retract_and_sibling_actions_share_cooldown() {
    use kyubi_core::Hash32;
    use kyubi_rules_contract::rules::{IncidentKind, SiteId};
    use kyubi_rules_engine::{plan::Plan, runtime::Engine};
    for reverse in [false, true] {
        let text=support::rule().replace("valid_for: 10s}","valid_for: 10s, act: early, cooldown: 30s}").replace("tests: fixture.test.yaml","  - {name: follow, on: enter, do: {notify: {target: console}}, valid_for: 10s, act: early, cooldown: 30s}\ntests: fixture.test.yaml");
        let policy = support::policy();
        let pack = support::pack();
        let plan = Plan::check(&text, &support::binding(), &pack, &policy, BTreeMap::new())
            .expect("early plan");
        let mut engine = Engine::new(
            SiteId::new("site-a").expect("site"),
            support::log(LogKind::Rules),
            vec![plan],
            pack,
            policy,
            Hash32::from_bytes([0; 32]),
        )
        .expect("engine");
        let mut raw = Chain::new(support::log(LogKind::Raw));
        let mut all = Vec::new();
        for now in (1000..=4000).step_by(1000) {
            let mut input = Vec::new();
            if now == 1000 {
                input.push(raw.append(support::snapshot()).expect("snapshot"));
                input.push(raw.append(support::reading(1000, 20)).expect("reading"));
            }
            if now == 3000 && reverse {
                let mut record = support::reading(1500, 5);
                if let Record::RawPayload(r) = &mut record {
                    r.t_wall = kyubi_core::TimestampMs::new(now);
                }
                input.push(raw.append(record).expect("correction"));
            }
            all.extend(
                engine
                    .tick(
                        Tick {
                            event_time: now,
                            positions: vec![Position {
                                log: raw.log().clone(),
                                seq: if now >= 3000 && reverse { 3 } else { 2 },
                            }],
                        },
                        BTreeMap::from([(raw.log().clone(), input)]),
                        &support::layout(),
                    )
                    .expect("tick"),
            );
        }
        let incidents = all
            .iter()
            .filter_map(|e| {
                if let Some(RulesRecord::IncidentEvent(i)) =
                    e.record().open::<RulesRecord>().map(Result::unwrap)
                {
                    Some(i)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        assert_eq!(incidents.len(), 2);
        assert_eq!(incidents[0].event, IncidentKind::Enter);
        assert_eq!(
            incidents[1].event,
            if reverse {
                IncidentKind::Retracted
            } else {
                IncidentKind::Confirmed
            }
        );
        assert_eq!(incidents[0].incident_key, incidents[1].incident_key);
        assert_eq!(
            all.iter()
                .filter(|e| matches!(
                    e.record().open::<RulesRecord>().map(Result::unwrap),
                    Some(RulesRecord::ActionRequest(_))
                ))
                .count(),
            2
        );
        assert_eq!(
            all.iter()
                .filter(|e| matches!(
                    e.record().open::<RulesRecord>().map(Result::unwrap),
                    Some(RulesRecord::ActionRetraction(_))
                ))
                .count(),
            if reverse { 2 } else { 0 }
        );
    }
}

#[test]
fn captured_context_and_pack_changes_keep_each_samples_meaning_and_evidence() {
    use kyubi_core::Hash32;
    use kyubi_rules_contract::rules::{SiteId, Value};
    use kyubi_rules_engine::{plan::Plan, runtime::Engine};
    for change_pack in [false, true] {
        let mut pack = support::pack();
        pack.units.insert(
            "site-pressure".into(),
            kyubi_rules_lang::pack::Unit {
                dimension: "pressure".into(),
                factor: 100000.0,
                offset: 0.0,
                aliases: Vec::new(),
                display: None,
            },
        );
        let rule = support::rule().replace("unit: '1'", "unit: bar").replace(
            "condition: 'x > 10', value: 'last(x)'",
            "condition: 'true', value: 'sum(x,window.sample)'",
        );
        let policy = support::policy();
        let plan =
            Plan::check(&rule, &support::binding(), &pack, &policy, BTreeMap::new()).expect("plan");
        let mut engine = Engine::new(
            SiteId::new("site-a").expect("site"),
            support::log(LogKind::Rules),
            vec![plan],
            pack.clone(),
            policy,
            Hash32::from_bytes([0; 32]),
        )
        .expect("engine");
        let mut raw = Chain::new(support::log(LogKind::Raw));
        let mut seq = 0;
        let mut defs = Chain::new(support::log(LogKind::Definitions));
        let mut defseq = 0;
        let mut final_result = None;
        for now in (1000..=4000).step_by(1000) {
            let mut rows = Vec::new();
            let mut revisions = Vec::new();
            if now <= 2000 {
                if now == 1000 || !change_pack {
                    let Some(mut snapshot) = support::snapshot()
                        .open::<kyubi_context_contract::context_rows::Snapshot>()
                        .map(Result::unwrap)
                    else {
                        panic!("snapshot")
                    };
                    snapshot.version = format!("context-{now}");
                    snapshot.valid_from = now;
                    snapshot.current.clear();
                    snapshot.closed.clear();
                    snapshot.things[1].fields.insert(
                        "unit".into(),
                        Some(
                            if change_pack {
                                "site-pressure"
                            } else if now == 1000 {
                                "bar"
                            } else {
                                "Pa"
                            }
                            .into(),
                        ),
                    );
                    snapshot.transition(None).expect("snapshot");
                    rows.push(raw.append(Record::of(&snapshot).unwrap()).expect("context"));
                }
                if change_pack {
                    pack.edition = format!("pack-{now}");
                    pack.units.get_mut("site-pressure").expect("unit").factor =
                        if now == 1000 { 100000.0 } else { 200000.0 };
                    revisions.push(
                        defs.append(
                            RulesRecord::RulesPackRevision(pack.revision(None).expect("revision"))
                                .into_record()
                                .expect("pack record"),
                        )
                        .expect("sealed pack"),
                    );
                }
                rows.push(
                    raw.append(support::reading(
                        now,
                        if change_pack || now == 1000 {
                            1
                        } else {
                            200000
                        },
                    ))
                    .expect("reading"),
                );
                seq = rows.last().expect("rows").id().get();
            }
            if let Some(last) = revisions.last() {
                defseq = last.id().get();
            }
            let output = engine
                .tick(
                    Tick {
                        event_time: now,
                        positions: vec![
                            Position {
                                log: raw.log().clone(),
                                seq,
                            },
                            Position {
                                log: defs.log().clone(),
                                seq: defseq,
                            },
                        ],
                    },
                    BTreeMap::from([(raw.log().clone(), rows), (defs.log().clone(), revisions)]),
                    &support::layout(),
                )
                .expect("tick");
            for row in output {
                if let Some(RulesRecord::RuleResult(r)) =
                    row.record().open::<RulesRecord>().map(Result::unwrap)
                    && r.event_time == 2000
                    && r.final_result
                {
                    final_result = Some(r.clone());
                }
            }
        }
        let result = final_result.expect("final window");
        let value = match result.value {
            Value::Integer(v, _) => v as f64,
            Value::Quantity(v, _) => v.get(),
            v => panic!("number: {v:?}"),
        };
        assert_eq!(value, 3.0);
        assert_eq!(result.inputs[0].count, 2);
        let prefix = if change_pack { "rules_pack" } else { "context" };
        assert_eq!(
            result
                .as_of
                .iter()
                .filter(|r| r.name.starts_with(prefix))
                .count(),
            2,
            "both historical revisions remain evidence"
        );
    }
}

#[test]
fn trigger_table_and_event_episodes_have_exact_sealed_transitions() {
    use kyubi_core::Hash32;
    use kyubi_rules_contract::rules::{IncidentKind, SiteId};
    use kyubi_rules_engine::{plan::Plan, runtime::Engine};
    for (trigger, expected) in [
        ("{on_change: [x]}", vec![1000, 2000, 3000, 4000]),
        (
            "{on_change: [x], deadband: {x: '5 1'}}",
            vec![1000, 2000, 4000],
        ),
        ("{on_rise: 'x > 10'}", vec![2000]),
        ("{on_fall: 'x > 10'}", vec![4000]),
        (
            "{hysteresis: {on: 'x > 10', off: 'x < 4'}}",
            vec![2000, 4000],
        ),
        ("{every: 2s}", vec![2000, 4000]),
    ] {
        let text = support::rule()
            .replace("windows:\n  sample: {span: 2s, ends_at: tick 2s}\n", "")
            .replace(
                "when: [{on_change: [x]}, {every: 2s}]",
                &format!("when: [{trigger}]"),
            )
            .replace("late_up_to: 2s", "late_up_to: 0s")
            .replace(
                "kind: flag, condition: 'x > 10'",
                "kind: event, condition: 'true'",
            );
        let policy = support::policy();
        let pack = support::pack();
        let plan = Plan::check(&text, &support::binding(), &pack, &policy, BTreeMap::new())
            .expect("trigger plan");
        let mut engine = Engine::new(
            SiteId::new("site-a").expect("site"),
            support::log(LogKind::Rules),
            vec![plan],
            pack,
            policy,
            Hash32::from_bytes([0; 32]),
        )
        .expect("engine");
        let mut raw = Chain::new(support::log(LogKind::Raw));
        let mut observed = Vec::new();
        let mut enters = 0;
        let mut exits = 0;
        for (now, value) in [(1000, 5), (2000, 12), (3000, 13), (4000, 3)] {
            let mut rows = Vec::new();
            if now == 1000 {
                rows.push(raw.append(support::snapshot()).expect("context"));
            }
            rows.push(raw.append(support::reading(now, value)).expect("reading"));
            let seq = rows.last().expect("row").id().get();
            for row in engine
                .tick(
                    Tick {
                        event_time: now,
                        positions: vec![Position {
                            log: raw.log().clone(),
                            seq,
                        }],
                    },
                    BTreeMap::from([(raw.log().clone(), rows)]),
                    &support::layout(),
                )
                .expect("tick")
            {
                match row.record().open::<RulesRecord>().map(Result::unwrap) {
                    Some(RulesRecord::RuleResult(r)) if r.final_result => {
                        observed.push(r.event_time)
                    }
                    Some(RulesRecord::IncidentEvent(i)) => match i.event {
                        IncidentKind::Enter => enters += 1,
                        IncidentKind::Exit => exits += 1,
                        _ => panic!("unexpected event"),
                    },
                    _ => {}
                }
            }
        }
        assert_eq!(observed, expected, "{trigger}");
        assert_eq!(enters, expected.len(), "{trigger}");
        assert_eq!(exits, expected.len(), "{trigger}");
    }
}

#[test]
fn held_gap_backfill_quality_skew_and_staleness_match_sealed_expected_file() {
    use kyubi_core::{
        DataGap, GapCause, Hash32, LateDelivery, QualityClass, RecordRef, SourceQuality,
        TimestampMs,
    };
    use kyubi_rules_contract::rules::{ResultTruth, SiteId};
    use kyubi_rules_engine::{plan::Plan, runtime::Engine};
    let text = support::rule()
        .replace("windows:\n  sample: {span: 2s, ends_at: tick 2s}\n", "")
        .replace(
            "when: [{on_change: [x]}, {every: 2s}]",
            "when: [{every: 1s}]",
        )
        .replace("late_up_to: 2s", "late_up_to: 0s")
        .replace("condition: 'x > 10'", "condition: 'held(x > 10,2s)'");
    let policy = support::policy();
    let pack = support::pack();
    let plan = Plan::check(&text, &support::binding(), &pack, &policy, BTreeMap::new())
        .expect("held plan");
    let mut engine = Engine::new(
        SiteId::new("site-a").expect("site"),
        support::log(LogKind::Rules),
        vec![plan],
        pack,
        policy,
        Hash32::from_bytes([0; 32]),
    )
    .expect("engine");
    let mut raw = Chain::new(support::log(LogKind::Raw));
    let mut gap = None;
    let mut seq = 0;
    let mut observed = String::new();
    // Results are sealed by exception: each second reads the last sealed result.
    let mut last = String::new();
    let mut gap_lineage = false;
    for now in [1000, 2000, 3000, 4000, 5000, 6000, 7000, 8000, 9000, 30000] {
        let mut rows = Vec::new();
        if now == 1000 {
            rows.push(raw.append(support::snapshot()).expect("context"));
        }
        if now == 2000 {
            let sealed = raw
                .append(Record::DataGap(DataGap {
                    channel: support::channel().id(),
                    cause: GapCause::Disconnected,
                    last_seen: TimestampMs::new(1000),
                    detected_at: TimestampMs::new(3000),
                    lost: None,
                }))
                .expect("gap");
            gap = Some(RecordRef {
                log: raw.log().clone(),
                seq: sealed.id(),
            });
            rows.push(sealed);
        }
        if [1000, 4000, 5000, 6000, 7000, 8000].contains(&now) {
            let mut reading = support::reading(now, 20);
            if let Record::RawPayload(r) = &mut reading {
                match now {
                    5000 => {
                        r.t_origin = Some(TimestampMs::new(2000));
                        r.late = Some(LateDelivery::Backfill {
                            gap: gap.clone().expect("gap"),
                        });
                    }
                    6000 => {
                        r.source_quality = Some(SourceQuality {
                            class: QualityClass::Uncertain,
                            native: None,
                        })
                    }
                    7000 => r.t_origin = None,
                    8000 => r.t_origin = Some(TimestampMs::new(-99000)),
                    _ => {}
                }
            }
            rows.push(raw.append(reading).expect("reading"));
        }
        if let Some(last) = rows.last() {
            seq = last.id().get();
        }
        let output = engine
            .tick(
                Tick {
                    event_time: now,
                    positions: vec![Position {
                        log: raw.log().clone(),
                        seq,
                    }],
                },
                BTreeMap::from([(raw.log().clone(), rows)]),
                &support::layout(),
            )
            .expect("tick");
        for row in output {
            if let Some(RulesRecord::RuleResult(r)) =
                row.record().open::<RulesRecord>().map(Result::unwrap)
                && r.final_result
                && r.event_time == now
            {
                last = format!("{:?} complete={}", r.truth, r.complete);
                if now == 2000 {
                    assert!(r.inputs[0].count >= 2, "gap included in lineage");
                    gap_lineage = true;
                }
                if r.truth == ResultTruth::Unknown {
                    assert!(!r.complete);
                }
            }
        }
        observed.push_str(&format!("{now} {last}\n"));
    }
    assert!(
        gap_lineage,
        "the first result after the gap is sealed with it"
    );
    assert_eq!(observed, include_str!("fixtures/held-gap.expected"));
}

#[test]
fn unavailable_input_reports_health_even_when_no_trigger_fires() {
    use kyubi_core::{Hash32, QualityClass, SourceQuality};
    use kyubi_rules_contract::rules::{HealthState, IncidentKind, SiteId};
    use kyubi_rules_engine::{plan::Plan, runtime::Engine};
    let text = support::rule()
        .replace("windows:\n  sample: {span: 2s, ends_at: tick 2s}\n", "")
        .replace(
            "when: [{on_change: [x]}, {every: 2s}]",
            "when: [{on_change: [x]}]",
        )
        .replace("late_up_to: 2s", "late_up_to: 0s");
    let policy = support::policy();
    let pack = support::pack();
    let plan =
        Plan::check(&text, &support::binding(), &pack, &policy, BTreeMap::new()).expect("plan");
    let mut engine = Engine::new(
        SiteId::new("site-a").expect("site"),
        support::log(LogKind::Rules),
        vec![plan],
        pack,
        policy,
        Hash32::from_bytes([0; 32]),
    )
    .expect("engine");
    let mut raw = Chain::new(support::log(LogKind::Raw));
    let mut seq = 0;
    let mut health = Vec::new();
    for now in (1000..=6000).step_by(1000) {
        let mut rows = Vec::new();
        if now == 1000 {
            rows.push(raw.append(support::snapshot()).expect("context"));
        }
        if now <= 2000 || now == 6000 {
            let mut reading = support::reading(now, 20);
            if now == 2000
                && let Record::RawPayload(r) = &mut reading
            {
                r.source_quality = Some(SourceQuality {
                    class: QualityClass::Bad,
                    native: None,
                });
            }
            rows.push(raw.append(reading).expect("reading"));
            seq = rows.last().expect("row").id().get();
        }
        for row in engine
            .tick(
                Tick {
                    event_time: now,
                    positions: vec![Position {
                        log: raw.log().clone(),
                        seq,
                    }],
                },
                BTreeMap::from([(raw.log().clone(), rows)]),
                &support::layout(),
            )
            .expect("tick")
        {
            match row.record().open::<RulesRecord>().map(Result::unwrap) {
                Some(RulesRecord::RuleHealth(h)) => health.push((now, h.state)),
                Some(RulesRecord::IncidentEvent(i)) => assert!(
                    now == 1000 && i.event == IncidentKind::Enter,
                    "unknown cannot close or reopen"
                ),
                _ => {}
            }
        }
    }
    assert_eq!(
        health,
        vec![
            (4000, HealthState::InputsUnavailable),
            (6000, HealthState::Ok)
        ]
    );
}

#[test]
fn expanded_let_chain_cannot_bypass_the_expression_depth_limit() {
    use kyubi_expr::evaluate;
    use kyubi_rules_engine::plan::{Error, Plan};
    let policy = support::policy();
    let pack = support::pack();
    let mut definitions = "let:\n  n0: 'x'\n".to_owned();
    for n in 1..=policy.expression_depth {
        definitions.push_str(&format!("  n{n}: 'n{}'\n", n - 1));
    }
    let rule = support::rule().replace(
        "value: 'last(x)'",
        &format!("value: 'n{}'", policy.expression_depth),
    ) + &definitions;
    assert!(matches!(
        Plan::check(&rule, &support::binding(), &pack, &policy, BTreeMap::new()),
        Err(Error::Expression(evaluate::Error::Cost))
    ));
}

#[test]
fn sealed_dependency_graph_orders_downstream_first_and_isolates_cycles() {
    use kyubi_core::Hash32;
    use kyubi_rules_contract::rules::{
        BindingDefinition, Bytes, HealthState, RuleDefinition, RuleId, SiteId, binding_hash,
        definition_hash, tests_digest,
    };
    use kyubi_rules_engine::runtime::Engine;
    use kyubi_rules_lang::document::{Document, Kind, Limits};
    let pack = support::pack();
    let mut engine = Engine::new(
        SiteId::new("site-a").expect("site"),
        support::log(LogKind::Rules),
        Vec::new(),
        pack.clone(),
        support::policy(),
        Hash32::from_bytes([0; 32]),
    )
    .expect("engine");
    let mut defs = Chain::new(support::log(LogKind::Definitions));
    let mut definitions = Vec::new();
    for (id, dependency) in [
        ("downstream", Some("upstream")),
        ("cycle-a", Some("cycle-b")),
        ("cycle-b", Some("cycle-a")),
        ("upstream", None),
    ] {
        let mut text = support::rule().replace("test-rule", id);
        if let Some(parent) = dependency {
            text = text.replace(
                "of: this",
                &format!("of: {{result: {parent}, instance: this}}"),
            );
        }
        let rule = Document::parse(
            Kind::Rule,
            &text,
            Limits {
                bytes: 65536,
                depth: 64,
            },
            &pack,
        )
        .expect("rule")
        .canonical_yaml()
        .expect("canonical");
        let binding = Document::parse(
            Kind::Binding,
            &support::binding().replace("test-rule", id),
            Limits {
                bytes: 65536,
                depth: 64,
            },
            &pack,
        )
        .expect("binding")
        .canonical_yaml()
        .expect("canonical");
        for record in [
            RulesRecord::RuleDefinition(RuleDefinition {
                rule_id: RuleId::new(id).expect("id"),
                version: 1,
                previous: None,
                def_hash: definition_hash(&rule),
                canonical: Bytes(rule),
                tests_digest: tests_digest(b"test"),
                author: "test".into(),
                reason: "graph".into(),
            }),
            RulesRecord::BindingDefinition(BindingDefinition {
                site: SiteId::new("site-a").expect("site"),
                rule_id: RuleId::new(id).expect("id"),
                version: 1,
                previous: None,
                def_hash: binding_hash(&binding),
                canonical: Bytes(binding),
                author: "test".into(),
                reason: "graph".into(),
            }),
        ] {
            definitions.push(
                defs.append(record.into_record().expect("record"))
                    .expect("seal"),
            );
        }
    }
    let mut raw = Chain::new(support::log(LogKind::Raw));
    let source = vec![
        raw.append(support::snapshot()).expect("context"),
        raw.append(support::reading(1000, 20)).expect("value"),
    ];
    let mut all = Vec::new();
    for now in (1000..=6000).step_by(1000) {
        all.extend(
            engine
                .tick(
                    Tick {
                        event_time: now,
                        positions: vec![
                            Position {
                                log: raw.log().clone(),
                                seq: 2,
                            },
                            Position {
                                log: defs.log().clone(),
                                seq: if now == 1000 { 4 } else { 8 },
                            },
                        ],
                    },
                    if now == 1000 {
                        BTreeMap::from([
                            (raw.log().clone(), source.clone()),
                            (defs.log().clone(), definitions[..4].to_vec()),
                        ])
                    } else if now == 2000 {
                        BTreeMap::from([(defs.log().clone(), definitions[4..].to_vec())])
                    } else {
                        BTreeMap::new()
                    },
                    &support::layout(),
                )
                .expect("independent graph continues"),
        );
    }
    for id in ["upstream", "downstream"] {
        assert!(all.iter().any(
            |e| matches!(e.record().open::<RulesRecord>().map(Result::unwrap), Some(RulesRecord::RuleResult(r))
            if r.rule_id.as_str() == id && r.final_result)
        ));
        assert!(!all.iter().any(
            |e| matches!(e.record().open::<RulesRecord>().map(Result::unwrap), Some(RulesRecord::RuleHealth(h))
            if h.rule_id.as_str() == id && h.state == HealthState::Refused)
        ));
    }
    for id in ["cycle-a", "cycle-b"] {
        assert_eq!(
            all.iter()
                .filter(
                    |e| matches!(e.record().open::<RulesRecord>().map(Result::unwrap), Some(RulesRecord::RuleHealth(h))
            if h.rule_id.as_str() == id && h.state == HealthState::Refused)
                )
                .count(),
            1
        );
        assert!(!all.iter().any(
            |e| matches!(e.record().open::<RulesRecord>().map(Result::unwrap), Some(RulesRecord::RuleResult(r))
            if r.rule_id.as_str() == id)
        ));
    }
}

#[test]
fn edges_compare_with_last_known_value_across_unknown() {
    use kyubi_core::{Hash32, QualityClass, SourceQuality};
    use kyubi_rules_contract::rules::SiteId;
    use kyubi_rules_engine::{plan::Plan, runtime::Engine};
    for (trigger, values) in [("on_rise", [0, 0, 20]), ("on_fall", [20, 0, 0])] {
        let text = support::rule()
            .replace("late_up_to: 2s", "late_up_to: 0s")
            .replace("windows:\n  sample: {span: 2s, ends_at: tick 2s}\n", "")
            .replace(
                "when: [{on_change: [x]}, {every: 2s}]",
                &format!("when: [{{{trigger}: 'x > 10'}}]"),
            );
        let pack = support::pack();
        let policy = support::policy();
        let plan =
            Plan::check(&text, &support::binding(), &pack, &policy, BTreeMap::new()).expect("plan");
        let mut engine = Engine::new(
            SiteId::new("site-a").expect("site"),
            support::log(LogKind::Rules),
            vec![plan],
            pack,
            policy,
            Hash32::from_bytes([0; 32]),
        )
        .expect("engine");
        let mut raw = Chain::new(support::log(LogKind::Raw));
        let mut observed = Vec::new();
        for (i, value) in values.into_iter().enumerate() {
            let at = (i as i64 + 1) * 1000;
            let mut reading = support::reading(at, value);
            if i == 1
                && let Record::RawPayload(r) = &mut reading
            {
                r.source_quality = Some(SourceQuality {
                    class: QualityClass::Bad,
                    native: None,
                });
            }
            let mut rows = Vec::new();
            if i == 0 {
                rows.push(raw.append(support::snapshot()).expect("context"));
            }
            rows.push(raw.append(reading).expect("reading"));
            let seq = rows.last().expect("last").id().get();
            let out = engine
                .tick(
                    Tick {
                        event_time: at,
                        positions: vec![Position {
                            log: raw.log().clone(),
                            seq,
                        }],
                    },
                    BTreeMap::from([(raw.log().clone(), rows)]),
                    &support::layout(),
                )
                .expect("tick");
            observed.extend(out.into_iter().filter_map(|e| {
                match e.record().open::<RulesRecord>().map(Result::unwrap) {
                    Some(RulesRecord::RuleResult(r)) if r.final_result => Some(r.event_time),
                    _ => None,
                }
            }));
        }
        assert_eq!(observed, vec![3000], "{trigger}");
    }
}

#[path = "support/cut.rs"]
mod cut;
#[tokio::test(flavor = "multi_thread")]
async fn advance_retry_uses_the_durable_prefix_head() {
    use kyubi_core::{Limit, LogStore, RowReader, testing::InMemoryLogStore};
    use kyubi_rules_engine::host;
    use std::sync::Arc;
    let mut raw = InMemoryLogStore::new(support::log(LogKind::Raw));
    raw.append(vec![support::snapshot(), support::reading(1000, 20)])
        .await
        .expect("raw");
    let readers = host::Readers::from([(
        support::log(LogKind::Raw),
        Arc::new(raw) as Arc<dyn RowReader>,
    )]);
    let tick = Tick {
        event_time: 1000,
        positions: vec![Position {
            log: support::log(LogKind::Raw),
            seq: 2,
        }],
    };
    let page = Limit::new(10000).expect("page");
    let model = Arc::new(support::layout());
    let expected = host::replay(
        support::engine(),
        std::slice::from_ref(&tick),
        &readers,
        model.clone(),
        page,
    )
    .await
    .expect("reference")
    .records;
    assert!(expected.len() > 1);
    for count in 1..expected.len() {
        let mut writer = cut::Cut {
            read_floor: 1,
            store: InMemoryLogStore::new(support::log(LogKind::Rules)),
            remaining: Some(count),
            hang: false,
            partial: None,
        };
        let mut engine = support::engine();
        assert!(
            host::advance(
                &mut engine,
                tick.clone(),
                &readers,
                &mut writer,
                model.clone(),
                page
            )
            .await
            .is_err()
        );
        assert!(engine.head().is_none());
        assert_eq!(
            writer
                .store
                .rows_since(None, page)
                .await
                .expect("prefix")
                .len(),
            count
        );
        let actual = host::advance(
            &mut engine,
            tick.clone(),
            &readers,
            &mut writer,
            model.clone(),
            page,
        )
        .await
        .expect("retry");
        assert_eq!(actual, expected);
        assert_eq!(
            writer.store.rows_since(None, page).await.expect("sealed"),
            expected
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn derived_replay_merges_source_heads_in_event_time_order() {
    use kyubi_core::{EdgeId, Hash32, LogId};
    use kyubi_rules_contract::rules::SiteId;
    use kyubi_rules_engine::{host, plan::Plan, runtime::Engine};
    let pack = support::pack();
    let policy = support::policy();
    let rule = support::rule()
        .replace("windows:\n  sample: {span: 2s, ends_at: tick 2s}\n", "")
        .replace(
            "when: [{on_change: [x]}, {every: 2s}]",
            "when: [{on_change: [x]}]",
        )
        .replace("late_up_to: 2s", "late_up_to: 0s");
    let plan =
        Plan::check(&rule, &support::binding(), &pack, &policy, BTreeMap::new()).expect("plan");
    let engine = Engine::new(
        SiteId::new("site-a").expect("site"),
        support::log(LogKind::Rules),
        vec![plan],
        pack,
        policy,
        Hash32::from_bytes([0; 32]),
    )
    .expect("engine");
    let mut a = Chain::new(support::log(LogKind::Raw));
    let mut b = Chain::new(LogId {
        edge: EdgeId::new("edge-b").expect("edge"),
        kind: LogKind::Raw,
    });
    let rows = BTreeMap::from([
        (
            a.log().clone(),
            vec![
                a.append(support::snapshot()).expect("context"),
                a.append(support::reading(1000, 11)).expect("a1"),
                a.append(support::reading(4000, 14)).expect("a2"),
            ],
        ),
        (
            b.log().clone(),
            vec![
                b.append(support::reading(2000, 12)).expect("b1"),
                b.append(support::reading(3000, 13)).expect("b2"),
            ],
        ),
    ]);
    let report = host::replay_derived(engine, rows, std::sync::Arc::new(support::layout()))
        .await
        .expect("derived replay");
    assert!(report.derived_time);
    let times = report
        .records
        .iter()
        .filter_map(
            |e| match e.record().open::<RulesRecord>().map(Result::unwrap) {
                Some(RulesRecord::Tick(t)) => Some(t.event_time),
                _ => None,
            },
        )
        .collect::<Vec<_>>();
    assert_eq!(times, [1000, 2000, 3000, 4000]);
    let values = report
        .records
        .iter()
        .filter_map(
            |e| match e.record().open::<RulesRecord>().map(Result::unwrap) {
                Some(RulesRecord::RuleResult(r)) if r.final_result => Some(r.value.clone()),
                _ => None,
            },
        )
        .collect::<Vec<_>>();
    assert_eq!(
        values,
        (11..=14)
            .map(|n| kyubi_rules_contract::rules::Value::Integer(n, "1".into()))
            .collect::<Vec<_>>()
    );
}

#[test]
fn mixed_actions_respect_individual_finality_in_both_orders() {
    use kyubi_core::Hash32;
    use kyubi_rules_contract::rules::{IncidentKind, SiteId};
    use kyubi_rules_engine::{plan::Plan, runtime::Engine};
    for final_first in [false, true] {
        for reverse in [false, true] {
            let early = "  - {name: note, on: enter, do: {notify: {target: console}}, valid_for: 10s, act: early, cooldown: 30s}\n";
            let final_action = "  - {name: ticket, on: enter, do: {create_ticket: {target: cmms}}, valid_for: 10s, cooldown: 30s}\n";
            let text = support::rule().replace(
                "  - {name: note, on: enter, do: {notify: {target: console}}, valid_for: 10s}\n",
                &if final_first {
                    format!("{final_action}{early}")
                } else {
                    format!("{early}{final_action}")
                },
            );
            let policy = support::policy();
            let pack = support::pack();
            let plan = Plan::check(&text, &support::binding(), &pack, &policy, BTreeMap::new())
                .expect("early plan");
            let mut engine = Engine::new(
                SiteId::new("site-a").expect("site"),
                support::log(LogKind::Rules),
                vec![plan],
                pack,
                policy,
                Hash32::from_bytes([0; 32]),
            )
            .expect("engine");
            let mut raw = Chain::new(support::log(LogKind::Raw));
            let mut all = Vec::new();
            for now in (1000..=4000).step_by(1000) {
                let mut input = Vec::new();
                if now == 1000 {
                    input.push(raw.append(support::snapshot()).expect("snapshot"));
                    input.push(raw.append(support::reading(1000, 20)).expect("reading"));
                }
                if now == 3000 && reverse {
                    let mut record = support::reading(1500, 5);
                    if let Record::RawPayload(r) = &mut record {
                        r.t_wall = kyubi_core::TimestampMs::new(now);
                    }
                    input.push(raw.append(record).expect("correction"));
                }
                let before = all.len();
                all.extend(
                    engine
                        .tick(
                            Tick {
                                event_time: now,
                                positions: vec![Position {
                                    log: raw.log().clone(),
                                    seq: if now >= 3000 && reverse { 3 } else { 2 },
                                }],
                            },
                            BTreeMap::from([(raw.log().clone(), input)]),
                            &support::layout(),
                        )
                        .expect("tick"),
                );
                if now < 4000 {
                    assert!(!all[before..].iter().any(|e| matches!(e.record().open::<RulesRecord>().map(Result::unwrap), Some(RulesRecord::ActionRequest(a)) if a.action == "ticket")));
                }
            }
            let incidents = all
                .iter()
                .filter_map(|e| {
                    if let Some(RulesRecord::IncidentEvent(i)) =
                        e.record().open::<RulesRecord>().map(Result::unwrap)
                    {
                        Some(i)
                    } else {
                        None
                    }
                })
                .collect::<Vec<_>>();
            assert_eq!(incidents.len(), 2);
            assert_eq!(incidents[0].event, IncidentKind::Enter);
            assert_eq!(
                incidents[1].event,
                if reverse {
                    IncidentKind::Retracted
                } else {
                    IncidentKind::Confirmed
                }
            );
            assert_eq!(incidents[0].incident_key, incidents[1].incident_key);
            assert_eq!(
                all.iter()
                    .filter(|e| matches!(
                        e.record().open::<RulesRecord>().map(Result::unwrap),
                        Some(RulesRecord::ActionRequest(_))
                    ))
                    .count(),
                if reverse { 1 } else { 2 }
            );
            assert_eq!(
                all.iter()
                    .filter(|e| matches!(
                        e.record().open::<RulesRecord>().map(Result::unwrap),
                        Some(RulesRecord::ActionRetraction(_))
                    ))
                    .count(),
                if reverse { 1 } else { 0 }
            );
        }
    }
}

#[test]
fn action_suppression_never_claims_healthy_recovery() {
    use kyubi_core::Hash32;
    use kyubi_rules_contract::rules::{HealthState, SiteId};
    use kyubi_rules_engine::{plan::Plan, runtime::Engine};
    for state in [
        HealthState::ActionCooldown,
        HealthState::ActionBudget,
        HealthState::ActionExpired,
    ] {
        let mut policy = support::policy();
        let mut text = support::rule().replace("kind: flag", "kind: event");
        match state {
            HealthState::ActionCooldown => {
                text = text.replace("valid_for: 10s", "valid_for: 10s, cooldown: 60s")
            }
            HealthState::ActionBudget => policy.actions_per_interval = 1,
            HealthState::ActionExpired => text = text.replace("valid_for: 10s", "valid_for: 2s"),
            _ => unreachable!(),
        }
        let pack = support::pack();
        let plan =
            Plan::check(&text, &support::binding(), &pack, &policy, BTreeMap::new()).expect("plan");
        let mut engine = Engine::new(
            SiteId::new("site-a").expect("site"),
            support::log(LogKind::Rules),
            vec![plan],
            pack,
            policy,
            Hash32::from_bytes([0; 32]),
        )
        .expect("engine");
        let mut raw = Chain::new(support::log(LogKind::Raw));
        let source = vec![
            raw.append(support::snapshot()).expect("context"),
            raw.append(support::reading(1000, 20)).expect("value"),
        ];
        let mut all = Vec::new();
        for at in [1000, 5000, 7000] {
            all.extend(
                engine
                    .tick(
                        Tick {
                            event_time: at,
                            positions: vec![Position {
                                log: raw.log().clone(),
                                seq: 2,
                            }],
                        },
                        if at == 1000 {
                            BTreeMap::from([(raw.log().clone(), source.clone())])
                        } else {
                            BTreeMap::new()
                        },
                        &support::layout(),
                    )
                    .expect("tick"),
            );
        }
        assert!(all.iter().any(|e| matches!(e.record().open::<RulesRecord>().map(Result::unwrap), Some(RulesRecord::RuleHealth(h)) if h.state == state)), "{state:?}");
        assert!(!all.iter().any(|e| matches!(e.record().open::<RulesRecord>().map(Result::unwrap), Some(RulesRecord::RuleHealth(h)) if h.state == HealthState::Ok)));
        for e in all {
            assert_eq!(
                kyubi_core::Envelope::decode(&e.to_bytes()).expect("roundtrip"),
                e
            );
        }
    }
}

#[test]
fn resource_overruns_degrade_rules_without_stopping_ticks() {
    use kyubi_core::Hash32;
    use kyubi_rules_contract::rules::{HealthState, ResultTruth, SiteId, Value};
    use kyubi_rules_engine::{plan::Plan, runtime::Engine};
    for checkpoint in [false, true] {
        let pack = support::pack();
        let mut policy = support::policy();
        let plans = [
            support::rule(),
            support::rule()
                .replace("test-rule", "independent")
                .replace("measure: quantity", "measure: other")
                .replace(
                    "condition: 'x > 10', value: 'last(x)'",
                    "condition: 'true', value: '1'",
                ),
        ]
        .into_iter()
        .map(|rule| {
            let binding = if rule.contains("id: independent") {
                support::binding().replace("test-rule", "independent")
            } else {
                support::binding()
            };
            Plan::check(&rule, &binding, &pack, &policy, BTreeMap::new()).expect("admitted plan")
        })
        .collect();
        if checkpoint {
            policy.checkpoint_bytes = 100;
        } else {
            policy.samples_per_rule = 2;
        }
        let mut engine = Engine::new(
            SiteId::new("site-a").expect("site"),
            support::log(LogKind::Rules),
            plans,
            pack,
            policy,
            Hash32::from_bytes([0; 32]),
        )
        .expect("engine");
        let mut raw = Chain::new(support::log(LogKind::Raw));
        let mut all = Vec::new();
        let mut seq = 0;
        for at in (1000..=16000).step_by(1000) {
            let mut rows = Vec::new();
            if at == 1000 {
                rows.push(raw.append(support::snapshot()).expect("context"));
            }
            if at <= 4000 {
                rows.push(raw.append(support::reading(at, 20)).expect("reading"));
            }
            if let Some(last) = rows.last() {
                seq = last.id().get();
            }
            all.extend(
                engine
                    .tick(
                        Tick {
                            event_time: at,
                            positions: vec![Position {
                                log: raw.log().clone(),
                                seq,
                            }],
                        },
                        BTreeMap::from([(raw.log().clone(), rows)]),
                        &support::layout(),
                    )
                    .expect("site keeps ticking"),
            );
        }
        let cause = if checkpoint {
            "checkpoint_bytes"
        } else {
            "capacity"
        };
        assert_eq!(all.iter().filter(|e| matches!(e.record().open::<RulesRecord>().map(Result::unwrap), Some(RulesRecord::RuleHealth(h))
            if h.rule_id.as_str() == "test-rule" && h.state == HealthState::InputsUnavailable && h.detail.contains(cause))).count(), 1);
        assert!(all.iter().any(|e| matches!(e.record().open::<RulesRecord>().map(Result::unwrap), Some(RulesRecord::RuleResult(r))
            if r.rule_id.as_str() == "test-rule" && r.event_time >= 10000 && r.truth == ResultTruth::Unknown && r.value == Value::Unknown)));
        if !checkpoint {
            assert!(all.iter().any(|e| matches!(e.record().open::<RulesRecord>().map(Result::unwrap), Some(RulesRecord::RuleResult(r))
                if r.rule_id.as_str() == "independent" && r.event_time >= 10000 && r.truth == ResultTruth::True)));
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn recovery_streams_from_latest_checkpoint_with_a_small_transaction_budget() {
    use kyubi_core::{Hash32, Limit, LogStore, RowReader, testing::InMemoryLogStore};
    use kyubi_rules_contract::rules::SiteId;
    use kyubi_rules_engine::{host, plan::Plan, runtime::Engine};
    use std::sync::Arc;
    let new_engine = || {
        let pack = support::pack();
        let mut policy = support::policy();
        policy.output_records_per_tick = 32;
        let plan = Plan::check(
            &support::rule(),
            &support::binding(),
            &pack,
            &policy,
            BTreeMap::new(),
        )
        .expect("plan");
        Engine::new(
            SiteId::new("site-a").expect("site"),
            support::log(LogKind::Rules),
            vec![plan],
            pack,
            policy,
            Hash32::from_bytes([0; 32]),
        )
        .expect("engine")
    };
    let mut raw = InMemoryLogStore::new(support::log(LogKind::Raw));
    let input = raw
        .append(vec![support::snapshot(), support::reading(1000, 20)])
        .await
        .expect("raw");
    let readers = host::Readers::from([(
        support::log(LogKind::Raw),
        Arc::new(raw) as Arc<dyn RowReader>,
    )]);
    let mut writer = cut::Cut {
        store: InMemoryLogStore::new(support::log(LogKind::Rules)),
        read_floor: 1,
        remaining: None,
        hang: false,
        partial: None,
    };
    let mut live = new_engine();
    let mut latest_tick = 0;
    for time in (1000..=1000000).step_by(1000) {
        let out = live
            .tick(
                Tick {
                    event_time: time,
                    positions: vec![Position {
                        log: support::log(LogKind::Raw),
                        seq: 2,
                    }],
                },
                if time == 1000 {
                    BTreeMap::from([(support::log(LogKind::Raw), input.clone())])
                } else {
                    BTreeMap::new()
                },
                &support::layout(),
            )
            .expect("tick");
        latest_tick = out[0].id().get();
        writer
            .append(out.into_iter().map(|e| e.record().clone()).collect())
            .await
            .expect("seal");
    }
    assert!(latest_tick > 1000);
    writer.read_floor = latest_tick - 3; // One page may start just before the last tick.
    let mut restored = new_engine();
    host::recover(
        &mut restored,
        &readers,
        &mut writer,
        Arc::new(support::layout()),
        Limit::new(4).expect("page"),
    )
    .await
    .expect("bounded checkpoint recovery");
    let next = Tick {
        event_time: 1001000,
        positions: vec![Position {
            log: support::log(LogKind::Raw),
            seq: 2,
        }],
    };
    assert_eq!(
        restored
            .tick(next.clone(), BTreeMap::new(), &support::layout())
            .expect("restored"),
        live.tick(next, BTreeMap::new(), &support::layout())
            .expect("live")
    );
}

#[test]
fn sealed_runtime_settings_activate_at_their_effective_tick_and_survive_restore() {
    use kyubi_rules_contract::rules::{Setting, SettingsRevision, SiteId, Value, settings_digest};
    let mut engine = support::engine();
    let mut replay = support::engine();
    let mut raw = Chain::new(support::log(LogKind::Raw));
    let mut defs = Chain::new(support::log(LogKind::Definitions));
    let entries = [
        ("checkpoint_bytes", 1_000_000, ""),
        ("checkpoint_interval", 2, "s"),
        ("input_rate.test-rule.x", 2, ""),
        ("max_source_skew", 1, "s"),
        ("rule_state_budget", 2_000_000, ""),
        ("tick_interval", 2, "s"),
    ]
    .into_iter()
    .map(|(name, n, unit)| Setting {
        name: name.into(),
        value: Value::Integer(n, unit.into()),
        effective_from: 3000,
    })
    .collect::<Vec<_>>();
    let revision = defs
        .append(
            RulesRecord::SettingsRevision(SettingsRevision {
                site: SiteId::new("site-a").expect("site"),
                previous: None,
                digest: settings_digest(&entries).expect("digest"),
                entries,
                author: "test".into(),
                reason: "runtime bounds".into(),
            })
            .into_record()
            .expect("revision"),
        )
        .expect("seal");
    let source = vec![
        raw.append(support::snapshot()).expect("context"),
        raw.append(support::reading(1000, 20)).expect("reading"),
    ];
    let evidence = source
        .iter()
        .map(|e| ((raw.log().clone(), e.id()), e.clone()))
        .chain(std::iter::once((
            (defs.log().clone(), revision.id()),
            revision.clone(),
        )))
        .collect();
    for time in [1000, 2000, 3000, 4000, 6000] {
        let tick = Tick {
            event_time: time,
            positions: vec![
                Position {
                    log: raw.log().clone(),
                    seq: 2,
                },
                Position {
                    log: defs.log().clone(),
                    seq: 1,
                },
            ],
        };
        let rows = if time == 1000 {
            BTreeMap::from([
                (raw.log().clone(), source.clone()),
                (defs.log().clone(), vec![revision.clone()]),
            ])
        } else {
            BTreeMap::new()
        };
        let output = engine
            .tick(tick.clone(), rows.clone(), &support::layout())
            .expect("live");
        let actual = replay.tick(tick, rows, &support::layout()).expect("replay");
        assert!(output == actual, "continuation differs at {time}");
        if time < 3000 {
            assert_eq!(engine.policy().tick_interval, 1000);
        } else {
            assert_eq!(engine.policy().tick_interval, 2000);
            assert_eq!(engine.policy().checkpoint_interval, 2000);
            assert_eq!(engine.policy().checkpoint_bytes, 1_000_000);
            assert_eq!(engine.policy().rule_state_budget, 2_000_000);
            assert_eq!(engine.policy().max_source_skew, 1000);
            assert_eq!(engine.policy().input_rates.get("test-rule.x"), Some(&2));
        }
        if time == 4000 {
            let checkpoints = output
                .into_iter()
                .filter(|e| {
                    matches!(
                        e.record().open::<RulesRecord>().map(Result::unwrap),
                        Some(RulesRecord::RuleCheckpoint(_))
                    )
                })
                .collect::<Vec<_>>();
            assert_eq!(checkpoints.len(), 1);
            replay = support::engine();
            replay
                .restore(&checkpoints, &evidence)
                .expect("restore effective policy");
            assert_eq!(replay.policy(), engine.policy());
        }
    }
    let mut policy = support::policy();
    policy.input_rates.insert("test-rule.x".into(), 1_000_000);
    assert!(
        kyubi_rules_engine::plan::Plan::check(
            &support::rule(),
            &support::binding(),
            &support::pack(),
            &policy,
            BTreeMap::new()
        )
        .is_err()
    );
    assert!(
        kyubi_rules_engine::plan::Plan::check(
            &support::rule().replace("test-rule", "other"),
            &support::binding().replace("test-rule", "other"),
            &support::pack(),
            &policy,
            BTreeMap::new()
        )
        .is_ok()
    );
}

#[test]
fn initial_cycles_do_not_prevent_independent_rules_from_starting() {
    use kyubi_core::Hash32;
    use kyubi_rules_contract::rules::{HealthState, SiteId};
    use kyubi_rules_engine::{plan::Plan, runtime::Engine};
    let policy = support::policy();
    let pack = support::pack();
    let plans = [
        ("cycle-a", Some("cycle-b")),
        ("cycle-b", Some("cycle-a")),
        ("independent", None),
    ]
    .into_iter()
    .map(|(id, parent)| {
        let mut text = support::rule().replace("test-rule", id);
        if let Some(parent) = parent {
            text = text.replace(
                "of: this",
                &format!("of: {{result: {parent}, instance: this}}"),
            );
        }
        Plan::check(
            &text,
            &support::binding().replace("test-rule", id),
            &pack,
            &policy,
            BTreeMap::new(),
        )
        .expect("plan")
    })
    .collect();
    let mut engine = Engine::new(
        SiteId::new("site-a").expect("site"),
        support::log(LogKind::Rules),
        plans,
        pack,
        policy,
        Hash32::from_bytes([0; 32]),
    )
    .expect("site starts despite cyclic components");
    let mut raw = Chain::new(support::log(LogKind::Raw));
    let rows = vec![
        raw.append(support::snapshot()).expect("context"),
        raw.append(support::reading(1000, 20)).expect("reading"),
    ];
    let out = engine
        .tick(
            Tick {
                event_time: 1000,
                positions: vec![Position {
                    log: raw.log().clone(),
                    seq: 2,
                }],
            },
            BTreeMap::from([(raw.log().clone(), rows)]),
            &support::layout(),
        )
        .expect("tick");
    assert_eq!(out.iter().filter(|e| matches!(e.record().open::<RulesRecord>().map(Result::unwrap), Some(RulesRecord::RuleHealth(h)) if h.state == HealthState::Refused)).count(), 2);
    assert!(out.iter().any(|e| matches!(e.record().open::<RulesRecord>().map(Result::unwrap), Some(RulesRecord::RuleResult(r)) if r.rule_id.as_str() == "independent")));
}
