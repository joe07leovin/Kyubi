//! Records a destination never accepts: set aside, counted, and a stop after a limit.
use crate::{DeliveryFactory, Error};
use kyubi_adapter_contract::{
    adapter_sink::{SetAsideError, SetAsidePolicy, SetAsideRecord, SetAsideStore},
    operations::PublishObserver,
};
use kyubi_core::{
    Alarm, AlarmKind, AlarmSink, AlarmSite, Envelope, LogId, RecordRef, SeqId, TimestampMs,
};
use std::sync::Arc;

/// Per-destination refusal state. No store means the first refusal stops.
#[derive(Default)]
pub(crate) struct Refusals {
    pub(crate) store: Option<Arc<dyn SetAsideStore>>,
    pub(crate) policy: Option<SetAsidePolicy>,
    pub(crate) alarms: Option<Arc<dyn AlarmSink>>,
    pub(crate) stopped: Option<String>,
    pub(crate) in_row: u32,
    /// Declared by the package: a refusal stops it, nothing is set aside or skipped.
    pub(crate) ordered: bool,
}
fn storage(error: SetAsideError) -> Error {
    Error::Detail(error.to_string())
}
/// Run file work on the blocking pool, so a slow disk never holds an async worker.
pub(crate) async fn on_disk<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, Error> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|error| Error::Detail(format!("file work ended: {error}")))
}
impl Refusals {
    /// Restore a stop that is still waiting for a person; show the store.
    pub(crate) async fn bind(
        &mut self,
        destination: &str,
        log: &LogId,
        observer: Option<&dyn PublishObserver>,
    ) -> Result<(), Error> {
        if let Some(store) = self.store.clone() {
            let (name, id) = (destination.to_owned(), log.clone());
            let summary = on_disk(move || store.summary(&name, &id))
                .await?
                .map_err(storage)?;
            self.stopped = summary.stopped.clone();
            if let Some(observer) = observer {
                observer.set_aside(&summary);
            }
        }
        Ok(())
    }
    /// True once a person resumed the destination (the stop marker is gone).
    pub(crate) async fn resumed(&mut self, destination: &str, log: &LogId) -> bool {
        let Some(store) = self.store.clone() else {
            return false;
        };
        let (name, id) = (destination.to_owned(), log.clone());
        if on_disk(move || store.summary(&name, &id))
            .await
            .is_ok_and(|summary| summary.is_ok_and(|summary| summary.stopped.is_none()))
        {
            self.stopped = None;
            self.in_row = 0;
            return true;
        }
        false
    }
    /// Keep one refused record, or stop when the limit in a row or the store size is reached.
    /// Returns an error when the destination stopped; the position must not move then.
    pub(crate) async fn set_aside(
        &mut self,
        destination: &str,
        log: &LogId,
        envelope: Envelope,
        reason: &str,
        observer: Option<&dyn PublishObserver>,
    ) -> Result<(), Error> {
        let at = envelope.id();
        self.in_row = self.in_row.saturating_add(1);
        if self.ordered {
            let cause = format!(
                "record {at} refused: {reason}; an ordered destination sends nothing after it"
            );
            return Err(self.stop(destination, log, at, cause).await);
        }
        let (Some(store), Some(policy)) = (self.store.clone(), self.policy.clone()) else {
            return Err(self
                .stop(
                    destination,
                    log,
                    at,
                    format!("record {at} refused: {reason}"),
                )
                .await);
        };
        if self.in_row >= policy.refusals_in_row.get() {
            let cause = format!(
                "{} refusals in a row; record {at} refused: {reason}",
                self.in_row
            );
            return Err(self.stop(destination, log, at, cause).await);
        }
        let record = SetAsideRecord {
            seq: at,
            envelope: envelope.to_wire(),
            cause: reason.into(),
        };
        let (name, id) = (destination.to_owned(), log.clone());
        let (put, summary) = on_disk(move || {
            let put = store.put(&name, &id, &record, policy.store_bytes);
            let summary = put.is_ok().then(|| store.summary(&name, &id));
            (put, summary)
        })
        .await?;
        match put {
            Ok(_) => {}
            Err(SetAsideError::Full) => {
                let cause = format!("set-aside store is full; record {at} refused: {reason}");
                return Err(self.stop(destination, log, at, cause).await);
            }
            Err(error) => return Err(storage(error)),
        }
        if let Some(observer) = observer
            && let Some(Ok(summary)) = summary
        {
            observer.set_aside(&summary);
        }
        Ok(())
    }
    async fn stop(&mut self, destination: &str, log: &LogId, at: SeqId, cause: String) -> Error {
        self.stop_at(destination, log, Some(at), cause).await
    }
    /// Stop durably, raise the one alarm, and wait for a person. `at` names the record
    /// the stop is about, when there is one.
    pub(crate) async fn stop_at(
        &mut self,
        destination: &str,
        log: &LogId,
        at: Option<SeqId>,
        cause: String,
    ) -> Error {
        let first = match self.store.clone() {
            Some(store) => {
                let (name, id, why) = (destination.to_owned(), log.clone(), cause.clone());
                match on_disk(move || store.stop(&name, &id, &why)).await {
                    Ok(Ok(first)) => first,
                    Ok(Err(error)) => return storage(error),
                    Err(error) => return error,
                }
            }
            None => self.stopped.is_none(),
        };
        self.stopped = Some(cause.clone());
        if first {
            let alarm = Alarm {
                kind: AlarmKind::DeliveryStopped {
                    destination: destination.into(),
                    reason: cause.clone(),
                },
                location: AlarmSite::Record(RecordRef {
                    log: log.clone(),
                    seq: at.unwrap_or(SeqId::FIRST),
                }),
                raised_at: TimestampMs::new(
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX)),
                ),
            };
            match &self.alarms {
                Some(alarms) => alarms.raise(alarm),
                None => kyubi_fs::say!("{destination}: ALARM stopped: {cause}"),
            }
        }
        Error::Stopped(cause)
    }
}

/// What a resend did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ResendReport {
    /// Records the destination now confirmed; removed from the store.
    pub delivered: u64,
    /// Records it still refuses; kept.
    pub refused: u64,
    /// The first cause still given, if any.
    pub cause: Option<String>,
    /// Whether the stop was lifted so delivery continues.
    pub resumed: bool,
}

/// After a person fixed the cause: send every set-aside record again, one at a time, in
/// order. Confirmed records leave the store; refused ones stay. When none is refused any
/// more the stop is lifted. A destination that is down fails this with its cause.
pub async fn resend(
    factory: &dyn DeliveryFactory,
    store: &dyn SetAsideStore,
    destination: &str,
    log: &LogId,
) -> Result<ResendReport, Error> {
    let records = store.list(destination, log).map_err(storage)?;
    let mut report = ResendReport::default();
    if !records.is_empty() {
        let mut session = factory.open(log).await?;
        for record in records {
            match session.deliver(vec![record.envelope]).await {
                Ok(ack) if ack == record.seq => {
                    store
                        .remove(destination, log, record.seq)
                        .map_err(storage)?;
                    report.delivered += 1;
                }
                Ok(_) => return Err(Error::Protocol),
                Err(Error::Refused { reason, .. }) => {
                    report.refused += 1;
                    report.cause.get_or_insert(reason);
                }
                Err(error) => {
                    let _ = session.close().await;
                    return Err(error);
                }
            }
        }
        session.close().await?;
    }
    if report.refused == 0 {
        store.resume(destination, log).map_err(storage)?;
        report.resumed = true;
    }
    Ok(report)
}
