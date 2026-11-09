//! Pulled Source events over the existing bounded process session. No WAL ownership.
use super::{Error, Host, Session};
use async_trait::async_trait;
use kyubi_core::{
    BoxFuture, BoxStream, ChannelId, DataGap, DeviceId, GapCause, MonoNs, RawReading, RunId,
    Source, SourceChannel, SourceError, SourceEvent, SourceQuality, TimestampMs,
    adapter_source::{SourceFailure, WireChannel},
    connection_setup::SetupDraft,
};
use std::{
    collections::{BTreeMap, VecDeque},
    num::NonZeroU64,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::time::Instant;

/// Host-owned pacing captured by the caller. Neither duration has a library default.
#[derive(Clone, Copy)]
pub struct Polling {
    /// Delay between completed reads, milliseconds; idle batches are paced too.
    pub interval_ms: NonZeroU64,
    /// Delay before reconnect after transient failure or exhausted admission, milliseconds.
    pub reconnect_ms: NonZeroU64,
}

/// Existing Source port implemented by a reviewed read-only installed process.
pub struct ProcessSource {
    host: Host,
    device: DeviceId,
    settings: SetupDraft,
    wires: Vec<WireChannel>,
    channels: Vec<SourceChannel>,
    run: RunId,
    polling: Polling,
    session: Option<Session>,
    mono: Instant,
    started: TimestampMs,
    prior: BTreeMap<ChannelId, TimestampMs>,
    observer: Option<std::sync::Arc<dyn kyubi_core::operations::LinkObserver>>,
}

fn wall() -> Result<TimestampMs, SourceError> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| SourceError::Configuration("host receive clock is invalid".into()))?;
    let milliseconds = i64::try_from(now.as_millis())
        .map_err(|_| SourceError::Configuration("host receive clock is out of range".into()))?;
    Ok(TimestampMs::new(milliseconds))
}

fn later(delay: NonZeroU64) -> Result<Instant, SourceError> {
    Instant::now()
        .checked_add(Duration::from_millis(delay.get()))
        .ok_or_else(|| SourceError::Configuration("source pacing is out of range".into()))
}

fn failure(error: Error) -> SourceError {
    match error {
        Error::Configuration
        | Error::Launch
        | Error::Protocol
        | Error::Budget
        | Error::Phase
        | Error::Rejected(
            SourceFailure::Unsupported
            | SourceFailure::Configuration
            | SourceFailure::Authentication
            | SourceFailure::TrustRequired,
        ) => SourceError::Configuration(Box::new(error)),
        _ => SourceError::Connect(Box::new(error)),
    }
}

