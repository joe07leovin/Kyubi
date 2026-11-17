//! Unreadable checkpoints recover evidence without inventing state.
#![expect(clippy::expect_used, reason = "fixtures name their failures")]
#[expect(dead_code, reason = "this fixture uses its own hysteresis engine")]
mod support;
use kyubi_core::{
    Chain, Hash32, Limit, LogKind, LogStore, Record, RowReader,
    rules::{Bytes, Position, ResultTruth, RulesRecord, SiteId, Tick},
    testing::InMemoryLogStore,
};
use kyubi_rules_engine::{host, plan::Plan, runtime::Engine};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, sync::Arc};
fn engine() -> Engine {
    let policy = support::policy();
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
        vec![plan],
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
    let source = raw
        .append(vec![
            support::snapshot(),
            support::reading(1000, 25),
            support::reading(50000, 15),
            support::reading(62000, 26),
            support::reading(64000, 2),
            support::reading(68000, 26),
        ])
        .await
        .expect("source");
    let readers = host::Readers::from([(raw_log.clone(), Arc::new(raw) as Arc<dyn RowReader>)]);
    let mut live = engine();
    let mut prefix = Chain::new(rules_log.clone());
    let mut records = Vec::new();
    for now in (1000..=60000).step_by(1000) {
        let rows = if now == 1000 {
            source[..2].to_vec()
        } else if now == 50000 {
            vec![source[2].clone()]
        } else {
            Vec::new()
        };
        let output = live
            .tick(
                Tick {
                    event_time: now,
                    positions: vec![Position {
                        log: raw_log.clone(),
                        seq: if now < 50000 { 2 } else { 3 },
                    }],
                },
                BTreeMap::from([(raw_log.clone(), rows)]),
                &support::layout(),
            )
            .expect("live");
        for e in output {
            let mut record = e.record().clone();
            if now == 60000
                && let Record::Rules(RulesRecord::RuleCheckpoint(c)) = &mut record
            {
                c.state_format = u32::MAX;
                c.state = Bytes(vec![255, 0, 255]);
                c.state_digest = Hash32::from_bytes(Sha256::digest(&c.state.0).into());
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
    host::recover(
        &mut recovered,
        &records,
        &readers,
        &mut writer,
        model.clone(),
        page,
    )
    .await
    .expect("bounded rebuild");
    let all = writer.rows_since(None, page).await.expect("read");
    let rebuilt = &all[records.len()..];
    for detail in [
        "state rebuilt: hysteresis latch unknown after an unreadable checkpoint format",
        "state rebuilt: cooldown unknown after an unreadable checkpoint format",
    ] {
        assert_eq!(rebuilt.iter().filter(|e|matches!(e.record(),Record::Rules(RulesRecord::RuleHealth(h)) if h.detail==detail)).count(),1);
    }
    assert!(!rebuilt.iter().any(|e| matches!(
        e.record(),
        Record::Rules(RulesRecord::ActionRequest(_) | RulesRecord::IncidentEvent(_))
    )));
    // A second restart reads the new checkpoint and preserves the unknown markers.
    let mut again = engine();
    host::recover(&mut again, &all, &readers, &mut writer, model.clone(), page)
        .await
        .expect("second restart");
    assert_eq!(writer.rows_since(None, page).await.expect("read"), all);
    for now in (61000..=70000).step_by(1000) {
        let seq = if now < 62000 {
            3
        } else if now < 64000 {
            4
        } else if now < 68000 {
            5
        } else {
            6
        };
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
            !out.iter()
                .any(|e| matches!(e.record(), Record::Rules(RulesRecord::ActionRequest(_)))),
            "unknown cooldown cannot authorize an action"
        );
        if now == 61000 {
            assert!(!out.iter().any(|e|matches!(e.record(),Record::Rules(RulesRecord::RuleResult(r)) if r.complete&&r.truth==ResultTruth::True)));
        }
        if now == 62000 {
            assert!(out.iter().any(|e|matches!(e.record(),Record::Rules(RulesRecord::RuleResult(r)) if r.complete&&r.truth==ResultTruth::True)));
        }
        if now == 66000 {
            assert!(out.iter().any(|e|matches!(e.record(),Record::Rules(RulesRecord::RuleResult(r)) if r.complete&&r.truth==ResultTruth::False)));
        }
    }
}
