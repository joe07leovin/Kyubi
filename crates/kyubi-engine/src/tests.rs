#![allow(clippy::unwrap_used)]
use super::*;
use kyubi_core::testing::{InMemoryLogStore, sample_log, sample_records};
use kyubi_core::{DecodeError, Decoder, EdgeId, Encoder, LogId};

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

/// A fake engine: reads check results, counts them, seals the running count.
struct Counter {
    name: &'static str,
    seen: u64,
    checkpoint: Option<SeqId>,
    seal_foreign: bool,
}
impl Counter {
    fn new(name: &'static str) -> Self {
        Self {
            name,
            seen: 0,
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
    fn start(&mut self) -> Result<Option<SeqId>, String> {
        Ok(self.checkpoint)
    }
    fn take(&mut self, changes: &[Envelope]) -> Result<Vec<Record>, String> {
        self.seen += changes.len() as u64;
        if self.seal_foreign {
            return Ok(sample_records(1..2));
        }
        Ok(vec![
            Record::of(&Count(self.seen)).map_err(|e| e.to_string())?,
        ])
    }
    fn look(&self, question: &str) -> Option<serde_json::Value> {
        (question == "seen").then(|| serde_json::json!(self.seen))
    }
    fn health(&self) -> Health {
        Health::Running
    }
    fn stop(&mut self) {}
}

async fn sealed(store: &InMemoryLogStore) -> Vec<Envelope> {
    store
        .replay(SeqId::FIRST)
        .map(|e| e.unwrap())
        .collect()
        .await
}

fn output() -> InMemoryLogStore {
    InMemoryLogStore::new(LogId::derived(EdgeId::new("edge-a").unwrap()))
}

#[tokio::test]
async fn an_engine_gets_only_what_it_subscribes_to_once_and_seals_its_own_kinds() {
    let mut input = InMemoryLogStore::new(sample_log());
    input.append(sample_records(1..4)).await.unwrap();
    let mut out = output();
    let mut bus = Bus::new();
    bus.register(Box::new(Counter::new("counter"))).unwrap();
    let step = bus.step(&input, &mut out, 100).await.unwrap();
    assert_eq!(step.engines, vec![("counter".to_owned(), 3, 1)]);
    assert_eq!(
        bus.look("counter", "seen").unwrap(),
        Some(serde_json::json!(3))
    );
    // Nothing new: nothing handed, nothing sealed.
    let again = bus.step(&input, &mut out, 100).await.unwrap();
    assert_eq!(again.engines, vec![("counter".to_owned(), 0, 0)]);
    // Only what changed after its position.
    input.append(sample_records(4..6)).await.unwrap();
    let more = bus.step(&input, &mut out, 100).await.unwrap();
    assert_eq!(more.engines, vec![("counter".to_owned(), 2, 1)]);
    let sealed: Vec<_> = sealed(&out)
        .await
        .iter()
        .map(|e| e.open::<Count>())
        .collect();
    assert_eq!(sealed.len(), 2);
    assert_eq!(sealed[1].clone().unwrap().unwrap(), Count(5));
}

#[tokio::test]
async fn an_engine_restarts_from_its_checkpoint() {
    let mut input = InMemoryLogStore::new(sample_log());
    input.append(sample_records(1..6)).await.unwrap();
    let mut counter = Counter::new("counter");
    counter.checkpoint = Some(SeqId::new(3).unwrap());
    let mut bus = Bus::new();
    bus.register(Box::new(counter)).unwrap();
    let step = bus.step(&input, &mut output(), 100).await.unwrap();
    assert_eq!(step.engines, vec![("counter".to_owned(), 2, 1)]);
}

#[tokio::test]
async fn a_kind_the_engine_does_not_declare_is_refused_and_nothing_is_sealed() {
    let mut input = InMemoryLogStore::new(sample_log());
    input.append(sample_records(1..3)).await.unwrap();
    let mut counter = Counter::new("counter");
    counter.seal_foreign = true;
    let mut bus = Bus::new();
    bus.register(Box::new(counter)).unwrap();
    let mut out = output();
    let refused = bus.step(&input, &mut out, 100).await.unwrap_err();
    assert!(
        matches!(refused, EngineError::NotItsKind { .. }),
        "{refused}"
    );
    assert!(sealed(&out).await.is_empty());
}

#[test]
fn engines_are_data_named_once_and_asked_only_through_the_bus() {
    let mut bus = Bus::new();
    bus.register(Box::new(Counter::new("a"))).unwrap();
    bus.register(Box::new(Counter::new("b"))).unwrap();
    assert_eq!(
        bus.register(Box::new(Counter::new("a"))),
        Err(EngineError::Duplicate("a".into()))
    );
    assert_eq!(bus.look("c", "seen"), Err(EngineError::Unknown("c".into())));
    assert_eq!(bus.limits().len(), 2);
    assert_eq!(
        bus.health(),
        vec![("a".into(), Health::Running), ("b".into(), Health::Running)]
    );
}

#[tokio::test]
async fn a_page_bounds_what_one_step_reads() {
    let mut input = InMemoryLogStore::new(sample_log());
    input.append(sample_records(1..11)).await.unwrap();
    let mut bus = Bus::new();
    bus.register(Box::new(Counter::new("counter"))).unwrap();
    let mut out = output();
    let first = bus.step(&input, &mut out, 4).await.unwrap();
    assert_eq!(first.engines, vec![("counter".to_owned(), 4, 1)]);
    let second = bus.step(&input, &mut out, 100).await.unwrap();
    assert_eq!(second.engines, vec![("counter".to_owned(), 6, 1)]);
}
