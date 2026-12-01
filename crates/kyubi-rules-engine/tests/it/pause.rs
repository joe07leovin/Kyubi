//! A rule paused by a person (a RuleRunState in the definitions input) is not evaluated until
//! it is resumed; the pause is part of the engine's state, so a replay of the same inputs
//! pauses at the same tick.
#![expect(clippy::expect_used, reason = "fixtures name their failures")]
use crate::support;
use kyubi_core::{Chain, Envelope, LogKind};
use kyubi_rules_contract::rules::{Position, RuleId, RuleRunState, RulesRecord, Tick};
use std::collections::BTreeMap;

fn results(out: &[Envelope]) -> usize {
    out.iter()
        .filter(|e| {
            matches!(
                e.record().open::<RulesRecord>(),
                Some(Ok(RulesRecord::RuleResult(_)))
            )
        })
        .count()
}

fn run_state(paused: bool, at_ms: i64) -> kyubi_core::Record {
    RulesRecord::RuleRunState(RuleRunState {
        rule_id: RuleId::new("test-rule").expect("id"),
        running: 1,
        paused,
        by: "operator".into(),
        reason: if paused { "pause" } else { "resume" }.into(),
        at_ms,
    })
    .into_record()
    .expect("run state")
}

/// Results per tick over: a reading, a pause, a reading, a resume, a reading.
fn run() -> Vec<usize> {
    let mut engine = support::engine();
    let model = support::layout();
    let raw_log = support::log(LogKind::Raw);
    let def_log = support::log(LogKind::Definitions);
    let mut raw = Chain::new(raw_log.clone());
    let mut defs = Chain::new(def_log.clone());
    let mut counts = Vec::new();
    let context = raw.append(support::snapshot()).expect("context");
    let steps: Vec<(i64, Vec<Envelope>, Vec<Envelope>)> = vec![
        (
            1000,
            vec![context, raw.append(support::reading(1000, 20)).expect("r")],
            vec![],
        ),
        (
            2000,
            vec![],
            vec![defs.append(run_state(true, 1500)).expect("pause")],
        ),
        (
            3000,
            vec![raw.append(support::reading(3000, 30)).expect("r")],
            vec![],
        ),
        (
            4000,
            vec![],
            vec![defs.append(run_state(false, 3500)).expect("resume")],
        ),
        (
            5000,
            vec![raw.append(support::reading(5000, 40)).expect("r")],
            vec![],
        ),
    ];
    let (mut raw_seq, mut def_seq) = (0, 0);
    for (now, raw_rows, def_rows) in steps {
        raw_seq += raw_rows.len() as u64;
        def_seq += def_rows.len() as u64;
        let mut positions = vec![Position {
            log: raw_log.clone(),
            seq: raw_seq,
        }];
        let mut rows = BTreeMap::from([(raw_log.clone(), raw_rows)]);
        if def_seq > 0 {
            positions.push(Position {
                log: def_log.clone(),
                seq: def_seq,
            });
            rows.insert(def_log.clone(), def_rows);
        }
        let out = engine
            .tick(
                Tick {
                    event_time: now,
                    positions,
                },
                rows,
                &model,
            )
            .expect("tick");
        counts.push(results(&out));
    }
    counts
}

#[test]
fn a_paused_rule_is_not_evaluated_until_it_is_resumed_and_replay_agrees() {
    let counts = run();
    assert!(counts[0] > 0, "{counts:?}");
    assert_eq!(counts[2], 0, "paused: {counts:?}");
    assert!(counts[4] > 0, "resumed: {counts:?}");
    assert_eq!(run(), counts);
}
