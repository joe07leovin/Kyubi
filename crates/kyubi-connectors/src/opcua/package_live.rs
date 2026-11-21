//! The native package retains the existing source driver's sole output stream.
use kyubi_adapter_contract::{
    adapter_source::{
        SourceFailure, SourceNotice, SourceResult, WireChannel, WireEvent, WireSample,
    },
    operations::{LinkObserver, LinkState},
};
use kyubi_core::{
    Alarm, AlarmKind, AlarmSink, BoxStream, ChannelId, EdgeId, RunId, Source, SourceError,
    SourceEvent,
};
use kyubi_source_process::server::{EventsBudget, RequestContext};
use std::{
    collections::BTreeMap,
    future::poll_fn,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    task::Poll,
};
use tokio::sync::{mpsc, watch};
use tokio_util::sync::CancellationToken;

use super::{OpcUaDevice, OpcUaSource};

#[derive(Debug)]
struct Observe(watch::Sender<LinkState>);
impl LinkObserver for Observe {
    fn link(&self, state: LinkState) {
        self.0.send_replace(state);
    }
}

struct Notices {
    sender: mpsc::Sender<SourceNotice>,
    dropped: Arc<AtomicU64>,
}
impl Notices {
    fn lost(&self) {
        let mut previous = self.dropped.load(Ordering::Acquire);
        loop {
            match self.dropped.compare_exchange_weak(
                previous,
                previous.saturating_add(1),
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => break,
                Err(observed) => previous = observed,
            }
        }
    }
}
impl AlarmSink for Notices {
    fn raise(&self, alarm: Alarm) {
        let notice = match alarm.kind {
            AlarmKind::ServerCertificateRejected { thumbprint, file } => {
                SourceNotice::ServerCertificateRejected { thumbprint, file }
            }
            AlarmKind::ClientCertificateExpiring { file, not_after } => {
                SourceNotice::ClientCertificateExpiring { file, not_after }
            }
            AlarmKind::ClientCertificateExpired { file, not_after } => {
                SourceNotice::ClientCertificateExpired { file, not_after }
            }
            _ => {
                self.lost();
                return;
            }
        };
        if self.sender.try_send(notice).is_err() {
            self.lost();
        }
    }
}

/// One non-blocking look at a stream, outside Tokio's cooperative budget.
///
/// A page is filled with whatever the driver already holds. Polled inside the
/// budget, Tokio answers Pending after about 128 channel operations although
/// values are ready; the page then ended early and every read carried 127
/// values, capping intake near 1,200 values/s whatever the plant offered.
async fn look<S: futures_core::Stream + ?Sized>(
    mut stream: std::pin::Pin<&mut S>,
) -> Poll<Option<S::Item>> {
    tokio::task::unconstrained(poll_fn(|cx| Poll::Ready(stream.as_mut().poll_next(cx)))).await
}

/// Local control state only; subscriptions, reconnects, gaps, timers and the
/// data queue remain owned by the existing source driver.
pub(super) struct Live {
    stream: BoxStream<'static, Result<SourceEvent, SourceError>>,
    addresses: BTreeMap<String, WireChannel>,
    ids: BTreeMap<ChannelId, WireChannel>,
    notices: mpsc::Receiver<SourceNotice>,
    dropped: Arc<AtomicU64>,
    link: watch::Receiver<LinkState>,
    stop: CancellationToken,
    stopping: bool,
    ended: bool,
    pending: Option<WireEvent>,
    issue: Option<SourceFailure>,
}
impl Live {
    pub async fn open(
        device: OpcUaDevice,
        edge: EdgeId,
        selected: Vec<WireChannel>,
    ) -> Result<Self, SourceFailure> {
        if selected.is_empty() {
            return Err(SourceFailure::Configuration);
        }
        let configured: std::collections::HashSet<_> = device
            .channels
            .iter()
            .map(|native| native.source_channel(&device.id))
            .collect();
        let mut addresses = BTreeMap::new();
        let mut ids = BTreeMap::new();
        for wire in selected {
            if wire.protocol.namespace != "opcua" {
                return Err(SourceFailure::Configuration);
            }
            let channel = wire
                .source_channel(&device.id)
                .map_err(|_| SourceFailure::Configuration)?;
            if !configured.contains(&channel)
                || addresses
                    .insert(wire.address.clone(), wire.clone())
                    .is_some()
                || ids.insert(channel.id(), wire).is_some()
            {
                return Err(SourceFailure::Configuration);
            }
        }
        let (sender, notices) = mpsc::channel(device.read_limits.source_control_capacity.get());
        let dropped = Arc::new(AtomicU64::new(0));
        let (observed, link) = watch::channel(LinkState::Connecting);
        let alarms = Arc::new(Notices {
            sender,
            dropped: dropped.clone(),
        });
        let mut source = OpcUaSource::new(
            device,
            edge,
            RunId::new(0),
            Arc::new(crate::SystemClock::new()),
            alarms,
        )
        .with_link_observer(Arc::new(Observe(observed)));
        let pending = match source.connect().await {
            Ok(()) => None,
            Err(error) if error.is_terminal() => return Err(SourceFailure::Configuration),
            Err(SourceError::ClientCertificateExpired(_)) => Some(WireEvent::Notice {
                notice: SourceNotice::IdentityExpired {},
            }),
            Err(_) => Some(WireEvent::Notice {
                notice: SourceNotice::ConnectionFailure {},
            }),
        };
        let stop = CancellationToken::new();
        let stream = source.package_stream(Box::pin(stop.clone().cancelled_owned()));
        Ok(Self {
            stream,
            addresses,
            ids,
            notices,
            dropped,
            link,
            stop,
            stopping: false,
            ended: false,
            pending,
            issue: None,
        })
    }

