//! The health guard on the engine bus: a `keep` engine named the bus's governor. After each
//! step the bus hands it every engine's state; it measures the box, moves its watches, and
//! answers with what to shed or restore. What it saw and did is sealed as [`HealthEvent`]s on
//! its next step, through its own sealing port.
use crate::guard::{Guard, Measured};
use crate::probe::{Probe, cpu_percent};
use crate::record::{HealthEvent, LeaseRenewed};
use crate::settings::Settings;
use kyubi_core::{LogStore, Record, TimestampMs};
use kyubi_engine::{
    Class, Directive, Engine, EngineFuture, EngineState, Health, Limits, Logs, Subscription,
};
use std::collections::BTreeSet;
use std::num::{NonZeroU32, NonZeroU64};
use std::path::PathBuf;

/// Elapsed time on this box, ms (tests pass their own).
pub type Clock = Box<dyn Fn() -> u64 + Send>;
/// Wall time, ms, for the events (tests pass their own).
pub type Wall = Box<dyn Fn() -> i64 + Send>;

/// The guard as an engine.
pub struct HealthEngine {
    guard: Guard,
    probe: Box<dyn Probe>,
    /// The folder whose volume's free bytes are watched (the log's).
    volume: PathBuf,
    clock: Clock,
    wall: Wall,
    /// Its own budget on the bus.
    limits: Limits,
    /// The last CPU reading and when.
    cpu_last: Option<(u64, u64)>,
    /// What it saw or did since its last step, to seal.
    pending: Vec<Record>,
    /// As the site's primary: its fencing number, its name, how often it renews, when it last
    /// did (elapsed).
    lease: Option<Lease>,
}

struct Lease {
    fence: u64,
    holder: String,
    every_ms: u64,
    last: Option<u64>,
}

impl HealthEngine {
    /// The guard over `volume`'s disk, measuring with `probe`.
    pub fn new(
        settings: Settings,
        probe: Box<dyn Probe>,
        volume: PathBuf,
        clock: Clock,
        wall: Wall,
        memory_bytes: NonZeroU64,
        cpu_ms_per_s: NonZeroU32,
    ) -> Self {
        Self {
            guard: Guard::new(settings),
            probe,
            volume,
            clock,
            wall,
            limits: Limits {
                class: Class::Keep,
                memory_bytes,
                cpu_ms_per_s,
                pools: Vec::new(),
            },
            cpu_last: None,
            pending: Vec::new(),
            lease: None,
        }
    }

    /// This box is the site's primary, holding fencing number `fence`: it seals a lease every
    /// `every_ms` (the settings' `standby.lease_ms`) for a standby to read.
    #[must_use]
    pub fn primary(mut self, fence: u64, holder: &str, every_ms: u64) -> Self {
        self.lease = Some(Lease {
            fence,
            holder: holder.to_owned(),
            every_ms,
            last: None,
        });
        self
    }

    fn measure(&mut self) -> Measured {
        let now = (self.clock)();
        let cpu = match (self.probe.cpu_ms(), self.cpu_last) {
            (Ok(used), Some((before, at))) => {
                self.cpu_last = Some((used, now));
                cpu_percent(before, used, now.saturating_sub(at))
                    .ok_or_else(|| "no time passed since the last reading".to_owned())
            }
            (Ok(used), None) => {
                self.cpu_last = Some((used, now));
                Err("the first reading has no rate yet".into())
            }
            (Err(why), _) => Err(why),
        };
        Measured {
            elapsed_ms: now,
            memory: self.probe.memory_bytes().map(|b| b as f64),
            cpu,
            disk: self.probe.free_bytes(&self.volume).map(|b| b as f64),
        }
    }
}

