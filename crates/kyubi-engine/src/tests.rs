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

/// What a troubled engine does.
enum Trouble {
    /// Every step refuses.
    Refuses,
    /// A step says it has begun, then waits until it is let go (a step that does not return).
    Stuck(
        std::sync::mpsc::Sender<()>,
        Arc<Mutex<std::sync::mpsc::Receiver<()>>>,
    ),
    /// Steps well, but its finish never returns.
    NeverFinishes,
}
struct Troubled {
    name: &'static str,
    trouble: Trouble,
    order: Arc<Mutex<Vec<String>>>,
}
impl Engine for Troubled {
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
        Box::pin(async move {
            match &self.trouble {
                Trouble::Refuses => Err("the fixture refuses".into()),
                Trouble::Stuck(entered, release) => {
                    entered.send(()).unwrap();
                    // The dedicated test thread blocks here until the test lets it go.
                    release.lock().unwrap().recv().unwrap();
                    Ok(0)
                }
                Trouble::NeverFinishes => Ok(0),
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
        self.order
            .lock()
            .unwrap()
            .push(format!("{} finishes", self.name));
        if matches!(self.trouble, Trouble::NeverFinishes) {
            return Box::pin(std::future::pending());
        }
        Box::pin(async { Ok(()) })
    }
}

/// The governor of these tests: keep, and it remembers every state it was shown.
struct Seer(Counter, Arc<Mutex<Vec<Vec<EngineState>>>>);
impl Engine for Seer {
    fn name(&self) -> &str {
        self.0.name()
    }
    fn subscribe(&self) -> Subscription {
        self.0.subscribe()
    }
    fn results(&self) -> BTreeSet<String> {
        self.0.results()
    }
    fn limits(&self) -> Limits {
        self.0.limits()
    }
    fn start<'a>(
        &'a mut self,
        logs: &'a Logs,
        out: &'a mut dyn LogStore,
    ) -> EngineFuture<'a, Result<(), String>> {
        self.0.start(logs, out)
    }
    fn step<'a>(
        &'a mut self,
        now: TimestampMs,
        logs: &'a Logs,
        out: &'a mut dyn LogStore,
    ) -> EngineFuture<'a, Result<usize, String>> {
        self.0.step(now, logs, out)
    }
    fn look(&self, question: &str) -> Option<serde_json::Value> {
        self.0.look(question)
    }
    fn health(&self) -> Health {
        Health::Running
    }
    fn held_bytes(&self) -> u64 {
        self.0.held_bytes()
    }
    fn directives(&mut self, engines: &[EngineState]) -> Vec<Directive> {
        self.1.lock().unwrap().push(engines.to_vec());
        Vec::new()
    }
}

/// Audit N08: an engine registered before the others that keeps refusing hides nothing. The
/// healthy engines after it are still stepped, and the governor still sees every state, the
/// refusing one marked with its fault; the bus says the refusal; a good step clears the fault.
#[tokio::test]
async fn an_engine_that_refuses_neither_stops_the_others_nor_hides_the_bus_from_its_governor() {
    let order = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut bus = Bus::new();
    bus.register(
        Box::new(Troubled {
            name: "maths",
            trouble: Trouble::Refuses,
            order: order.clone(),
        }),
        out().0,
    )
    .unwrap();
    bus.register(Box::new(Counter::new("rules")), out().0)
        .unwrap();
    let mut guard = Counter::new("guard");
    guard.class = Class::Keep;
    bus.register(Box::new(Seer(guard, seen.clone())), out().0)
        .unwrap();
    bus.govern("guard").unwrap();
    for n in 1..=3 {
        let refused = bus.step(now(), &raw(n).await).await;
        assert!(
            matches!(&refused, Err(EngineError::Engine { engine, .. }) if engine == "maths"),
            "{refused:?}"
        );
    }
    // The engine after the refusing one read every check.
    assert_eq!(
        bus.look("rules", "seen").unwrap(),
        Some(serde_json::json!(3))
    );
    // The governor was asked on every step and saw the fault each time.
    {
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 3);
        for states in seen.iter() {
            let maths = states.iter().find(|s| s.name == "maths").unwrap();
            assert_eq!(maths.fault.as_deref(), Some("the fixture refuses"));
            let rules = states.iter().find(|s| s.name == "rules").unwrap();
            assert_eq!(rules.fault, None);
        }
    }
    bus.stop().await.unwrap();
}

/// Audit N08: a step that does not return is seen and named from outside the bus (a watchdog's
/// thread), with when it began, while the bus is stuck in it; the bus never cuts it in half.
#[test]
fn a_step_that_does_not_return_is_seen_from_outside_the_bus() {
    let (entered, began) = std::sync::mpsc::channel();
    let (release, released) = std::sync::mpsc::channel::<()>();
    let (watch_to, watch_from) = std::sync::mpsc::channel();
    let order = Arc::new(Mutex::new(Vec::new()));
    let busy = std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        runtime.block_on(async move {
            let mut bus = Bus::new();
            bus.register(
                Box::new(Troubled {
                    name: "maths",
                    trouble: Trouble::Stuck(entered, Arc::new(Mutex::new(released))),
                    order,
                }),
                out().0,
            )
            .unwrap();
            watch_to.send(bus.watch()).unwrap();
            bus.step(now(), &Logs::new()).await.unwrap();
            bus.stop().await.unwrap();
        });
    });
    let watch = watch_from.recv().unwrap();
    began.recv().unwrap();
    // The bus is inside the step now: the watchdog sees which engine, which call, since when.
    let stuck = watch.busy().unwrap();
    assert_eq!((stuck.engine.as_str(), stuck.call), ("maths", "step"));
    assert!(stuck.since <= std::time::Instant::now());
    assert_eq!(watch.busy().unwrap().since, stuck.since, "the same call");
    release.send(()).unwrap();
    busy.join().unwrap();
    assert_eq!(watch.busy(), None, "nothing in a call once it returned");
}

/// Audit N08: a finish that never returns does not keep the logs open. Shutdown waits for it
/// until the caller's deadline, says so, and still closes its log and every later one, in
/// reverse order as always.
#[tokio::test]
async fn a_finish_that_never_returns_does_not_keep_the_other_logs_open() {
    let order = Arc::new(Mutex::new(Vec::new()));
    let mut bus = Bus::new();
    let (engine, log) = hoarder("first", &order);
    bus.register(engine, log).unwrap();
    let stuck_log = InMemoryLogStore::new(LogId::derived(EdgeId::new("edge-a").unwrap()));
    bus.register(
        Box::new(Troubled {
            name: "stuck",
            trouble: Trouble::NeverFinishes,
            order: order.clone(),
        }),
        Box::new(Ordered(
            Out(stuck_log, Arc::default()),
            "stuck",
            order.clone(),
        )),
    )
    .unwrap();
    let (engine, log) = hoarder("last", &order);
    bus.register(engine, log).unwrap();
    bus.step(now(), &raw(1).await).await.unwrap();
    // The deadline the caller gives: here one that has already passed, so no clock is waited on.
    let passed: &dyn Fn() -> EngineFuture<'static, ()> = &|| Box::pin(std::future::ready(()));
    let stopped = bus.stop_within(Some(passed)).await;
    assert!(
        matches!(&stopped, Err(EngineError::Engine { engine, reason }) if engine == "stuck" && reason.contains("in time")),
        "{stopped:?}"
    );
    assert_eq!(
        *order.lock().unwrap(),
        [
            "last finishes",
            "last closes",
            "stuck finishes",
            "stuck closes",
            "first finishes",
            "first closes"
        ]
    );
}
