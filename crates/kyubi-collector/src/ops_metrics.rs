//! Bounded transient measurements. No I/O, callbacks never await or perform filesystem work.
use kyubi_adapter_contract::operations::{LinkObserver, LinkSample, LinkState, PublishObserver};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
#[derive(Debug, Default, Clone)]
/// What a delivery link reports.
pub struct Sample {
    pub peer_versions: Vec<kyubi_adapter_contract::adapter_versions::PeerVersion>,
    /// The broker it delivers to.
    pub broker: Option<String>,
    pub diagnostic: Option<String>,
    /// The last record the peer acknowledged.
    pub acknowledged: Option<kyubi_core::SeqId>,
    pub link: Option<LinkSample>,
    /// The last acknowledgement round trip.
    pub puback: Option<Duration>,
    pub puback_at: Option<kyubi_core::TimestampMs>,
    pub state: Option<&'static str>,
    /// When the current fault began; None while it delivers.
    pub down_since: Option<kyubi_core::TimestampMs>,
    /// An output's: when it opened. Until its peer confirms a position it delivers nothing
    /// anyone can count on, so that is a fault from the time it opened.
    pub opened: Option<kyubi_core::TimestampMs>,
    /// When the link tries again.
    pub next_try: Option<kyubi_core::TimestampMs>,
    pub sizes: Option<kyubi_adapter_contract::operations::DeliverySizes>,
    /// The mapped fields the last contract check could not check against the target itself.
    pub unchecked: Vec<kyubi_adapter_contract::operations::UncheckedField>,
}
/// The one rule for when a fault began, for every source and output the screens show: set as
/// one begins (at `at`), kept while it lasts, cleared when it ends, so each later fault of the
/// same source or output has its own start.
pub(crate) fn fault_start(
    start: &mut Option<kyubi_core::TimestampMs>,
    faulty: bool,
    at: kyubi_core::TimestampMs,
) {
    if !faulty {
        *start = None;
    } else if start.is_none() {
        *start = Some(at);
    }
}
impl Sample {
    /// A fault as the screens show it: a cause, or down, stopped or held, or an opened output
    /// whose peer has confirmed no position yet.
    fn faulty(&self) -> bool {
        self.diagnostic.is_some()
            || matches!(self.state, Some("down" | "stopped" | "held"))
            || (self.opened.is_some() && self.acknowledged.is_none())
    }
    fn mark(&mut self, now: kyubi_core::TimestampMs) {
        let faulty = self.faulty();
        fault_start(&mut self.down_since, faulty, now);
    }
}
#[derive(Debug)]
/// One delivery link's metrics, stamped with the engine's clock.
pub struct LinkMetrics(Mutex<Sample>, crate::engine_ports::Clock);
impl LinkMetrics {
    /// A link sample that stamps with the engine's clock.
    pub fn new(clock: crate::engine_ports::Clock) -> Self {
        Self(Mutex::default(), clock)
    }
    /// An output's link sample, opened now: a fault from now until its peer confirms a position.
    pub(crate) fn opened(clock: crate::engine_ports::Clock) -> Self {
        let now = clock.now();
        let mut sample = Sample {
            opened: Some(now),
            ..Sample::default()
        };
        sample.mark(now);
        Self(Mutex::new(sample), clock)
    }
    /// The engine's time now.
    pub(crate) fn now(&self) -> kyubi_core::TimestampMs {
        self.1.now()
    }
    pub fn snapshot(&self) -> Sample {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}
impl LinkObserver for LinkMetrics {
    fn versions(&self, versions: &[kyubi_adapter_contract::adapter_versions::PeerVersion]) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .peer_versions = versions.to_vec();
    }
    fn link(&self, state: LinkState) {
        let mut sample = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        sample.link = Some(LinkSample {
            state,
            at: self.1.now(),
        });
        if state == LinkState::Up {
            sample.diagnostic = None;
        }
        if state != LinkState::Up {
            sample.puback = None;
            sample.puback_at = None;
        }
        sample.mark(self.1.now());
    }
}
impl PublishObserver for LinkMetrics {
    fn failure(&self, reason: &str) {
        let mut sample = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        sample.diagnostic = Some(reason.into());
        sample.mark(self.1.now());
    }
    fn delivered(&self, through: Option<kyubi_core::SeqId>) {
        let mut sample = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        sample.acknowledged = through;
        sample.mark(self.1.now());
    }
    fn broker(&self, address: &str) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).broker = Some(address.to_owned());
    }
    fn state(&self, state: &kyubi_adapter_contract::operations::DestinationState) {
        let mut sample = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        sample.state = Some(state.word());
        sample.next_try = state.next_try().map(|wait| {
            let now = self.1.now().get();
            kyubi_core::TimestampMs::new(
                now.saturating_add(i64::try_from(wait.as_millis()).unwrap_or(i64::MAX)),
            )
        });
        sample.diagnostic = state.cause().map(str::to_owned);
        sample.mark(self.1.now());
    }
    fn acknowledged(&self, elapsed: Duration) {
        let mut sample = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        sample.puback = Some(elapsed);
        sample.puback_at = Some(self.1.now());
    }
    fn sizes(&self, sizes: &kyubi_adapter_contract::operations::DeliverySizes) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).sizes = Some(*sizes);
    }
    fn unchecked(&self, fields: &[kyubi_adapter_contract::operations::UncheckedField]) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .unchecked = fields.to_vec();
    }
}
#[derive(Debug)]
pub(crate) struct Metrics {
    clock: crate::engine_ports::Clock,
    faces: Mutex<BTreeMap<String, (u64, Arc<LinkMetrics>)>>,
    next: std::sync::atomic::AtomicU64,
    generations: Mutex<BTreeMap<String, std::sync::Weak<std::sync::atomic::AtomicU64>>>,
}
impl Metrics {
    pub(crate) fn clock(&self) -> crate::engine_ports::Clock {
        self.clock.clone()
    }
    pub(crate) fn now(&self) -> kyubi_core::TimestampMs {
        self.clock.now()
    }
    pub(crate) fn new(clock: crate::engine_ports::Clock) -> Self {
        Self {
            clock,
            faces: Mutex::default(),
            next: std::sync::atomic::AtomicU64::default(),
            generations: Mutex::default(),
        }
    }
    // Register only actual connection attempts; validation-only builders cannot replace active metrics.
    pub fn face(self: &Arc<Self>, name: &str) -> Arc<dyn PublishObserver> {
        let current = {
            let mut generations = self
                .generations
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            generations.retain(|_, state| state.strong_count() > 0);
            if let Some(current) = generations.get(name).and_then(std::sync::Weak::upgrade) {
                current
            } else {
                let current = Arc::new(std::sync::atomic::AtomicU64::new(0));
                generations.insert(name.into(), Arc::downgrade(&current));
                current
            }
        };
        Arc::new(Face {
            current,
            name: name.into(),
            generation: self.next.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            owner: self.clone(),
            sample: Arc::new(LinkMetrics::opened(self.clock.clone())),
        })
    }
    pub fn faces(&self) -> Vec<(String, Sample)> {
        self.faces
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .map(|(name, (_, sample))| (name.clone(), sample.snapshot()))
            .collect()
    }
}
#[derive(Debug)]
struct Face {
    name: String,
    generation: u64,
    owner: Arc<Metrics>,
    sample: Arc<LinkMetrics>,
    current: Arc<std::sync::atomic::AtomicU64>,
}
impl LinkObserver for Face {
    fn versions(&self, versions: &[kyubi_adapter_contract::adapter_versions::PeerVersion]) {
        self.sample.versions(versions);
    }
    fn link(&self, state: LinkState) {
        self.sample.link(state);
        self.register();
    }
}
impl Face {
    /// This face becomes the one shown for its name, unless a newer one already is.
    fn register(&self) {
        self.current
            .fetch_max(self.generation, std::sync::atomic::Ordering::AcqRel);
        let mut faces = self
            .owner
            .faces
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if self.current.load(std::sync::atomic::Ordering::Acquire) == self.generation
            && faces
                .get(&self.name)
                .is_none_or(|(generation, _)| *generation <= self.generation)
        {
            faces.insert(self.name.clone(), (self.generation, self.sample.clone()));
        }
    }
}
impl PublishObserver for Face {
    fn failure(&self, reason: &str) {
        self.sample.failure(reason);
    }
    fn delivered(&self, through: Option<kyubi_core::SeqId>) {
        self.sample.delivered(through);
    }
    fn broker(&self, address: &str) {
        self.sample.broker(address);
    }
    fn state(&self, state: &kyubi_adapter_contract::operations::DestinationState) {
        self.sample.state(state);
        // An output held before it ever connects is shown too: its state is all there is.
        if matches!(
            state,
            kyubi_adapter_contract::operations::DestinationState::Held { .. }
        ) {
            self.register();
        }
    }
    fn acknowledged(&self, elapsed: Duration) {
        self.sample.acknowledged(elapsed);
    }
    fn sizes(&self, sizes: &kyubi_adapter_contract::operations::DeliverySizes) {
        self.sample.sizes(sizes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn old_publisher_events_and_validation_builds_cannot_replace_new_status() {
        let metrics = Arc::new(Metrics::new(crate::engine_ports::system_clock()));
        let old = metrics.face("json");
        old.link(LinkState::Up);
        let new = metrics.face("json");
        new.link(LinkState::Up);
        new.acknowledged(Duration::from_micros(4));
        let _validation_only = metrics.face("json");
        old.link(LinkState::Closed);
        let sample = &metrics.faces()[0].1;
        assert_eq!(sample.link.unwrap().state, LinkState::Up);
        assert_eq!(sample.puback, Some(Duration::from_micros(4)));
    }
}

impl Drop for Face {
    fn drop(&mut self) {
        let mut faces = self
            .owner
            .faces
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if faces
            .get(&self.name)
            .is_some_and(|(generation, _)| *generation == self.generation)
        {
            faces.remove(&self.name);
        }
    }
}

#[cfg(test)]
mod retirement_tests {
    use super::*;
    #[test]
    fn arbitrary_destination_names_are_retired_and_stale_observers_cannot_resurrect_them() {
        let metrics = Arc::new(Metrics::new(crate::engine_ports::system_clock()));
        let old = metrics.face("destination");
        old.link(LinkState::Up);
        let new = metrics.face("destination");
        new.link(LinkState::Up);
        drop(new);
        old.link(LinkState::Up);
        assert!(metrics.faces().is_empty());
        drop(old);
        for index in 0..64 {
            let face = metrics.face(&format!("destination-{index}"));
            face.link(LinkState::Down);
            drop(face);
            assert!(metrics.faces().is_empty());
        }
        assert!(
            metrics
                .generations
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .len()
                <= 1
        );
    }
}

#[cfg(test)]
mod failure_tests {
    use super::*;
    #[test]
    fn destination_failure_survives_until_an_actual_recovery() {
        let metrics = Arc::new(Metrics::new(crate::engine_ports::system_clock()));
        let face = metrics.face("destination");
        face.failure("down: fixture path: connection refused (os error 10061)");
        face.link(LinkState::Down);
        let sample = &metrics.faces()[0].1;
        assert_eq!(sample.link.unwrap().state, LinkState::Down);
        assert!(
            sample
                .diagnostic
                .as_ref()
                .unwrap()
                .contains("os error 10061")
        );
        face.link(LinkState::Up);
        assert!(metrics.faces()[0].1.diagnostic.is_none());
    }
}

#[cfg(test)]
mod fault_start_tests {
    use super::*;
    use kyubi_adapter_contract::operations::DestinationState;
    use std::sync::atomic::{AtomicI64, Ordering};
    /// A clock the test moves by hand.
    #[derive(Debug, Default)]
    struct Hand(AtomicI64);
    impl crate::engine_ports::WallClock for Hand {
        fn now(&self) -> kyubi_core::TimestampMs {
            kyubi_core::TimestampMs::new(self.0.load(Ordering::Acquire))
        }
    }
    #[test]
    fn each_stop_of_an_output_has_its_own_start_and_a_delivering_output_has_none() {
        let hand = Arc::new(Hand::default());
        let metrics = Arc::new(Metrics::new(hand.clone()));
        let face = metrics.face("lake");
        face.link(LinkState::Up);
        face.delivered(Some(kyubi_core::SeqId::FIRST));
        let since = || metrics.faces()[0].1.down_since;
        assert_eq!(since(), None);
        hand.0.store(1_000, Ordering::Release);
        face.state(&DestinationState::Stopped {
            cause: "refused".into(),
        });
        assert_eq!(since(), Some(kyubi_core::TimestampMs::new(1_000)));
        // Still the same fault: its start does not move.
        hand.0.store(2_000, Ordering::Release);
        face.failure("refused again");
        face.state(&DestinationState::Held {
            cause: "contract broken".into(),
            next_check: Duration::from_secs(1),
        });
        assert_eq!(since(), Some(kyubi_core::TimestampMs::new(1_000)));
        // It delivers again, then stops again later: a new fault with its own start.
        hand.0.store(3_000, Ordering::Release);
        face.state(&DestinationState::Delivering);
        assert_eq!(since(), None);
        hand.0.store(4_000, Ordering::Release);
        face.state(&DestinationState::Down {
            cause: "refused".into(),
            next_try: Duration::from_secs(1),
        });
        assert_eq!(since(), Some(kyubi_core::TimestampMs::new(4_000)));
    }
    #[test]
    fn an_output_never_confirmed_is_a_fault_from_when_it_opened() {
        let hand = Arc::new(Hand::default());
        let metrics = Arc::new(Metrics::new(hand.clone()));
        hand.0.store(500, Ordering::Release);
        let face = metrics.face("lake");
        hand.0.store(900, Ordering::Release);
        face.link(LinkState::Up);
        let since = || metrics.faces()[0].1.down_since;
        // Up, but no position confirmed: a fault since it opened, not since it was looked at.
        assert_eq!(since(), Some(kyubi_core::TimestampMs::new(500)));
        hand.0.store(1_500, Ordering::Release);
        face.state(&DestinationState::Delivering);
        assert_eq!(since(), Some(kyubi_core::TimestampMs::new(500)));
        // Its first confirmed position ends it.
        face.delivered(Some(kyubi_core::SeqId::FIRST));
        assert_eq!(since(), None);
        // Opened again (a restart): a new fault with its own start.
        hand.0.store(3_000, Ordering::Release);
        let again = metrics.face("lake");
        again.link(LinkState::Up);
        assert_eq!(
            metrics.faces()[0].1.down_since,
            Some(kyubi_core::TimestampMs::new(3_000))
        );
    }
}
