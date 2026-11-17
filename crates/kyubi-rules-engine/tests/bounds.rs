//! Reproducible evaluator measurements; sizes/rates/budgets are fixture data.
#![expect(clippy::expect_used, reason = "measurement fixtures name failures")]
#[expect(
    dead_code,
    reason = "measurement builds an indexed captured model and its own plans"
)]
mod support;
use kyubi_core::{
    Chain, ChannelAddress, Envelope, Hash32, Limit, LogId, LogKind, LogStore, Record, RowReader,
    SourceChannel,
    context_rows::{Definition, Snapshot, Thing},
    rules::{Position, RulesRecord, SiteId, Tick, Value},
    testing::InMemoryLogStore,
};
use kyubi_rules_engine::{
    host,
    model::{Model, Point},
    plan::Plan,
    runtime::Engine,
};
use kyubi_rules_lang::pack::Pack;
use std::{collections::BTreeMap, sync::Arc, time::Instant};
#[derive(Debug, serde::Deserialize)]
struct Case {
    points: usize,
    rules: usize,
    groups: usize,
    ticks: i64,
    reading_every: i64,
    checkpoint_every: i64,
}
#[derive(Debug, serde::Deserialize)]
struct Bounds {
    load: Case,
    restart: Case,
    month: Case,
    checkpoint_bytes: usize,
    rule_state_budget: usize,
    output_records_per_tick: usize,
    restart_seconds: u64,
    maximum_resident_bytes: u64,
}
fn bounds() -> Bounds {
    serde_json::from_str(include_str!("fixtures/bounds.json")).expect("bounds")
}
struct Indexed {
    version: String,
    instances: BTreeMap<String, Vec<String>>,
    points: BTreeMap<String, Point>,
}
impl Model for Indexed {
    fn instances(&self, s: &Snapshot, kind: &str) -> Vec<String> {
        if s.version == self.version {
            self.instances.get(kind).cloned().unwrap_or_default()
        } else {
            Vec::new()
        }
    }
    fn thing(&self, s: &Snapshot, instance: &str, path: &[String]) -> Option<String> {
        (s.version == self.version && path.is_empty() && self.points.contains_key(instance))
            .then(|| instance.to_owned())
    }
    fn attribute(&self, _: &Snapshot, _: &str, _: &str, _: &Pack) -> Value {
        Value::Unknown
    }
    fn point(&self, s: &Snapshot, instance: &str, measure: &str, sort: &str) -> Option<Point> {
        if s.version == self.version && measure == "quantity" && sort == "reading" {
            self.points.get(instance).cloned()
        } else {
            None
        }
    }
}
struct Fixture {
    engine: Engine,
    model: Arc<Indexed>,
    snapshot: Record,
    channels: Vec<SourceChannel>,
    log: LogId,
}
fn fixture(case: &Case, limits: &Bounds, month: bool) -> Fixture {
    let mut snapshot = Snapshot::new("measurement".into(), 0);
    let mut model = Indexed {
        version: snapshot.version.clone(),
        instances: BTreeMap::new(),
        points: BTreeMap::new(),
    };
    let mut channels = Vec::new();
    for i in 0..case.points {
        let kind = format!("group-{}", i % case.groups);
        let id = format!("member-{i}");
        let mut channel = support::channel();
        channel.address = ChannelAddress::new(format!("value-{i}")).expect("address");
        snapshot
            .schema
            .entry(kind.clone())
            .or_insert_with(|| Definition {
                attributes: [
                    ("channel".into(), "text".into()),
                    ("unit".into(), "text".into()),
                    ("measure".into(), "text".into()),
                    ("sort".into(), "text".into()),
                ]
                .into(),
                ..Definition::default()
            });
        snapshot.things.push(Thing {
            entity: kind.clone(),
            id: id.clone(),
            fields: [
                ("channel".into(), Some(channel.id().to_string())),
                ("unit".into(), Some("1".into())),
                ("measure".into(), Some("quantity".into())),
                ("sort".into(), Some("reading".into())),
            ]
            .into(),
        });
        model
            .instances
            .entry(kind.clone())
            .or_default()
            .push(id.clone());
        model.points.insert(
            id,
            Point {
                channel: channel.id().to_string(),
                unit: "1".into(),
                kind,
                measure: "quantity".into(),
            },
        );
        channels.push(channel);
    }
    snapshot.transition(None).expect("captured context");
    let mut policy = support::policy();
    policy.instances_per_rule = case.points.div_ceil(case.groups);
    policy.rules = case.rules;
    policy.input_rate = 1;
    policy.checkpoint_bytes = limits.checkpoint_bytes;
    policy.rule_state_budget = limits.rule_state_budget;
    policy.checkpoint_interval = case.checkpoint_every * 1000;
    policy.input_records_per_tick = case.points + 1;
    policy.output_records_per_tick = limits.output_records_per_tick;
    let pack = support::pack();
    let mut plans = Vec::new();
    for i in 0..case.rules {
        let id = format!("measure-{i}");
        let kind = format!("group-{}", i % case.groups);
        let window = if month {
            "windows: {sample: {span: 5s, ends_at: tick 1h}}\n"
        } else {
            ""
        };
        let when = if month {
            "[{on_change: [x]}, {every: 1h}]"
        } else {
            "[{on_change: [x]}]"
        };
        let text = format!(
            "schema: kyubi.rule/v1\nid: {id}\nversion: 1\nabout: Measurement\nowner: role:test\nscope: {{for_each: {{kind: {kind}}}}}\ninputs:\n  x: {{of: this, measure: quantity, unit: '1', quality: good, hold_up_to: 1s}}\n{window}when: {when}\nlate_up_to: 0s\nresult: {{name: value, kind: value, value: 'last(x)'}}\ntests: measurement.test.yaml\n"
        );
        let binding = support::binding().replace("test-rule", &id);
        plans.push(
            Plan::check(&text, &binding, &pack, &policy, BTreeMap::new())
                .expect("admitted within configured bounds"),
        );
    }
    Fixture {
        engine: Engine::new(
            SiteId::new("site-a").expect("site"),
            support::log(LogKind::Rules),
            plans,
            pack,
            policy,
            Hash32::from_bytes([0; 32]),
        )
        .expect("engine"),
        model: Arc::new(model),
        snapshot: Record::ContextSnapshot(snapshot),
        channels,
        log: support::log(LogKind::Raw),
    }
}
fn readings(f: &Fixture, at: i64, value: i64) -> Vec<Record> {
    f.channels
        .iter()
        .map(|channel| {
            let mut r = support::reading(at, value);
            if let Record::RawPayload(raw) = &mut r {
                raw.channel = channel.clone();
            }
            r
        })
        .collect()
}
#[test]
#[ignore = "explicit 2,000 point x 100 rule measurement"]
fn lag_at_two_thousand_points_and_one_hundred_rules() {
    let limits = bounds();
    let case = &limits.load;
    let mut f = fixture(case, &limits, false);
    let mut raw = Chain::new(f.log.clone());
    let mut latencies = Vec::new();
    let started = Instant::now();
    let mut results = 0usize;
    for second in 1..=case.ticks {
        let mut rows = Vec::new();
        if second == 1 {
            rows.push(raw.append(f.snapshot.clone()).expect("snapshot"));
        }
        rows.extend(
            readings(&f, second * 1000, second)
                .into_iter()
                .map(|r| raw.append(r).expect("reading")),
        );
        let seq = rows.last().expect("batch").id().get();
        let at = Instant::now();
        let out = f
            .engine
            .tick(
                Tick {
                    event_time: second * 1000,
                    positions: vec![Position {
                        log: f.log.clone(),
                        seq,
                    }],
                },
                BTreeMap::from([(f.log.clone(), rows)]),
                f.model.as_ref(),
            )
            .expect("backpressured tick loses no input");
        latencies.push(at.elapsed().as_secs_f64());
        let count=out.iter().filter(|e|matches!(e.record(),Record::Rules(RulesRecord::RuleResult(r)) if r.final_result)).count();
        assert_eq!(count, case.points * case.rules);
        let mut identities = std::collections::BTreeSet::new();
        for envelope in &out {
            if let Record::Rules(RulesRecord::RuleResult(r)) = envelope.record()
                && r.final_result
            {
                assert_eq!(r.value, Value::Integer(second, "1".into()));
                let kyubi_core::rules::InstanceKey::Thing(instance) = &r.instance else {
                    panic!("point instance")
                };
                assert!(
                    identities.insert((r.rule_id.as_str(), instance.as_str())),
                    "each rule/point occurs once"
                );
            }
        }
        assert_eq!(identities.len(), case.points * case.rules);
        results += count;
        if second % 10 == 0 {
            println!(
                "load {second}/{}: {:.3}s per batch",
                case.ticks,
                latencies.last().expect("latency")
            );
        }
    }
    latencies.sort_by(f64::total_cmp);
    let p99 = latencies[(latencies.len() * 99).div_ceil(100) - 1];
    println!(
        "{}",
        serde_json::json!({"case":"load","points":case.points,"rules":case.rules,"batches":case.ticks,"p99_batch_lag_seconds":p99,"seconds":started.elapsed().as_secs_f64(),"final_results":results,"source_behavior":"one bounded batch at a time; next batch waits for acknowledgement","resident_limit":limits.maximum_resident_bytes})
    );
}
#[test]
#[ignore = "explicit thirty-day virtual clock with 1,000 instances and one-second ticks"]
fn month_of_one_second_ticks_keeps_thousand_instances_bounded() {
    let limits = bounds();
    let case = &limits.month;
    let mut f = fixture(case, &limits, true);
    let mut raw = Chain::new(f.log.clone());
    let mut seq = 0;
    let mut peak = 0usize;
    let mut checkpoints = 0;
    let started = Instant::now();
    for second in 1..=case.ticks {
        let mut rows = Vec::new();
        if second == 1 {
            rows.push(raw.append(f.snapshot.clone()).expect("snapshot"));
        }
        if second == 1 || second % case.reading_every == 0 {
            rows.extend(
                readings(&f, second * 1000, second)
                    .into_iter()
                    .map(|r| raw.append(r).expect("reading")),
            );
            seq = rows.last().expect("input").id().get();
        }
        let out = f
            .engine
            .tick(
                Tick {
                    event_time: second * 1000,
                    positions: vec![Position {
                        log: f.log.clone(),
                        seq,
                    }],
                },
                if rows.is_empty() {
                    BTreeMap::new()
                } else {
                    BTreeMap::from([(f.log.clone(), rows)])
                },
                f.model.as_ref(),
            )
            .expect("bounded month tick");
        for e in out {
            if let Record::Rules(RulesRecord::RuleCheckpoint(c)) = e.record() {
                peak = peak.max(c.state.0.len());
                checkpoints += 1;
                assert!(c.state.0.len() <= limits.checkpoint_bytes);
                let state: serde_json::Value = serde_json::from_slice(&c.state.0).expect("state");
                assert_eq!(state["slots"].as_array().expect("slots").len(), case.points);
            }
        }
        if second % case.checkpoint_every == 0 {
            println!(
                "month day {}: peak checkpoint {peak} bytes",
                second / case.checkpoint_every
            );
        }
    }
    println!(
        "{}",
        serde_json::json!({"case":"month","ticks":case.ticks,"instances":case.points,"reading_every_seconds":case.reading_every,"window":"five seconds, hourly endpoints","checkpoint_count":checkpoints,"peak_checkpoint_bytes":peak,"checkpoint_limit":limits.checkpoint_bytes,"seconds":started.elapsed().as_secs_f64()})
    );
}
#[test]
#[ignore = "explicit 20,000-point checkpoint/restart measurement"]
fn restart_twenty_thousand_points_within_sixty_seconds() {
    let limits = bounds();
    let case = &limits.restart;
    let mut f = fixture(case, &limits, false);
    let original = f.engine.clone();
    let mut raw = Chain::new(f.log.clone());
    let mut source = vec![raw.append(f.snapshot.clone()).expect("context")];
    source.extend(
        readings(&f, 1000, 1)
            .into_iter()
            .map(|r| raw.append(r).expect("reading")),
    );
    let seq = source.last().expect("head").id().get();
    let mut existing = Vec::<Envelope>::new();
    for second in 1..=case.ticks {
        existing.extend(
            f.engine
                .tick(
                    Tick {
                        event_time: second * 1000,
                        positions: vec![Position {
                            log: f.log.clone(),
                            seq,
                        }],
                    },
                    if second == 1 {
                        BTreeMap::from([(f.log.clone(), source.clone())])
                    } else {
                        BTreeMap::new()
                    },
                    f.model.as_ref(),
                )
                .expect("live"),
        );
    }
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    runtime.block_on(async {
        let mut input=InMemoryLogStore::new(f.log.clone());input.append(source.iter().map(|e|e.record().clone()).collect()).await.expect("source");let readers=host::Readers::from([(f.log.clone(),Arc::new(input) as Arc<dyn RowReader>)]);let mut writer=InMemoryLogStore::new(support::log(LogKind::Rules));writer.append(existing.iter().map(|e|e.record().clone()).collect()).await.expect("output");let mut restored=original;let start=Instant::now();host::recover(&mut restored,&existing,&readers,&mut writer,f.model.clone(),Limit::new(1024).expect("page")).await.expect("recover");let seconds=start.elapsed().as_secs_f64();assert!(seconds<=limits.restart_seconds as f64,"restart {seconds}s exceeds configured target");let tick=Tick{event_time:(case.ticks+1)*1000,positions:vec![Position{log:f.log.clone(),seq}]};assert_eq!(restored.tick(tick.clone(),BTreeMap::new(),f.model.as_ref()).expect("restored next"),f.engine.tick(tick,BTreeMap::new(),f.model.as_ref()).expect("live next"));println!("{}",serde_json::json!({"case":"restart","points":case.points,"rules":case.rules,"seconds":seconds,"target_seconds":limits.restart_seconds,"byte_identical_continuation":true}));
    });
}
#[test]
fn admission_refuses_state_over_budget() {
    let mut policy = support::policy();
    policy.rule_state_budget = 1;
    assert!(matches!(
        Plan::check(
            &support::rule(),
            &support::binding(),
            &support::pack(),
            &policy,
            BTreeMap::new()
        ),
        Err(kyubi_rules_engine::plan::Error::State { .. })
    ));
}
