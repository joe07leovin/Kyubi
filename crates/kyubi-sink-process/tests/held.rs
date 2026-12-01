//! A package that says its output is held (an archive kept paused, a replay it cannot check)
//! shows as held on the host: no failure, no outage, no restart spent, and it delivers again
//! once the package stops saying so.
#![allow(clippy::unwrap_used)]
use async_trait::async_trait;
use kyubi_adapter_contract::{
    adapter_sink::{DeliveryPolicy, PositionStore},
    operations::{DestinationState, LinkObserver, LinkState, PublishObserver},
};
use kyubi_core::{LogId, LogStore, SeqId, Sink, testing::InMemoryLogStore};
use kyubi_sink_process::{Delivery, DeliveryFactory, Error, FilePositions, Held, ProcessSink};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU32, Ordering},
};
use std::time::Duration;

#[derive(Debug, Default)]
struct Seen {
    states: Mutex<Vec<DestinationState>>,
    failures: AtomicU32,
    outages: AtomicU32,
}
impl LinkObserver for Seen {
    fn link(&self, _: LinkState) {}
}
impl PublishObserver for Seen {
    fn state(&self, state: &DestinationState) {
        self.states.lock().unwrap().push(state.clone());
    }
    fn failure(&self, _: &str) {
        self.failures.fetch_add(1, Ordering::SeqCst);
    }
    fn outage(&self, _: &str) {
        self.outages.fetch_add(1, Ordering::SeqCst);
    }
    fn acknowledged(&self, _: Duration) {}
}

/// Held on its first `held` opens (as a package says it), then delivering.
struct Factory {
    held: u32,
    opens: AtomicU32,
    delivered: Mutex<Vec<u64>>,
    /// Held from `deliver` instead of from `open`.
    on_deliver: bool,
}
struct Session(Arc<Factory>);
#[async_trait]
impl Delivery for Session {
    async fn deliver(&mut self, envelopes: Vec<Vec<u8>>) -> Result<SeqId, Error> {
        if self.0.on_deliver && self.0.opens.load(Ordering::SeqCst) <= self.0.held {
            return Err(Error::Held(held()));
        }
        let batch = kyubi_adapter_contract::adapter_sink::decode_chain(&envelopes)
            .map_err(|_| Error::Protocol)?;
        self.0
            .delivered
            .lock()
            .unwrap()
            .extend(batch.iter().map(|e| e.id().get()));
        Ok(batch.last().ok_or(Error::Protocol)?.id())
    }
    async fn close(&mut self) -> Result<(), Error> {
        Ok(())
    }
}
struct Wrapped(Arc<Factory>);
#[async_trait]
impl DeliveryFactory for Wrapped {
    async fn open(&self, _: &LogId) -> Result<Box<dyn Delivery>, Error> {
        let n = self.0.opens.fetch_add(1, Ordering::SeqCst) + 1;
        if !self.0.on_deliver && n <= self.0.held {
            return Err(Error::Held(held()));
        }
        Ok(Box::new(Session(self.0.clone())))
    }
}
fn held() -> Held {
    Held::new("the archive is paused for a removal", "removal r1 since 7")
}

async fn run_until_delivered(on_deliver: bool) -> (Arc<Factory>, Arc<Seen>) {
    let dir = tempfile::tempdir().unwrap();
    let factory = Arc::new(Factory {
        held: 3,
        opens: AtomicU32::new(0),
        delivered: Mutex::default(),
        on_deliver,
    });
    let policy: DeliveryPolicy = toml::from_str(kyubi_config::installed_sinks::DEFAULTS).unwrap();
    let mut host = kyubi_config::installed_sinks::destination_host(None, "out").unwrap();
    host.wait_initial_ms = 1.try_into().unwrap();
    host.wait_max_ms = 1.try_into().unwrap();
    let positions: Arc<dyn PositionStore> = Arc::new(FilePositions::new(dir.path().join("out")));
    let seen = Arc::new(Seen::default());
    let mut sink = ProcessSink::new(
        "out".into(),
        policy,
        host,
        Arc::new(Wrapped(factory.clone())),
        positions,
    )
    .unwrap()
    .observed(seen.clone());
    let mut log = InMemoryLogStore::new(kyubi_core::testing::sample_log());
    log.append(kyubi_core::testing::sample_records(1..4))
        .await
        .unwrap();
    let (stop, stopped) = tokio::sync::watch::channel(false);
    let shutdown = Box::pin(async move {
        let mut stopped = stopped;
        let _ = stopped.wait_for(|stop| *stop).await;
    });
    let watch = {
        let factory = factory.clone();
        async move {
            while factory.delivered.lock().unwrap().len() < 3 {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
            stop.send(true).unwrap();
        }
    };
    let Ok((result, ())) = tokio::time::timeout(Duration::from_secs(30), async {
        tokio::join!(sink.run(&mut log, shutdown), watch)
    })
    .await
    else {
        panic!("a held output delivers again once it is not held");
    };
    result.unwrap();
    (factory, seen)
}

#[tokio::test]
async fn a_package_that_holds_its_open_shows_held_not_down_and_delivers_after() {
    let (factory, seen) = run_until_delivered(false).await;
    check(&factory, &seen);
}

#[tokio::test]
async fn a_package_that_holds_a_delivery_shows_held_not_down_and_delivers_after() {
    let (factory, seen) = run_until_delivered(true).await;
    check(&factory, &seen);
}

fn check(factory: &Factory, seen: &Seen) {
    assert_eq!(*factory.delivered.lock().unwrap(), [1, 2, 3]);
    let states = seen.states.lock().unwrap();
    let held: Vec<_> = states
        .iter()
        .filter(|s| matches!(s, DestinationState::Held { .. }))
        .collect();
    assert_eq!(held.len(), 3, "{states:?}");
    for state in held {
        assert_eq!(state.cause(), Some("the archive is paused for a removal"));
    }
    assert!(
        states.iter().all(|s| !matches!(
            s,
            DestinationState::Waiting { .. } | DestinationState::Down { .. }
        )),
        "a held output is never shown as waiting or down: {states:?}"
    );
    assert_eq!(
        seen.failures.load(Ordering::SeqCst),
        0,
        "no failure counted"
    );
    assert_eq!(seen.outages.load(Ordering::SeqCst), 0, "no outage counted");
}
