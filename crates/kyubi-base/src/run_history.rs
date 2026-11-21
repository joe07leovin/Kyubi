//! Independent package history sessions. The host owns scope, pacing and receive clocks.
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use kyubi_adapter_contract::{
    adapter_capabilities::{
        History, HistoryEligibility, HistoryFactory, HistoryQuery, SourceDefinition,
    },
    adapter_source::WireChannel,
};
use kyubi_core::TimeSpan;
use kyubi_core::{
    MonoNs, RawReading, Record, RunId, SourceChannel, SourceError, SourceQuality, TimestampMs,
};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::run_recovery::{Clock, HistoryEnd, HistoryError, HistoryReader, RawHistory};

pub struct ReceiveClock(Instant, crate::engine_ports::Clock);
impl ReceiveClock {
    pub fn new(clock: crate::engine_ports::Clock) -> Self {
        Self(Instant::now(), clock)
    }
}
impl Clock for ReceiveClock {
    fn wall(&self) -> TimestampMs {
        self.1.now()
    }
    fn mono(&self) -> MonoNs {
        MonoNs::new(u64::try_from(self.0.elapsed().as_nanos()).unwrap_or(u64::MAX))
    }
}

pub struct Reader {
    factory: Arc<dyn HistoryFactory>,
    definition: SourceDefinition,
    session: Option<Box<dyn History>>,
    run: RunId,
    clock: Arc<dyn Clock>,
    last_page: Option<tokio::time::Instant>,
    live: mpsc::WeakSender<Record>,
    busy_percent: u32,
}
impl Reader {
    pub fn new(
        factory: Arc<dyn HistoryFactory>,
        definition: SourceDefinition,
        run: RunId,
        clock: Arc<dyn Clock>,
        live: mpsc::WeakSender<Record>,
        busy_percent: u32,
    ) -> Self {
        Self {
            factory,
            definition,
            session: None,
            run,
            clock,
            last_page: None,
            live,
            busy_percent,
        }
    }
    async fn release(&mut self) {
        if let Some(mut session) = self.session.take()
            && session.close().await.is_err()
        {
            tracing::warn!("history session close failed; session discarded");
        }
    }
    async fn chunk(
        &mut self,
        selected: WireChannel,
        span: TimeSpan,
        values: &mut Vec<RawReading>,
    ) -> Result<HistoryEnd, HistoryError> {
        let policy = self.definition.connection.policy.clone();
        if self.session.is_none() {
            self.session = Some(self.factory.history(&self.definition).await.map_err(|e| {
                if matches!(e, SourceError::Unsupported) {
                    HistoryError::NotSupported
                } else {
                    HistoryError::Failed
                }
            })?);
        }
        let mut cursor = None;
        loop {
            while self.live.upgrade().is_some_and(|queue| {
                queue.capacity() == 0
                    || (queue.max_capacity() - queue.capacity()).saturating_mul(100)
                        > queue
                            .max_capacity()
                            .saturating_mul(self.busy_percent as usize)
            }) {
                tokio::time::sleep(Duration::from_millis(policy.recovery.pause_poll_ms.get()))
                    .await;
            }
            if let Some(at) = self.last_page {
                tokio::time::sleep_until(
                    at + Duration::from_secs(1) / policy.recovery.max_requests_per_s.get(),
                )
                .await;
            }
            let Some(session) = self.session.as_mut() else {
                return Err(HistoryError::Failed);
            };
            let result = session
                .read(HistoryQuery {
                    channel: selected.clone(),
                    start_ms: span.start.get(),
                    end_ms: span.end.get(),
                    cursor: cursor.take(),
                })
                .await;
            self.last_page = Some(tokio::time::Instant::now());
            let page = match result {
                Ok(page) => page,
                Err(error) => {
                    self.release().await;
                    if !values.is_empty() {
                        return Ok(HistoryEnd::Interrupted);
                    }
                    return Err(if matches!(error, SourceError::Unsupported) {
                        HistoryError::NotSupported
                    } else {
                        HistoryError::Failed
                    });
                }
            };
            if page.eligibility != HistoryEligibility::Supported {
                if !values.is_empty() {
                    return Ok(HistoryEnd::Interrupted);
                }
                return Err(match page.eligibility {
                    HistoryEligibility::Unsupported => HistoryError::NotSupported,
                    _ => HistoryError::Unknown,
                });
            }
            for sample in page.samples {
                let channel = sample
                    .channel
                    .source_channel(
                        &kyubi_core::DeviceId::new(&self.definition.connection.id)
                            .map_err(|_| HistoryError::Failed)?,
                    )
                    .map_err(|_| HistoryError::Failed)?;
                values.push(RawReading {
                    channel,
                    payload: sample.payload.into(),
                    run: self.run,
                    t_wall: self.clock.wall(),
                    t_mono: self.clock.mono(),
                    t_origin: sample.source_time_ms.map(TimestampMs::new),
                    source_id: None,
                    source_quality: sample
                        .quality
                        .and_then(kyubi_core::QualityClass::from_code)
                        .map(|class| SourceQuality {
                            class,
                            native: sample.status,
                        }),
                    late: None,
                });
            }
            if page.next.is_none() {
                return Ok(if page.complete {
                    HistoryEnd::Complete
                } else {
                    HistoryEnd::Truncated
                });
            }
            // Preserve every admitted page. Stop before another page could exceed the
            // aggregate bound; never truncate an already observed page's values.
            if policy
                .recovery
                .max_values_per_chunk
                .get()
                .saturating_sub(values.len())
                < policy.values.get()
            {
                self.release().await;
                return Ok(HistoryEnd::Truncated);
            }
            cursor = page.next;
        }
    }
}
impl HistoryReader for Reader {
    async fn close(&mut self) {
        self.release().await;
    }
    async fn read(
        &mut self,
        channel: &SourceChannel,
        span: TimeSpan,
        stop: &CancellationToken,
    ) -> Result<RawHistory, HistoryError> {
        let selected = self
            .definition
            .connection
            .channels
            .iter()
            .find(|w| {
                w.source_channel(&channel.device)
                    .is_ok_and(|c| c == *channel)
            })
            .cloned()
            .ok_or(HistoryError::Failed)?;
        let deadline = Duration::from_millis(
            self.definition
                .connection
                .policy
                .recovery
                .overall_timeout_ms
                .get(),
        );
        let mut values = Vec::new();
        let result = tokio::select! {
            biased;
            () = stop.cancelled() => Err(HistoryError::Stopped),
            result = tokio::time::timeout(deadline, self.chunk(selected, span, &mut values)) => result.unwrap_or(Err(HistoryError::Failed)),
        };
        if result.is_err() {
            self.release().await;
        }
        match result {
            Ok(end) => Ok(RawHistory { values, end }),
            Err(HistoryError::Stopped) => Err(HistoryError::Stopped),
            Err(error) if values.is_empty() => Err(error),
            Err(_) => Ok(RawHistory {
                values,
                end: HistoryEnd::Interrupted,
            }),
        }
    }
}

#[cfg(test)]
mod tests;
