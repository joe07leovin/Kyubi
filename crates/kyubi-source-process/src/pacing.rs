//! One shared gate for each normalized device address, independent of sessions.
use std::{
    collections::BTreeMap,
    num::NonZeroU64,
    sync::{Arc, Mutex, Weak},
    time::Duration,
};
use tokio::time::Instant;

#[derive(Default)]
pub(crate) struct Budgets(Mutex<BTreeMap<String, Weak<Gate>>>);
struct Gate {
    last: tokio::sync::Mutex<Option<Instant>>,
    intervals: Mutex<BTreeMap<u64, NonZeroU64>>,
    serial: std::sync::atomic::AtomicU64,
}
pub(crate) struct Lease {
    gate: Arc<Gate>,
    id: u64,
}
impl Budgets {
    pub fn register(
        &self,
        address: String,
        interval: NonZeroU64,
    ) -> Result<Arc<Lease>, crate::Error> {
        let mut budgets = self.0.lock().map_err(|_| crate::Error::Configuration)?;
        budgets.retain(|_, gate| gate.strong_count() != 0);
        let gate = budgets
            .get(&address)
            .and_then(Weak::upgrade)
            .unwrap_or_else(|| {
                Arc::new(Gate {
                    last: tokio::sync::Mutex::new(None),
                    intervals: Mutex::new(BTreeMap::new()),
                    serial: Default::default(),
                })
            });
        budgets.insert(address, Arc::downgrade(&gate));
        let id = gate
            .serial
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        gate.intervals
            .lock()
            .map_err(|_| crate::Error::Configuration)?
            .insert(id, interval);
        Ok(Arc::new(Lease { gate, id }))
    }
}
impl Lease {
    /// Change this connection's interval; the slowest active one on the device still wins.
    pub fn set(&self, interval: NonZeroU64) -> Result<(), crate::Error> {
        self.gate
            .intervals
            .lock()
            .map_err(|_| crate::Error::Configuration)?
            .insert(self.id, interval);
        Ok(())
    }
    pub async fn wait(&self) -> Result<(), crate::Error> {
        let mut last = self.gate.last.lock().await;
        loop {
            let interval = self
                .gate
                .intervals
                .lock()
                .map_err(|_| crate::Error::Configuration)?
                .values()
                .copied()
                .max()
                .ok_or(crate::Error::Configuration)?;
            let due = last.map(|last| last + Duration::from_millis(interval.get()));
            match due {
                Some(due) if due > Instant::now() => tokio::time::sleep_until(due).await,
                _ => break,
            }
        }
        *last = Some(Instant::now());
        Ok(())
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        if let Ok(mut intervals) = self.gate.intervals.lock() {
            intervals.remove(&self.id);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test(start_paused = true)]
    async fn connections_and_reconnects_share_the_slowest_active_profile_without_bursts() {
        let budgets = Budgets::default();
        let fast = budgets
            .register("one".into(), NonZeroU64::new(10).unwrap())
            .unwrap();
        let slow = budgets
            .register("one".into(), NonZeroU64::new(100).unwrap())
            .unwrap();
        let other = budgets
            .register("two".into(), NonZeroU64::new(10).unwrap())
            .unwrap();
        let start = Instant::now();
        fast.wait().await.unwrap();
        other.wait().await.unwrap();
        assert_eq!(Instant::now(), start);
        slow.wait().await.unwrap();
        assert_eq!(start.elapsed(), Duration::from_millis(100));
        fast.wait().await.unwrap();
        assert_eq!(start.elapsed(), Duration::from_millis(200));
        drop(slow);
        fast.wait().await.unwrap();
        assert_eq!(start.elapsed(), Duration::from_millis(210));
        let again = budgets
            .register("one".into(), NonZeroU64::new(10).unwrap())
            .unwrap();
        again.wait().await.unwrap();
        assert_eq!(start.elapsed(), Duration::from_millis(220));
    }
    fn policy(text: &str) -> kyubi_adapter_contract::installed_sources::SourcePolicy {
        let mut policy = toml::from_str::<toml::Table>(include_str!(
            "../../../config/source-process-defaults.toml"
        ))
        .unwrap();
        policy.extend(toml::from_str::<toml::Table>(text).unwrap());
        policy.try_into().unwrap()
    }
    /// Read as the collector does: wait at the gate, then set the next interval.
    async fn read(
        lease: &Lease,
        policy: &kyubi_adapter_contract::installed_sources::SourcePolicy,
        floor: NonZeroU64,
        completed: &mut u64,
    ) -> Instant {
        lease.wait().await.unwrap();
        *completed += 1;
        lease.set(policy.read_interval(floor, *completed)).unwrap();
        Instant::now()
    }
    #[tokio::test(start_paused = true)]
    async fn onboarding_reads_never_beat_the_device_cap_and_the_normal_rate_returns() {
        let floor = NonZeroU64::new(10).unwrap();
        let policy = policy(
            "interval_ms = 1000\nread_cap_interval_ms = 200\nonboarding = { interval_ms = 50, reads = 3 }",
        );
        let budgets = Budgets::default();
        let lease = budgets
            .register("one".into(), policy.read_interval(floor, 0))
            .unwrap();
        let mut completed = 0;
        let mut times = Vec::new();
        for _ in 0..6 {
            times.push(read(&lease, &policy, floor, &mut completed).await);
        }
        let gaps: Vec<_> = times
            .windows(2)
            .map(|w| w[1].duration_since(w[0]).as_millis())
            .collect();
        assert_eq!(gaps, [200, 200, 1000, 1000, 1000]);
    }
    #[tokio::test(start_paused = true)]
    async fn an_onboarding_connection_still_shares_the_slowest_interval_on_its_device() {
        let floor = NonZeroU64::new(10).unwrap();
        let policy = policy("interval_ms = 1000\nonboarding = { interval_ms = 50, reads = 2 }");
        let budgets = Budgets::default();
        let onboarding = budgets
            .register("one".into(), policy.read_interval(floor, 0))
            .unwrap();
        let steady = budgets
            .register("one".into(), NonZeroU64::new(300).unwrap())
            .unwrap();
        let (mut completed, start) = (0, Instant::now());
        read(&onboarding, &policy, floor, &mut completed).await;
        steady.wait().await.unwrap();
        assert_eq!(start.elapsed(), Duration::from_millis(300));
        read(&onboarding, &policy, floor, &mut completed).await;
        assert_eq!(start.elapsed(), Duration::from_millis(600));
        steady.wait().await.unwrap();
        assert_eq!(start.elapsed(), Duration::from_millis(1600));
        drop(steady);
        read(&onboarding, &policy, floor, &mut completed).await;
        assert_eq!(start.elapsed(), Duration::from_millis(2600));
    }
    #[tokio::test(start_paused = true)]
    async fn cancelled_wait_does_not_reserve_a_read_or_allow_a_burst() {
        let budgets = Budgets::default();
        let a = budgets
            .register("one".into(), NonZeroU64::new(100).unwrap())
            .unwrap();
        a.wait().await.unwrap();
        assert!(
            tokio::time::timeout(Duration::from_millis(20), a.wait())
                .await
                .is_err()
        );
        let start = Instant::now();
        a.wait().await.unwrap();
        assert_eq!(start.elapsed(), Duration::from_millis(80));
    }
}

#[cfg(test)]
mod load_tests {
    use super::*;
    #[tokio::test(start_paused = true)]
    async fn fifty_connections_with_equivalent_addresses_share_one_floor() {
        let budgets = Budgets::default();
        let leases: Vec<_> = (0..50)
            .map(|n| {
                budgets
                    .register(
                        kyubi_adapter_contract::fault_control::canonical_device_address(
                            if n % 2 == 0 {
                                "tcp://PLC.Example.:502/path"
                            } else {
                                "plc.example:123"
                            },
                        )
                        .unwrap(),
                        NonZeroU64::new(10).unwrap(),
                    )
                    .unwrap()
            })
            .collect();
        let start = Instant::now();
        let times = futures_util::future::join_all(leases.iter().map(|lease| async {
            lease.wait().await.unwrap();
            Instant::now()
        }))
        .await;
        assert_eq!(
            times.last().unwrap().duration_since(start),
            Duration::from_millis(490)
        );
        assert!(
            times
                .windows(2)
                .all(|w| w[1].duration_since(w[0]) >= Duration::from_millis(10))
        );
    }
}