impl ProcessSource {
    /// Capture exact selection and explicit pacing. Construction never launches code.
    pub fn new(
        host: Host,
        device: DeviceId,
        settings: SetupDraft,
        wires: Vec<WireChannel>,
        run: RunId,
        polling: Polling,
    ) -> Result<Self, SourceError> {
        host.package
            .manifest
            .setup
            .validate_draft(&settings)
            .map_err(|_| failure(Error::Configuration))?;
        if wires.is_empty()
            || wires.len() > host.limits.channels.get()
            || [polling.interval_ms, polling.reconnect_ms]
                .iter()
                .any(|duration| {
                    Instant::now()
                        .checked_add(Duration::from_millis(duration.get()))
                        .is_none()
                })
        {
            return Err(failure(Error::Configuration));
        }
        let channels = wires
            .iter()
            .map(|wire| {
                wire.source_channel(&device)
                    .map_err(|_| failure(Error::Configuration))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut identities = std::collections::BTreeSet::new();
        if channels
            .iter()
            .any(|channel| !identities.insert(channel.id()))
        {
            return Err(failure(Error::Configuration));
        }
        Ok(Self {
            host,
            device,
            settings,
            wires,
            channels,
            run,
            polling,
            session: None,
            mono: Instant::now(),
            started: wall()?,
            prior: BTreeMap::new(),
            observer: None,
        })
    }

    /// Resume only exact selected channels from the caller's verified source-origin boundary.
    pub fn with_last_seen(
        mut self,
        prior: BTreeMap<ChannelId, TimestampMs>,
    ) -> Result<Self, SourceError> {
        let selected: std::collections::BTreeSet<_> =
            self.channels.iter().map(SourceChannel::id).collect();
        if prior.len() > self.channels.len() || prior.keys().any(|id| !selected.contains(id)) {
            return Err(failure(Error::Configuration));
        }
        self.prior = prior;
        Ok(self)
    }
    /// Observe actual session health independently of changing values or historical gaps.
    pub fn with_link_observer(
        mut self,
        observer: std::sync::Arc<dyn kyubi_core::operations::LinkObserver>,
    ) -> Self {
        self.observer = Some(observer);
        self
    }
    fn link(&self, state: kyubi_core::operations::LinkState) {
        if let Some(observer) = &self.observer {
            observer.link(state);
        }
    }
}

struct Running<'a> {
    source: &'a mut ProcessSource,
    shutdown: BoxFuture<'static, ()>,
    pending: VecDeque<Result<SourceEvent, SourceError>>,
    last_seen: BTreeMap<ChannelId, TimestampMs>,
    next: Instant,
    disconnected: bool,
    stopping: bool,
    finished: bool,
}
impl Running<'_> {
    fn gaps(&mut self) -> Result<(), SourceError> {
        self.gaps_for(GapCause::Disconnected)
    }
    fn gaps_for(&mut self, cause: GapCause) -> Result<(), SourceError> {
        let detected_at = wall()?;
        for channel in &self.source.channels {
            self.pending.push_back(Ok(SourceEvent::Gap(DataGap {
                channel: channel.id(),
                cause,
                last_seen: self
                    .last_seen
                    .get(&channel.id())
                    .copied()
                    .unwrap_or(self.source.started),
                detected_at,
            })));
        }
        Ok(())
    }
    fn failed(&mut self, error: SourceError) {
        self.source.link(if error.is_terminal() {
            kyubi_core::operations::LinkState::Failed
        } else {
            kyubi_core::operations::LinkState::Down
        });
        self.source.session = None;
        if !self.disconnected
            && let Err(clock) = self.gaps()
        {
            self.pending.push_back(Err(clock));
            self.stopping = true;
        }
        self.disconnected = true;
        self.stopping |= error.is_terminal();
        self.pending.push_back(Err(error));
        match later(self.source.polling.reconnect_ms) {
            Ok(next) => self.next = next,
            Err(error) => {
                self.pending.push_back(Err(error));
                self.stopping = true;
            }
        }
    }
}

#[async_trait]
impl Source for ProcessSource {
    async fn connect(&mut self) -> Result<(), SourceError> {
        self.link(kyubi_core::operations::LinkState::Connecting);
        self.session = None;
        let connected = async {
            let mut session = self.host.start().await.map_err(failure)?;
            session
                .open(
                    self.device.clone(),
                    self.settings.clone(),
                    self.wires.clone(),
                )
                .await
                .map_err(failure)?;
            Ok::<_, SourceError>(session)
        }
        .await;
        match connected {
            Ok(session) => {
                self.session = Some(session);
                self.link(kyubi_core::operations::LinkState::Up);
                Ok(())
            }
            Err(error) => {
                self.link(if error.is_terminal() {
                    kyubi_core::operations::LinkState::Failed
                } else {
                    kyubi_core::operations::LinkState::Down
                });
                Err(error)
            }
        }
    }

    async fn browse(&mut self) -> Result<Vec<SourceChannel>, SourceError> {
        let session = self
            .session
            .as_mut()
            .ok_or_else(|| SourceError::Browse("connect before discovery".into()))?;
        let (channels, next) = session
            .browse(None)
            .await
            .map_err(|error| SourceError::Browse(Box::new(error)))?;
        if next.is_some() {
            return Err(SourceError::Browse(
                "use paged setup discovery; partial results refused".into(),
            ));
        }
        channels
            .iter()
            .map(|wire| {
                wire.source_channel(&self.device)
                    .map_err(|_| failure(Error::Protocol))
            })
            .collect()
    }

