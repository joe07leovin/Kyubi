//! Per-instance business attempt supervision. Policy, authentication, durable
//! intent and outcome persistence remain the application's responsibilities.
use kyubi_command::business::{BusinessWrite, BusinessWriteDriver, BusinessWriteOutcome};
use kyubi_command_contract::write::NotSentReason;
use kyubi_core::TimestampMs;
use std::time::Duration;

/// One exclusively owned adapter, without a queue or global driver lock.
/// The composition root bounds admission and persists intent/outcome.
///
/// Timeout, panic or an uncertain result quarantines this instance. Reconciliation
/// does not automatically make it reusable. A separately supervised process may
/// be needed to terminate a non-cooperative vendor SDK.
pub struct BusinessWorker<D: BusinessWriteDriver + 'static> {
    driver: Option<D>,
}
impl<D: BusinessWriteDriver + 'static> BusinessWorker<D> {
    /// Installs one adapter instance with exclusive ownership.
    pub fn new(driver: D) -> Self {
        Self {
            driver: Some(driver),
        }
    }
    /// False after ambiguity, panic, timeout or cancelled supervision.
    pub fn available(&self) -> bool {
        self.driver.is_some()
    }
    /// Performs at most one attempt under the smaller of remaining lifetime and
    /// native timeout. The caller rechecks active policy, ownership and
    /// authenticated approval immediately before this call. The supplied time
    /// is local dispatch time, never sender metadata. Construction must not
    /// itself dispatch a mutation.
    pub async fn attempt(
        &mut self,
        command: BusinessWrite,
        expires_at: TimestampMs,
        now: TimestampMs,
    ) -> BusinessWriteOutcome {
        let remaining = i128::from(expires_at.get()) - i128::from(now.get());
        if remaining <= 0 {
            return BusinessWriteOutcome::NotSent(NotSentReason::DeadlineExpired);
        }
        let Some(mut driver) = self.driver.take() else {
            return BusinessWriteOutcome::NotSent(NotSentReason::NotConnected);
        };
        let remaining = u64::try_from(remaining).unwrap_or(u64::MAX);
        let budget = command
            .timeout()
            .duration()
            .min(Duration::from_millis(remaining));
        let deadline = tokio::time::Instant::now() + budget;
        let task = tokio::spawn(async move {
            // Scheduling delay also consumes the budget. Never begin a vendor
            // call after its deadline just because the worker was queued.
            if tokio::time::Instant::now() >= deadline {
                return (
                    driver,
                    BusinessWriteOutcome::NotSent(NotSentReason::DeadlineExpired),
                );
            }
            let result = driver.write(&command).await;
            (driver, result)
        });
        let mut task = AbortOnDrop(task);
        match tokio::time::timeout_at(deadline, &mut task.0).await {
            Ok(Ok((driver, result))) => {
                if result != BusinessWriteOutcome::Uncertain {
                    self.driver = Some(driver);
                }
                result
            }
            // Dispatch may have happened; never synthesize NotSent.
            Ok(Err(_)) | Err(_) => BusinessWriteOutcome::Uncertain,
        }
    }
}
// Dropping supervision must not detach a cooperative native task.
// Cancellation never proves that a vendor mutation was not applied.
struct AbortOnDrop<T>(tokio::task::JoinHandle<T>);
impl<T> Drop for AbortOnDrop<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}