impl Engine for HealthEngine {
    fn name(&self) -> &str {
        "health"
    }
    fn subscribe(&self) -> Subscription {
        // It reads no log: it measures the box and the bus tells it the engines' states.
        Subscription::default()
    }
    fn results(&self) -> BTreeSet<String> {
        BTreeSet::from(["HealthEvent".to_owned(), "LeaseRenewed".to_owned()])
    }
    fn limits(&self) -> Limits {
        self.limits.clone()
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
        out: &'a mut dyn LogStore,
    ) -> EngineFuture<'a, Result<usize, String>> {
        Box::pin(async move {
            if self.pending.is_empty() {
                return Ok(0);
            }
            let records = std::mem::take(&mut self.pending);
            let sealed = out.append(records).await.map_err(|e| e.to_string())?;
            self.pending.clear();
            Ok(sealed.len())
        })
    }
    fn look(&self, question: &str) -> Option<serde_json::Value> {
        match question {
            "levels" => serde_json::to_value(self.guard.levels()).ok(),
            "shed" => Some(serde_json::json!(
                self.guard
                    .shed()
                    .iter()
                    .map(|d| format!("{d:?}"))
                    .collect::<Vec<_>>()
            )),
            _ => None,
        }
    }
    fn health(&self) -> Health {
        Health::Running
    }
    fn held_bytes(&self) -> u64 {
        // Its watches and the events not yet sealed: small and bounded by the engines' count.
        self.pending.iter().map(|r| r.encoded_len() as u64).sum()
    }
    fn directives(&mut self, engines: &[EngineState]) -> Vec<Directive> {
        let measured = self.measure();
        let (seen, directives) = self.guard.tick(&measured, engines);
        let at_ms = (self.wall)();
        for s in seen {
            if let Ok(record) = Record::of(&HealthEvent {
                watch: s.watch,
                said: s.said,
                measured: s.measured,
                at_ms,
            }) {
                self.pending.push(record);
            }
        }
        if let Some(lease) = &mut self.lease
            && lease
                .last
                .is_none_or(|last| measured.elapsed_ms.saturating_sub(last) >= lease.every_ms)
        {
            lease.last = Some(measured.elapsed_ms);
            if let Ok(record) = Record::of(&LeaseRenewed {
                fence: lease.fence,
                holder: lease.holder.clone(),
                at_ms,
            }) {
                self.pending.push(record);
            }
        }
        directives
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use kyubi_core::testing::InMemoryLogStore;
    use kyubi_core::{EdgeId, Envelope, LogId};
    use kyubi_engine::{Bus, EngineLog};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};

    /// A box whose memory the test sets.
    struct Fake(Arc<AtomicU64>);
    impl Probe for Fake {
        fn memory_bytes(&self) -> Result<u64, String> {
            Ok(self.0.load(Ordering::SeqCst))
        }
        fn cpu_ms(&self) -> Result<u64, String> {
            Ok(0)
        }
        fn free_bytes(&self, _: &std::path::Path) -> Result<u64, String> {
            Ok(1 << 40)
        }
    }

    /// A deferrable engine that counts its steps.
    struct Busy(Arc<AtomicU64>);
    impl Engine for Busy {
        fn name(&self) -> &str {
            "maths"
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
            _: &'a Logs,
            _: &'a mut dyn LogStore,
        ) -> EngineFuture<'a, Result<(), String>> {
            Box::pin(async { Ok(()) })
        }
        fn step<'a>(
            &'a mut self,
            _: TimestampMs,
            _: &'a Logs,
            _: &'a mut dyn LogStore,
        ) -> EngineFuture<'a, Result<usize, String>> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Ok(0) })
        }
        fn look(&self, _: &str) -> Option<serde_json::Value> {
            None
        }
        fn health(&self) -> Health {
            Health::Running
        }
        fn held_bytes(&self) -> u64 {
            0
        }
    }

    struct Out(InMemoryLogStore, Arc<Mutex<Vec<Envelope>>>);
    impl kyubi_core::LogReplay for Out {
        fn log(&self) -> &LogId {
            self.0.log()
        }
        fn replay(
            &self,
            from: kyubi_core::SeqId,
        ) -> kyubi_core::BoxStream<'_, Result<Envelope, kyubi_core::LogStoreError>> {
            self.0.replay(from)
        }
        fn head(&self) -> Option<kyubi_core::ChainHead> {
            self.0.head()
        }
    }
    #[async_trait::async_trait]
    impl LogStore for Out {
        async fn append(
            &mut self,
            records: Vec<Record>,
        ) -> Result<Vec<Envelope>, kyubi_core::LogStoreError> {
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

    #[tokio::test]
    async fn the_guard_pauses_a_deferrable_engine_while_memory_is_short_and_seals_why() {
        let memory = Arc::new(AtomicU64::new(1));
        let elapsed = Arc::new(AtomicU64::new(0));
        let mut settings = Settings::shipped().unwrap();
        settings.watch.memory.hold_ms = 100;
        let clock = elapsed.clone();
        let guard = HealthEngine::new(
            settings,
            Box::new(Fake(memory.clone())),
            PathBuf::from("."),
            Box::new(move || clock.load(Ordering::SeqCst)),
            Box::new(|| 1_800_000_000_000),
            NonZeroU64::new(1 << 20).unwrap(),
            NonZeroU32::new(10).unwrap(),
        );
        let steps = Arc::new(AtomicU64::new(0));
        let mut bus = Bus::new();
        let (log, sealed) = out();
        bus.register(Box::new(guard), log).unwrap();
        bus.register(Box::new(Busy(steps.clone())), out().0)
            .unwrap();
        bus.govern("health").unwrap();
        let logs = Logs::new();
        // Memory short (above 2 GiB) for the hold: the maths engine is paused.
        memory.store(3 << 30, Ordering::SeqCst);
        for _ in 0..3 {
            elapsed.fetch_add(100, Ordering::SeqCst);
            bus.step(TimestampMs::new(0), &logs).await.unwrap();
        }
        let maths = bus
            .states()
            .into_iter()
            .find(|s| s.name == "maths")
            .unwrap();
        assert!(maths.paused);
        let before = steps.load(Ordering::SeqCst);
        elapsed.fetch_add(100, Ordering::SeqCst);
        bus.step(TimestampMs::new(0), &logs).await.unwrap();
        assert_eq!(
            steps.load(Ordering::SeqCst),
            before,
            "a paused engine is not stepped"
        );
        // Memory back: resumed after the hold.
        memory.store(1, Ordering::SeqCst);
        for _ in 0..3 {
            elapsed.fetch_add(100, Ordering::SeqCst);
            bus.step(TimestampMs::new(0), &logs).await.unwrap();
        }
        assert!(
            !bus.states()
                .into_iter()
                .find(|s| s.name == "maths")
                .unwrap()
                .paused
        );
        // Why, sealed: the memory level and the action.
        let events: Vec<HealthEvent> = sealed
            .lock()
            .unwrap()
            .iter()
            .map(|e| e.open::<HealthEvent>().unwrap().unwrap())
            .collect();
        let said: Vec<_> = events
            .iter()
            .map(|e| format!("{} {}", e.watch, e.said))
            .collect();
        assert!(said.contains(&"memory short".to_owned()), "{said:?}");
        assert!(said.contains(&"shed paused maths".to_owned()), "{said:?}");
        assert!(said.contains(&"shed resumed maths".to_owned()), "{said:?}");
        assert_eq!(
            bus.look("health", "levels").unwrap().unwrap()["memory"],
            "ok"
        );
        bus.stop().await.unwrap();
    }

    #[tokio::test]
    async fn a_primary_seals_its_lease_every_lease_ms() {
        let elapsed = Arc::new(AtomicU64::new(0));
        let clock = elapsed.clone();
        let guard = HealthEngine::new(
            Settings::shipped().unwrap(),
            Box::new(Fake(Arc::new(AtomicU64::new(1)))),
            PathBuf::from("."),
            Box::new(move || clock.load(Ordering::SeqCst)),
            Box::new(|| 0),
            NonZeroU64::new(1 << 20).unwrap(),
            NonZeroU32::new(10).unwrap(),
        )
        .primary(7, "box-a", 1_000);
        let mut bus = Bus::new();
        let (log, sealed) = out();
        bus.register(Box::new(guard), log).unwrap();
        bus.govern("health").unwrap();
        for _ in 0..10 {
            elapsed.fetch_add(500, Ordering::SeqCst);
            bus.step(TimestampMs::new(0), &Logs::new()).await.unwrap();
        }
        bus.stop().await.unwrap();
        let leases: Vec<LeaseRenewed> = sealed
            .lock()
            .unwrap()
            .iter()
            .filter_map(|e| e.open::<LeaseRenewed>().and_then(Result::ok))
            .collect();
        // Every 1,000 ms over 5,000 ms (each sealed on the step after it was due).
        assert!((4..=5).contains(&leases.len()), "{}", leases.len());
        assert!(leases.iter().all(|l| l.fence == 7 && l.holder == "box-a"));
    }
}
