//! Read tables (CQRS read side): a graph change mid-load rebuilds the tables and swaps them
//! in whole. Every result carries the graph version it was computed from (its `context`
//! as_of) and its value comes from the channels of that version only, never a mix.
#![expect(clippy::expect_used, reason = "fixtures name their failures")]
#[path = "support/measured.rs"]
#[expect(dead_code, reason = "this case uses part of the shared captured model")]
mod measured;
#[expect(
    dead_code,
    reason = "this case builds its own captured model and plans"
)]
mod support;
use kyubi_core::{Chain, Envelope, Hash32, LogKind};
use kyubi_rules_contract::rules::{InstanceKey, Position, RulesRecord, SiteId, Tick, Value};
use kyubi_rules_engine::{plan::Plan, runtime::Engine};
use std::collections::BTreeMap;

const POINTS: usize = 40;
const SWAP_SECOND: i64 = 11;

fn engine(workers: usize) -> Engine {
    let mut policy = support::policy();
    policy.instances_per_rule = POINTS;
    policy.evaluation_workers = workers;
    let pack = support::pack();
    let plans = (0..4)
        .map(|r| {
            let id = format!("now-{r}");
            let rule = format!(
                "schema: kyubi.rule/v1\nid: {id}\nversion: 1\nabout: Swap\nowner: role:test\nscope: {{for_each: {{kind: group-0}}}}\ninputs:\n  x: {{of: this, measure: quantity, unit: '1', quality: good, hold_up_to: 3s}}\nwhen: [{{on_change: [x]}}]\nlate_up_to: 0s\nresult: {{name: now, kind: value, value: 'last(x)'}}\ntests: swap.test.yaml\n"
            );
            Plan::check(
                &rule,
                &support::binding().replace("test-rule", &id),
                &pack,
                &policy,
                BTreeMap::new(),
            )
            .expect("admitted")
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

/// Runs 20 seconds; in second 11 the new graph version arrives between two halves of the
/// readings. Thing `i` reads channel `i` before and channel `i + 1` after; channel `k`
/// carries `k * 1000 + second`. Returns each tick's records and the two context records.
fn run(workers: usize) -> (Vec<Vec<Envelope>>, Vec<Envelope>) {
    let before = measured::captured_as(POINTS, 1, "before", 0, 0);
    let after = measured::captured_as(POINTS, 1, "after", SWAP_SECOND * 1000 - 500, 1);
    let channels = before.channels.clone();
    let model = measured::Versions(vec![before.model, after.model]);
    let mut engine = engine(workers);
    let log = support::log(LogKind::Raw);
    let mut raw = Chain::new(log.clone());
    let mut contexts = Vec::new();
    let mut ticks = Vec::new();
    for second in 1..=20 {
        let mut rows = Vec::new();
        if second == 1 {
            let e = raw.append(before.snapshot.clone()).expect("before");
            contexts.push(e.clone());
            rows.push(e);
        }
        for (k, channel) in channels.iter().enumerate() {
            if second == SWAP_SECOND && k == POINTS / 2 {
                let e = raw.append(after.snapshot.clone()).expect("after");
                contexts.push(e.clone());
                rows.push(e);
            }
            let wall = second * 1000 - 200;
            let value = i64::try_from(k).expect("index") * 1000 + second;
            rows.push(
                raw.append(measured::reading(channel, wall, wall, value))
                    .expect("reading"),
            );
        }
        let seq = rows.last().expect("rows").id().get();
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
                    BTreeMap::from([(log.clone(), rows)]),
                    &model,
                )
                .expect("tick"),
        );
    }
    (ticks, contexts)
}

#[test]
fn a_graph_change_under_load_never_mixes_versions() {
    let (ticks, contexts) = run(4);
    let version = |e: &Envelope| contexts.iter().position(|c| c.id() == e.id());
    let mut seen = [0usize; 2];
    for (index, records) in ticks.iter().enumerate() {
        let second = i64::try_from(index).expect("index") + 1;
        for envelope in records {
            let Some(RulesRecord::RuleResult(r)) =
                envelope.record().open::<RulesRecord>().map(Result::unwrap)
            else {
                continue;
            };
            let context = r
                .as_of
                .iter()
                .find(|a| a.name == "context")
                .expect("every result names its graph version");
            let stamp = contexts
                .iter()
                .find(|c| c.id() == context.reference.seq)
                .and_then(version)
                .expect("a known version");
            seen[stamp] += 1;
            let InstanceKey::Thing(thing) = &r.instance else {
                panic!("thing")
            };
            let i: usize = thing
                .strip_prefix("member-")
                .and_then(|n| n.parse().ok())
                .expect("member");
            let channel = (i + stamp) % POINTS;
            let Value::Integer(value, _) = r.value else {
                panic!("value {:?}", r.value)
            };
            assert_eq!(
                (value / 1000, value % 1000),
                (i64::try_from(channel).expect("channel"), second),
                "{thing} at second {second} with version {stamp}"
            );
        }
    }
    assert!(
        seen[0] > 0 && seen[1] > 0,
        "both versions answered: {seen:?}"
    );
    assert_eq!(
        run(1).0,
        ticks,
        "workers seal the serial bytes across the swap"
    );
}
