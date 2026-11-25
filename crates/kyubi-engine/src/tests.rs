#![allow(clippy::unwrap_used)]
use super::*;
use kyubi_core::testing::{InMemoryLogStore, sample_log, sample_records};
use kyubi_core::{DecodeError, Decoder, EdgeId, Encoder, Limit};
use std::sync::Mutex;

/// What the fake engine seals: how many checks it has seen.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Count(u64);
impl Count {
    fn encode(&self, enc: &mut Encoder) {
        enc.u64(self.0);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        Ok(Self(dec.u64()?))
    }
}
kyubi_core::record_kind!(Count, "test.engine.count");

/// A fake engine: reads check results from the raw log, counts them, seals the running count.
struct Counter {
    name: &'static str,
    seen: u64,
    position: Option<SeqId>,
    checkpoint: Option<SeqId>,
    seal_foreign: bool,
    class: Class,
    /// What it asks when it is the governor.
    asks: Vec<Directive>,
}
impl Counter {
    fn new(name: &'static str) -> Self {
        Self {
            name,
            seen: 0,
            position: None,
            checkpoint: None,
            seal_foreign: false,
            class: Class::Deferrable,
            asks: Vec::new(),
        }
    }
}
impl Engine for Counter {
    fn name(&self) -> &str {
        self.name
    }
    fn subscribe(&self) -> Subscription {
        Subscription {
            logs: BTreeSet::from([LogKind::Raw]),
            kinds: BTreeSet::from(["CheckResult".to_owned()]),
            owners: BTreeSet::new(),
        }
    }
    fn results(&self) -> BTreeSet<String> {
        BTreeSet::from(["test.engine.count".to_owned()])
    }
    fn limits(&self) -> Limits {
        Limits {
            class: self.class,
            memory_bytes: NonZeroU64::new(1 << 20).unwrap(),
            cpu_ms_per_s: NonZeroU32::new(10).unwrap(),
            pools: Vec::new(),
        }
    }
    fn start<'a>(
        &'a mut self,
        _logs: &'a Logs,
        _out: &'a mut dyn LogStore,
    ) -> EngineFuture<'a, Result<(), String>> {
        self.position = self.checkpoint;
        Box::pin(async { Ok(()) })
    }
    fn step<'a>(
        &'a mut self,
        _now: TimestampMs,
        logs: &'a Logs,
        out: &'a mut dyn LogStore,
    ) -> EngineFuture<'a, Result<usize, String>> {
        Box::pin(async move {
            let subscription = self.subscribe();
            let mut new = 0;
            for reader in logs.values() {
                let rows = reader
                    .rows_since(self.position, Limit::new(100).unwrap())
                    .await
                    .map_err(|e| e.to_string())?;
                for row in rows {
                    self.position = Some(row.id());
                    if subscription.wants(&row.kind()) {
                        new += 1;
                    }
                }
            }
            if new == 0 {
                return Ok(0);
            }
            self.seen += new;
            let records = if self.seal_foreign {
                sample_records(1..2)
            } else {
                vec![Record::of(&Count(self.seen)).map_err(|e| e.to_string())?]
            };
            out.append(records).await.map_err(|e| {
                use std::error::Error as _;
                e.source()
                    .map_or(e.to_string(), |cause| format!("{e}: {cause}"))
            })?;
            Ok(1)
        })
    }
    fn look(&self, question: &str) -> Option<serde_json::Value> {
        (question == "seen").then(|| serde_json::json!(self.seen))
    }
    fn health(&self) -> Health {
        Health::Running
    }
    fn held_bytes(&self) -> u64 {
        // Its state is a count and a position: bounded, whatever it has read.
        16
    }
    fn directives(&mut self, _engines: &[EngineState]) -> Vec<Directive> {
        std::mem::take(&mut self.asks)
    }
}

/// The engine's own log for the tests, keeping what was sealed for the assertions.
struct Out(InMemoryLogStore, Arc<Mutex<Vec<Envelope>>>);
impl LogReplay for Out {
    fn log(&self) -> &LogId {
        self.0.log()
    }
    fn replay(&self, from: SeqId) -> BoxStream<'_, Result<Envelope, LogStoreError>> {
        self.0.replay(from)
    }
    fn head(&self) -> Option<ChainHead> {
        LogReplay::head(&self.0)
    }
}
#[async_trait::async_trait]
impl LogStore for Out {
    async fn append(&mut self, records: Vec<Record>) -> Result<Vec<Envelope>, LogStoreError> {
        let sealed = self.0.append(records).await?;
        self.1.lock().unwrap().extend(sealed.clone());
        Ok(sealed)
    }
}
impl EngineLog for Out {
    fn close(self: Box<Self>) -> EngineFuture<'static, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }
}

