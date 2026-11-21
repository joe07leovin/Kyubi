//! Source failure policy over the shared retry scheduler. No duplicate backoff.
use kyubi_adapter_contract::fault_control::FaultControls;
use kyubi_core::SourceError;
use kyubi_retry::{Backoff, Clock, Jitter, WindowBudget};
use std::{
    num::{NonZeroU64, NonZeroUsize},
    time::Duration,
};
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Class {
    Transient,
    Malformed,
    Crash,
    Terminal,
}
impl Class {
    pub fn of(error: &SourceError) -> Self {
        match error {
            SourceError::MalformedData(_) => Self::Malformed,
            SourceError::ProcessCrashed(_) => Self::Crash,
            e if e.is_terminal() => Self::Terminal,
            _ => Self::Transient,
        }
    }
}
#[derive(Default)]
pub(crate) struct Retry {
    backoff: Option<Backoff>,
    restarts: Option<WindowBudget>,
    malformed_recorded: bool,
    restart_pending: bool,
    stopped: bool,
}
pub(crate) struct Plan {
    pub deadline: Duration,
    pub wait: u64,
    pub record_failed: bool,
}
impl Retry {
    pub fn stopped(&self) -> bool {
        self.stopped
    }
    pub fn before_connect(&mut self, clock: &dyn Clock) -> bool {
        if self.stopped {
            return false;
        }
        if !self.restart_pending {
            return true;
        }
        self.restart_pending = false;
        if self
            .restarts
            .as_mut()
            .is_none_or(|budget| !budget.admit(clock))
        {
            self.stopped = true;
            return false;
        }
        true
    }
    pub fn recovered(&mut self) {
        if let Some(backoff) = &mut self.backoff {
            backoff.reset();
        }
        self.malformed_recorded = false;
    }
    pub fn plan(
        &mut self,
        class: Class,
        clock: &dyn Clock,
        policy: FaultControls,
        base: NonZeroU64,
    ) -> Option<Plan> {
        if self.stopped || class == Class::Terminal {
            return None;
        }
        let restarts = self.restarts.get_or_insert_with(|| {
            WindowBudget::new(
                NonZeroUsize::new(policy.restart_limit_per_hour.get() as usize)
                    .unwrap_or(NonZeroUsize::MIN),
                Duration::from_secs(60 * 60),
            )
        });
        if class == Class::Crash {
            if !restarts.has_capacity(clock) {
                self.stopped = true;
                return None;
            }
            self.restart_pending = true;
        }
        let backoff = self.backoff.get_or_insert_with(|| {
            Backoff::new(
                Duration::from_millis(base.get()),
                Duration::from_millis(policy.max_fault_wait_ms.get()),
                Jitter::NONE,
                policy.backoff_multiplier,
            )
        });
        let scheduled = backoff.schedule(clock)?;
        let wait = if class == Class::Malformed {
            policy.malformed_retry_ms.get()
        } else {
            u64::try_from(scheduled.delay.as_millis()).ok()?
        };
        let record_failed = class == Class::Malformed && !self.malformed_recorded;
        if class == Class::Malformed {
            self.malformed_recorded = true;
        }
        Some(Plan {
            deadline: if class == Class::Malformed {
                clock.now().checked_add(Duration::from_millis(wait))?
            } else {
                scheduled.at
            },
            wait,
            record_failed,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    struct Time(Duration);
    impl Clock for Time {
        fn now(&self) -> Duration {
            self.0
        }
    }
    #[test]
    fn hundred_faults_grow_to_the_ceiling_without_resetting_on_connect() {
        let mut r = Retry::default();
        let p = FaultControls::default();
        let mut clock = Time(Duration::ZERO);
        let mut expected = 1000;
        for _ in 0..100 {
            let plan = r
                .plan(Class::Transient, &clock, p, NonZeroU64::new(1000).unwrap())
                .unwrap();
            assert_eq!(plan.wait, expected);
            clock.0 = plan.deadline;
            expected = (expected * 2).min(p.max_fault_wait_ms.get());
        }
        r.recovered();
        assert_eq!(
            r.plan(Class::Transient, &clock, p, NonZeroU64::new(1000).unwrap())
                .unwrap()
                .wait,
            1000
        );
    }
    #[test]
    fn malformed_is_retried_once_per_episode_and_restart_hour_survives_recovery() {
        let mut r = Retry::default();
        let p = FaultControls {
            restart_limit_per_hour: std::num::NonZeroU32::new(2).unwrap(),
            ..Default::default()
        };
        let mut clock = Time(Duration::ZERO);
        let base = NonZeroU64::new(1000).unwrap();
        let m = r.plan(Class::Malformed, &clock, p, base).unwrap();
        assert_eq!(m.wait, p.malformed_retry_ms.get());
        assert!(m.record_failed);
        assert!(
            !r.plan(Class::Malformed, &clock, p, base)
                .unwrap()
                .record_failed
        );
        r.recovered();
        assert!(r.plan(Class::Crash, &clock, p, base).is_some());
        assert!(r.before_connect(&clock));
        r.recovered();
        assert!(r.plan(Class::Crash, &clock, p, base).is_some());
        assert!(r.before_connect(&clock));
        assert!(r.plan(Class::Crash, &clock, p, base).is_none());
        clock.0 = Duration::from_secs(3599);
        assert!(r.plan(Class::Crash, &clock, p, base).is_none());
        clock.0 = Duration::from_secs(3600);
        assert!(!r.before_connect(&clock));
    }
    #[test]
    fn restart_window_is_charged_after_the_wait_when_the_restart_begins() {
        let mut r = Retry::default();
        let p = FaultControls {
            restart_limit_per_hour: std::num::NonZeroU32::new(2).unwrap(),
            ..Default::default()
        };
        let mut clock = Time(Duration::ZERO);
        let base = NonZeroU64::new(1000).unwrap();
        assert!(r.plan(Class::Crash, &clock, p, base).is_some());
        clock.0 = Duration::from_secs(1);
        assert!(r.before_connect(&clock));
        clock.0 = Duration::from_secs(2);
        r.recovered();
        assert!(r.plan(Class::Crash, &clock, p, base).is_some());
        clock.0 = Duration::from_secs(3);
        assert!(r.before_connect(&clock));
        // An hour since failure is still less than an hour since the first restart.
        clock.0 = Duration::from_secs(3600);
        assert!(r.plan(Class::Crash, &clock, p, base).is_none());
        assert!(r.stopped());
    }
}
