//! Result by exception: the result of every rule at every second, rebuilt as "last value"
//! from the sealed changes (and from a checkpoint forward), equals what the engine sealed
//! before result-by-exception (tests/fixtures/exception.expected, recorded from that engine).
#![expect(clippy::expect_used, reason = "fixtures name their failures")]
#[path = "support/measured.rs"]
#[expect(dead_code, reason = "this case uses part of the shared captured model")]
mod measured;
#[expect(
    dead_code,
    reason = "this case builds its own captured model and plans"
)]
mod support;
use kyubi_core::{Chain, DataGap, Envelope, GapCause, Hash32, LogKind, Record, TimestampMs};
use kyubi_rules_contract::rules::{InstanceKey, Position, RulesRecord, SiteId, Tick};
use kyubi_rules_engine::{plan::Plan, runtime::Engine};
use std::collections::BTreeMap;

const POINTS: usize = 40;
const GROUPS: usize = 2;
const SECONDS: i64 = 150;

fn rules() -> Vec<(String, String)> {
    let shapes = [
        (
            "now",
            "inputs:\n  x: {of: this, measure: quantity, unit: '1', quality: good, hold_up_to: 3s}\nwhen: [{on_change: [x]}]\nlate_up_to: 0s\nresult: {name: now, kind: value, value: 'last(x)'}\n",
        ),
        (
            "high",
            "inputs:\n  x: {of: this, measure: quantity, unit: '1', quality: good, hold_up_to: 3s}\nwhen: [{on_change: [x]}]\nlate_up_to: 0s\nresult: {name: high, kind: flag, condition: 'x > 50', value: 'last(x)'}\nactions:\n  - {name: note, on: enter, do: {notify: {target: console}}, valid_for: 10s}\n",
        ),
        (
            "mean",
            "inputs:\n  x: {of: this, measure: quantity, unit: '1', quality: good, hold_up_to: 3s}\nwindows:\n  w: {span: 5s, ends_at: tick 5s}\nwhen: [{on_change: [x]}, {every: 5s}]\nlate_up_to: 2s\nresult: {name: mean, kind: value, value: 'mean(x, window.w)'}\n",
        ),
        (
            "early",
            "inputs:\n  x: {of: this, measure: quantity, unit: '1', quality: good, hold_up_to: 3s}\nwindows:\n  w: {span: 4s, ends_at: tick 2s}\nwhen: [{on_change: [x]}, {every: 2s}]\nlate_up_to: 1s\nresult: {name: early, kind: flag, condition: 'mean(x, window.w) > 50', value: 'mean(x, window.w)'}\nactions:\n  - {name: note, on: enter, do: {notify: {target: console}}, valid_for: 10s, act: early, cooldown: 10s}\n",
        ),
    ];
    let mut out = Vec::new();
    for group in 0..GROUPS {
        for (name, body) in shapes {
            let id = format!("{name}-{group}");
            out.push((
                format!(
                    "schema: kyubi.rule/v1\nid: {id}\nversion: 1\nabout: Exception\nowner: role:test\nscope: {{for_each: {{kind: group-{group}}}}}\n{body}tests: exception.test.yaml\n"
                ),
                support::binding().replace("test-rule", &id),
            ));
        }
    }
    out
}
fn engine(workers: usize) -> Engine {
    bounded(workers, support::policy().output_records_per_tick)
}
fn bounded(workers: usize, output: usize) -> Engine {
    let mut policy = support::policy();
    policy.evaluation_workers = workers;
    policy.output_records_per_tick = output;
    policy.instances_per_rule = POINTS;
    policy.checkpoint_interval = 30_000;
    let pack = support::pack();
    let plans = rules()
        .iter()
        .map(|(rule, binding)| {
            Plan::check(rule, binding, &pack, &policy, BTreeMap::new()).expect("admitted")
        })
        .collect();
    Engine::new(
        SiteId::new("site-a").expect("site"),
        support::log(LogKind::Rules),
        plans,
        pack,
        policy,
        Hash32::from_bytes([0; 32]),
    )
    .expect("engine")
}
/// Seeded source: polled points repeat their value every second, the others report only
/// on change; about 5 % change per second; one group of points falls silent, two points
/// arrive out of order (one after its window closed), one channel has a gap.
fn source(
    second: i64,
    values: &mut [i64],
    seed: &mut u64,
    captured: &measured::Captured,
) -> Vec<Record> {
    let mut rows = Vec::new();
    let wall = second * 1000 - 200;
    for (i, channel) in captured.channels.iter().enumerate() {
        *seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let roll = (*seed >> 33) as i64;
        if i % 10 == 3 && (40..60).contains(&second) {
            continue;
        }
        if i == 7 && second == 80 {
            rows.push(Record::DataGap(DataGap {
                channel: channel.id(),
                cause: GapCause::Disconnected,
                last_seen: TimestampMs::new(wall - 1000),
                detected_at: TimestampMs::new(wall),
                lost: None,
            }));
            continue;
        }
        if i == 7 && (81..83).contains(&second) {
            continue;
        }
        let changed = second == 1 || roll % 20 == 0;
        if changed {
            values[i] = (roll / 20) % 100;
        }
        let origin = if i == 5 && second % 17 == 0 {
            wall - 1500
        } else if i == 9 && second % 29 == 0 {
            wall - 6000
        } else {
            wall
        };
        if changed || i % 2 == 0 {
            rows.push(measured::reading(channel, wall, origin, values[i]));
        }
    }
    rows
}
/// Runs the scenario and returns each tick's sealed records.
fn run(workers: usize) -> Vec<Vec<Envelope>> {
    let captured = measured::captured(POINTS, GROUPS);
    let mut engine = engine(workers);
    let log = support::log(LogKind::Raw);
    let mut raw = Chain::new(log.clone());
    let mut values = vec![0; POINTS];
    let mut seed = 7u64;
    let mut seq = 0;
    let mut ticks = Vec::new();
    for second in 1..=SECONDS {
        let mut rows = Vec::new();
        if second == 1 {
            rows.push(raw.append(captured.snapshot.clone()).expect("snapshot"));
        }
        for record in source(second, &mut values, &mut seed, &captured) {
            rows.push(raw.append(record).expect("reading"));
        }
        if let Some(last) = rows.last() {
            seq = last.id().get();
        }
        ticks.push(
            engine
                .tick(
                    Tick {
                        event_time: second * 1000,
                        positions: vec![Position {
                            log: log.clone(),
                            seq,
                        }],
                    },
                    if rows.is_empty() {
                        BTreeMap::new()
                    } else {
                        BTreeMap::from([(log.clone(), rows)])
                    },
                    &captured.model,
                )
                .expect("tick"),
        );
    }
    ticks
}
type Last = BTreeMap<(String, String), String>;
fn instance(key: &InstanceKey) -> String {
    match key {
        InstanceKey::Thing(id) => id.clone(),
        InstanceKey::Across => "*".into(),
    }
}
/// Expected-file lines: per second, every slot whose last value changed, then every
/// incident, action, skip and health record in sealed order (revision numbers left out:
/// they count sealed revisions, which result-by-exception reduces).
fn lines(ticks: &[Vec<Envelope>], from: usize, mut last: Last) -> Vec<String> {
    let mut out = Vec::new();
    for (index, records) in ticks.iter().enumerate().skip(from) {
        let second = index + 1;
        let before = last.clone();
        let mut events = Vec::new();
        for envelope in records {
            let Some(record) = envelope.record().open::<RulesRecord>().map(Result::unwrap) else {
                continue;
            };
            match record {
                RulesRecord::RuleResult(r) => {
                    last.insert(
                        (r.rule_id.as_str().into(), instance(&r.instance)),
                        format!(
                            "{:?} {:?} complete={} {:?}",
                            r.truth, r.value, r.complete, r.quality
                        ),
                    );
                }
                RulesRecord::IncidentEvent(e) => {
                    let mut e = e.clone();
                    e.result_revision = 0;
                    events.push(format!("{second} {e:?}"));
                }
                RulesRecord::Tick(_) | RulesRecord::RuleCheckpoint(_) => {}
                other => events.push(format!("{second} {other:?}")),
            }
        }
        for (key, value) in &last {
            if before.get(key) != Some(value) {
                out.push(format!("{second} {} {} = {value}", key.0, key.1));
            }
        }
        out.extend(events);
    }
    out
}
#[test]
fn last_value_from_changes_matches_the_engine_that_sealed_every_result() {
    let ticks = run(1);
    let actual = lines(&ticks, 0, Last::new());
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/exception.expected"
    );
    if std::env::var_os("KYUBI_WRITE_EXPECTED").is_some() {
        std::fs::write(path, actual.join("\n") + "\n").expect("write expected");
    }
    if let Some(actual_path) = std::env::var_os("KYUBI_WRITE_ACTUAL") {
        std::fs::write(actual_path, actual.join("\n") + "\n").expect("write actual");
    }
    let expected = std::fs::read_to_string(path).expect("expected file");
    let expected = expected.lines().collect::<Vec<_>>();
    for (i, (a, e)) in actual.iter().zip(&expected).enumerate() {
        assert_eq!(a, e, "line {} differs", i + 1);
    }
    assert_eq!(actual.len(), expected.len(), "line count");
}
#[test]
fn workers_seal_the_same_bytes_as_the_serial_pass() {
    let serial = run(1);
    for workers in [2, 3, 8] {
        assert_eq!(run(workers), serial, "{workers} workers");
    }
}
/// Every point changes every tick; the output bound is a policy value. A tick that would
/// exceed it is refused before anything is sealed and leaves no trace: the source sends the
/// same readings in smaller ticks and the sealed bytes equal those of an engine that never
/// saw the refused tick. Nothing is dropped; the source is slowed.
#[test]
fn an_over_budget_tick_is_refused_whole_and_the_source_is_slowed() {
    let captured = measured::captured(POINTS, GROUPS);
    let log = support::log(LogKind::Raw);
    let mut raw = Chain::new(log.clone());
    let mut rows = vec![raw.append(captured.snapshot.clone()).expect("snapshot")];
    for (i, channel) in captured.channels.iter().enumerate() {
        rows.push(
            raw.append(measured::reading(channel, 800, 800, 60 + i as i64))
                .expect("reading"),
        );
    }
    let tick = |second: i64, upto: usize| Tick {
        event_time: second * 1000,
        positions: vec![Position {
            log: log.clone(),
            seq: rows[upto - 1].id().get(),
        }],
    };
    // The same readings in five smaller ticks.
    let parts = [0, 9, 17, 25, 33, rows.len()];
    let split = |engine: &mut Engine| {
        (1..parts.len())
            .map(|i| {
                engine
                    .tick(
                        tick(i as i64, parts[i]),
                        BTreeMap::from([(log.clone(), rows[parts[i - 1]..parts[i]].to_vec())]),
                        &captured.model,
                    )
                    .expect("bounded tick")
            })
            .collect::<Vec<_>>()
    };
    let whole = engine(1)
        .tick(
            tick(1, rows.len()),
            BTreeMap::from([(log.clone(), rows.clone())]),
            &captured.model,
        )
        .expect("unbounded whole tick")
        .len();
    let expected = split(&mut engine(1));
    let bound = expected.iter().map(Vec::len).max().expect("ticks");
    assert!(whole > bound, "the whole tick must exceed the bound");
    for workers in [1, 4] {
        let mut bounded = bounded(workers, bound);
        let refused = bounded.tick(
            tick(1, rows.len()),
            BTreeMap::from([(log.clone(), rows.clone())]),
            &captured.model,
        );
        assert!(
            matches!(&refused, Err(kyubi_rules_engine::runtime::Error::Evidence(e)) if e.contains("output_records_per_tick")),
            "{refused:?}"
        );
        assert!(bounded.head().is_none(), "nothing sealed");
        assert_eq!(split(&mut bounded), expected, "{workers} workers");
    }
}
/// A reader that starts from the checkpoints of one second (every slot's last result) and
/// applies only the results sealed after it sees the same result at every later second.
#[test]
fn last_value_from_a_checkpoint_forward_matches_the_full_history() {
    let ticks = run(1);
    let full = lines(&ticks, 0, Last::new());
    let expected = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/exception.expected"
    ))
    .expect("expected file");
    assert_eq!(full.join("\n") + "\n", expected);
    let mut births = 0;
    for second in [30usize, 60, 90, 120] {
        let mut last = Last::new();
        for envelope in &ticks[second - 1] {
            if let Some(RulesRecord::RuleCheckpoint(c)) =
                envelope.record().open::<RulesRecord>().map(Result::unwrap)
            {
                births += 1;
                for (key, l) in
                    kyubi_rules_engine::runtime::checkpoint::last_results(&c).expect("birth")
                {
                    last.insert(
                        (c.rule_id.as_str().into(), instance(&key)),
                        format!(
                            "{:?} {:?} complete={} {:?}",
                            l.truth, l.value, l.complete, l.quality
                        ),
                    );
                }
            }
        }
        let after = |line: &&String| {
            line.split(' ')
                .next()
                .and_then(|s| s.parse::<usize>().ok())
                .is_some_and(|s| s > second)
        };
        let from_birth = lines(&ticks, second, last);
        assert_eq!(
            from_birth.iter().filter(after).collect::<Vec<_>>(),
            full.iter().filter(after).collect::<Vec<_>>(),
            "from the checkpoint of second {second}"
        );
    }
    assert_eq!(
        births,
        4 * rules().len(),
        "one checkpoint per rule per interval"
    );
}