fn out() -> (Box<dyn EngineLog>, Arc<Mutex<Vec<Envelope>>>) {
    let sealed = Arc::new(Mutex::new(Vec::new()));
    let log = InMemoryLogStore::new(LogId::derived(EdgeId::new("edge-a").unwrap()));
    (Box::new(Out(log, sealed.clone())), sealed)
}

/// The raw log with `n` check results, as the bus reads it.
async fn raw(n: u64) -> Logs {
    let mut store = InMemoryLogStore::new(sample_log());
    store.append(sample_records(1..n + 1)).await.unwrap();
    Logs::from([(sample_log(), Arc::new(store) as Arc<dyn RowReader>)])
}

fn now() -> TimestampMs {
    TimestampMs::new(0)
}

#[tokio::test]
async fn an_engine_reads_only_what_changed_in_its_logs_and_seals_its_own_kinds() {
    let mut bus = Bus::new();
    let (log, sealed) = out();
    bus.register(Box::new(Counter::new("counter")), log)
        .unwrap();
    assert_eq!(
        bus.step(now(), &raw(3).await).await.unwrap(),
        vec![("counter".into(), 1)]
    );
    assert_eq!(
        bus.look("counter", "seen").unwrap(),
        Some(serde_json::json!(3))
    );
    // Nothing new: nothing sealed.
    assert_eq!(
        bus.step(now(), &raw(3).await).await.unwrap(),
        vec![("counter".into(), 0)]
    );
    // Only what changed after its position.
    assert_eq!(
        bus.step(now(), &raw(5).await).await.unwrap(),
        vec![("counter".into(), 1)]
    );
    let sealed = sealed.lock().unwrap().clone();
    assert_eq!(sealed.len(), 2);
    assert_eq!(sealed[1].open::<Count>().unwrap().unwrap(), Count(5));
    bus.stop().await.unwrap();
}

#[tokio::test]
async fn an_engine_sees_only_the_logs_it_subscribes_to() {
    let mut bus = Bus::new();
    let (log, sealed) = out();
    bus.register(Box::new(Counter::new("counter")), log)
        .unwrap();
    let mut other = InMemoryLogStore::new(LogId::derived(EdgeId::new("edge-a").unwrap()));
    other.append(sample_records(1..4)).await.unwrap();
    let logs = Logs::from([(other.log().clone(), Arc::new(other) as Arc<dyn RowReader>)]);
    assert_eq!(
        bus.step(now(), &logs).await.unwrap(),
        vec![("counter".into(), 0)]
    );
    assert!(sealed.lock().unwrap().is_empty());
}

#[tokio::test]
async fn an_engine_restarts_from_its_checkpoint() {
    let mut counter = Counter::new("counter");
    counter.checkpoint = Some(SeqId::new(3).unwrap());
    let mut bus = Bus::new();
    bus.register(Box::new(counter), out().0).unwrap();
    bus.step(now(), &raw(5).await).await.unwrap();
    assert_eq!(
        bus.look("counter", "seen").unwrap(),
        Some(serde_json::json!(2))
    );
}

#[tokio::test]
async fn a_kind_the_engine_does_not_declare_is_refused_and_nothing_is_sealed() {
    let mut counter = Counter::new("counter");
    counter.seal_foreign = true;
    let mut bus = Bus::new();
    let (log, sealed) = out();
    bus.register(Box::new(counter), log).unwrap();
    let refused = bus.step(now(), &raw(2).await).await.unwrap_err();
    assert!(
        refused
            .to_string()
            .contains("does not declare as its results"),
        "{refused}"
    );
    assert!(sealed.lock().unwrap().is_empty());
}

#[test]
fn engines_are_data_named_once_and_asked_only_through_the_bus() {
    let mut bus = Bus::new();
    bus.register(Box::new(Counter::new("a")), out().0).unwrap();
    bus.register(Box::new(Counter::new("b")), out().0).unwrap();
    assert_eq!(
        bus.register(Box::new(Counter::new("a")), out().0),
        Err(EngineError::Duplicate("a".into()))
    );
    assert_eq!(bus.look("c", "seen"), Err(EngineError::Unknown("c".into())));
    assert_eq!(bus.limits().len(), 2);
    assert!(bus.limits().iter().all(|(_, l)| l.pools.is_empty()));
    assert_eq!(
        bus.health(),
        vec![("a".into(), Health::Running), ("b".into(), Health::Running)]
    );
}

