//! Bounded transient measurements. No I/O, callbacks never await or perform filesystem work.
use selvedge_core::operations::{LinkObserver, LinkSample, LinkState, PublishObserver};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
#[derive(Debug, Default, Clone)]
pub(crate) struct Sample {
    pub broker: Option<selvedge_core::BrokerAddr>,
    pub link: Option<LinkSample>,
    pub puback: Option<Duration>,
    pub puback_at: Option<selvedge_core::TimestampMs>,
}
#[derive(Debug, Default)]
pub(crate) struct LinkMetrics(Mutex<Sample>);
impl LinkMetrics {
    pub fn snapshot(&self) -> Sample {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}
impl LinkObserver for LinkMetrics {
    fn link(&self, state: LinkState) {
        let mut sample = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        sample.link = Some(LinkSample {
            state,
            at: crate::log_view::now(),
        });
        if state != LinkState::Up {
            sample.puback = None;
            sample.puback_at = None;
        }
    }
}
impl PublishObserver for LinkMetrics {
    fn broker(&self, address: &selvedge_core::BrokerAddr) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).broker = Some(address.clone());
    }
    fn acknowledged(&self, elapsed: Duration) {
        let mut sample = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        sample.puback = Some(elapsed);
        sample.puback_at = Some(crate::log_view::now());
    }
}
#[derive(Debug, Default)]
pub(crate) struct Metrics {
    faces: Mutex<BTreeMap<String, (u64, Arc<LinkMetrics>)>>,
    next: std::sync::atomic::AtomicU64,
}
impl Metrics {
    // Register only actual connection attempts; validation-only builders cannot replace active metrics.
    pub fn face(self: &Arc<Self>, name: &str) -> Arc<dyn PublishObserver> {
        Arc::new(Face {
            name: name.into(),
            generation: self.next.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            owner: self.clone(),
            sample: Arc::new(LinkMetrics::default()),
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
}
impl LinkObserver for Face {
    fn link(&self, state: LinkState) {
        self.sample.link(state);
        if matches!(self.name.as_str(), "json" | "sparkplug") {
            let mut faces = self
                .owner
                .faces
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if faces
                .get(&self.name)
                .is_none_or(|(generation, _)| *generation <= self.generation)
            {
                faces.insert(self.name.clone(), (self.generation, self.sample.clone()));
            }
        }
    }
}
impl PublishObserver for Face {
    fn broker(&self, address: &selvedge_core::BrokerAddr) {
        self.sample.broker(address);
    }
    fn acknowledged(&self, elapsed: Duration) {
        self.sample.acknowledged(elapsed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn old_publisher_events_and_validation_builds_cannot_replace_new_status() {
        let metrics = Arc::new(Metrics::default());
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