    fn run(
        &mut self,
        shutdown: BoxFuture<'static, ()>,
    ) -> BoxStream<'_, Result<SourceEvent, SourceError>> {
        let disconnected = self.session.is_none();
        let prior = self.prior.clone();
        let mut state = Running {
            source: self,
            shutdown,
            pending: VecDeque::new(),
            last_seen: prior,
            next: Instant::now(),
            disconnected,
            stopping: false,
            finished: false,
        };
        if !state.last_seen.is_empty()
            && let Err(error) = state.gaps_for(GapCause::Downtime)
        {
            state.pending.push_back(Err(error));
            state.stopping = true;
        }
        if disconnected && let Err(error) = state.gaps() {
            state.pending.push_back(Err(error));
            state.stopping = true;
        }
        Box::pin(futures_util::stream::unfold(
            state,
            |mut state| async move {
                loop {
                    if let Some(event) = state.pending.pop_front() {
                        return Some((event, state));
                    }
                    if state.finished {
                        return None;
                    }
                    if state.stopping {
                        state.finished = true;
                        if let Some(mut session) = state.source.session.take()
                            && matches!(session.phase, super::Phase::Ready | super::Phase::Open)
                            && let Err(error) = session.close().await
                        {
                            state.source.link(kyubi_core::operations::LinkState::Failed);
                            return Some((Err(failure(error)), state));
                        }
                        state.source.link(kyubi_core::operations::LinkState::Closed);
                        return None;
                    }
                    tokio::select! {biased;
                        () = &mut state.shutdown => {state.stopping = true;continue;}
                        () = tokio::time::sleep_until(state.next) => {}
                    }
                    if state.source.session.is_none() {
                        let connected = tokio::select! {biased;
                            () = &mut state.shutdown => None,
                            result = state.source.connect() => Some(result),
                        };
                        match connected {
                            None => {
                                state.stopping = true;
                                continue;
                            }
                            Some(Err(error)) => {
                                state.failed(error);
                                continue;
                            }
                            Some(Ok(())) => {
                                if state.disconnected
                                    && let Err(error) = state.gaps()
                                {
                                    state.failed(error);
                                    continue;
                                }
                                state.disconnected = false;
                            }
                        }
                    }
                    let Some(session) = state.source.session.as_mut() else {
                        continue;
                    };
                    // Prefer an already-admitted completed batch over simultaneous shutdown.
                    let read = tokio::select! {biased;
                        result = session.read() => Some(result),
                        () = &mut state.shutdown => None,
                    };
                    match read {
                        None => state.stopping = true,
                        Some(Err(error)) => state.failed(failure(error)),
                        Some(Ok(samples)) => {
                            state.next = match later(state.source.polling.interval_ms) {
                                Ok(next) => next,
                                Err(error) => {
                                    state.failed(error);
                                    continue;
                                }
                            };
                            let at = match wall() {
                                Ok(at) => at,
                                Err(error) => {
                                    state.failed(error);
                                    continue;
                                }
                            };
                            let nanos = match u64::try_from(state.source.mono.elapsed().as_nanos())
                            {
                                Ok(nanos) => nanos,
                                Err(_) => {
                                    state.failed(SourceError::Configuration(
                                        "monotonic receive clock exhausted".into(),
                                    ));
                                    continue;
                                }
                            };
                            for sample in samples {
                                let channel =
                                    match sample.channel.source_channel(&state.source.device) {
                                        Ok(channel) => channel,
                                        Err(_) => {
                                            state.failed(failure(Error::Protocol));
                                            break;
                                        }
                                    };
                                state.last_seen.insert(channel.id(), at);
                                state.pending.push_back(Ok(SourceEvent::Reading(RawReading {
                                    channel,
                                    payload: sample.payload.into(),
                                    run: state.source.run,
                                    t_wall: at,
                                    t_mono: MonoNs::new(nanos),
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
                                })));
                            }
                        }
                    }
                }
            },
        ))
    }
}