/// An engine that keeps every change it reads (a leak) and records when it finishes.
struct Hoarder {
    name: &'static str,
    kept: Vec<Envelope>,
    position: Option<SeqId>,
    order: Arc<Mutex<Vec<String>>>,
}
impl Engine for Hoarder {
    fn name(&self) -> &str {
        self.name
    }
    fn subscribe(&self) -> Subscription {
        Subscription {
            logs: BTreeSet::from([LogKind::Raw]),
            ..Subscription::default()
        }
    }
    fn results(&self) -> BTreeSet<String> {
        BTreeSet::new()
    }
    fn limits(&self) -> Limits {
        Limits {
            class: Class::Deferrable,
            memory_bytes: NonZeroU64::new(1_000).unwrap(),
            cpu_ms_per_s: NonZeroU32::new(10).unwrap(),
            pools: vec![Pool {
                name: "fixture server".into(),
                max: NonZeroU32::new(2).unwrap(),
            }],
        }
    }
    fn start<'a>(
        &'a mut self,
        _logs: &'a Logs,
        _out: &'a mut dyn LogStore,
    ) -> EngineFuture<'a, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }
    fn step<'a>(
        &'a mut self,
        _now: TimestampMs,
        logs: &'a Logs,
        _out: &'a mut dyn LogStore,
    ) -> EngineFuture<'a, Result<usize, String>> {
        Box::pin(async move {
            for reader in logs.values() {
                for row in reader
                    .rows_since(self.position, Limit::new(100).unwrap())
                    .await
                    .map_err(|e| e.to_string())?
                {
                    self.position = Some(row.id());
                    self.kept.push(row);
                }
            }
            Ok(0)
        })
    }
    fn look(&self, _question: &str) -> Option<serde_json::Value> {
        None
    }
    fn health(&self) -> Health {
        Health::Running
    }
    fn held_bytes(&self) -> u64 {
        self.kept.iter().map(|e| e.stored_size() as u64).sum()
    }
    fn finish<'a>(
        &'a mut self,
        _out: &'a mut dyn LogStore,
    ) -> EngineFuture<'a, Result<(), String>> {
        self.order
            .lock()
            .unwrap()
            .push(format!("{} finishes", self.name));
        Box::pin(async { Ok(()) })
    }
}

/// A log that records when it closes.
struct Ordered(Out, &'static str, Arc<Mutex<Vec<String>>>);
impl LogReplay for Ordered {
    fn log(&self) -> &LogId {
        self.0.log()
    }
    fn replay(&self, from: SeqId) -> BoxStream<'_, Result<Envelope, LogStoreError>> {
        self.0.replay(from)
    }
    fn head(&self) -> Option<ChainHead> {
        LogReplay::head(&self.0)
    }
}
#[async_trait::async_trait]
impl LogStore for Ordered {
    async fn append(&mut self, records: Vec<Record>) -> Result<Vec<Envelope>, LogStoreError> {
        self.0.append(records).await
    }
}
impl EngineLog for Ordered {
    fn close(self: Box<Self>) -> EngineFuture<'static, Result<(), String>> {
        self.2.lock().unwrap().push(format!("{} closes", self.1));
        Box::pin(async { Ok(()) })
    }
}

fn hoarder(
    name: &'static str,
    order: &Arc<Mutex<Vec<String>>>,
) -> (Box<dyn Engine>, Box<dyn EngineLog>) {
    let log = InMemoryLogStore::new(LogId::derived(EdgeId::new("edge-a").unwrap()));
    (
        Box::new(Hoarder {
            name,
            kept: Vec::new(),
            position: None,
            order: order.clone(),
        }),
        Box::new(Ordered(Out(log, Arc::default()), name, order.clone())),
    )
}

