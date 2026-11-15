//! One complete-call deadline wrapper. It never retries or owns engine work.
use kyubi_engine_api::Error;
use std::{future::Future, num::NonZeroU64, time::Duration};
pub(crate) async fn limit<F: Future>(
    milliseconds: NonZeroU64,
    work: F,
) -> Result<F::Output, Error> {
    let deadline = tokio::time::Instant::now()
        .checked_add(Duration::from_millis(milliseconds.get()))
        .ok_or(Error::Budget)?;
    let result = tokio::time::timeout_at(deadline, work)
        .await
        .map_err(|_| Error::Timeout)?;
    if tokio::time::Instant::now() >= deadline {
        return Err(Error::Timeout);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test(start_paused = true)]
    async fn hung_work_releases_its_call_at_the_captured_deadline() {
        let start = tokio::time::Instant::now();
        let wait = NonZeroU64::new(17).unwrap_or(NonZeroU64::MIN);
        assert_eq!(
            limit(wait, std::future::pending::<()>()).await,
            Err(Error::Timeout)
        );
        assert_eq!(start.elapsed(), Duration::from_millis(17));
    }
}
