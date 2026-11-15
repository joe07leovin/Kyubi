//! One fixed slot per configured person; unknown tokens never create state.
use kyubi_engine_api::Error;
use std::{
    num::{NonZeroU32, NonZeroU64},
    sync::Mutex,
    time::Instant,
};
/// Inject monotonic time into caller admission; never use caller-supplied time.
pub trait Clock: Send + Sync {
    /// Elapsed monotonic milliseconds.
    fn now_ms(&self) -> u64;
}
pub(crate) struct Monotonic(Instant);
impl Monotonic {
    pub fn new() -> Self {
        Self(Instant::now())
    }
}
impl Clock for Monotonic {
    fn now_ms(&self) -> u64 {
        u64::try_from(self.0.elapsed().as_millis()).unwrap_or(u64::MAX)
    }
}
#[derive(Clone, Copy)]
struct Window {
    start: u64,
    used: u32,
}
pub(crate) struct Limiter {
    windows: Mutex<Vec<Window>>,
    count: NonZeroU32,
    span: NonZeroU64,
}
impl Limiter {
    pub fn new(slots: usize, count: NonZeroU32, span: NonZeroU64, now: u64) -> Self {
        Self {
            windows: Mutex::new(vec![
                Window {
                    start: now,
                    used: 0
                };
                slots
            ]),
            count,
            span,
        }
    }
    pub fn admit(&self, slot: usize, now: u64) -> Result<(), Error> {
        let mut windows = self.windows.lock().map_err(|_| Error::TryLater)?;
        let window = windows.get_mut(slot).ok_or(Error::Unauthorized)?;
        let age = now.checked_sub(window.start).ok_or(Error::TryLater)?;
        if age >= self.span.get() {
            window.start = now;
            window.used = 0;
        }
        if window.used >= self.count.get() {
            return Err(Error::TryLater);
        }
        window.used += 1;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn thousand_calls_keep_other_people_usable_and_a_month_never_adds_slots() {
        let limiter = Limiter::new(
            2,
            NonZeroU32::new(100).unwrap_or(NonZeroU32::MIN),
            NonZeroU64::new(1000).unwrap_or(NonZeroU64::MIN),
            0,
        );
        let mut admitted = 0;
        for _ in 0..1000 {
            admitted += usize::from(limiter.admit(0, 0).is_ok());
        }
        assert_eq!(admitted, 100);
        assert_eq!(limiter.admit(1, 0), Ok(()));
        assert_eq!(limiter.admit(2, 0), Err(Error::Unauthorized));
        for second in 1..31 * 24 * 60 * 60 {
            assert_eq!(limiter.admit(0, second * 1000), Ok(()));
        }
        assert_eq!(limiter.windows.lock().map(|v| v.len()).ok(), Some(2));
        assert_eq!(limiter.admit(0, 0), Err(Error::TryLater));
    }
}