#[tokio::test]
async fn the_bus_stops_engines_in_reverse_order_each_finishing_before_its_log_closes() {
    let order = Arc::new(Mutex::new(Vec::new()));
    let mut bus = Bus::new();
    let (engine, log) = hoarder("first", &order);
    bus.register(engine, log).unwrap();
    let (engine, log) = hoarder("second", &order);
    bus.register(engine, log).unwrap();
    bus.step(now(), &raw(1).await).await.unwrap();
    bus.stop().await.unwrap();
    assert_eq!(
        *order.lock().unwrap(),
        [
            "second finishes",
            "second closes",
            "first finishes",
            "first closes"
        ]
    );
}

#[tokio::test]
async fn an_engine_over_its_memory_budget_is_degraded_and_its_pools_are_declared() {
    let order = Arc::new(Mutex::new(Vec::new()));
    let mut bus = Bus::new();
    let (engine, log) = hoarder("hoarder", &order);
    bus.register(engine, log).unwrap();
    bus.step(now(), &raw(1).await).await.unwrap();
    assert_eq!(bus.health()[0].1, Health::Running);
    bus.step(now(), &raw(40).await).await.unwrap();
    assert!(
        matches!(&bus.health()[0].1, Health::Degraded(reason) if reason.contains("over its budget")),
        "{:?}",
        bus.health()
    );
    assert_eq!(bus.limits()[0].1.pools[0].max.get(), 2);
}

/// Steps the bus `windows` x `window` times over a log that keeps growing and returns, per
/// engine, the most bytes held in each window: the soak's evidence.
async fn soak(bus: &mut Bus, windows: u64, window: u64) -> Vec<(String, Vec<u64>)> {
    let mut held: Vec<(String, Vec<u64>)> = Vec::new();
    for w in 0..windows {
        let mut most: Vec<(String, u64)> = Vec::new();
        for s in 0..window {
            let records = 1 + (w * window + s) * 3;
            bus.step(now(), &raw(records).await).await.unwrap();
            for (name, bytes) in bus.held() {
                match most.iter_mut().find(|(n, _)| *n == name) {
                    Some((_, m)) => *m = (*m).max(bytes),
                    None => most.push((name, bytes)),
                }
            }
        }
        for (name, bytes) in most {
            match held.iter_mut().find(|(n, _)| *n == name) {
                Some((_, v)) => v.push(bytes),
                None => held.push((name, vec![bytes])),
            }
        }
    }
    held
}

/// An engine whose held bytes keep growing window after window fails the soak.
fn grows(windows: &[u64]) -> bool {
    windows.windows(2).skip(1).all(|pair| pair[1] > pair[0])
}

#[tokio::test]
async fn a_soak_fails_on_an_engine_whose_memory_keeps_growing() {
    let order = Arc::new(Mutex::new(Vec::new()));
    let mut bus = Bus::new();
    bus.register(Box::new(Counter::new("counter")), out().0)
        .unwrap();
    let (engine, log) = hoarder("hoarder", &order);
    bus.register(engine, log).unwrap();
    let held = soak(&mut bus, 6, 10).await;
    let counter = &held.iter().find(|(n, _)| n == "counter").unwrap().1;
    let hoarder = &held.iter().find(|(n, _)| n == "hoarder").unwrap().1;
    assert!(
        !grows(counter),
        "a bounded engine passes the soak: {counter:?}"
    );
    assert!(
        grows(hoarder),
        "a leaking engine fails the soak: {hoarder:?}"
    );
}

#[tokio::test]
async fn a_paused_engine_is_not_stepped_and_catches_up_from_the_log_when_resumed() {
    let mut bus = Bus::new();
    let (log, sealed) = out();
    bus.register(Box::new(Counter::new("counter")), log)
        .unwrap();
    bus.step(now(), &raw(3).await).await.unwrap();
    bus.apply(&Directive::Pause("counter".into())).unwrap();
    assert_eq!(
        bus.step(now(), &raw(5).await).await.unwrap(),
        vec![("counter".into(), 0)]
    );
    assert_eq!(
        bus.look("counter", "seen").unwrap(),
        Some(serde_json::json!(3))
    );
    bus.apply(&Directive::Resume("counter".into())).unwrap();
    // Nothing lost while paused: it reads on from its own position.
    assert_eq!(
        bus.step(now(), &raw(7).await).await.unwrap(),
        vec![("counter".into(), 1)]
    );
    assert_eq!(
        bus.look("counter", "seen").unwrap(),
        Some(serde_json::json!(7))
    );
    assert_eq!(sealed.lock().unwrap().len(), 2);
    bus.stop().await.unwrap();
}

