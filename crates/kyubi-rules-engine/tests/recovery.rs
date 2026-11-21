//! Unreadable checkpoints recover evidence without inventing state.
#![expect(clippy::expect_used, reason = "fixtures name their failures")]
#[expect(dead_code, reason = "this fixture uses its own hysteresis engine")]
mod support;
use kyubi_core::{
    Chain, Hash32, Limit, LogKind, LogStore, Record, RowReader, testing::InMemoryLogStore,
};
use kyubi_rules_contract::rules::{Bytes, Position, ResultTruth, RulesRecord, SiteId, Tick};
use kyubi_rules_engine::{host, plan::Plan, runtime::Engine};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, sync::Arc};
fn engine() -> Engine {
    let mut policy = support::policy();
    policy.input_records_per_tick = 8;
    let pack = support::pack();
    let rule = support::rule()
        .replace(
            "when: [{on_change: [x]}, {every: 2s}]",
            "when: [{hysteresis: {on: 'x > 20', off: 'x < 5'}}]",
        )
        .replace("valid_for: 10s}", "valid_for: 10s, cooldown: 30s}");
    let plan =
        Plan::check(&rule, &support::binding(), &pack, &policy, BTreeMap::new()).expect("plan");
    Engine::new(
        SiteId::new("site-a").expect("site"),
        support::log(LogKind::Rules),
        vec![
            plan,
            Plan::check(
                &rule.replace("test-rule", "other-rule"),
                &support::binding().replace("test-rule", "other-rule"),
                &pack,
                &policy,
                BTreeMap::new(),
            )
            .expect("second plan"),
        ],
        pack,
        policy,
        Hash32::from_bytes([0; 32]),
    )
    .expect("engine")
}
#[tokio::test(flavor = "multi_thread")]
async fn unreadable_checkpoint_keeps_latch_and_cooldown_unknown_until_proved() {
    let raw_log = support::log(LogKind::Raw);
    let rules_log = support::log(LogKind::Rules);
    let mut raw = InMemoryLogStore::new(raw_log.clone());
    let mut input = vec![support::snapshot(), support::reading(1000, 25)];
    input.extend(
        (2000..=25000)
            .step_by(1000)
            .map(|at| support::reading(at, 25)),
    );
    input.extend([
        support::reading(50000, 15),
        support::reading(62000, 26),
        support::reading(64000, 2),
        support::reading(68000, 26),
    ]);
    let source = raw.append(input).await.expect("source");
    // More historical rows than the read budget: unbounded rewind would refuse.
    let position_at = |now| {
        source
            .iter()
            .take_while(|e| match e.record() {
                Record::RawPayload(r) => r.t_wall.get() <= now,
                _ => true,
            })
            .count()
    };
    let readers = host::Readers::from([(raw_log.clone(), Arc::new(raw) as Arc<dyn RowReader>)]);
    let mut live = engine();
    let mut prefix = Chain::new(rules_log.clone());
    let mut records = Vec::new();
    let mut merged = 0;
    for now in (1000..=60000).step_by(1000) {
        let end = position_at(now);
        let rows = source[merged..end].to_vec();
        merged = end;
        let output = live
            .tick(
                Tick {
                    event_time: now,
                    positions: vec![Position {
                        log: raw_log.clone(),
                        seq: merged as u64,
                    }],
                },
                BTreeMap::from([(raw_log.clone(), rows)]),
                &support::layout(),
            )
            .expect("live");
        for e in output {
            let mut record = e.record().clone();
            if now == 60000
                && let Some(RulesRecord::RuleCheckpoint(mut c)) =
                    record.open::<RulesRecord>().map(Result::unwrap)
            {
                c.state_format = u32::MAX;
                c.state = Bytes(vec![255, 0, 255]);
                c.state_digest = Hash32::from_bytes(Sha256::digest(&c.state.0).into());
                record = Record::of(&RulesRecord::RuleCheckpoint(c)).unwrap();
            }
            records.push(prefix.append(record).expect("sealed opaque state"));
        }
    }
    let mut writer = InMemoryLogStore::new(rules_log);
    writer
        .append(records.iter().map(|e| e.record().clone()).collect())
        .await
        .expect("prefix");
    let mut recovered = engine();
    let page = Limit::new(10000).expect("page");
    let model = Arc::new(support::layout());
    host::recover(&mut recovered, &readers, &mut writer, model.clone(), page)
        .await
        .expect("bounded rebuild");
    let all = writer.rows_since(None, page).await.expect("read");
    let rebuilt = &all[records.len()..];
    for detail in [
        "state rebuilt: hysteresis latch unknown after an unreadable checkpoint format",
        "state rebuilt: cooldown unknown after an unreadable checkpoint format",
    ] {
        assert_eq!(rebuilt.iter().filter(|e|matches!(e.record().open::<RulesRecord>().map(Result::unwrap), Some(RulesRecord::RuleHealth(h)) if h.detail==detail)).count(),2);
    }
    assert!(!rebuilt.iter().any(|e| matches!(
        e.record().open::<RulesRecord>().map(Result::unwrap),
        Some(RulesRecord::ActionRequest(_) | RulesRecord::IncidentEvent(_))
    )));
    // Every crash boundary in the rebuild itself must resume byte-for-byte,
    // including health notices and a partial multi-rule checkpoint group.
    for cut in records.len()..all.len() {
        let mut partial = InMemoryLogStore::new(support::log(LogKind::Rules));
        partial
            .append(all[..cut].iter().map(|e| e.record().clone()).collect())
            .await
            .expect("partial recovery seal");
        host::recover(&mut engine(), &readers, &mut partial, model.clone(), page)
            .await
            .expect("recover interrupted rebuild");
        assert_eq!(
            partial.rows_since(None, page).await.expect("read resumed"),
            all,
            "cut {cut}"
        );
    }
    // A second restart reads the new checkpoint and preserves the unknown markers.
    let mut again = engine();
    host::recover(&mut again, &readers, &mut writer, model.clone(), page)
        .await
        .expect("second restart");
    assert_eq!(writer.rows_since(None, page).await.expect("read"), all);
    for now in (61000..=70000).step_by(1000) {
        let seq = position_at(now) as u64;
        let out = host::advance(
            &mut again,
            Tick {
                event_time: now,
                positions: vec![Position {
                    log: raw_log.clone(),
                    seq,
                }],
            },
            &readers,
            &mut writer,
            model.clone(),
            page,
        )
        .await
        .expect("advance");
        assert!(
            !out.iter().any(|e| matches!(
                e.record().open::<RulesRecord>().map(Result::unwrap),
                Some(RulesRecord::ActionRequest(_))
            )),
            "unknown cooldown cannot authorize an action"
        );
        if now == 61000 {
            assert!(!out.iter().any(|e|matches!(e.record().open::<RulesRecord>().map(Result::unwrap), Some(RulesRecord::RuleResult(r)) if r.complete&&r.truth==ResultTruth::True)));
        }
        if now == 62000 {
            assert!(out.iter().any(|e|matches!(e.record().open::<RulesRecord>().map(Result::unwrap), Some(RulesRecord::RuleResult(r)) if r.complete&&r.truth==ResultTruth::True)));
        }
        if now == 66000 {
            assert!(out.iter().any(|e|matches!(e.record().open::<RulesRecord>().map(Result::unwrap), Some(RulesRecord::RuleResult(r)) if r.complete&&r.truth==ResultTruth::False)));
        }
    }
}
