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
}
impl Counter {
    fn new(name: &'static str) -> Self {
        Self {
            name,
            seen: 0,
            position: None,
            checkpoint: None,
            seal_foreign: false,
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
            memory_bytes: NonZeroU64::new(1 << 20).unwrap(),
            cpu_ms_per_s: NonZeroU32::new(10).unwrap(),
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
    assert_eq!(
        bus.health(),
        vec![("a".into(), Health::Running), ("b".into(), Health::Running)]
    );
}