#[tokio::test]
async fn keep_is_never_shed_essential_is_only_slowed_and_a_slowed_engine_steps_every_nth_time() {
    let mut bus = Bus::new();
    let mut keep = Counter::new("collector");
    keep.class = Class::Keep;
    let mut essential = Counter::new("rules");
    essential.class = Class::Essential;
    bus.register(Box::new(keep), out().0).unwrap();
    bus.register(Box::new(essential), out().0).unwrap();
    for refused in [
        Directive::Pause("collector".into()),
        Directive::Slow("collector".into(), 2),
        Directive::Pause("rules".into()),
        Directive::Slow("rules".into(), 0),
        Directive::Pause("nobody".into()),
    ] {
        assert!(bus.apply(&refused).is_err(), "{refused:?}");
    }
    bus.apply(&Directive::Slow("rules".into(), 3)).unwrap();
    let mut stepped = Vec::new();
    for n in 1..=6 {
        let step = bus.step(now(), &raw(n).await).await.unwrap();
        stepped.push(step.iter().find(|(e, _)| e == "rules").unwrap().1 > 0);
    }
    assert_eq!(stepped, vec![false, false, true, false, false, true]);
    bus.stop().await.unwrap();
}

#[tokio::test]
async fn only_the_governor_is_asked_and_its_directives_are_applied_after_the_step() {
    let mut bus = Bus::new();
    let mut guard = Counter::new("guard");
    guard.class = Class::Keep;
    guard.asks = vec![
        Directive::Pause("maths".into()),
        Directive::Pause("guard".into()),
    ];
    let mut other = Counter::new("maths");
    other.asks = vec![Directive::Pause("guard".into())];
    bus.register(Box::new(guard), out().0).unwrap();
    bus.register(Box::new(other), out().0).unwrap();
    // A governor must be keep; an engine that is not is refused.
    assert!(bus.govern("maths").is_err());
    assert!(bus.govern("nobody").is_err());
    bus.govern("guard").unwrap();
    bus.step(now(), &raw(2).await).await.unwrap();
    let states = bus.states();
    let of = |name: &str| states.iter().find(|s| s.name == name).unwrap().clone();
    // The governor's directive applied; its own pause refused (keep); maths was never asked.
    assert!(of("maths").paused);
    assert!(!of("guard").paused);
    assert_eq!(of("guard").class, Class::Keep);
    bus.stop().await.unwrap();
}

/// How a [`Faulty`] engine misbehaves.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fault {
    /// Its step refuses.
    Refuses,
    /// Its step never returns.
    Stalls,
    /// Its finish never returns.
    NeverFinishes,
}

/// An engine that misbehaves in one way (N08).
struct Faulty {
    name: &'static str,
    fault: Fault,
}
impl Engine for Faulty {
    fn name(&self) -> &str {
        self.name
    }
    fn subscribe(&self) -> Subscription {
        Subscription::default()
    }
    fn results(&self) -> BTreeSet<String> {
        BTreeSet::new()
    }
    fn limits(&self) -> Limits {
        Limits {
            class: Class::Deferrable,
            memory_bytes: NonZeroU64::new(1 << 20).unwrap(),
            cpu_ms_per_s: NonZeroU32::new(10).unwrap(),
            pools: Vec::new(),
        }
    }
    fn start<'a>(
        &'a mut self,
        _logs: &'a Logs,
        _out: &'a mut dyn LogStore,
    ) -> EngineFuture<'a, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }
    fn step<'a>(
        &'a mut self,
        _now: TimestampMs,
        _logs: &'a Logs,
        _out: &'a mut dyn LogStore,
    ) -> EngineFuture<'a, Result<usize, String>> {
        let fault = self.fault;
        Box::pin(async move {
            match fault {
                Fault::Refuses => Err("the fixture refuses".to_owned()),
                Fault::Stalls => std::future::pending().await,
                Fault::NeverFinishes => Ok(0),
            }
        })
    }
    fn look(&self, _question: &str) -> Option<serde_json::Value> {
        None
    }
    fn health(&self) -> Health {
        Health::Running
    }
    fn held_bytes(&self) -> u64 {
        0
    }
    fn finish<'a>(
        &'a mut self,
        _out: &'a mut dyn LogStore,
    ) -> EngineFuture<'a, Result<(), String>> {
        let fault = self.fault;
        Box::pin(async move {
            if fault == Fault::NeverFinishes {
                std::future::pending::<()>().await;
            }
            Ok(())
        })
    }
}