    pub fn link(&self) -> LinkState {
        *self.link.borrow()
    }
    pub fn stop_intake(&mut self) {
        self.stopping = true;
        self.stop.cancel();
    }
    pub fn drained(&self) -> bool {
        self.ended
            && self.pending.is_none()
            && self.notices.is_empty()
            && self.dropped.load(Ordering::Acquire) == 0
    }

    fn convert(
        &mut self,
        item: Result<SourceEvent, SourceError>,
    ) -> Result<Option<WireEvent>, SourceFailure> {
        match item {
            Ok(SourceEvent::Reading(reading)) => {
                let selected = self
                    .addresses
                    .get(reading.channel.address.as_str())
                    .ok_or(SourceFailure::Configuration)?
                    .clone();
                let mut channel = selected.clone();
                channel.encoding = reading.channel.encoding.name().into();
                Ok(Some(WireEvent::Reading {
                    selected,
                    sample: WireSample {
                        channel,
                        payload: reading.payload.into_vec(),
                        source_time_ms: reading.t_origin.map(kyubi_core::TimestampMs::get),
                        quality: reading
                            .source_quality
                            .as_ref()
                            .map(|quality| quality.class.code()),
                        status: reading.source_quality.and_then(|quality| quality.native),
                    },
                }))
            }
            Ok(SourceEvent::Gap(gap)) => Ok(Some(WireEvent::Gap {
                channel: self
                    .ids
                    .get(&gap.channel)
                    .ok_or(SourceFailure::Configuration)?
                    .clone(),
                cause: gap.cause.code(),
                last_seen_ms: gap.last_seen.get(),
                detected_at_ms: gap.detected_at.get(),
            })),
            Ok(_) => Err(SourceFailure::Unsupported),
            Err(error) if error.is_terminal() => {
                self.issue = Some(SourceFailure::Configuration);
                Ok(None)
            }
            Err(SourceError::ClientCertificateExpired(_)) => Ok(Some(WireEvent::Notice {
                notice: SourceNotice::IdentityExpired {},
            })),
            Err(_) => Ok(Some(WireEvent::Notice {
                notice: SourceNotice::ConnectionFailure {},
            })),
        }
    }

    pub async fn read(
        &mut self,
        limit: usize,
        context: RequestContext,
    ) -> Result<SourceResult, SourceFailure> {
        if limit == 0 || self.drained() {
            return Err(SourceFailure::Configuration);
        }
        let mut budget = EventsBudget::new(context)?;
        let mut events = Vec::new();
        while events.len() < limit {
            let next = if let Some(event) = self.pending.take() {
                Some(event)
            } else {
                let lost = self.dropped.swap(0, Ordering::AcqRel);
                if lost > 0 {
                    Some(WireEvent::Notice {
                        notice: SourceNotice::AlarmOverflow { count: lost },
                    })
                } else if let Ok(notice) = self.notices.try_recv() {
                    Some(WireEvent::Notice { notice })
                } else if self.ended {
                    break;
                } else {
                    let polled = look(self.stream.as_mut()).await;
                    let item = match polled {
                        Poll::Ready(item) => item,
                        Poll::Pending if self.stopping && events.is_empty() => {
                            poll_fn(|cx| self.stream.as_mut().poll_next(cx)).await
                        }
                        Poll::Pending => break,
                    };
                    match item {
                        Some(item) => self.convert(item)?,
                        None => {
                            self.ended = true;
                            continue;
                        }
                    }
                }
            };
            let Some(event) = next else {
                continue;
            };
            if !budget.admit(&event) {
                self.pending = Some(event);
                if events.is_empty() {
                    return Err(SourceFailure::Budget);
                }
                break;
            }
            events.push(event);
        }
        let finished = self.drained();
        let issue = if finished {
            self.issue
                .or((!self.stopping).then_some(SourceFailure::Disconnected))
        } else {
            None
        };
        Ok(SourceResult::Events {
            events,
            link: self.link(),
            finished,
            issue,
        })
    }

    /// Lost parent input is failure, not a clean-close receipt. Still let the
    /// existing driver stop and release its session rather than abandoning it.
    pub async fn shutdown(&mut self) {
        self.stop_intake();
        while !self.ended {
            if poll_fn(|cx| self.stream.as_mut().poll_next(cx))
                .await
                .is_none()
            {
                self.ended = true;
            }
        }
    }
}
impl Drop for Live {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Regression (2026-11-18): a page stopped at 127 ready values because a
    /// budget-forced Pending was read as "nothing ready". Every queued value
    /// must be seen in one task, with no await between looks.
    #[tokio::test(flavor = "current_thread")]
    async fn one_look_per_value_sees_every_ready_value_past_the_cooperative_budget() {
        const READY: usize = 1_000;
        let (sender, mut receiver) = mpsc::channel(READY);
        for value in 0..READY {
            sender.try_send(value).expect("capacity holds every value");
        }
        let mut stream = futures_util::stream::poll_fn(move |cx| receiver.poll_recv(cx));
        let mut stream = std::pin::Pin::new(&mut stream);
        let mut seen = Vec::with_capacity(READY);
        while let Poll::Ready(Some(value)) = look(stream.as_mut()).await {
            seen.push(value);
            if seen.len() == READY {
                break;
            }
        }
        assert_eq!(seen, (0..READY).collect::<Vec<_>>());
        assert!(
            look(stream.as_mut()).await.is_pending(),
            "nothing more is ready"
        );
    }
}
