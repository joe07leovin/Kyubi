//! Reproducible evaluator measurements; sizes/rates/budgets are fixture data.
#![expect(clippy::expect_used, reason = "measurement fixtures name failures")]
#[path = "support/measured.rs"]
mod measured;
#[expect(
    dead_code,
    reason = "measurement builds an indexed captured model and its own plans"
)]
mod support;
use kyubi_core::{
    Chain, Envelope, Hash32, Limit, LogId, LogKind, LogStore, Record, RowReader, SourceChannel,
    testing::InMemoryLogStore,
};
use kyubi_rules_contract::rules::{Position, RulesRecord, SiteId, Tick, Value};
use kyubi_rules_engine::{host, plan::Plan, runtime::Engine};
use std::{collections::BTreeMap, sync::Arc, time::Instant};
#[derive(Debug, Clone, serde::Deserialize)]
struct Case {
    points: usize,
    rules: usize,
    groups: usize,
    ticks: i64,
    reading_every: i64,
    checkpoint_every: i64,
    #[serde(default = "every_point")]
    change_percent: usize,
    maximum_p99_ms: Option<u64>,
}
fn every_point() -> usize {
    100
}
#[derive(Debug, serde::Deserialize)]
struct Bounds {
    load: Case,
    realistic: Case,
    rebuild: Case,
    restart: Case,
    month: Case,
    checkpoint_bytes: usize,
    rule_state_budget: usize,
    output_records_per_tick: usize,
    restart_seconds: u64,
    maximum_resident_bytes: u64,
    evaluation_workers: usize,
}
/// Monotonic elapsed time for phase timings.
pub struct Elapsed(pub std::time::Instant);
impl kyubi_retry::Clock for Elapsed {
    fn now(&self) -> std::time::Duration {
        self.0.elapsed()
    }
}
/// Peak resident bytes of this process where the platform reports it (Linux), else none.
pub fn resident_peak() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|l| l.starts_with("VmHWM:"))?;
    let kib = line.split_whitespace().nth(1)?.parse::<u64>().ok()?;
    Some(kib * 1024)
}
fn bounds() -> Bounds {
    serde_json::from_str(include_str!("fixtures/bounds.json")).expect("bounds")
}
struct Fixture {
    engine: Engine,
    model: Arc<measured::Indexed>,
    snapshot: Record,
    channels: Vec<SourceChannel>,
    log: LogId,
}
fn fixture(case: &Case, limits: &Bounds, month: bool) -> Fixture {
    let captured = measured::captured(case.points, case.groups);
    let mut policy = support::policy();
    policy.instances_per_rule = case.points.div_ceil(case.groups);
    policy.rules = case.rules;
    policy.input_rate = 1;
    policy.checkpoint_bytes = limits.checkpoint_bytes;
    policy.rule_state_budget = limits.rule_state_budget;
    policy.checkpoint_interval = case.checkpoint_every * 1000;
    policy.input_records_per_tick = case.points + 1;
    policy.output_records_per_tick = limits.output_records_per_tick;
    policy.evaluation_workers = limits.evaluation_workers;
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
        model: Arc::new(captured.model),
        snapshot: captured.snapshot,
        channels: captured.channels,
        log: support::log(LogKind::Raw),
    }
}
fn readings(f: &Fixture, at: i64, value: i64) -> Vec<Record> {
    f.channels
        .iter()
        .map(|channel| measured::reading(channel, at, at, value))
        .collect()
}
/// Feeds every point every second; `change_percent` of them carry a new value (the worst
/// case is 100). Each batch waits for the previous one: the source is slowed, never dropped.
fn lag(case: &Case, limits: &Bounds, name: &str) {
    let mut f = fixture(case, limits, false);
    f.engine.meter(Arc::new(Elapsed(Instant::now())));
    let mut raw = Chain::new(f.log.clone());
    let mut latencies = Vec::new();
    let mut phases = Vec::new();
    let started = Instant::now();
    let mut results = 0usize;
    let mut values = vec![0i64; case.points];
    let changing = (case.points * case.change_percent).div_ceil(100);
    for second in 1..=case.ticks {
        let mut rows = Vec::new();
        if second == 1 {
            rows.push(raw.append(f.snapshot.clone()).expect("snapshot"));
        }
        // A rotating share of points changes; the first second every point is new.
        let first = (second as usize * changing) % case.points;
        let mut changed = std::collections::BTreeSet::new();
        for (i, value) in values.iter_mut().enumerate() {
            if second == 1 || (i + case.points - first) % case.points < changing {
                *value = second;
                changed.insert(format!("member-{i}"));
            }
        }
        rows.extend(
            f.channels
                .iter()
                .zip(&values)
                .map(|(channel, value)| {
                    measured::reading(channel, second * 1000, second * 1000, *value)
                })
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
        phases.push(f.engine.phases());
        let mut identities = std::collections::BTreeSet::new();
        for envelope in &out {
            if let Some(RulesRecord::RuleResult(r)) =
                envelope.record().open::<RulesRecord>().map(Result::unwrap)
            {
                assert!(
                    r.final_result,
                    "a closing window seals only its final result"
                );
                assert_eq!(r.value, Value::Integer(second, "1".into()));
                let kyubi_rules_contract::rules::InstanceKey::Thing(instance) = &r.instance else {
                    panic!("point instance")
                };
                assert!(
                    changed.contains(instance),
                    "only a changed point has a new result"
                );
                assert!(
                    identities
                        .insert((r.rule_id.as_str().to_owned(), instance.as_str().to_owned())),
                    "each rule/point occurs once"
                );
            }
        }
        assert_eq!(identities.len(), changed.len() * case.rules);
        results += identities.len();
        if second % 10 == 0 {
            println!(
                "{name} {second}/{}: {:.3}s per batch",
                case.ticks,
                latencies.last().expect("latency")
            );
        }
    }
    let mut order = (0..latencies.len()).collect::<Vec<_>>();
    order.sort_by(|a, b| latencies[*a].total_cmp(&latencies[*b]));
    let p99 = order[(order.len() * 99).div_ceil(100) - 1];
    let mean = |pick: fn(&kyubi_rules_engine::runtime::Phases) -> u64| {
        phases.iter().map(pick).sum::<u64>() as f64 / phases.len() as f64 / 1e6
    };
    let resident = resident_peak();
    if let Some(peak) = resident {
        assert!(
            peak <= limits.maximum_resident_bytes,
            "resident peak {peak} bytes"
        );
    }
    println!(
        "{}",
        serde_json::json!({"case":name,"points":case.points,"rules":case.rules,"change_percent":case.change_percent,"batches":case.ticks,"p99_batch_lag_seconds":latencies[p99],"p50_batch_lag_seconds":latencies[order[order.len() / 2]],"first_batch_lags_seconds":&latencies[..latencies.len().min(5)],"first_phases_ns":&phases[..phases.len().min(3)],"p99_phases_ns":phases[p99],"last_phases_ns":phases.last(),"mean_phase_ms":{"inputs":mean(|p|p.inputs),"evaluate":mean(|p|p.evaluate),"encode":mean(|p|p.encode),"retain":mean(|p|p.retain),"wake":mean(|p|p.wake),"slots":mean(|p|p.slots)*1e6,"records":mean(|p|p.records)*1e6},"seconds":started.elapsed().as_secs_f64(),"results":results,"resident_peak_bytes":resident,"source_behavior":"one bounded batch at a time; next batch waits for acknowledgement","resident_limit":limits.maximum_resident_bytes})
    );
    if let Some(maximum) = case.maximum_p99_ms {
        assert!(
            latencies[p99] <= std::time::Duration::from_millis(maximum).as_secs_f64(),
            "p99 was {:.3} ms, target {maximum} ms",
            latencies[p99] * 1000.0
        );
    }
}
#[test]
#[ignore = "explicit 2,000 point x 100 rule measurement, every point changes every second"]
fn lag_at_two_thousand_points_and_one_hundred_rules() {
    let limits = bounds();
    lag(&limits.load, &limits, "load");
}
#[test]
#[ignore = "explicit 2,000 point x 100 rule measurement, 5 % of points change per second"]
fn lag_scales_with_changes_when_five_percent_change() {
    let limits = bounds();
    lag(&limits.realistic, &limits, "realistic");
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
            if let Some(RulesRecord::RuleCheckpoint(c)) =
                e.record().open::<RulesRecord>().map(Result::unwrap)
            {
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
        let mut input=InMemoryLogStore::new(f.log.clone());input.append(source.iter().map(|e|e.record().clone()).collect()).await.expect("source");let readers=host::Readers::from([(f.log.clone(),Arc::new(input) as Arc<dyn RowReader>)]);let mut writer=InMemoryLogStore::new(support::log(LogKind::Rules));writer.append(existing.iter().map(|e|e.record().clone()).collect()).await.expect("output");let mut restored=original;let start=Instant::now();host::recover(&mut restored,&readers,&mut writer,f.model.clone(),Limit::new(1024).expect("page")).await.expect("recover");let seconds=start.elapsed().as_secs_f64();assert!(seconds<=limits.restart_seconds as f64,"restart {seconds}s exceeds configured target");let tick=Tick{event_time:(case.ticks+1)*1000,positions:vec![Position{log:f.log.clone(),seq}]};assert_eq!(restored.tick(tick.clone(),BTreeMap::new(),f.model.as_ref()).expect("restored next"),f.engine.tick(tick,BTreeMap::new(),f.model.as_ref()).expect("live next"));println!("{}",serde_json::json!({"case":"restart","points":case.points,"rules":case.rules,"seconds":seconds,"target_seconds":limits.restart_seconds,"byte_identical_continuation":true}));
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
/// The floor under the load case: building and sealing one second of its results
/// (points x rules results of the real shape) with no evaluation at all. When this alone
/// exceeds the lag target, no evaluator change can meet the target for that case.
#[test]
#[ignore = "explicit measurement of sealing one load-case second without evaluation"]
fn seal_floor_for_one_second_of_the_load_case() {
    let limits = bounds();
    let case = &limits.load;
    let mut small = fixture(
        &Case {
            points: 1,
            rules: 1,
            groups: 1,
            ticks: 1,
            reading_every: 1,
            checkpoint_every: case.checkpoint_every,
            change_percent: 100,
            maximum_p99_ms: None,
        },
        &limits,
        false,
    );
    let mut raw = Chain::new(small.log.clone());
    let mut rows = vec![raw.append(small.snapshot.clone()).expect("snapshot")];
    rows.extend(
        readings(&small, 1000, 7)
            .into_iter()
            .map(|r| raw.append(r).expect("reading")),
    );
    let seq = rows.last().expect("rows").id().get();
    let out = small
        .engine
        .tick(
            Tick {
                event_time: 1000,
                positions: vec![Position {
                    log: small.log.clone(),
                    seq,
                }],
            },
            BTreeMap::from([(small.log.clone(), rows)]),
            small.model.as_ref(),
        )
        .expect("tick");
    let Some(RulesRecord::RuleResult(result)) = out
        .iter()
        .filter_map(|e| e.record().open::<RulesRecord>().map(Result::unwrap))
        .find(|r| matches!(r, RulesRecord::RuleResult(_)))
    else {
        panic!("one result")
    };
    let count = case.points * case.rules;
    let started = Instant::now();
    let built = (0..count)
        .map(|_| RulesRecord::RuleResult(result.clone()))
        .collect::<Vec<_>>();
    let build = started.elapsed().as_secs_f64();
    let started = Instant::now();
    let mut previous = small.log.genesis();
    let mut seq = kyubi_core::SeqId::FIRST;
    let mut sealed = Vec::with_capacity(count);
    for record in built {
        let envelope = Envelope::seal(seq, previous, record.into_record().expect("valid"));
        previous = *envelope.hash();
        seq = seq.next().expect("sequence");
        sealed.push(envelope);
    }
    let seal = started.elapsed().as_secs_f64();
    println!(
        "{}",
        serde_json::json!({"case":"seal_floor","results":count,"build_seconds":build,"seal_seconds":seal,"stored_bytes_per_result":sealed[0].stored_size()})
    );
}
/// A large graph change under load: 2,000 things run, then a new context version arrives
/// with a site's worth more (the restart case's point count) in one tick. Every plan's read
/// table is rebuilt for it; the tick's `rebuild` phase is that time.
#[test]
#[ignore = "explicit measurement of rebuilding read tables after a large graph change"]
fn rebuild_after_a_new_site_of_things() {
    let limits = bounds();
    let case = &limits.rebuild;
    let grown = case.points + limits.restart.points;
    let f = fixture(
        &Case {
            points: grown,
            ..case.clone()
        },
        &limits,
        false,
    );
    let mut engine = f.engine;
    engine.meter(Arc::new(Elapsed(Instant::now())));
    let before = measured::captured_as(case.points, case.groups, "before", 0, 0);
    let after = measured::captured_as(grown, case.groups, "after", 2500, 0);
    let channels = after.channels.clone();
    let model = measured::Versions(vec![before.model, after.model]);
    let mut raw = Chain::new(f.log.clone());
    let mut report = serde_json::Map::new();
    for second in 1..=4 {
        let mut rows = Vec::new();
        if second == 1 {
            rows.push(raw.append(before.snapshot.clone()).expect("before"));
        }
        if second == 3 {
            rows.push(raw.append(after.snapshot.clone()).expect("after"));
        }
        let live = if second < 3 { case.points } else { grown };
        rows.extend(
            channels[..live]
                .iter()
                .map(|c| measured::reading(c, second * 1000, second * 1000, second))
                .map(|r| raw.append(r).expect("reading")),
        );
        let seq = rows.last().expect("rows").id().get();
        let started = Instant::now();
        engine
            .tick(
                Tick {
                    event_time: second * 1000,
                    positions: vec![Position {
                        log: f.log.clone(),
                        seq,
                    }],
                },
                BTreeMap::from([(f.log.clone(), rows)]),
                &model,
            )
            .expect("tick");
        report.insert(
            format!("second_{second}"),
            serde_json::json!({"lag_seconds":started.elapsed().as_secs_f64(),"phases_ns":engine.phases()}),
        );
    }
    println!(
        "{}",
        serde_json::json!({"case":"rebuild","things_before":case.points,"things_after":grown,"rules":case.rules,"ticks":report,"resident_peak_bytes":resident_peak()})
    );
}