fn faulty(
    name: &'static str,
    fault: Fault,
    order: &Arc<Mutex<Vec<String>>>,
) -> (Box<dyn Engine>, Box<dyn EngineLog>) {
    let log = InMemoryLogStore::new(LogId::derived(EdgeId::new("edge-a").unwrap()));
    (
        Box::new(Faulty { name, fault }),
        Box::new(Ordered(Out(log, Arc::default()), name, order.clone())),
    )
}

fn guard(asks: Vec<Directive>) -> Counter {
    let mut guard = Counter::new("guard");
    guard.class = Class::Keep;
    guard.asks = asks;
    guard
}

#[tokio::test]
async fn a_refusing_engine_never_stops_the_others_or_the_governor() {
    let order = Arc::new(Mutex::new(Vec::new()));
    let mut bus = Bus::new();
    let (engine, log) = faulty("bad", Fault::Refuses, &order);
    bus.register(engine, log).unwrap();
    let (log, good_sealed) = out();
    bus.register(Box::new(Counter::new("good")), log).unwrap();
    let (log, _) = out();
    bus.register(Box::new(guard(vec![Directive::Pause("good".into())])), log)
        .unwrap();
    bus.govern("guard").unwrap();
    let refused = bus.step(now(), &raw(3).await).await;
    assert!(matches!(refused, Err(EngineError::Engine { ref engine, .. }) if engine == "bad"));
    // The engine after the refusing one still stepped and sealed; the governor was consulted.
    assert_eq!(good_sealed.lock().unwrap().len(), 1);
    assert!(bus.states().iter().any(|s| s.name == "good" && s.paused));
    let health: BTreeMap<_, _> = bus.health().into_iter().collect();
    assert!(matches!(&health["bad"], Health::Degraded(reason) if reason.contains("refuses")));
    assert_eq!(health["good"], Health::Running);
    bus.stop().await.unwrap();
}

#[tokio::test]
async fn a_stalled_engine_is_seen_by_the_watch_while_the_guard_stays_observable() {
    let order = Arc::new(Mutex::new(Vec::new()));
    let mut bus = Bus::new();
    let (log, _) = out();
    bus.register(Box::new(guard(Vec::new())), log).unwrap();
    bus.govern("guard").unwrap();
    let (engine, log) = faulty("stuck", Fault::Stalls, &order);
    bus.register(engine, log).unwrap();
    let watch = bus.watch();
    let logs = raw(1).await;
    let mut step = std::pin::pin!(bus.step(now(), &logs));
    // One poll: the guard steps and returns, the stalled engine never does.
    let polled = std::future::poll_fn(|cx| {
        use std::future::Future as _;
        std::task::Poll::Ready(step.as_mut().poll(cx).is_pending())
    })
    .await;
    assert!(polled);
    let seen = watch.observed();
    // Its start and its step both returned.
    assert_eq!(seen["guard"].returned, 2);
    assert!(seen["guard"].busy_since.is_none());
    assert!(seen["stuck"].busy_since.is_some());
    let later = Instant::now() + Duration::from_secs(60);
    assert_eq!(watch.stalled(later, Duration::from_secs(1)), ["stuck"]);
    assert!(watch.stalled(later, Duration::from_secs(3600)).is_empty());
}

#[tokio::test]
async fn a_bounded_stop_hands_back_an_unfinished_engine_and_still_closes_every_other_log() {
    let order = Arc::new(Mutex::new(Vec::new()));
    let mut bus = Bus::new();
    let (engine, log) = hoarder("first", &order);
    bus.register(engine, log).unwrap();
    let (engine, log) = faulty("hung", Fault::NeverFinishes, &order);
    bus.register(engine, log).unwrap();
    let (engine, log) = hoarder("last", &order);
    bus.register(engine, log).unwrap();
    bus.step(now(), &raw(1).await).await.unwrap();
    // A deadline that has already passed: each finish gets exactly one poll.
    let stopped = bus.stop_within(|| Box::pin(async {})).await;
    assert!(stopped.errors.is_empty());
    assert_eq!(
        stopped
            .unfinished
            .iter()
            .map(|u| u.engine.as_str())
            .collect::<Vec<_>>(),
        ["hung"]
    );
    assert_eq!(
        *order.lock().unwrap(),
        [
            "last finishes",
            "last closes",
            "first finishes",
            "first closes"
        ]
    );
}
